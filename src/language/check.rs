use super::*;

fn parameters(tokens: &[&str]) -> Result<Vec<(String, String)>> {
    let mut names = BTreeSet::new();
    let mut fields = Vec::new();
    if tokens.is_empty() {
        return Ok(fields);
    }
    for arg in tokens.split(|&v| v == ",") {
        let [name, ":", ty] = arg else {
            bail!("expected parameter: Type")
        };
        identifier(name, false)?;
        ensure!(names.insert(*name), "duplicate parameter {name}");
        fields.push((name.to_string(), ty.to_string()));
    }
    Ok(fields)
}

fn values<'a>(tokens: &[&'a str]) -> Result<Vec<&'a str>> {
    if tokens.is_empty() {
        return Ok(vec![]);
    }
    tokens
        .split(|&v| v == ",")
        .map(|group| {
            let [v] = group else {
                bail!("expected one value per argument")
            };
            Ok(*v)
        })
        .collect()
}

fn parse_bound(index: usize, comparison: &str, raw: &str) -> Result<Bound> {
    let value = number(raw)?;
    ensure!(
        value.is_finite() && matches!(comparison, ">=" | "<="),
        "expected >= or <= and a finite bound"
    );
    Ok(Bound {
        index,
        lower: comparison == ">=",
        value,
    })
}

impl Program {
    pub(super) fn declare(&self, t: &[&str]) -> Result<(Item, String)> {
        match t {
            ["type", name, "=", kind, "(", rest @ ..] => {
                let (bounds, unit) = match rest {
                    [bounds @ .., ")", "unit", unit] => {
                        identifier(unit, false)?;
                        (bounds, Some(unit.to_string()))
                    }
                    [bounds @ .., ")"] => (bounds, None),
                    _ => bail!("expected ')' and optional unit"),
                };
                let (min, max) = match bounds {
                    [min] => (number(min)?, None),
                    [min, ",", max] => (number(min)?, Some(number(max)?)),
                    _ => bail!("expected minimum and optional maximum"),
                };
                ensure!(
                    min.is_finite() && min >= 0.,
                    "minimum must be non-negative and finite"
                );
                let finite = match *kind {
                    "finite" => true,
                    "extended" => false,
                    _ => bail!("expected finite or extended"),
                };
                let mut test = if finite {
                    format!("value.is_finite() && value >= {min:?}")
                } else {
                    format!("value >= {min:?}")
                };
                if let Some(max) = max {
                    ensure!(
                        finite && max.is_finite() && max >= min,
                        "invalid maximum for finite range"
                    );
                    write!(test, " && value <= {max:?}")?;
                }
                let mut rust = String::new();
                writeln!(
                    rust,
                    r#"
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(transparent)]
pub struct {name}(f64);

impl {name} {{
    pub fn new(value: f64) -> Option<Self> {{
        ({test}).then_some(Self(value))
    }}

    pub fn get(self) -> f64 {{
        self.0
    }}
}}"#
                )?;
                Ok((
                    Item::Type(Domain {
                        min,
                        max,
                        finite,
                        unit,
                    }),
                    rust,
                ))
            }
            ["const", name, ":", ty, "=", raw] => {
                ensure!(
                    !name.bytes().any(|b| b.is_ascii_lowercase()),
                    "constants use upper case"
                );
                let v = number(raw)?;
                ensure!(self.domain(ty)?.accepts(v), "{raw} is outside {ty}");
                Ok((
                    Item::Constant {
                        ty: ty.to_string(),
                        value: raw.to_string(),
                    },
                    format!("\npub const {name}: {ty} = {ty}({});\n", literal(v)),
                ))
            }
            [cmd @ ("accept" | "reject"), ty, raw] => {
                let v = number(raw)?;
                let accept = *cmd == "accept";
                ensure!(
                    self.domain(ty)?.accepts(v) == accept,
                    "example contradicts {ty}"
                );
                let method = if accept { "is_some" } else { "is_none" };
                Ok((
                    Item::Example {
                        ty: ty.to_string(),
                        value: raw.to_string(),
                        accept,
                    },
                    format!("    assert!({ty}::new({}).{method}());\n", literal(v)),
                ))
            }
            ["struct", name, "(", fields @ .., ")"] => {
                let fields = parameters(fields)?;
                ensure!(!fields.is_empty(), "empty struct");
                let mut rust =
                    format!("\n#[derive(Clone, Copy, Debug, PartialEq)]\npub struct {name} {{\n");
                for (field, ty) in &fields {
                    ensure!(
                        self.nodes.get(ty).is_some_and(|n| matches!(
                            n.item,
                            Item::Type(_) | Item::Enum(_) | Item::Struct(_)
                        )),
                        "unknown type {ty}"
                    );
                    writeln!(rust, "    pub {field}: {ty},")?;
                }
                rust.push_str("}\n");
                Ok((Item::Struct(fields), rust))
            }
            ["enum", name, "(", variants @ .., ")"] => {
                let variants = values(variants)?;
                ensure!(!variants.is_empty(), "empty enum");
                let mut seen = BTreeSet::new();
                let mut rust =
                    format!("\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub enum {name} {{\n");
                for v in &variants {
                    identifier(v, true)?;
                    ensure!(seen.insert(v), "duplicate variant {v}");
                    writeln!(rust, "    {v},")?;
                }
                rust.push_str("}\n");
                Ok((
                    Item::Enum(variants.into_iter().map(String::from).collect()),
                    rust,
                ))
            }
            ["case", name, "(", params @ .., ")", "=", expected] => {
                let f = self.function(name)?;
                ensure!(!f.env, "case requires a pure function");
                let inputs = values(params)?;
                ensure!(inputs.len() == f.params.len(), "wrong argument count");
                let mut args = vec![];
                for ((_, ty), raw) in f.params.iter().zip(&inputs) {
                    let v = number(raw)?;
                    ensure!(self.domain(ty)?.accepts(v), "{raw} is outside {ty}");
                    args.push(format!("{ty}::new({}).unwrap()", literal(v)));
                }
                let expect = if *expected == "none" {
                    ensure!(f.fallible, "function cannot return none");
                    "None".to_string()
                } else {
                    let v = number(expected)?;
                    ensure!(
                        self.domain(&f.result)?.accepts(v),
                        "invalid expected result"
                    );
                    format!("Some({})", literal(v))
                };
                let call = format!("{name}({})", args.join(", "));
                let value = if f.fallible {
                    format!("{call}.map(|v| v.get())")
                } else {
                    format!("Some({call}.get())")
                };
                Ok((
                    Item::Case {
                        callee: name.to_string(),
                        args: inputs.into_iter().map(String::from).collect(),
                        expected: expected.to_string(),
                    },
                    format!(
                        "    let actual: Option<f64> = {value};\n    let expected: Option<f64> = {expect};\n    assert_eq!(actual.map(f64::to_bits), expected.map(f64::to_bits));\n"
                    ),
                ))
            }
            ["fn", name, "(", rest @ ..] => self.check_function(name, rest),
            _ => bail!("malformed declaration"),
        }
    }

    fn check_function(&self, name: &str, rest: &[&str]) -> Result<(Item, String)> {
        let end = rest.iter().position(|&s| s == ")").context("missing ')'")?;
        let params = parameters(&rest[..end])?;
        let mut types = params
            .iter()
            .map(|(_, ty)| self.domain(ty).cloned())
            .collect::<Result<Vec<_>>>()?;
        let ["->", declared, mut_tail @ ..] = &rest[end + 1..] else {
            bail!("expected -> Type")
        };
        let (effect, tail) = match mut_tail {
            ["!", effect, rest @ ..] => (*effect, rest),
            _ => ("pure", mut_tail),
        };
        let mut f = Function {
            params,
            result: declared.to_string(),
            env: false,
            fallible: false,
            requires: vec![],
            orders: vec![],
            ensures: vec![],
            relative: vec![],
            op: Op::Arg(0),
        };
        let mut tail = tail;
        while let ["requires", param, cmp, raw, rest @ ..] = tail {
            let i = f.index(param)?;
            ensure!(matches!(*cmp, ">=" | "<="), "expected >= or <=");
            if let Ok(j) = f.index(raw) {
                ensure!(
                    f.params[i].1 == f.params[j].1,
                    "incompatible comparison types"
                );
                f.orders.push(if *cmp == "<=" { (i, j) } else { (j, i) });
            } else {
                f.requires.push(parse_bound(i, cmp, raw)?);
            }
            tail = rest;
        }
        f.narrow(&mut types)?;
        while let ["ensures", "result", cmp, raw, rest @ ..] = tail {
            ensure!(matches!(*cmp, ">=" | "<="), "expected >= or <=");
            if let Ok(j) = f.index(raw) {
                f.relative.push((j, *cmp == ">="));
            } else {
                f.ensures.push(parse_bound(0, cmp, raw)?);
            }
            tail = rest;
        }
        let ["=", expr @ ..] = tail else {
            bail!("expected = expression")
        };
        let mut optional = false;
        let mut used = BTreeSet::new();
        let mut arg = |v: &str| -> Result<usize> {
            let i = f.index(v)?;
            used.insert(i);
            Ok(i)
        };
        let (op, body, inferred, lo, hi) = match expr {
            [a, symbol @ ("+" | "-" | "*" | "/"), b] => {
                let left = arg(a)?;
                let right = arg(b)?;
                let x = &types[left];
                let y = &types[right];
                let operator = match *symbol {
                    "+" => Operator::Add,
                    "-" => Operator::Sub,
                    "*" => Operator::Mul,
                    _ => Operator::Div,
                };
                let ty = if *declared == "_" {
                    &f.params[left].1
                } else {
                    *declared
                };
                let out = self.domain(ty)?;
                ensure!(
                    x.finite && y.finite,
                    "cannot prove arithmetic on infinite inputs"
                );
                // A rate is expressed as N_per_D. Dividing N by that rate yields D.
                let by_rate = operator == Operator::Div
                    && matches!(
                        (&x.unit,&y.unit,&out.unit),
                        (Some(n),Some(rate),Some(d)) if rate == &format!("{n}_per_{d}")
                        && !n.contains("_per_") && !d.contains("_per_")
                    );
                ensure!(
                    by_rate
                        || (x.unit.is_some() || f.params[left].1 == ty)
                            && x.unit == out.unit
                            && match operator {
                                Operator::Add | Operator::Sub =>
                                    x.unit == y.unit
                                        && (x.unit.is_some()
                                            || f.params[left].1 == f.params[right].1),
                                _ => y.unit.is_none(),
                            },
                    "unit mismatch"
                );
                let (lo, hi) = match operator {
                    Operator::Add => (x.min + y.min, x.upper() + y.upper()),
                    Operator::Sub if left == right => (0., 0.),
                    Operator::Sub if f.ordered(right, left) => {
                        ((x.min - y.upper()).max(0.), x.upper() - y.min)
                    }
                    Operator::Sub => (x.min - y.upper(), x.upper() - y.min),
                    Operator::Mul => (x.min * y.min, x.upper() * y.upper()),
                    Operator::Div => {
                        ensure!(y.min > 0., "cannot prove non-zero divisor");
                        (x.min / y.upper(), x.upper() / y.min)
                    }
                };
                ensure!(
                    lo.is_finite() && hi.is_finite() && out.accepts(lo) && out.accepts(hi),
                    "cannot prove {ty} contains [{lo}, {hi}]"
                );
                (
                    Op::Binary {
                        left,
                        operator,
                        right,
                    },
                    format!("{ty}({a}.get() {symbol} {b}.get())"),
                    ty.to_string(),
                    lo,
                    hi,
                )
            }
            ["env", "(", key, ")"] => {
                identifier(key, true)?;
                let d = self.domain(declared)?;
                f.env = true;
                optional = true;
                (
                    Op::Env(key.to_string()),
                    format!(r#"{declared}::new(std::env::var("{key}").ok()?.parse().ok()?)"#),
                    declared.to_string(),
                    d.min,
                    d.upper(),
                )
            }
            [callee, "(", params @ .., ")"] => {
                let callee_fn = self.function(callee)?;
                let names = values(params)?;
                ensure!(
                    callee_fn.params.len() == names.len(),
                    "signature mismatch for {callee}"
                );
                let mut args = vec![];
                for (v, (_, ty)) in names.iter().zip(&callee_fn.params) {
                    let i = arg(v)?;
                    ensure!(f.params[i].1 == *ty, "argument type mismatch for {callee}");
                    args.push(i);
                }
                let mut d = self.domain(&callee_fn.result)?.clone();
                for post in &callee_fn.ensures {
                    post.narrow(&mut d)?;
                }
                f.env = callee_fn.env;
                optional = callee_fn.fallible;
                (
                    Op::Call {
                        callee: callee.to_string(),
                        args,
                    },
                    format!("self::{callee}({})", names.join(", ")),
                    callee_fn.result.clone(),
                    d.min,
                    d.upper(),
                )
            }
            [v] => {
                if let Some(Item::Constant { ty, value }) = self.nodes.get(*v).map(|n| &n.item) {
                    let val = number(value)?;
                    (
                        Op::Constant(v.to_string()),
                        format!("self::{v}"),
                        ty.clone(),
                        val,
                        val,
                    )
                } else {
                    let i = arg(v)?;
                    (
                        Op::Arg(i),
                        v.to_string(),
                        f.params[i].1.clone(),
                        types[i].min,
                        types[i].upper(),
                    )
                }
            }
            _ => bail!("expected parameter, constant, arithmetic, call or env(KEY)"),
        };
        ensure!(
            *declared == "_" || *declared == inferred,
            "return type mismatch"
        );
        f.result = inferred;
        f.op = op;
        ensure!(
            effect == "auto" || effect == if f.env { "env" } else { "pure" },
            "effect mismatch. {}",
            if f.env {
                "declare ! env on this function"
            } else {
                "remove unused ! env"
            }
        );
        for post in &f.ensures {
            ensure!(
                post.holds(lo) && post.holds(hi),
                "cannot prove postcondition on [{lo}, {hi}]"
            );
        }
        for &(i, lower) in &f.relative {
            ensure!(f.result == f.params[i].1, "incompatible result comparison");
            ensure!(
                f.proves_relative(&types, lo, hi, i, lower),
                "cannot prove postcondition relative to {}",
                f.params[i].0
            );
        }
        f.fallible = optional || !f.requires.is_empty() || !f.orders.is_empty();
        let mut code = String::new();
        for b in &f.requires {
            let param = &f.params[b.index].0;
            let fail = if b.lower { "<" } else { ">" };
            writeln!(
                code,
                "    if {param}.get() {fail} {:?} {{ return None; }}",
                b.value
            )?;
            used.insert(b.index);
        }
        for &(a, b) in &f.orders {
            writeln!(
                code,
                "    if {}.get() > {}.get() {{ return None; }}",
                f.params[a].0, f.params[b].0
            )?;
            used.extend([a, b]);
        }
        let signature = f
            .params
            .iter()
            .enumerate()
            .map(|(i, (n, t))| {
                if used.contains(&i) {
                    format!("{n}: {t}")
                } else {
                    format!("_: {t}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let ret = if f.fallible {
            format!("Option<{}>", f.result)
        } else {
            f.result.clone()
        };
        let body = if !optional && f.fallible {
            format!("Some({body})")
        } else {
            body
        };
        Ok((
            Item::Function(f),
            format!("\npub fn {name}({signature}) -> {ret} {{\n{code}    {body}\n}}\n"),
        ))
    }
}
