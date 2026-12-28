//! Iterative evaluation of the verified call graph. Only explicit CLI
//! execution can grant environment access. Tests and editor requests cannot.
use super::*;

pub fn value_text(v: Option<f64>) -> String {
    match v {
        None => "none".into(),
        Some(n) if n.is_nan() => "nan".into(),
        Some(n) => n.to_string(),
    }
}

impl Program {
    pub fn run(&self, name: &str, args: &[String], allow_env: bool) -> Result<String> {
        let args = args.iter().map(|s| number(s)).collect::<Result<Vec<_>>>()?;
        Ok(value_text(self.evaluate(name, &args, allow_env, None)?))
    }

    pub(super) fn evaluate(
        &self,
        name: &str,
        inputs: &[f64],
        allow_env: bool,
        mutation: Option<(&str, Operator)>,
    ) -> Result<Option<f64>> {
        let mut current = name;
        let mut args = inputs.to_vec();
        let mut stack = vec![];
        let result = loop {
            let f = self.function(current)?;
            ensure!(
                !f.env || allow_env,
                "environment access requires --allow-env"
            );
            ensure!(
                args.len() == f.params.len(),
                "{} expects {} values",
                current,
                f.params.len()
            );
            for ((n, ty), v) in f.params.iter().zip(&args) {
                ensure!(self.domain(ty)?.accepts(*v), "{n}={v} is outside {ty}");
            }
            if f.requires.as_ref().is_some_and(|b| !b.holds(args[b.index])) {
                return Ok(None);
            }
            stack.push((current, f));
            match &f.op {
                Op::Arg(i) => break args[*i],
                Op::Binary {
                    left,
                    operator,
                    right,
                } => {
                    let op = mutation
                        .filter(|(target, _)| *target == current)
                        .map_or(*operator, |(_, replacement)| replacement);
                    break op.apply(args[*left], args[*right]);
                }
                Op::Constant(n) => {
                    let Item::Constant { value, .. } = &self.nodes[n].item else {
                        bail!("invalid constant")
                    };
                    break number(value)?;
                }
                Op::Env(key) => {
                    let Some(v) = std::env::var(key).ok().and_then(|s| s.parse::<f64>().ok())
                    else {
                        return Ok(None);
                    };
                    if !self.domain(&f.result)?.accepts(v) {
                        return Ok(None);
                    }
                    break v;
                }
                Op::Call {
                    callee,
                    args: indices,
                } => {
                    args = indices.iter().map(|i| args[*i]).collect();
                    current = callee;
                }
            }
        };
        for (n, f) in stack {
            ensure!(
                self.domain(&f.result)?.accepts(result)
                    && f.ensures.as_ref().is_none_or(|b| b.holds(result)),
                "postcondition failed for {n} on {inputs:?}"
            );
        }
        Ok(Some(result))
    }
}
