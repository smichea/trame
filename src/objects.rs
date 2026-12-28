//! Native build units. The cache key is the generated LLVM module plus
//! its target and compiler. Callers link by symbol, never by inlining.
use crate::{
    digest, emit,
    language::{self, Item, Op, Program},
    save,
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize)]
pub struct Objects {
    pub compiled: Vec<String>,
    pub reused: Vec<String>,
    pub files: BTreeMap<String, PathBuf>,
    pub target: String,
}

pub(crate) fn compiler() -> String {
    format!("cranelift-x86_64-linux:{}", crate::backend::revision())
}

pub(crate) fn materialize(
    dir: &Path,
    source: &str,
    compiler: &str,
    language: &str,
    generate: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<(PathBuf, bool)> {
    let id = digest(serde_json::to_vec(&(
        "trame-object-v1",
        compiler,
        language,
        source,
    ))?);
    fs::create_dir_all(dir)?;
    let object = dir.join(format!("{id}.o"));
    let stamp = dir.join(format!("{id}.hash"));
    if let Ok(hash) = fs::read_to_string(&stamp)
        && let Ok(data) = fs::read(&object)
        && !data.is_empty()
        && digest(data) == hash
    {
        return Ok((object, false));
    }
    let data = generate()?;
    ensure!(!data.is_empty(), "empty object");
    save(&object, &data)?;
    save(&stamp, digest(&data).as_bytes())?;
    Ok((object, true))
}

pub fn build(program: &Program, entry: Option<&str>) -> Result<Objects> {
    program.check_cases()?;
    let target = compiler();
    let dir = language::cache_root()?.join("objects");
    let mut objects = Objects {
        compiled: vec![],
        reused: vec![],
        files: BTreeMap::new(),
        target,
    };
    let mut names = vec![];
    if let Some(name) = entry {
        let mut n = name;
        loop {
            let f = program.function(n)?;
            ensure!(!f.env, "native objects require pure functions");
            names.push(n);
            if let Op::Call { callee, .. } = &f.op {
                n = callee;
            } else {
                break;
            }
        }
        names.reverse();
    } else {
        names.extend(
            program
                .order
                .iter()
                .filter(|n| matches!(&program.nodes[*n].item,Item::Function(f) if !f.env))
                .map(String::as_str),
        );
    }
    ensure!(!names.is_empty(), "no pure functions");
    let jobs = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4);
    for chunk in names.chunks(jobs) {
        let dir = &dir;
        let version = &objects.target;
        let rows = std::thread::scope(|s| -> Result<Vec<_>> {
            let tasks = chunk
                .iter()
                .map(|&name| {
                    s.spawn(move || -> Result<_> {
                        let ir = emit::unit(program, name)?;
                        materialize(dir, &ir, version, "ir", || {
                            crate::backend::unit(program, name)
                        })
                        .with_context(|| format!("compiling {name}"))
                    })
                })
                .collect::<Vec<_>>();
            tasks
                .into_iter()
                .map(|j| {
                    j.join()
                        .map_err(|_| anyhow::anyhow!("object worker failed"))?
                })
                .collect()
        })?;
        for (name, (file, written)) in chunk.iter().zip(rows) {
            objects.files.insert(name.to_string(), file);
            if written {
                objects.compiled.push(name.to_string());
            } else {
                objects.reused.push(name.to_string());
            }
        }
    }
    Ok(objects)
}
