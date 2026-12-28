//! Commands that manage modules, including the line-oriented resident service.
use crate::language::{Program, build};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, Write},
    path::Path,
    thread,
};

pub fn init(path: &Path) -> Result<()> {
    fs::create_dir(path).context("init needs a new directory")?;
    fs::write(
        path.join("main.trame"),
        include_str!("../examples/geometry.trame"),
    )?;
    fs::write(path.join(".gitignore"), ".trame/\n")?;
    let (_, cases) = Program::parse(include_str!("../examples/geometry.trame"))?.verify(false)?;
    fs::write(path.join("golden.json"), serde_json::to_vec_pretty(&cases)?)?;
    let project = json!({"version":1,"modules":[{"source":"main.trame","replay":"golden.json"}]});
    fs::write(
        path.join("trame.json"),
        serde_json::to_vec_pretty(&project)?,
    )?;
    println!("trame validate {}", path.display());
    Ok(())
}

pub fn build_modules(files: &[String]) -> Result<()> {
    ensure!(!files.is_empty(), "build needs at least one source");
    let jobs = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8);
    for chunk in files.chunks(jobs) {
        thread::scope(|s| -> Result<()> {
            let tasks: Vec<_> = chunk
                .iter()
                .map(|p| s.spawn(move || build(Path::new(p))))
                .collect();
            for task in tasks {
                println!(
                    "{}",
                    task.join()
                        .map_err(|_| anyhow::anyhow!("build worker failed"))??
                );
            }
            Ok(())
        })?;
    }
    Ok(())
}

pub fn inspect(module: &Program, query: Option<&str>) -> Result<Value> {
    if let Some(name) = query {
        Ok(json!({"impacted":module.impact(name)?,"declaration":module.nodes[name]}))
    } else {
        Ok(serde_json::to_value(module)?)
    }
}

#[derive(Default)]
pub struct Session {
    module: Program,
    generation: u64,
}

impl Session {
    pub fn handle(&mut self, req: &Value) -> Result<Value> {
        let name = || req["name"].as_str().context("missing name");
        let answer = match req["op"].as_str() {
            Some("update") => {
                let text = req["source"].as_str().context("missing source")?;
                let (next, stats) = Program::update(text, &self.module)?;
                if req["verify"] == true {
                    next.verify(false)?;
                }
                self.module = next;
                self.generation += 1;
                json!(stats)
            }
            Some("inspect") => inspect(&self.module, req["name"].as_str())?,
            Some("run") => {
                let inputs: Vec<String> = serde_json::from_value(req["args"].clone())
                    .context("args must be an array of strings")?;
                json!(self.module.run(name()?, &inputs, false)?)
            }
            Some("verify") => self.module.verify(false)?.0,
            Some("compile") => {
                self.module.check_cases()?;
                json!(self.module.rust())
            }
            _ => bail!("unknown request"),
        };
        Ok(answer)
    }
}

pub fn serve() -> Result<()> {
    let mut session = Session::default();
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let req = serde_json::from_str::<Value>(&line);
        let id = req.as_ref().ok().map(|r| &r["id"]);
        let result = match req.as_ref() {
            Ok(req) => session.handle(req),
            Err(e) => Err(anyhow::anyhow!("{e}")),
        };
        let mut response = match result {
            Ok(data) => json!({"result":data}),
            Err(e) => json!({"error":format!("{e:#}")}),
        };
        response["id"] = json!(id);
        response["generation"] = json!(session.generation);
        writeln!(out, "{response}")?;
        out.flush()?;
    }
    Ok(())
}
