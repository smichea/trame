//! Block functions are parsed as syntax only. We own type checking, generic
//! specialization, lexical slots, control flow and execution. No macro expansion.
pub(crate) mod runtime;
use anyhow::{Context, Result, bail, ensure};
use runtime::{Machine, Op, Val};
use std::collections::{BTreeMap as Map, BTreeSet as Set};
use syn::{Block, Expr, Item, Pat, Stmt, Type, spanned::Spanned};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Ty {
    Num,
    Bool,
    Text,
    Unit,
    // Only present while checking declarations before specialization.
    Param(usize),
    Array(Box<Ty>),
    Record(String, Vec<Ty>),
}
use Ty::*;
impl Ty {
    fn array(self) -> Self {
        Array(Box::new(self))
    }
    fn scalar(&self) -> bool {
        matches!(self, Num | Bool | Text)
    }
    fn element(&self) -> Result<Ty> {
        if let Array(t) = self {
            Ok(*t.clone())
        } else {
            bail!("expected array, got {self:?}")
        }
    }
}
type Bindings = Map<String, Ty>;
fn simple(p: &syn::Path) -> Result<String> {
    Ok(p.get_ident().context("expected simple name")?.to_string())
}
fn parts(t: &Type) -> Result<(String, Vec<&Type>)> {
    let Type::Path(p) = t else {
        bail!("expected type name")
    };
    ensure!(
        p.qself.is_none() && p.path.leading_colon.is_none() && p.path.segments.len() == 1,
        "unsupported type"
    );
    let s = &p.path.segments[0];
    let args = match &s.arguments {
        syn::PathArguments::None => vec![],
        syn::PathArguments::AngleBracketed(a) if !a.args.is_empty() => a
            .args
            .iter()
            .map(|v| match v {
                syn::GenericArgument::Type(t) => Ok(t),
                _ => bail!("expected type parameter"),
            })
            .collect::<Result<_>>()?,
        _ => bail!("unsupported type arguments"),
    };
    Ok((s.ident.to_string(), args))
}
fn params(g: &syn::Generics) -> Result<Vec<String>> {
    ensure!(g.where_clause.is_none(), "unexpected constraints");
    ensure!(
        g.lt_token.is_none() || !g.params.is_empty(),
        "empty type parameter list"
    );
    let mut names = vec![];
    for p in &g.params {
        let syn::GenericParam::Type(t) = p else {
            bail!("expected generic type")
        };
        let n = t.ident.to_string();
        ensure!(
            !names.contains(&n)
                && t.attrs.is_empty()
                && t.colon_token.is_none()
                && t.bounds.is_empty()
                && t.default.is_none()
                && !matches!(n.as_str(), "Num" | "Bool" | "Text" | "Array"),
            "bad type parameter {n}"
        );
        names.push(n)
    }
    Ok(names)
}
#[derive(Clone, Debug)]
pub(crate) enum Ins {
    Step(Op, usize),
    TextLit(String),
    Call(usize),
    Jump(usize),
    Unless(usize),
}
#[derive(Default)]
pub struct Application {
    pub(crate) functions: Vec<Vec<Ins>>,
    pub(crate) names: Vec<String>,
}
impl Application {
    pub fn compile(text: &str) -> Result<Self> {
        let file = syn::parse_file(text)?;
        ensure!(
            file.attrs.is_empty() && file.shebang.is_none(),
            "unexpected file attributes"
        );
        let mut c = Compiler::default();
        for item in file.items {
            match item {
                Item::Fn(f) => {
                    let n = f.sig.ident.to_string();
                    ensure!(
                        f.attrs.is_empty()
                            && f.sig.asyncness.is_none()
                            && f.sig.abi.is_none()
                            && f.sig.constness.is_none()
                            && f.sig.variadic.is_none()
                            && f.sig.unsafety.is_none()
                            && matches!(f.vis, syn::Visibility::Inherited),
                        "unsupported function qualifiers"
                    );
                    ensure!(
                        !builtin(&n) && c.funcs.insert(n.clone(), f).is_none(),
                        "duplicate or reserved function {n}"
                    );
                }
                Item::Struct(s) => {
                    let n = s.ident.to_string();
                    ensure!(
                        s.attrs.is_empty()
                            && matches!(s.vis, syn::Visibility::Inherited)
                            && matches!(s.fields, syn::Fields::Named(_))
                            && !matches!(n.as_str(), "Num" | "Bool" | "Text" | "Array"),
                        "expected named record"
                    );
                    let mut fields = Set::new();
                    for f in &s.fields {
                        ensure!(
                            f.attrs.is_empty() && matches!(f.vis, syn::Visibility::Inherited),
                            "unsupported field qualifiers"
                        );
                        ensure!(
                            fields.insert(f.ident.as_ref().unwrap().to_string()),
                            "duplicate field"
                        )
                    }
                    ensure!(c.records.insert(n, s).is_none(), "duplicate struct");
                }
                _ => bail!("expected fn or struct"),
            }
        }
        c.validate_declarations()?;
        let entry = c.funcs.get("main").context("missing fn main()")?;
        ensure!(
            entry.sig.inputs.is_empty() && entry.sig.generics.params.is_empty(),
            "main takes no parameters"
        );
        ensure!(
            c.instantiate("main", &[])?.1 == Unit,
            "main must return unit"
        );
        for (name, f) in c.funcs.clone() {
            if f.sig.generics.params.is_empty() {
                let args = signature(&f)?
                    .into_iter()
                    .map(|(_, t)| c.ty(t, &Bindings::new()))
                    .collect::<Result<Vec<_>>>()?;
                c.instantiate(&name, &args)?;
            }
        }
        Ok(c.app)
    }
    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({"functions":self.names,"instructions":self.functions.iter().map(Vec::len).sum::<usize>()})
    }
    pub fn run(&self, args: &[String]) -> Result<()> {
        let mut m = Machine {
            args: args.to_vec(),
            ..Machine::default()
        };
        let mut calls = vec![];
        let (mut id, mut pc) = (0, 0);
        loop {
            let Some(i) = self.functions[id].get(pc) else {
                if let Some((f, next)) = calls.pop() {
                    id = f;
                    pc = next;
                    continue;
                }
                break;
            };
            pc += 1;
            match i {
                Ins::TextLit(s) => m.values.push(Val::Text(s.as_str().into())),
                Ins::Step(op, n) => m
                    .step(*op, *n)
                    .map_err(anyhow::Error::msg)
                    .with_context(|| self.names[id].clone())?,
                Ins::Jump(to) => pc = *to,
                Ins::Unless(to) => {
                    if !m.branch().map_err(anyhow::Error::msg)? {
                        pc = *to
                    }
                }
                Ins::Call(callee) => {
                    calls.push((id, pc));
                    id = *callee;
                    pc = 0
                }
            }
        }
        ensure!(
            matches!(m.values.as_slice(), [Val::Unit]),
            "unbalanced application"
        );
        Ok(())
    }
}
fn signature(f: &syn::ItemFn) -> Result<Vec<(String, &Type)>> {
    let mut names = Set::new();
    f.sig
        .inputs
        .iter()
        .map(|a| {
            let syn::FnArg::Typed(v) = a else {
                bail!("methods are not supported")
            };
            let Pat::Ident(i) = &*v.pat else {
                bail!("expected parameter name")
            };
            ensure!(
                v.attrs.is_empty()
                    && i.by_ref.is_none()
                    && i.mutability.is_none()
                    && i.subpat.is_none(),
                "parameters are immutable"
            );
            ensure!(
                names.insert(i.ident.to_string()),
                "duplicate parameter {}",
                i.ident
            );
            Ok((i.ident.to_string(), v.ty.as_ref()))
        })
        .collect()
}
#[derive(Default)]
struct Compiler {
    funcs: Map<String, syn::ItemFn>,
    records: Map<String, syn::ItemStruct>,
    compiled: Map<(String, Vec<Ty>), (usize, Ty)>,
    app: Application,
    depth: usize,
}
impl Compiler {
    // Check names, arities and inference even for generic declarations that
    // have no callers. Only inputs can supply a type argument in Trame.
    fn inputs<'a>(
        &self,
        generics: &syn::Generics,
        types: impl Iterator<Item = &'a Type>,
    ) -> Result<(Bindings, Vec<Ty>)> {
        let vars = params(generics)?
            .into_iter()
            .enumerate()
            .map(|(i, n)| (n, Param(i)))
            .collect::<Bindings>();
        let inputs = types
            .map(|t| self.ty(t, &vars))
            .collect::<Result<Vec<_>>>()?;
        let mut used = Set::new();
        let mut todo = inputs.iter().collect::<Vec<_>>();
        while let Some(ty) = todo.pop() {
            match ty {
                Param(i) => {
                    used.insert(*i);
                }
                Array(t) => todo.push(t),
                Record(_, args) => todo.extend(args),
                _ => {}
            }
        }
        ensure!(
            used.len() == vars.len(),
            "cannot infer all type parameters from inputs"
        );
        Ok((vars, inputs))
    }

    fn validate_declarations(&self) -> Result<()> {
        self.validate_records()?;
        for (name, f) in &self.funcs {
            let args = signature(f)?;
            let (vars, _) = self
                .inputs(&f.sig.generics, args.into_iter().map(|(_, t)| t))
                .with_context(|| format!("parameters of {name}"))?;
            if let syn::ReturnType::Type(_, t) = &f.sig.output {
                self.ty(t, &vars)
                    .with_context(|| format!("return type of {name}"))?;
            }
        }
        Ok(())
    }

    // Record which generic arguments are stored by value. For example
    // Wrap<T> { value: T } embeds T, but List<T> { items: Array<T> } does
    // not. A back edge while computing a layout has no finite value.
    fn validate_records(&self) -> Result<()> {
        let mut pending = Map::new();
        for (name, decl) in &self.records {
            let (_, fields) = self
                .inputs(&decl.generics, decl.fields.iter().map(|f| &f.ty))
                .with_context(|| format!("struct {name}"))?;
            pending.insert(name, fields);
        }
        let mut layouts = Map::<_, Set<usize>>::new();
        while let Some((name, fields)) = pending.pop_first() {
            let mut stack = vec![(name, fields, Set::new())];
            while let Some((_, todo, inline)) = stack.last_mut() {
                match todo.pop() {
                    Some(Param(i)) => {
                        inline.insert(i);
                    }
                    Some(Record(dep, args)) => {
                        if let Some(indices) = layouts.get(&dep) {
                            for (i, arg) in args.into_iter().enumerate() {
                                if indices.contains(&i) {
                                    todo.push(arg);
                                }
                            }
                        } else {
                            // A known record in neither map is on this stack.
                            let (name, fields) = pending
                                .remove_entry(&dep)
                                .with_context(|| format!("recursive record by value: {dep}"))?;
                            todo.push(Record(dep, args));
                            stack.push((name, fields, Set::new()));
                        }
                    }
                    Some(Array(_) | Num | Text | Bool | Unit) => {}
                    None => {
                        let (name, _, inline) = stack.pop().unwrap();
                        layouts.insert(name, inline);
                    }
                }
            }
        }
        Ok(())
    }

    fn ty(&self, t: &Type, vars: &Bindings) -> Result<Ty> {
        let (n, a) = parts(t)?;
        Ok(match (n.as_str(), a.as_slice()) {
            ("Num", []) => Num,
            ("Text", []) => Text,
            ("Bool", []) => Bool,
            ("Array", [t]) => self.ty(t, vars)?.array(),
            _ if vars.contains_key(&n) => {
                ensure!(a.is_empty(), "type parameter {n} takes no arguments");
                vars[&n].clone()
            }
            _ => {
                let decl = self
                    .records
                    .get(&n)
                    .with_context(|| format!("unknown type {n}"))?;
                ensure!(
                    a.len() == decl.generics.params.len(),
                    "wrong type arguments for {n}"
                );
                Record(
                    n,
                    a.into_iter()
                        .map(|t| self.ty(t, vars))
                        .collect::<Result<_>>()?,
                )
            }
        })
    }
    fn infer(&self, t: &Type, actual: &Ty, g: &[String], vars: &mut Bindings) -> Result<()> {
        let (name, args) = parts(t)?;
        if g.contains(&name) {
            ensure!(
                args.is_empty() && vars.entry(name).or_insert_with(|| actual.clone()) == actual,
                "inconsistent generic argument"
            );
            return Ok(());
        }
        if let ("Array", [e], Array(item)) = (name.as_str(), args.as_slice(), actual) {
            return self.infer(e, item, g, vars);
        }
        if let Record(n, types) = actual
            && *n == name
            && args.len() == types.len()
        {
            for (p, a) in args.into_iter().zip(types) {
                self.infer(p, a, g, vars)?
            }
            return Ok(());
        }
        ensure!(
            self.ty(t, vars)? == *actual,
            "unexpected argument {actual:?}, expected {name}"
        );
        Ok(())
    }
    fn fields(&self, ty: &Ty) -> Result<Vec<(String, Ty)>> {
        let Record(n, v) = ty else {
            bail!("expected record")
        };
        let s = &self.records[n];
        let vars = params(&s.generics)?
            .into_iter()
            .zip(v.iter().cloned())
            .collect();
        s.fields
            .iter()
            .map(|f| {
                Ok((
                    f.ident.as_ref().unwrap().to_string(),
                    self.ty(&f.ty, &vars)?,
                ))
            })
            .collect()
    }
    fn instantiate(&mut self, n: &str, args: &[Ty]) -> Result<(usize, Ty)> {
        let key = (n.to_owned(), args.to_vec());
        if let Some(old) = self.compiled.get(&key) {
            return Ok(old.clone());
        }
        ensure!(
            self.compiled.len() < 4096 && self.depth < 64,
            "too many specializations"
        );
        let f = self
            .funcs
            .get(n)
            .with_context(|| format!("unknown function {n}"))?
            .clone();
        let generic = params(&f.sig.generics)?;
        let inputs = signature(&f)?;
        ensure!(inputs.len() == args.len(), "wrong arity for {n}");
        let mut vars = Bindings::new();
        for ((_, t), a) in inputs.iter().zip(args) {
            self.infer(t, a, &generic, &mut vars)?
        }
        ensure!(
            vars.len() == generic.len(),
            "cannot infer type arguments for {n}"
        );
        let result = match &f.sig.output {
            syn::ReturnType::Default => Unit,
            syn::ReturnType::Type(_, t) => self.ty(t, &vars)?,
        };
        let id = self.app.functions.len();
        self.compiled.insert(key, (id, result.clone()));
        self.app.names.push(format!("{n}{args:?}"));
        self.app.functions.push(vec![]);
        self.depth += 1;
        let mut b = Body {
            owner: self,
            vars,
            scope: Map::new(),
            count: 0,
            code: vec![Ins::Step(Op::Enter, 0)],
        };
        for ((name, _), t) in inputs.into_iter().zip(args).rev() {
            let slot = b.bind(name, t.clone(), false)?;
            b.op(Op::Store, slot);
        }
        let actual = b.block(&f.block).with_context(|| format!("function {n}"))?;
        ensure!(actual == result, "{n}: expected {result:?}, got {actual:?}");
        b.op(Op::Leave, 0);
        b.code[0] = Ins::Step(Op::Enter, b.count);
        self.app.functions[id] = b.code;
        self.depth -= 1;
        Ok((id, result))
    }
}
fn builtin(n: &str) -> bool {
    matches!(
        n,
        "push"
            | "len"
            | "print"
            | "show"
            | "number"
            | "split"
            | "trim"
            | "lines"
            | "args"
            | "read"
            | "write"
            | "check"
            | "fail"
            | "numeric"
            | "round"
            | "abs"
            | "floor"
            | "sqrt"
    )
}
struct Body<'a> {
    owner: &'a mut Compiler,
    vars: Bindings,
    scope: Map<String, (usize, Ty, bool)>,
    count: usize,
    code: Vec<Ins>,
}
impl Body<'_> {
    fn op(&mut self, op: Op, arg: usize) {
        self.code.push(Ins::Step(op, arg))
    }
    fn emit(&mut self, op: Op) {
        self.op(op, 0)
    }
    fn reserve(&mut self) -> usize {
        self.count += 1;
        self.count - 1
    }
    fn bind(&mut self, name: String, ty: Ty, mutable: bool) -> Result<usize> {
        let id = self.reserve();
        ensure!(
            self.scope.insert(name.clone(), (id, ty, mutable)).is_none(),
            "duplicate variable {name}"
        );
        Ok(id)
    }
    fn slot(&self, e: &Expr, write: bool) -> Result<(usize, Ty)> {
        let Expr::Path(p) = e else {
            bail!("expected a variable")
        };
        let n = simple(&p.path)?;
        let (i, t, mut_ok) = self
            .scope
            .get(&n)
            .with_context(|| format!("undefined {n}"))?;
        ensure!(!write || *mut_ok, "immutable {n}");
        Ok((*i, t.clone()))
    }
    fn patch(&mut self, index: usize) {
        let target = self.code.len();
        match &mut self.code[index] {
            Ins::Unless(pos) | Ins::Jump(pos) => *pos = target,
            _ => unreachable!(),
        }
    }
    fn guard(&mut self) -> usize {
        let i = self.code.len();
        self.code.push(Ins::Unless(0));
        i
    }
    fn block(&mut self, b: &Block) -> Result<Ty> {
        let before = self.scope.clone();
        let mut result = None;
        for (i, s) in b.stmts.iter().enumerate() {
            let line = s.span().start().line;
            match s {
                Stmt::Local(l) => {
                    let init = l.init.as_ref().context("missing initializer")?;
                    ensure!(init.diverge.is_none(), "unsupported let else");
                    let (pat, expected) = match &l.pat {
                        Pat::Type(t) => (&*t.pat, Some(self.owner.ty(&t.ty, &self.vars)?)),
                        v => (v, None),
                    };
                    let Pat::Ident(v) = pat else {
                        bail!("expected binding")
                    };
                    ensure!(
                        v.by_ref.is_none() && v.subpat.is_none(),
                        "expected a simple variable"
                    );
                    let ty = if matches!(&*init.expr,Expr::Array(a) if a.elems.is_empty()) {
                        let ty = expected.clone().context("empty array needs a type")?;
                        ty.element()?;
                        self.emit(Op::Group);
                        ty
                    } else {
                        self.expr(&init.expr)
                            .with_context(|| format!("line {line}"))?
                    };
                    ensure!(
                        expected.is_none_or(|t| t == ty),
                        "incorrect variable type at line {line}"
                    );
                    let slot = self.bind(v.ident.to_string(), ty, v.mutability.is_some())?;
                    self.op(Op::Store, slot)
                }
                Stmt::Expr(e, semi) => {
                    let ty = self.expr(e).with_context(|| format!("line {line}"))?;
                    if i + 1 == b.stmts.len() && semi.is_none() {
                        result = Some(ty)
                    } else {
                        self.emit(Op::Pop)
                    }
                }
                _ => bail!("unsupported statement at line {line}"),
            }
        }
        for (n, (slot, _, _)) in &self.scope {
            if !before.contains_key(n) {
                self.code.push(Ins::Step(Op::Clear, *slot))
            }
        }
        self.scope = before;
        if let Some(t) = result {
            Ok(t)
        } else {
            self.emit(Op::Unit);
            Ok(Unit)
        }
    }
    fn expr(&mut self, e: &Expr) -> Result<Ty> {
        match e {
            Expr::Paren(p) => self.expr(&p.expr),
            Expr::Block(b) => self.block(&b.block),
            Expr::Path(_) => {
                let (n, t) = self.slot(e, false)?;
                self.op(Op::Load, n);
                Ok(t)
            }
            Expr::Lit(x) => {
                let v = match &x.lit {
                    syn::Lit::Str(t) => {
                        self.code.push(Ins::TextLit(t.value()));
                        return Ok(Text);
                    }
                    syn::Lit::Bool(t) => {
                        self.op(Op::Boolean, t.value() as usize);
                        return Ok(Bool);
                    }
                    syn::Lit::Float(n) if n.suffix().is_empty() => n.base10_parse::<f64>()?,
                    syn::Lit::Int(n) if n.suffix().is_empty() => n.base10_parse::<f64>()?,
                    _ => bail!("unsupported literal"),
                };
                ensure!(v.is_finite(), "non-finite literal");
                self.op(Op::Number, v.to_bits() as usize);
                Ok(Num)
            }
            Expr::Struct(s) => {
                let name = simple(&s.path)?;
                let decl = self
                    .owner
                    .records
                    .get(&name)
                    .context("unknown struct")?
                    .clone();
                let g = params(&decl.generics)?;
                let mut vars = Bindings::new();
                ensure!(
                    s.rest.is_none() && s.fields.len() == decl.fields.len(),
                    "wrong field count"
                );
                for (actual, expected) in s.fields.iter().zip(&decl.fields) {
                    ensure!(
                        matches!(&actual.member,syn::Member::Named(n) if Some(n)==expected.ident.as_ref()),
                        "provide all fields in declaration order"
                    );
                    let value = self.expr(&actual.expr)?;
                    self.owner.infer(&expected.ty, &value, &g, &mut vars)?;
                }
                self.op(Op::Group, s.fields.len());
                Ok(Record(
                    name,
                    g.iter()
                        .map(|n| vars.get(n).cloned().context("missing generic type"))
                        .collect::<Result<_>>()?,
                ))
            }
            Expr::Field(f) => {
                let ty = self.expr(&f.base)?;
                let syn::Member::Named(n) = &f.member else {
                    bail!("expected named field")
                };
                let (i, (_, ty)) = self
                    .owner
                    .fields(&ty)?
                    .into_iter()
                    .enumerate()
                    .find(|(_, (k, _))| n == k)
                    .context("unknown field")?;
                self.op(Op::Field, i);
                Ok(ty)
            }
            Expr::Array(a) => {
                let mut t = None;
                for e in &a.elems {
                    let ty = self.expr(e)?;
                    ensure!(t.get_or_insert(ty.clone()) == &ty, "mixed element types")
                }
                self.op(Op::Group, a.elems.len());
                Ok(t.context("empty array needs a declared type")?.array())
            }
            Expr::Index(v) => {
                let t = self.expr(&v.expr)?.element()?;
                ensure!(self.expr(&v.index)? == Num, "expected numeric index");
                self.emit(Op::Index);
                Ok(t)
            }
            Expr::Assign(a) => {
                if let Expr::Index(v) = &*a.left {
                    let (i, t) = self.slot(&v.expr, true)?;
                    ensure!(
                        self.expr(&v.index)? == Num && self.expr(&a.right)? == t.element()?,
                        "bad array store"
                    );
                    self.op(Op::Set, i)
                } else {
                    let (i, t) = self.slot(&a.left, true)?;
                    ensure!(
                        t == self.expr(&a.right)?,
                        "type mismatch assigning variable"
                    );
                    self.op(Op::Store, i);
                    self.emit(Op::Unit)
                }
                Ok(Unit)
            }
            Expr::Unary(u) => {
                let t = self.expr(&u.expr)?;
                match u.op {
                    syn::UnOp::Neg(_) if t == Num => self.emit(Op::Neg),
                    syn::UnOp::Not(_) if t == Bool => self.emit(Op::Not),
                    _ => bail!("bad unary operator"),
                };
                Ok(t)
            }
            Expr::Binary(b) => {
                use syn::BinOp::*;
                let x = self.expr(&b.left)?;
                if matches!(b.op, And(_) | Or(_)) {
                    ensure!(x == Bool, "expected boolean");
                    let or = matches!(b.op, Or(_));
                    if or {
                        self.emit(Op::Not)
                    }
                    let no = self.guard();
                    ensure!(self.expr(&b.right)? == Bool, "expected boolean");
                    let end = self.code.len();
                    self.code.push(Ins::Jump(0));
                    self.patch(no);
                    self.op(Op::Boolean, or as usize);
                    self.patch(end);
                    return Ok(Bool);
                }
                let y = self.expr(&b.right)?;
                ensure!(x == y, "operand types differ");
                let (op, ty) = match b.op {
                    Add(_) if x == Text => (Op::Add, Text),
                    Eq(_) if x.scalar() => (Op::Eq, Bool),
                    Ne(_) if x.scalar() => (Op::Ne, Bool),
                    _ if x != Num => bail!("expected numbers"),
                    Add(_) => (Op::Add, Num),
                    Sub(_) => (Op::Sub, Num),
                    Mul(_) => (Op::Mul, Num),
                    Div(_) => (Op::Div, Num),
                    Rem(_) => (Op::Rem, Num),
                    Lt(_) => (Op::Lt, Bool),
                    Le(_) => (Op::Le, Bool),
                    Gt(_) => (Op::Gt, Bool),
                    Ge(_) => (Op::Ge, Bool),
                    _ => bail!("unsupported binary operator"),
                };
                self.emit(op);
                Ok(ty)
            }
            Expr::Call(c) => {
                let Expr::Path(path) = &*c.func else {
                    bail!("expected named function")
                };
                let name = simple(&path.path)?;
                if name == "push" {
                    ensure!(c.args.len() == 2, "push needs an array and a value");
                    let (i, t) = self.slot(&c.args[0], true)?;
                    ensure!(t.element()? == self.expr(&c.args[1])?, "bad push");
                    self.op(Op::Push, i);
                    return Ok(Unit);
                }
                let args = c
                    .args
                    .iter()
                    .map(|a| self.expr(a))
                    .collect::<Result<Vec<_>>>()?;
                let (op, result) = match (name.as_str(), args.as_slice()) {
                    ("print", [t]) if t.scalar() => (Op::Print, Unit),
                    ("show", [t]) if t.scalar() => (Op::Show, Text),
                    ("len", [Array(_) | Text]) => (Op::Len, Num),
                    ("lines", []) => (Op::Lines, Text.array()),
                    ("args", []) => (Op::Args, Text.array()),
                    ("read", [Text]) => (Op::Read, Text),
                    ("write", [Text, Text]) => (Op::Write, Unit),
                    ("split", [Text, Text]) => (Op::Split, Text.array()),
                    ("trim", [Text]) => (Op::Trim, Text),
                    ("number", [Text]) => (Op::Parse, Num),
                    ("fail", [Text]) => (Op::Fail, Unit),
                    ("numeric", [Text]) => (Op::Numeric, Bool),
                    ("check", [Bool]) => (Op::Check, Unit),
                    ("sqrt", [Num]) => (Op::Sqrt, Num),
                    ("abs", [Num]) => (Op::Abs, Num),
                    ("floor", [Num]) => (Op::Floor, Num),
                    ("round", [Num]) => (Op::Round, Num),
                    _ => {
                        ensure!(!builtin(&name), "wrong arguments for {name}");
                        let (id, t) = self.owner.instantiate(&name, &args)?;
                        self.code.push(Ins::Call(id));
                        return Ok(t);
                    }
                };
                self.emit(op);
                Ok(result)
            }
            Expr::If(v) => {
                ensure!(self.expr(&v.cond)? == Bool, "expected boolean");
                let no = self.guard();
                let t = self.block(&v.then_branch)?;
                let end = self.code.len();
                self.code.push(Ins::Jump(0));
                self.patch(no);
                let other = if let Some((_, e)) = &v.else_branch {
                    self.expr(e)?
                } else {
                    self.emit(Op::Unit);
                    Unit
                };
                self.patch(end);
                ensure!(t == other, "if branches disagree");
                Ok(t)
            }
            Expr::While(v) => {
                let start = self.code.len();
                ensure!(self.expr(&v.cond)? == Bool, "expected boolean");
                let end = self.guard();
                self.block(&v.body)?;
                self.emit(Op::Pop);
                self.code.push(Ins::Jump(start));
                self.patch(end);
                self.emit(Op::Unit);
                Ok(Unit)
            }
            Expr::ForLoop(v) => {
                let Pat::Ident(name) = &*v.pat else {
                    bail!("expected loop variable")
                };
                let item = self.expr(&v.expr)?.element()?;
                let arr = self.reserve();
                let idx = self.reserve();
                let name = name.ident.to_string();
                let val = self.bind(name.clone(), item, false)?;
                self.op(Op::Store, arr);
                self.emit(Op::Number);
                self.op(Op::Store, idx);
                let start = self.code.len();
                self.op(Op::Load, idx);
                self.op(Op::Load, arr);
                self.emit(Op::Len);
                self.emit(Op::Lt);
                let end = self.guard();
                self.op(Op::Load, arr);
                self.op(Op::Load, idx);
                self.emit(Op::Index);
                self.op(Op::Store, val);
                self.block(&v.body)?;
                self.emit(Op::Pop);
                self.op(Op::Load, idx);
                self.op(Op::Number, 1f64.to_bits() as usize);
                self.emit(Op::Add);
                self.op(Op::Store, idx);
                self.code.push(Ins::Jump(start));
                self.patch(end);
                self.scope.remove(&name);
                for s in [val, idx, arr] {
                    self.op(Op::Clear, s)
                }
                self.emit(Op::Unit);
                Ok(Unit)
            }
            _ => bail!("unsupported expression"),
        }
    }
}
