//! System V code generation. Each pure definition has a standalone object.
//! Application control flow is compiled to native branches and calls.
use crate::{
    application::{Application, Ins},
    language::{Item, Op, Operator, Program},
};
use anyhow::{Context, Result, bail, ensure};
use cranelift_codegen::{
    ir::{
        AbiParam, InstBuilder, MemFlags, Type, UserFuncName, Value,
        condcodes::{FloatCC, IntCC},
        types::*,
    },
    isa,
    settings::{self, Configurable},
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataDescription, FuncId, Linkage, Module, default_libcall_names};
use cranelift_object::{ObjectBuilder, ObjectModule};

pub const RUNTIME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/libtrame_rt.a"));
pub fn revision() -> String {
    crate::digest(concat!(
        include_str!("backend.rs"),
        include_str!("../Cargo.lock"),
        include_str!("application/runtime.rs"),
        include_str!("application.rs")
    ))
}
fn module() -> Result<ObjectModule> {
    ensure!(
        cfg!(all(target_os = "linux", target_arch = "x86_64")),
        "native target requires x86-64 Linux"
    );
    let mut flags = settings::builder();
    flags.set("is_pic", "true")?;
    flags.set("opt_level", "speed")?;
    let isa =
        isa::lookup_by_name("x86_64-unknown-linux-gnu")?.finish(settings::Flags::new(flags))?;
    Ok(ObjectModule::new(ObjectBuilder::new(
        isa,
        "trame",
        default_libcall_names(),
    )?))
}
fn declare(
    m: &mut ObjectModule,
    name: &str,
    link: Linkage,
    params: &[Type],
    result: Option<Type>,
) -> Result<FuncId> {
    let mut sig = m.make_signature();
    sig.params.extend(params.iter().copied().map(AbiParam::new));
    if let Some(t) = result {
        sig.returns.push(AbiParam::new(t))
    }
    Ok(m.declare_function(name, link, &sig)?)
}
fn define(
    m: &mut ObjectModule,
    id: FuncId,
    body: impl FnOnce(&mut ObjectModule, &mut FunctionBuilder, &[Value]) -> Result<()>,
) -> Result<()> {
    let mut ctx = m.make_context();
    ctx.func.signature = m.declarations().get_function_decl(id).signature.clone();
    ctx.func.name = UserFuncName::user(0, id.as_u32());
    let mut fc = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fc);
    let block = b.create_block();
    b.append_block_params_for_function_params(block);
    b.switch_to_block(block);
    let args = b.block_params(block).to_vec();
    body(m, &mut b, &args)?;
    b.seal_all_blocks();
    b.finalize();
    m.define_function(id, &mut ctx)
        .map_err(|e| anyhow::anyhow!("object emission: {e:?}"))?;
    Ok(())
}
fn call(
    m: &mut ObjectModule,
    b: &mut FunctionBuilder,
    id: FuncId,
    args: &[Value],
) -> Option<Value> {
    let func = m.declare_func_in_func(id, b.func);
    let instr = b.ins().call(func, args);
    b.inst_results(instr).first().copied()
}
fn numeric(m: &mut ObjectModule, n: &str, arity: usize, link: Linkage) -> Result<FuncId> {
    ensure!(arity <= 1024, "too many native parameters");
    declare(m, &format!("trame_{n}"), link, &vec![F64; arity], Some(F64))
}
pub fn unit(p: &Program, n: &str) -> Result<Vec<u8>> {
    let mut m = module()?;
    let f = p.function(n)?;
    ensure!(!f.env, "native function must be pure");
    let id = numeric(&mut m, n, f.params.len(), Linkage::Export)?;
    define(&mut m, id, |m, b, args| {
        let mut guards = vec![];
        for (i, (_, ty)) in f.params.iter().enumerate() {
            let d = p.domain(ty)?;
            let lo = b.ins().f64const(d.min);
            guards.push(b.ins().fcmp(FloatCC::GreaterThanOrEqual, args[i], lo));
            if d.finite {
                let hi = b.ins().f64const(d.max.unwrap_or(f64::MAX));
                guards.push(b.ins().fcmp(FloatCC::LessThanOrEqual, args[i], hi));
            }
        }
        for bound in &f.requires {
            let v = b.ins().f64const(bound.value);
            let cc = if bound.lower {
                FloatCC::GreaterThanOrEqual
            } else {
                FloatCC::LessThanOrEqual
            };
            guards.push(b.ins().fcmp(cc, args[bound.index], v));
        }
        for &(i, j) in &f.orders {
            guards.push(b.ins().fcmp(FloatCC::LessThanOrEqual, args[i], args[j]));
        }
        if let Some(ok) = guards.into_iter().reduce(|a, c| b.ins().band(a, c)) {
            let yes = b.create_block();
            let no = b.create_block();
            b.ins().brif(ok, yes, &[], no, &[]);
            b.switch_to_block(no);
            let nan = b.ins().f64const(f64::NAN);
            b.ins().return_(&[nan]);
            b.switch_to_block(yes)
        }
        let val = match &f.op {
            Op::Arg(i) => args[*i],
            Op::Constant(n) => {
                let Item::Constant { value, .. } = &p.nodes[n].item else {
                    bail!("invalid constant")
                };
                b.ins().f64const(value.parse::<f64>()?)
            }
            Op::Binary {
                operator,
                left,
                right,
            } => {
                let (x, y) = (args[*left], args[*right]);
                match operator {
                    Operator::Add => b.ins().fadd(x, y),
                    Operator::Sub => b.ins().fsub(x, y),
                    Operator::Mul => b.ins().fmul(x, y),
                    Operator::Div => b.ins().fdiv(x, y),
                }
            }
            Op::Call {
                callee,
                args: indices,
            } => {
                let target = numeric(m, callee, indices.len(), Linkage::Import)?;
                let inputs = indices.iter().map(|i| args[*i]).collect::<Vec<_>>();
                call(m, b, target, &inputs).context("missing result")?
            }
            Op::Env(_) => bail!("unexpected env"),
        };
        b.ins().return_(&[val]);
        Ok(())
    })?;
    Ok(m.finish().emit()?)
}
pub fn launcher(p: &Program, n: &str) -> Result<Vec<u8>> {
    let mut m = module()?;
    let f = p.function(n)?;
    let target = numeric(&mut m, n, f.params.len(), Linkage::Import)?;
    let entry = declare(&mut m, "main", Linkage::Export, &[I32, I64], Some(I32))?;
    let parse = declare(
        &mut m,
        "tm_parse",
        Linkage::Import,
        &[I64, F64, F64],
        Some(F64),
    )?;
    let display = declare(&mut m, "tm_output", Linkage::Import, &[F64], None)?;
    define(&mut m, entry, |m, b, args| {
        let arity = b
            .ins()
            .icmp_imm(IntCC::Equal, args[0], (f.params.len() + 1) as i64);
        let ok = b.create_block();
        let no = b.create_block();
        b.ins().brif(arity, ok, &[], no, &[]);
        b.switch_to_block(no);
        let err = b.ins().iconst(I32, 2);
        b.ins().return_(&[err]);
        b.switch_to_block(ok);
        let mut inputs = vec![];
        for (i, (_, t)) in f.params.iter().enumerate() {
            let d = p.domain(t)?;
            let ptr = b
                .ins()
                .load(I64, MemFlags::new(), args[1], (8 * (i + 1)) as i32);
            let lo = b.ins().f64const(d.min);
            let hi =
                b.ins().f64const(
                    d.max
                        .unwrap_or(if d.finite { f64::MAX } else { f64::INFINITY }),
                );
            inputs.push(call(m, b, parse, &[ptr, lo, hi]).unwrap());
        }
        let val = call(m, b, target, &inputs).unwrap();
        call(m, b, display, &[val]);
        let zero = b.ins().iconst(I32, 0);
        b.ins().return_(&[zero]);
        Ok(())
    })?;
    Ok(m.finish().emit()?)
}
fn symbol(app: &Application, i: usize) -> String {
    format!("tm_fn_{}", crate::digest(&app.names[i]))
}

/// Transient indices depend on discovery order. Canonicalize calls by specialization.
pub fn key(app: &Application, id: usize) -> Result<String> {
    let code = app.functions[id]
        .iter()
        .map(|ins| match ins {
            Ins::Call(i) => format!("call {}", symbol(app, *i)),
            other => format!("{other:?}"),
        })
        .collect::<Vec<_>>();
    Ok(serde_json::to_string(&(symbol(app, id), code))?)
}
pub fn app_main(app: &Application) -> Result<Vec<u8>> {
    let mut m = module()?;
    let entry = declare(&mut m, "main", Linkage::Export, &[I32, I64], Some(I32))?;
    let init = declare(&mut m, "tm_arguments", Linkage::Import, &[I32, I64], None)?;
    let start = declare(&mut m, &symbol(app, 0), Linkage::Import, &[], None)?;
    define(&mut m, entry, |m, b, args| {
        call(m, b, init, args);
        call(m, b, start, &[]);
        let zero = b.ins().iconst(I32, 0);
        b.ins().return_(&[zero]);
        Ok(())
    })?;
    Ok(m.finish().emit()?)
}
pub fn app_unit(app: &Application, id: usize) -> Result<Vec<u8>> {
    let mut m = module()?;
    let step = declare(&mut m, "tm_op", Linkage::Import, &[I32, I64], None)?;
    let condition = declare(&mut m, "tm_condition", Linkage::Import, &[], Some(I32))?;
    let text = declare(&mut m, "tm_literal", Linkage::Import, &[I64, I64], None)?;
    let code = &app.functions[id];
    let mut funcs = std::collections::BTreeMap::new();
    funcs.insert(
        id,
        declare(&mut m, &symbol(app, id), Linkage::Export, &[], None)?,
    );
    for ins in code {
        if let Ins::Call(i) = ins
            && let std::collections::btree_map::Entry::Vacant(slot) = funcs.entry(*i)
        {
            slot.insert(declare(
                &mut m,
                &symbol(app, *i),
                Linkage::Import,
                &[],
                None,
            )?);
        }
    }
    define(&mut m, funcs[&id], |m, b, _| {
        let mut blocks = std::collections::BTreeMap::new();
        for (i, ins) in code.iter().enumerate() {
            if let Ins::Jump(to) | Ins::Unless(to) = ins {
                ensure!(*to < code.len(), "invalid jump");
                blocks.entry(*to).or_insert_with(|| b.create_block());
                blocks.entry(i + 1).or_insert_with(|| b.create_block());
            }
        }
        let mut ended = false;
        for (pc, ins) in code.iter().enumerate() {
            if let Some(&next) = blocks.get(&pc) {
                if !ended {
                    b.ins().jump(next, &[]);
                }
                b.switch_to_block(next);
                ended = false;
            }
            match ins {
                Ins::Step(op, n) => {
                    let opcode = b.ins().iconst(I32, *op as i64);
                    let arg = b.ins().iconst(I64, *n as i64);
                    call(m, b, step, &[opcode, arg]);
                }
                Ins::TextLit(s) => {
                    let id = m.declare_anonymous_data(false, false)?;
                    let mut d = DataDescription::new();
                    let mut bytes = s.as_bytes().to_vec();
                    bytes.push(0);
                    d.define(bytes.into_boxed_slice());
                    m.define_data(id, &d)?;
                    let symbol = m.declare_data_in_func(id, b.func);
                    let ptr = b.ins().global_value(I64, symbol);
                    let len = b.ins().iconst(I64, s.len() as i64);
                    call(m, b, text, &[ptr, len]);
                }
                Ins::Call(i) => {
                    call(m, b, funcs[i], &[]);
                }
                Ins::Jump(n) => {
                    b.ins().jump(blocks[n], &[]);
                    ended = true;
                }
                Ins::Unless(n) => {
                    let flag = call(m, b, condition, &[]).unwrap();
                    b.ins().brif(flag, blocks[&(pc + 1)], &[], blocks[n], &[]);
                    ended = true;
                }
            }
        }
        b.ins().return_(&[]);
        Ok(())
    })?;
    Ok(m.finish().emit()?)
}
