//! Separate user assertions, property checks and recorded observations.
//! Only assertions and contract violations count towards the mutation score.
use super::runtime::value_text;
use super::*;
use serde_json::{Value, json};

#[derive(Serialize, Deserialize)]
pub struct Replay {
    version: u8,
    observations: Vec<Observation>,
}
#[derive(Serialize, Deserialize)]
enum Observation {
    Domain {
        name: String,
        input: String,
        accepted: bool,
    },
    Call {
        name: String,
        inputs: Vec<String>,
        output: String,
    },
}

#[derive(Default, Serialize)]
struct Outcomes {
    yes: usize,
    no: usize,
}
impl Outcomes {
    fn observe(&mut self, outcome: bool) {
        if outcome {
            self.yes += 1;
        } else {
            self.no += 1;
        }
    }
}

fn probes(d: &Domain) -> Vec<f64> {
    let mut values = vec![
        f64::NEG_INFINITY,
        -1.,
        -0.,
        0.,
        1.,
        d.min.next_down(),
        d.min,
        d.min.next_up(),
        d.upper().next_down(),
        d.upper(),
        d.upper().next_up(),
        f64::INFINITY,
        f64::NAN,
    ];
    values.sort_by(f64::total_cmp);
    values.dedup_by_key(|v| v.to_bits());
    values
}
fn arguments(module: &Program, f: &Function) -> Result<Vec<Vec<f64>>> {
    let base = f
        .params
        .iter()
        .map(|(_, ty)| module.domain(ty).map(|d| d.min))
        .collect::<Result<Vec<_>>>()?;
    let mut rows = vec![base.clone()];
    for (i, (_, ty)) in f.params.iter().enumerate() {
        let d = module.domain(ty)?;
        let mut values = probes(d);
        for b in f.requires.iter().filter(|b| b.index == i) {
            values.extend([b.value.next_down(), b.value, b.value.next_up()]);
        }
        for v in values.into_iter().filter(|v| d.accepts(*v)) {
            let mut row = base.clone();
            for b in &f.requires {
                if b.lower {
                    row[b.index] = row[b.index].max(b.value);
                }
            }
            row[i] = v;
            rows.push(row.clone());
            for &(a, b) in &f.orders {
                if i == a || i == b {
                    let mut equal = row.clone();
                    equal[a] = v;
                    equal[b] = v;
                    rows.push(equal);
                }
            }
        }
    }
    Ok(rows)
}

impl Program {
    pub fn check_cases(&self) -> Result<()> {
        for name in &self.order {
            let node = &self.nodes[name];
            if let Item::Case {
                callee,
                args,
                expected,
            } = &node.item
            {
                let got = self.run(callee, args, false)?;
                let expected = if expected == "none" {
                    expected.clone()
                } else {
                    value_text(Some(number(expected)?))
                };
                ensure!(
                    got == expected,
                    "line {}: {callee}({args:?}) expected {expected}, got {got}",
                    node.line
                );
            }
        }
        Ok(())
    }
    pub fn replay(&self, snapshot: &Replay) -> Result<usize> {
        ensure!(
            snapshot.version == 1 && !snapshot.observations.is_empty(),
            "empty or unsupported replay"
        );
        for (i, row) in snapshot.observations.iter().enumerate() {
            match row {
                Observation::Domain {
                    name,
                    input,
                    accepted,
                } => {
                    ensure!(
                        self.domain(name)?.accepts(number(input)?) == *accepted,
                        "observation {} changed: {name}({input}) expected acceptance {accepted}",
                        i + 1
                    );
                }
                Observation::Call {
                    name,
                    inputs,
                    output,
                } => {
                    let got = self.run(name, inputs, false)?;
                    ensure!(
                        got == *output,
                        "observation {} changed: {name}({inputs:?}) expected {output}, got {got}",
                        i + 1
                    );
                }
            }
        }
        Ok(snapshot.observations.len())
    }

    pub fn verify(&self, mutate: bool) -> Result<(Value, Replay)> {
        let mut rows = vec![];
        let mut conditions = BTreeMap::<String, Outcomes>::new();
        let mut observed = |key: String, hit| conditions.entry(key).or_default().observe(hit);
        let mut skipped = vec![];
        let mut assertions = vec![];
        let mut mutants = vec![];
        for name in &self.order {
            let node = &self.nodes[name];
            match &node.item {
                Item::Type(d) => {
                    let values = probes(d);
                    for &v in &values {
                        let finite = !d.finite || v.is_finite();
                        if d.finite {
                            observed(format!("{name}.finite"), finite);
                        }
                        if finite {
                            observed(format!("{name}.minimum"), v >= d.min);
                            if v >= d.min
                                && let Some(max) = d.max
                            {
                                observed(format!("{name}.maximum"), v <= max);
                            }
                        }
                        rows.push(Observation::Domain {
                            name: name.clone(),
                            input: value_text(Some(v)),
                            accepted: d.accepts(v),
                        });
                    }
                    if mutate {
                        let mut edits = vec![("exclude minimum", d.min)];
                        if let Some(max) = d.max {
                            edits.push(("exclude maximum", max));
                        }
                        if d.finite && d.max.is_none() {
                            edits.push(("allow infinity", f64::INFINITY));
                        }
                        for (edit, bound) in edits {
                            let changed = |v: f64| match edit {
                                "exclude minimum" => d.accepts(v) && v > d.min,
                                "exclude maximum" => d.accepts(v) && v < bound,
                                _ => v >= d.min,
                            };
                            let witness = values.iter().find(|&&v| changed(v) != d.accepts(v));
                            let explicit=self.nodes.values().any(|n|{
                                matches!(&n.item, Item::Example{ty,value,accept} if ty==name && number(value).is_ok_and(|v|changed(v)!=*accept))
                            });
                            mutants.push(json!({"name":name,"change":edit,"example":explicit,"killed":witness.is_some(),
                                "witness":witness.map(|&v|value_text(Some(v)))}));
                        }
                    }
                }
                Item::Example { .. } => assertions.push(name),
                Item::Case {
                    callee,
                    args,
                    expected,
                } => {
                    let got = self.run(callee, args, false)?;
                    let expected = if expected == "none" {
                        expected.clone()
                    } else {
                        value_text(Some(number(expected)?))
                    };
                    ensure!(
                        got == expected,
                        "line {}: {callee}({args:?}) expected {expected}, got {got}",
                        node.line
                    );
                    assertions.push(name);
                    rows.push(Observation::Call {
                        name: callee.clone(),
                        inputs: args.clone(),
                        output: got,
                    });
                }
                Item::Function(f) if f.env => skipped.push(name),
                Item::Function(f) => {
                    for args in arguments(self, f)? {
                        let mut pass = true;
                        for (i, b) in f.requires.iter().enumerate() {
                            if !pass {
                                break;
                            }
                            pass = b.holds(args[b.index]);
                            observed(format!("{name}.requires.{i}"), pass);
                        }
                        for (i, &(a, b)) in f.orders.iter().enumerate() {
                            if !pass {
                                break;
                            }
                            pass = args[a] <= args[b];
                            observed(format!("{name}.order.{i}"), pass);
                        }
                        let result = self.evaluate(name, &args, false, None)?;
                        rows.push(Observation::Call {
                            name: name.clone(),
                            inputs: args.into_iter().map(|x| value_text(Some(x))).collect(),
                            output: value_text(result),
                        });
                    }
                }
                _ => {}
            }
        }
        if mutate {
            for (name, node) in &self.nodes {
                let Item::Function(Function {
                    op: Op::Binary { operator, .. },
                    ..
                }) = &node.item
                else {
                    continue;
                };
                let users = self.impact(name)?;
                for op in [Operator::Add, Operator::Sub, Operator::Mul, Operator::Div] {
                    if &op == operator {
                        continue;
                    }
                    let mut witness = None;
                    let mut explicit = false;
                    for row in &rows {
                        let Observation::Call {
                            name: callee,
                            inputs,
                            output,
                        } = row
                        else {
                            continue;
                        };
                        if !users.contains(callee) {
                            continue;
                        }
                        let args = inputs
                            .iter()
                            .map(|v| number(v))
                            .collect::<Result<Vec<_>>>()?;
                        let candidate = self.evaluate(callee, &args, false, Some((name, op)));
                        let case = users.iter().any(|id| {
                            matches!(&self.nodes[id].item,
                            Item::Case{callee:n,args,..} if n==callee && args==inputs)
                        });
                        if candidate.is_err()
                            || case && candidate.is_ok_and(|v| value_text(v) != *output)
                        {
                            witness = Some(json!({"function":callee,"values":inputs}));
                            explicit = case;
                            if explicit {
                                break;
                            }
                        }
                    }
                    mutants.push(json!({"name":name,"change":format!("{} to {}",operator.symbol(),op.symbol()),
                        "killed":witness.is_some(),"witness":witness,"example":explicit}));
                }
            }
        }
        let covered: usize = conditions
            .values()
            .map(|o| usize::from(o.yes > 0) + usize::from(o.no > 0))
            .sum();
        let killed = mutants.iter().filter(|m| m["killed"] == true).count();
        let summary = json!({"assertions":assertions.len(),"observations":rows.len(),"skipped_env":skipped,
            "conditions":conditions,"outcomes_covered":covered,"outcomes_total":conditions.len()*2,
            "mutants":mutants,"killed":killed,"survived":mutants.len()-killed});
        Ok((
            summary,
            Replay {
                version: 1,
                observations: rows,
            },
        ))
    }
}

impl Replay {
    pub(crate) fn calls(&self) -> impl Iterator<Item = (&str, &[String], &str)> {
        self.observations.iter().filter_map(|row| match row {
            Observation::Call {
                name,
                inputs,
                output,
            } => Some((name.as_str(), inputs.as_slice(), output.as_str())),
            _ => None,
        })
    }
}
