//! A paused numerical execution. Each step enters a callee or returns one
//! frame. The leaf uses the same checked operation as the regular interpreter.
use super::{runtime::value_text, *};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, IsTerminal, Write as _},
    time::Instant,
};

#[derive(Clone)]
struct Frame<'a> {
    name: &'a str,
    args: Vec<f64>,
}

pub struct Debugger<'a> {
    module: &'a Program,
    initial: Frame<'a>,
    stack: Vec<Frame<'a>>,
    pending: Option<Option<f64>>,
    stops: BTreeSet<String>,
}

impl<'a> Debugger<'a> {
    pub fn new(module: &'a Program, name: &'a str, inputs: &[String]) -> Result<Self> {
        let function = module.function(name)?;
        ensure!(!function.env, "debugging requires a pure function");
        ensure!(
            function.params.len() == inputs.len(),
            "wrong argument count"
        );
        let args = inputs
            .iter()
            .map(|s| number(s))
            .collect::<Result<Vec<_>>>()?;
        for ((var, ty), v) in function.params.iter().zip(&args) {
            ensure!(module.domain(ty)?.accepts(*v), "{var} outside {ty}");
        }
        let initial = Frame { name, args };
        Ok(Self {
            module,
            stack: vec![initial.clone()],
            initial,
            pending: None,
            stops: BTreeSet::new(),
        })
    }
    fn step(&mut self) -> Result<()> {
        let frame = self.stack.last().context("execution finished")?;
        let f = self.module.function(frame.name)?;
        if self.pending.is_none() {
            if !f.accepts_args(&frame.args) {
                self.pending = Some(None);
            } else if let Op::Call { callee, args } = &f.op {
                let args = args.iter().map(|i| frame.args[*i]).collect();
                self.stack.push(Frame { name: callee, args });
                return Ok(());
            } else {
                self.pending = Some(self.module.evaluate(frame.name, &frame.args, false, None)?);
            }
        }
        if let Some(Some(v)) = self.pending {
            ensure!(
                self.module.domain(&f.result)?.accepts(v) && f.post(&frame.args, v),
                "failed return contract"
            );
        }
        self.stack.pop();
        Ok(())
    }
    fn state(&self, reason: &str) -> Result<Value> {
        let mut frames = vec![];
        for frame in self.stack.iter().rev() {
            let node = &self.module.nodes[frame.name];
            let f = self.module.function(frame.name)?;
            let locals = f
                .params
                .iter()
                .zip(&frame.args)
                .map(|((name, ty), v)| json!({"name":name,"type":ty,"value":value_text(Some(*v))}))
                .collect::<Vec<_>>();
            frames.push(
                json!({"name":frame.name,"line":node.line,"source":node.source,
                "locals":locals,"precondition":f.accepts_args(&frame.args)}),
            );
        }
        Ok(
            json!({"reason":if frames.is_empty(){"finished"}else{reason},
            "frames":frames,"breakpoints":self.stops,"result":self.pending.map(value_text)}),
        )
    }
    pub fn command(&mut self, req: &Value) -> Result<Value> {
        let op = req["op"].as_str().context("missing op")?;
        let mut reason = op;
        match op {
            "status" => {}
            "restart" => {
                self.stack = vec![self.initial.clone()];
                self.pending = None;
            }
            "break" | "clear" => {
                let name = req["name"].as_str().context("missing name")?;
                self.module.function(name)?;
                if op == "break" {
                    self.stops.insert(name.into());
                } else {
                    self.stops.remove(name);
                }
            }
            "step" => self.step()?,
            "next" | "continue" => {
                let depth = self.stack.len();
                while !self.stack.is_empty() {
                    self.step()?;
                    if let Some(f) = self.stack.last()
                        && self.pending.is_none()
                        && self.stops.contains(f.name)
                    {
                        reason = "breakpoint";
                        break;
                    }
                    if op == "next" && self.stack.len() < depth {
                        break;
                    }
                }
            }
            _ => bail!("expected status, break, clear, step, next, continue or restart"),
        }
        self.state(reason)
    }
}

pub fn serve(module: &Program, name: &str, inputs: &[String]) -> Result<()> {
    let mut debugger = Debugger::new(module, name, inputs)?;
    let terminal = io::stdin().is_terminal();
    let mut out = io::stdout().lock();
    if terminal {
        writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&debugger.state("start")?)?
        )?;
        eprintln!("step | next | break NAME | clear NAME | continue | restart | status | quit");
    }
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line == "quit" {
            break;
        }
        let req = if line.trim_start().starts_with('{') {
            serde_json::from_str(&line).unwrap_or_default()
        } else {
            let mut words = line.split_whitespace();
            json!({"op":words.next(),"name":words.next()})
        };
        let response = debugger
            .command(&req)
            .unwrap_or_else(|e| json!({"error":format!("{e:#}")}));
        if terminal {
            writeln!(out, "{}", serde_json::to_string_pretty(&response)?)?;
        } else {
            writeln!(out, "{response}")?;
        }
        out.flush()?;
    }
    Ok(())
}

pub fn hotspots(module: &Program, name: &str, inputs: &[String], runs: usize) -> Result<Value> {
    ensure!((1..=100_000).contains(&runs), "expected 1..100000 samples");
    let mut d = Debugger::new(module, name, inputs)?;
    let expected = module.run(name, inputs, false)?;
    let mut times = BTreeMap::<&str, Vec<u64>>::new();
    let mut totals = vec![];
    for round in 0..=runs {
        d.stack.clear();
        d.stack.push(d.initial.clone());
        d.pending = None;
        let begin = Instant::now();
        while let Some(frame) = d.stack.last() {
            let current = frame.name;
            let tick = Instant::now();
            d.step()?;
            let elapsed = tick.elapsed().as_nanos() as u64;
            if round != 0 {
                times.entry(current).or_default().push(elapsed);
            }
        }
        if round != 0 {
            totals.push(begin.elapsed().as_nanos() as u64);
        }
        ensure!(
            d.pending.map(value_text).as_ref() == Some(&expected),
            "debugger disagrees with interpreter"
        );
    }
    let mut rows=times.into_iter().map(|(name,mut samples)|{
        samples.sort_unstable();
        let n=samples.len();
        json!({"name":name,"line":module.nodes[name].line,"steps":n,"total_ns":samples.iter().sum::<u64>(),
            "median_step_ns":samples[n/2],"p95_step_ns":samples[(n*95).div_ceil(100)-1]})
    }).collect::<Vec<_>>();
    rows.sort_by_key(|r| std::cmp::Reverse(r["total_ns"].as_u64().unwrap()));
    totals.sort_unstable();
    Ok(
        json!({"runs":runs,"result":expected,"median_ns":totals[runs/2],
        "p95_ns":totals[(runs*95).div_ceil(100)-1],"functions":rows}),
    )
}
