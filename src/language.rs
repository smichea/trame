//! Typed numerical modules. A declaration may use only earlier names.
//! Checks, execution and lowering all share the same typed operations.
use crate::digest;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::Arc;

mod check;
pub mod debug;
mod runtime;
mod session;
pub mod verify;
pub use session::build;
pub(crate) use session::cache_root;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Domain {
    pub min: f64,
    pub max: Option<f64>,
    pub finite: bool,
    pub unit: Option<String>,
}
impl Domain {
    pub fn accepts(&self, v: f64) -> bool {
        v >= self.min && (!self.finite || v.is_finite()) && self.max.is_none_or(|m| v <= m)
    }
    fn upper(&self) -> f64 {
        self.max
            .unwrap_or(if self.finite { f64::MAX } else { f64::INFINITY })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bound {
    pub index: usize,
    pub lower: bool,
    pub value: f64,
}
impl Bound {
    fn holds(&self, v: f64) -> bool {
        if self.lower {
            v >= self.value
        } else {
            v <= self.value
        }
    }
    fn narrow(&self, d: &mut Domain) -> Result<()> {
        if self.lower {
            d.min = d.min.max(self.value);
        } else {
            d.max = Some(d.upper().min(self.value));
            d.finite = true;
        }
        ensure!(d.min <= d.upper(), "unsatisfiable precondition");
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Operator {
    Add,
    Sub,
    Mul,
    Div,
}
impl Operator {
    pub fn apply(self, a: f64, b: f64) -> f64 {
        match self {
            Self::Add => a + b,
            Self::Sub => a - b,
            Self::Mul => a * b,
            Self::Div => a / b,
        }
    }
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Op {
    Arg(usize),
    Binary {
        left: usize,
        operator: Operator,
        right: usize,
    },
    Call {
        callee: String,
        args: Vec<usize>,
    },
    Env(String),
    Constant(String),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Function {
    pub params: Vec<(String, String)>,
    pub result: String,
    pub env: bool,
    pub fallible: bool,
    pub requires: Vec<Bound>,
    /// Each pair (a,b) means input a <= input b.
    pub orders: Vec<(usize, usize)>,
    pub ensures: Vec<Bound>,
    /// (i,true) means result >= input i, (i,false) means result <= input i.
    pub relative: Vec<(usize, bool)>,
    pub op: Op,
}
impl Function {
    pub fn accepts_args(&self, args: &[f64]) -> bool {
        args.len() == self.params.len()
            && self.requires.iter().all(|b| b.holds(args[b.index]))
            && self.orders.iter().all(|&(a, b)| args[a] <= args[b])
    }
    pub fn post(&self, args: &[f64], result: f64) -> bool {
        args.len() == self.params.len()
            && self.ensures.iter().all(|b| b.holds(result))
            && self.relative.iter().all(|&(i, lower)| {
                if lower {
                    result >= args[i]
                } else {
                    result <= args[i]
                }
            })
    }
    fn ordered(&self, a: usize, b: usize) -> bool {
        let mut reached = BTreeSet::from([a]);
        loop {
            if reached.contains(&b) {
                return true;
            }
            let n = reached.len();
            for &(x, y) in &self.orders {
                if reached.contains(&x) {
                    reached.insert(y);
                }
            }
            if reached.len() == n {
                return false;
            }
        }
    }
    fn narrow(&self, types: &mut [Domain]) -> Result<()> {
        for b in &self.requires {
            b.narrow(&mut types[b.index])?;
        }
        // Propagate lower bounds forward and upper bounds backward.
        for _ in 0..types.len() {
            let mut changed = false;
            for &(a, b) in &self.orders {
                ensure!(types[a].min <= types[b].upper(), "unsatisfiable order");
                if types[a].min > types[b].min {
                    types[b].min = types[a].min;
                    changed = true;
                }
                if types[a].upper() > types[b].upper() {
                    types[a].max = Some(types[b].upper());
                    types[a].finite = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        Ok(())
    }
    fn proves_relative(&self, types: &[Domain], lo: f64, hi: f64, i: usize, lower: bool) -> bool {
        if (lower && lo >= types[i].upper()) || (!lower && hi <= types[i].min) {
            return true;
        }
        match &self.op {
            Op::Arg(j) => {
                if lower {
                    self.ordered(i, *j)
                } else {
                    self.ordered(*j, i)
                }
            }
            Op::Binary {
                left,
                operator,
                right,
            } => {
                let d = &types[*right];
                let monotone = match operator {
                    Operator::Add => lower,
                    Operator::Sub => !lower,
                    Operator::Mul => {
                        if lower {
                            d.min >= 1.
                        } else {
                            d.upper() <= 1.
                        }
                    }
                    Operator::Div => {
                        if lower {
                            d.upper() <= 1.
                        } else {
                            d.min >= 1.
                        }
                    }
                };
                monotone
                    && if lower {
                        self.ordered(i, *left)
                    } else {
                        self.ordered(*left, i)
                    }
            }
            _ => false,
        }
    }

    pub fn index(&self, name: &str) -> Result<usize> {
        self.params
            .iter()
            .position(|(n, _)| n == name)
            .with_context(|| format!("unknown parameter {name}"))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Item {
    Type(Domain),
    Constant {
        ty: String,
        value: String,
    },
    Function(Function),
    Struct(Vec<(String, String)>),
    Enum(Vec<String>),
    Example {
        ty: String,
        value: String,
        accept: bool,
    },
    Case {
        callee: String,
        args: Vec<String>,
        expected: String,
    },
}
impl Item {
    fn interface(&self) -> Result<Vec<u8>> {
        Ok(match self {
            Self::Function(f) => serde_json::to_vec(&(
                &f.params,
                &f.result,
                f.env,
                f.fallible,
                &f.requires,
                &f.ensures,
                &f.orders,
                &f.relative,
            ))?,
            _ => serde_json::to_vec(self)?,
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub line: usize,
    pub source: String,
    pub uses: BTreeSet<String>,
    pub key: String,
    pub interface: String,
    pub item: Item,
    rust: String,
}
#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Program {
    pub nodes: BTreeMap<String, Arc<Node>>,
    pub order: Vec<String>,
    header: String,
}
impl Program {
    pub fn parse(source: &str) -> Result<Self> {
        Ok(Self::update(source, &Self::default())?.0)
    }
    pub fn function(&self, name: &str) -> Result<&Function> {
        match self.nodes.get(name).map(|n| &n.item) {
            Some(Item::Function(f)) => Ok(f),
            _ => bail!("unknown function or forward reference {name}"),
        }
    }
    pub fn domain(&self, ty: &str) -> Result<&Domain> {
        match self.nodes.get(ty).map(|n| &n.item) {
            Some(Item::Type(d)) => Ok(d),
            _ => bail!("unknown type {ty}"),
        }
    }
    pub fn rust(&self) -> String {
        let mut rust = self.header.clone();
        let mut tests = String::new();
        for name in &self.order {
            let node = &self.nodes[name];
            if name.starts_with('@') {
                tests.push_str(&node.rust);
            } else {
                rust.push_str(&node.rust);
            }
        }
        if !tests.is_empty() {
            rust.push_str("\n#[cfg(test)]\n#[test]\nfn contract_examples() {\n");
            rust.push_str(&tests);
            rust.push_str("}\n");
        }
        rust
    }
    pub fn impact(&self, name: &str) -> Result<BTreeSet<String>> {
        ensure!(self.nodes.contains_key(name), "unknown name {name}");
        let mut names = BTreeSet::from([name.to_owned()]);
        for id in &self.order {
            if !self.nodes[id].uses.is_disjoint(&names) {
                names.insert(id.clone());
            }
        }
        Ok(names)
    }
}

pub fn compile(source: &str) -> Result<String> {
    let p = Program::parse(source)?;
    p.check_cases()?;
    Ok(p.rust())
}

fn number(text: &str) -> Result<f64> {
    let x = text.parse::<f64>().context("expected a number")?;
    ensure!(
        x.is_finite() || matches!(text, "inf" | "-inf" | "nan"),
        "write non-finite values as inf, -inf or nan"
    );
    Ok(x)
}
fn literal(v: f64) -> String {
    if v.is_nan() {
        "f64::NAN".into()
    } else if v == f64::INFINITY {
        "f64::INFINITY".into()
    } else if v == f64::NEG_INFINITY {
        "f64::NEG_INFINITY".into()
    } else {
        format!("{v:?}")
    }
}

const KEYWORDS: &str = "as break const continue crate else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while async await dyn abstract become box do final macro override priv typeof unsized virtual yield try gen union env contract_examples Option Some None std f64";

fn identifier(s: &str, upper: bool) -> Result<()> {
    ensure!(
        s.as_bytes().first().is_some_and(|c| if upper {
            c.is_ascii_uppercase()
        } else {
            c.is_ascii_lowercase()
        }) && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            && !KEYWORDS.split_whitespace().any(|k| k == s),
        "invalid identifier '{s}'"
    );
    Ok(())
}
