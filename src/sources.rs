//! Combine imports in dependency order. A diamond shares the same canonical source.
use crate::digest;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Default, Serialize)]
pub struct Sources {
    pub files: BTreeMap<PathBuf, String>,
    pub imports: BTreeMap<PathBuf, Vec<PathBuf>>,
    #[serde(skip)]
    pub text: String,
    #[serde(skip)]
    visiting: BTreeSet<PathBuf>,
}
impl Sources {
    pub fn load(path: &Path) -> Result<Self> {
        let file = path.canonicalize()?;
        let root = file.parent().context("missing parent")?;
        let mut bundle = Self::default();
        bundle.visit(root, &file)?;
        for (name, hash) in &bundle.files {
            ensure!(
                digest(fs::read(root.join(name))?) == *hash,
                "source changed during resolution"
            );
        }
        Ok(bundle)
    }
    fn visit(&mut self, root: &Path, path: &Path) -> Result<()> {
        let file = path
            .canonicalize()
            .with_context(|| format!("reading {}", path.display()))?;
        let rel = file
            .strip_prefix(root)
            .context("import outside source directory")?
            .to_owned();
        ensure!(file.is_file(), "expected source file");
        if self.files.contains_key(&rel) {
            return Ok(());
        }
        ensure!(
            self.visiting.len() < 128 && self.visiting.insert(rel.clone()),
            "cyclic or too deep import: {}",
            rel.display()
        );
        let data = fs::read_to_string(&file)?;
        let mut deps = vec![];
        let mut lines = String::new();
        for line in data.split_inclusive('\n') {
            let s = line.trim();
            if let Some(raw) = s.strip_prefix("use ") {
                let name: String = serde_json::from_str(raw.trim())
                    .context("expected use followed by a quoted .trame path")?;
                let dep = Path::new(&name);
                ensure!(
                    dep.is_relative() && dep.extension().is_some_and(|s| s == "trame"),
                    "bad import {name}"
                );
                let dependency = file.parent().unwrap().join(dep);
                self.visit(root, &dependency)?;
                deps.push(dependency.canonicalize()?.strip_prefix(root)?.to_owned());
            } else {
                lines.push_str(line);
            }
        }
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n')
        }
        self.text.push_str(&lines);
        self.visiting.remove(&rel);
        self.imports.insert(rel.clone(), deps);
        self.files.insert(rel, digest(data));
        Ok(())
    }
}
pub fn read(path: &Path) -> Result<String> {
    Ok(Sources::load(path)?.text)
}
