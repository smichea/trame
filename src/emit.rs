//! LLVM receives doubles and returns a quiet NaN on a failed input check.
//! Trame domains exclude NaNs. Never request fast-math transformations.
use crate::language::{Item, Op, Operator, Program};
use anyhow::{Result, bail};
use std::fmt::Write;

fn bits(x: f64) -> String {
    format!("0x{:016X}", x.to_bits())
}

pub fn llvm(program: &Program) -> Result<String> {
    lower(program, None)
}
pub(crate) fn unit(program: &Program, function: &str) -> Result<String> {
    lower(program, Some(function))
}
fn lower(program: &Program, only: Option<&str>) -> Result<String> {
    let mut out = String::from("; Trame: pure functions. Rejected inputs return NaN.\n");
    let mut count = 0;
    let names: &[String];
    let single;
    if let Some(name) = only {
        single = [name.to_owned()];
        names = &single;
    } else {
        names = &program.order;
    }
    for name in names {
        let Item::Function(f) = &program.nodes[name].item else {
            continue;
        };
        if f.env {
            continue;
        }
        count += 1;
        if only.is_some()
            && let Op::Call { callee, args } = &f.op
        {
            writeln!(
                out,
                "declare double @trame_{callee}({})",
                vec!["double"; args.len()].join(", ")
            )?;
        }
        let args = (0..f.params.len())
            .map(|i| format!("double %x{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(out, "define double @trame_{name}({args}) {{\nentry:")?;
        let mut guards = vec![];
        for (i, (_, ty)) in f.params.iter().enumerate() {
            let d = program.domain(ty)?;
            guards.push((i, "oge", bits(d.min)));
            if d.finite {
                guards.push((i, "ole", bits(d.max.unwrap_or(f64::MAX))));
            }
        }
        for b in &f.requires {
            guards.push((b.index, if b.lower { "oge" } else { "ole" }, bits(b.value)));
        }
        for &(a, b) in &f.orders {
            guards.push((a, "ole", format!("%x{b}")));
        }
        if !guards.is_empty() {
            let mut ok = "true".to_owned();
            for (j, (i, cmp, v)) in guards.iter().enumerate() {
                writeln!(out, "  %cond{j} = fcmp {cmp} double %x{i}, {v}")?;
                writeln!(out, "  %ok{j} = and i1 {ok}, %cond{j}")?;
                ok = format!("%ok{j}");
            }
            writeln!(
                out,
                "  br i1 {ok}, label %compute, label %invalid\ninvalid:\n  ret double {}\ncompute:",
                bits(f64::NAN)
            )?;
        }
        let result = match &f.op {
            Op::Arg(i) => format!("%x{i}"),
            Op::Constant(n) => {
                let Item::Constant { value, .. } = &program.nodes[n].item else {
                    bail!("invalid constant")
                };
                bits(value.parse()?)
            }
            Op::Call { callee, args } => {
                let args = args
                    .iter()
                    .map(|i| format!("double %x{i}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                writeln!(out, "  %result = call double @trame_{callee}({args})")?;
                "%result".into()
            }
            Op::Binary {
                left,
                operator,
                right,
            } => {
                let instruction = match operator {
                    Operator::Add => "fadd",
                    Operator::Sub => "fsub",
                    Operator::Mul => "fmul",
                    Operator::Div => "fdiv",
                };
                writeln!(out, "  %result = {instruction} double %x{left}, %x{right}")?;
                "%result".into()
            }
            Op::Env(_) => bail!("environment access in pure function"),
        };
        writeln!(out, "  ret double {result}\n}}\n")?;
    }
    if count == 0 {
        bail!("no pure functions");
    }
    Ok(out)
}

pub fn wgsl(program: &Program, name: &str) -> Result<String> {
    let kernel = crate::kernel::Kernel::new(program, name)?;
    let op = kernel.operator.symbol();
    Ok(format!(
        "// Trame {name}. Validate both inputs and results on the host.\n\
@group(0) @binding(0) var<storage, read> inputs: array<vec2<f32>>;\n\
@group(0) @binding(1) var<storage, read_write> results: array<f32>;\n\
@compute @workgroup_size(64)\n\
fn main(@builtin(global_invocation_id) id: vec3<u32>) {{\n    let i = id.x;\n    if i < arrayLength(&inputs) && i < arrayLength(&results) {{\n        results[i] = inputs[i].x {op} inputs[i].y;\n    }}\n}}\n"
    ))
}
