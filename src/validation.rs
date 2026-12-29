//! Project validation is declarative. Files must be inside the project.
//! Native validation builds private launchers from the same source snapshot.
use crate::{
    digest,
    language::{Program, verify::Replay},
    native, output,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    process::Command,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    modules: Vec<Module>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Module {
    source: PathBuf,
    replay: Option<PathBuf>,
    rust: Option<PathBuf>,
}

fn read(root: &Path, rel: &Path, files: &mut BTreeMap<PathBuf, String>) -> Result<String> {
    ensure!(
        rel.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
        "expected a relative project path"
    );
    let path = root
        .join(rel)
        .canonicalize()
        .with_context(|| format!("reading {}", rel.display()))?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "outside project: {}",
        rel.display()
    );
    let data = fs::read_to_string(path)?;
    files.insert(rel.into(), digest(&data));
    Ok(data)
}

fn native_cases(source: &str, observations: &Replay) -> Result<usize> {
    let work = tempfile::tempdir()?;
    let path = work.path().join("input.trame");
    fs::write(&path, source)?;
    let mut built = BTreeSet::new();
    let mut count = 0;
    for (name, args, expected) in observations.calls() {
        let exe = work.path().join(format!("entry_{name}"));
        if built.insert(name) {
            native::build(&path, name, &exe, false)?;
        }
        let result = output(Command::new(exe).env_clear().args(args))?;
        let got = std::str::from_utf8(&result)?.trim();
        let same = if expected == "none" {
            got == "none"
        } else {
            got.parse::<f64>()?.to_bits() == expected.parse::<f64>()?.to_bits()
        };
        ensure!(
            same,
            "native mismatch for {name}({args:?}): expected {expected}, got {got}"
        );
        count += 1;
    }
    Ok(count)
}

pub fn validate(root: &Path, native: bool) -> Result<Value> {
    let root = root.canonicalize()?;
    let mut files = BTreeMap::new();
    let manifest: Manifest =
        serde_json::from_str(&read(&root, Path::new("trame.json"), &mut files)?)?;
    ensure!(
        manifest.version == 1 && !manifest.modules.is_empty(),
        "unsupported or empty project"
    );
    let mut sources = BTreeSet::new();
    let mut reports = vec![];
    for m in manifest.modules {
        read(&root, &m.source, &mut files)?;
        let bundle = crate::sources::Sources::load(&root.join(&m.source))?;
        for (rel, before) in bundle.files {
            let abs = root.join(&m.source).canonicalize()?;
            let input = abs.parent().unwrap().join(rel);
            let rel = input.strip_prefix(&root)?;
            ensure!(
                digest(read(&root, rel, &mut files)?) == before,
                "source changed during resolution"
            );
        }
        let text = bundle.text;
        ensure!(
            sources.insert(root.join(&m.source).canonicalize()?),
            "duplicate module"
        );
        if crate::proposal::blocks(&text) {
            ensure!(
                m.replay.is_none() && m.rust.is_none(),
                "block applications do not support scalar replay or Rust output"
            );
            let app = crate::application::Application::compile(&text)?;
            if native {
                let temp = tempfile::tempdir()?;
                let src = temp.path().join("app.trame");
                fs::write(&src, &text)?;
                native::app(&src, &temp.path().join("program"), false)?;
            }
            reports.push(json!({"source":m.source,"digest":digest(&text),"application":app.summary(),"native_built":native,"executed":false}));
            continue;
        }
        let p = Program::parse(&text).with_context(|| m.source.display().to_string())?;
        let (report, observations) = p
            .verify(false)
            .with_context(|| m.source.display().to_string())?;
        let replayed = if let Some(rel) = m.replay {
            let cases: Replay = serde_json::from_str(&read(&root, &rel, &mut files)?)?;
            Some(
                p.replay(&cases)
                    .with_context(|| m.source.display().to_string())?,
            )
        } else {
            None
        };
        if let Some(rel) = &m.rust {
            ensure!(
                p.rust() == read(&root, rel, &mut files)?,
                "stale generated Rust: {}",
                rel.display()
            );
        }
        let count = if native {
            Some(native_cases(&text, &observations)?)
        } else {
            None
        };
        reports.push(json!({"source":m.source,"digest":digest(&text),"assertions":report["assertions"],
            "observations":report["observations"],"skipped_env":report["skipped_env"],"replayed":replayed,
            "rust_checked":m.rust.is_some(),"native_comparisons":count}));
    }
    for (rel, before) in files {
        let path = root.join(&rel).canonicalize()?;
        ensure!(
            path.starts_with(&root) && digest(fs::read(path)?) == before,
            "project changed during validation"
        );
    }
    Ok(json!({"schema":1,"ok":true,"modules":reports}))
}

pub fn doctor() -> Value {
    let mut tools = BTreeMap::new();
    for tool in [
        "cargo",
        "rustc",
        "gcc",
        "ld",
        "llvm-cov",
        "llvm-profdata",
        "nvim",
        "timeout",
    ] {
        let result = Command::new(tool)
            .arg("--version")
            .output()
            .ok()
            .filter(|r| r.status.success());
        let version = result.and_then(|r| {
            String::from_utf8_lossy(&r.stdout)
                .lines()
                .map(str::trim)
                .find(|s| !s.is_empty())
                .map(String::from)
        });
        tools.insert(tool, version);
    }
    json!({"version":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,
        "architecture":std::env::consts::ARCH,"backend":"cranelift","gpu_compiled":cfg!(feature="gpu"),"tools":tools})
}
