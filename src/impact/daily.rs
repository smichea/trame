//! A daily plan is a list of libraries paired with their versioned contracts.
use super::*;
use serde_json::{Value, json};
use std::path::Component;

fn inside(root: &Path, rel: &str) -> Result<PathBuf> {
    ensure!(
        Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_))),
        "invalid relative path"
    );
    let path = root.join(rel).canonicalize()?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "contract outside package"
    );
    Ok(path)
}

pub fn daily(root: &Path, mode: &str) -> Result<Value> {
    ensure!(
        matches!(
            mode,
            "check" | "record" | "local" | "certify" | "quick" | "qualify" | "full"
        ),
        "invalid daily operation"
    );
    let root = root.canonicalize()?;
    let config = root.join("trame.workspace");
    let text = fs::read_to_string(&config)?;
    let graph = Graph::scan(&root)?;
    let dir = root.join("target/trame");
    let mut tasks = BTreeMap::new();
    let mut checked = BTreeMap::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let words: Vec<_> = line.split_whitespace().collect();
        let [name, source, rust] = words.as_slice() else {
            bail!("expected package source generated-rust")
        };
        let pkg = graph
            .packages
            .get(*name)
            .context("unknown workspace package")?;
        let base = root.join(&pkg.directory).canonicalize()?;
        ensure!(base.starts_with(&root), "package outside workspace");
        let src = inside(&base, source)?;
        let generated = inside(&base, rust)?;
        let inputs = crate::sources::Sources::load(&src)?;
        let p = crate::language::Program::parse(&inputs.text)?;
        let (report, _) = p.verify(false)?;
        let expected = p.rust();
        ensure!(
            expected == fs::read_to_string(&generated)?,
            "{name}: stale Rust for {source}"
        );
        for (rel, hash) in inputs.files {
            let input = src
                .parent()
                .context("missing contract directory")?
                .join(rel);
            if let Some(prior) = checked.insert(input, hash.clone()) {
                ensure!(prior == hash, "shared contract changed during validation");
            }
        }
        checked.insert(generated, digest(expected));
        let data = json!({"source":source,"assertions":report["assertions"],"observations":report["observations"]});
        ensure!(
            tasks.insert(*name, data).is_none(),
            "duplicate package {name}"
        );
    }
    ensure!(!tasks.is_empty(), "empty daily plan");
    if mode == "record" {
        fs::create_dir_all(&dir)?;
    }
    let mut ok = true;
    for (name, row) in &mut tasks {
        let file = dir.join(format!("{name}.json"));
        let tests = match mode {
            "check" => continue,
            "record" => {
                record(&root, name, &file)?;
                json!({"ok":true,"recorded":true})
            }
            "full" => {
                let index = index(&root, name)?;
                let (ran, failures) = execute(&root, name, None)?;
                ensure!(unchanged(&root, &index)?, "inputs changed during tests");
                json!({"ok":failures.is_empty(),"total":ran.len(),"failures":failures})
            }
            _ => {
                let snapshot =
                    load(&file).context("run daily record on a known good revision first")?;
                ensure!(snapshot.index.package == *name, "snapshot package mismatch");
                if matches!(mode, "quick" | "local")
                    && unchanged(&root, &snapshot.index)?
                    && index(&root, name)?.settings == snapshot.index.settings
                {
                    json!({"ok":true,"selected_run":0,"unchanged":true})
                } else {
                    resident::once(&root, snapshot, mode)?
                }
            }
        };
        ok &= tests["ok"] == true;
        row["tests"] = tests;
    }
    ensure!(
        fs::read_to_string(config)? == text,
        "daily configuration changed"
    );
    for (path, before) in checked {
        ensure!(
            digest(fs::read(path)?) == before,
            "contract changed during validation"
        );
    }
    Ok(json!({"ok":ok,"mode":mode,"packages":tasks}))
}
