//! Value operations shared by the interpreter and the ahead-of-time runtime.
//! Arrays and records share storage until a writer needs an independent value.
use std::{io::BufRead, rc::Rc};
#[derive(Clone, Debug)]
pub enum Val {
    Num(f64),
    Text(Rc<str>),
    Flag(bool),
    Group(Rc<Vec<Val>>),
    Unit,
}
impl Val {
    fn num(self) -> Result<f64, String> {
        if let Self::Num(n) = self {
            Ok(n)
        } else {
            Err("expected number".into())
        }
    }
    fn index(self) -> Result<usize, String> {
        let x = self.num()?;
        if x < 0. || x.fract() != 0. || x >= usize::MAX as f64 {
            return Err("invalid index".into());
        }
        Ok(x as usize)
    }
    fn text(self) -> Result<Rc<str>, String> {
        if let Self::Text(s) = self {
            Ok(s)
        } else {
            Err("expected text".into())
        }
    }
    fn group(self) -> Result<Rc<Vec<Val>>, String> {
        if let Self::Group(v) = self {
            Ok(v)
        } else {
            Err("expected array".into())
        }
    }
    fn display(self) -> Result<String, String> {
        Ok(match self {
            Self::Num(n) => n.to_string(),
            Self::Text(t) => t.to_string(),
            Self::Flag(b) => b.to_string(),
            _ => return Err("not printable".into()),
        })
    }
}
macro_rules! operations {
 ($($v:ident),*)=>{
  #[derive(Debug,Clone,Copy)]
  #[repr(u32)]
  pub enum Op{$($v),*}
  impl Op {
    #[allow(dead_code)]
    pub fn from_code(n:u32)->Option<Self>{$(if n==Self::$v as u32{return Some(Self::$v)})* None}
  }
 }
}
operations!(
    Number, Boolean, Unit, Load, Store, Clear, Pop, Group, Field, Index, Set, Push, Len, Neg, Not,
    Add, Sub, Mul, Div, Rem, Eq, Ne, Lt, Le, Gt, Ge, Print, Show, Parse, Trim, Split, Lines, Check,
    Enter, Leave, Round, Abs, Floor, Sqrt, Read, Write, Args, Fail, Numeric
);
#[derive(Default)]
pub struct Machine {
    pub values: Vec<Val>,
    pub(crate) frames: Vec<Vec<Val>>,
    pub args: Vec<String>,
}
impl Machine {
    fn pop(&mut self) -> Result<Val, String> {
        self.values.pop().ok_or_else(|| "empty stack".into())
    }
    fn slot(&mut self, n: usize) -> Result<&mut Val, String> {
        self.frames
            .last_mut()
            .and_then(|f| f.get_mut(n))
            .ok_or_else(|| "bad slot".into())
    }
    pub fn branch(&mut self) -> Result<bool, String> {
        if let Val::Flag(v) = self.pop()? {
            Ok(v)
        } else {
            Err("expected condition".into())
        }
    }
    fn take(&mut self, n: usize) -> Result<Vec<Val>, String> {
        let start = self.values.len().checked_sub(n).ok_or("missing operands")?;
        Ok(self.values.split_off(start))
    }
    pub fn step(&mut self, op: Op, arg: usize) -> Result<(), String> {
        use Op::*;
        let value = match op {
            Enter => {
                if self.frames.len() >= 512 {
                    return Err("call depth exceeded".into());
                }
                self.frames.push(vec![Val::Unit; arg]);
                return Ok(());
            }
            Leave => {
                self.frames.pop().ok_or("missing call frame")?;
                return Ok(());
            }
            Pop => {
                self.pop()?;
                return Ok(());
            }
            Load => self.slot(arg)?.clone(),
            Store => {
                *self.slot(arg)? = self.pop()?;
                return Ok(());
            }
            Clear => {
                *self.slot(arg)? = Val::Unit;
                return Ok(());
            }
            Number => Val::Num(f64::from_bits(arg as u64)),
            Boolean => Val::Flag(arg != 0),
            Unit => Val::Unit,
            Group => Val::Group(Rc::new(self.take(arg)?)),
            Field | Index => {
                let i = if matches!(op, Index) {
                    self.pop()?.index()?
                } else {
                    arg
                };
                self.pop()?
                    .group()?
                    .get(i)
                    .ok_or("index out of bounds")?
                    .clone()
            }
            Set | Push => {
                let v = self.pop()?;
                let i = if matches!(op, Set) {
                    Some(self.pop()?.index()?)
                } else {
                    None
                };
                let Val::Group(xs) = self.slot(arg)? else {
                    return Err("expected mutable array".into());
                };
                let xs = Rc::make_mut(xs);
                if let Some(i) = i {
                    *xs.get_mut(i).ok_or("index out of bounds")? = v;
                } else {
                    xs.push(v);
                }
                Val::Unit
            }
            Len => Val::Num(match self.pop()? {
                Val::Text(s) => s.chars().count(),
                v => v.group()?.len(),
            } as f64),
            Not => Val::Flag(!self.branch()?),
            Neg | Abs | Round | Floor | Sqrt => {
                let n = self.pop()?.num()?;
                Val::Num(match op {
                    Neg => -n,
                    Abs => n.abs(),
                    Round => n.round(),
                    Floor => n.floor(),
                    _ => n.sqrt(),
                })
            }
            Eq | Ne => {
                let b = self.pop()?;
                let a = self.pop()?;
                let same = match (a, b) {
                    (Val::Num(x), Val::Num(y)) => x == y,
                    (Val::Flag(x), Val::Flag(y)) => x == y,
                    (Val::Text(x), Val::Text(y)) => x == y,
                    _ => return Err("incompatible equality".into()),
                };
                Val::Flag(same == matches!(op, Eq))
            }
            Add if matches!(self.values.last(), Some(Val::Text(_))) => {
                let b = self.pop()?.text()?;
                let a = self.pop()?.text()?;
                Val::Text(format!("{a}{b}").into())
            }
            Add | Sub | Mul | Div | Rem | Lt | Le | Gt | Ge => {
                let b = self.pop()?.num()?;
                let a = self.pop()?.num()?;
                match op {
                    Add => Val::Num(a + b),
                    Sub => Val::Num(a - b),
                    Mul => Val::Num(a * b),
                    Div => Val::Num(a / b),
                    Rem => Val::Num(a % b),
                    Lt => Val::Flag(a < b),
                    Le => Val::Flag(a <= b),
                    Gt => Val::Flag(a > b),
                    _ => Val::Flag(a >= b),
                }
            }
            Print => {
                println!("{}", self.pop()?.display()?);
                Val::Unit
            }
            Show => Val::Text(self.pop()?.display()?.into()),
            Parse => Val::Num(
                self.pop()?
                    .text()?
                    .trim()
                    .parse()
                    .map_err(|_| "invalid number")?,
            ),
            Trim => Val::Text(self.pop()?.text()?.trim().into()),
            Split => {
                let sep = self.pop()?.text()?;
                let s = self.pop()?.text()?;
                Val::Group(Rc::new(
                    s.split(&*sep).map(|p| Val::Text(p.into())).collect(),
                ))
            }
            Args => Val::Group(Rc::new(
                self.args
                    .iter()
                    .map(|s| Val::Text(s.as_str().into()))
                    .collect(),
            )),
            Lines => Val::Group(Rc::new(
                std::io::stdin()
                    .lock()
                    .lines()
                    .map(|l| l.map(|s| Val::Text(s.into())))
                    .collect::<std::io::Result<_>>()
                    .map_err(|e| e.to_string())?,
            )),
            Read => Val::Text(
                std::fs::read_to_string(&*self.pop()?.text()?)
                    .map_err(|e| e.to_string())?
                    .into(),
            ),
            Write => {
                use std::io::Write;
                let content = self.pop()?.text()?;
                let path = self.pop()?.text()?;
                std::fs::File::create_new(&*path)
                    .and_then(|mut f| f.write_all(content.as_bytes()))
                    .map_err(|e| e.to_string())?;
                Val::Unit
            }
            Fail => return Err(self.pop()?.text()?.to_string()),
            Numeric => Val::Flag(
                self.pop()?
                    .text()?
                    .trim()
                    .parse::<f64>()
                    .is_ok_and(f64::is_finite),
            ),
            Check => {
                if !self.branch()? {
                    return Err("assertion failed".into());
                }
                Val::Unit
            }
        };
        if matches!(value,Val::Num(n) if !n.is_finite()) {
            return Err("non-finite numeric result".into());
        }
        self.values.push(value);
        Ok(())
    }
}
