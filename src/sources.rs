//! Combine imports in dependency order. A diamond shares the same canonical source.
use crate::digest;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::Range,
    path::{Path, PathBuf},
};

#[derive(Default, Serialize)]
pub struct Sources {
    pub files: BTreeMap<PathBuf, String>,
    pub standard: BTreeSet<String>,
    pub imports: BTreeMap<PathBuf, Vec<PathBuf>>,
    #[serde(skip)]
    pub text: String,
    #[serde(skip)]
    visiting: BTreeSet<PathBuf>,
    #[serde(skip)]
    entry_start: usize,
}
impl Sources {
    pub fn load(path: &Path) -> Result<Self> {
        let file = path.canonicalize()?;
        let root = file.parent().context("missing parent")?;
        let mut bundle = Self::default();
        bundle.visit(root, &file, None)?;
        for (name, hash) in &bundle.files {
            ensure!(
                !root.join(name).is_symlink() && digest(fs::read(root.join(name))?) == *hash,
                "source changed during resolution"
            );
        }
        Ok(bundle)
    }
    pub(crate) fn unsaved(path: &Path, text: &str) -> Result<String> {
        let file = path.canonicalize()?;
        let mut s = Self::default();
        s.visit(file.parent().context("missing parent")?, &file, Some(text))?;
        Ok(s.text)
    }
    fn visit(&mut self, root: &Path, path: &Path, overlay: Option<&str>) -> Result<()> {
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
        let data = match overlay {
            Some(text) => text.to_owned(),
            None => fs::read_to_string(&file)?,
        };
        let mut deps = vec![];
        let mut lines = String::new();
        for line in data.split_inclusive('\n') {
            if let Some(raw) = import(line) {
                let name: String = serde_json::from_str(raw.trim())
                    .context("expected use followed by a quoted .trame path")?;
                if let Some(unit) = name.strip_prefix("std:") {
                    deps.push(PathBuf::from(&name));
                    if self.standard.insert(unit.into()) {
                        self.text.push('\n');
                        self.text.push_str(crate::packages::standard(unit)?);
                        self.text.push('\n');
                    }
                    continue;
                }
                if let Some(unit) = name.strip_prefix("pkg:") {
                    let lock = root.join("trame.lock");
                    ensure!(
                        !lock.is_symlink() && lock.is_file(),
                        "expected regular trame.lock"
                    );
                    let hash = digest(fs::read(&lock)?);
                    let (dep, checksum) = crate::packages::resolve(root, unit)?;
                    let key = dep.strip_prefix(root)?.to_owned();
                    self.visit(root, &dep, None)?;
                    ensure!(
                        self.files[&key] == checksum,
                        "package changed during resolution"
                    );
                    self.files.insert("trame.lock".into(), hash);
                    deps.push(key);
                    continue;
                }
                let dep = Path::new(&name);
                ensure!(
                    dep.is_relative() && dep.extension().is_some_and(|s| s == "trame"),
                    "bad import {name}"
                );
                let dependency = file.parent().unwrap().join(dep);
                self.visit(root, &dependency, None)?;
                deps.push(dependency.canonicalize()?.strip_prefix(root)?.to_owned());
            } else {
                lines.push_str(line);
            }
        }
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n')
        }
        if self.visiting.len() == 1 {
            self.entry_start = self.text.len();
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

fn import(line: &str) -> Option<&str> {
    line.trim().strip_prefix("use ")
}

// Keep the original entry for writing. The resolved prefix belongs to its
// dependencies, including the built-in modules, and is never editable.
pub(crate) struct Document {
    pub entry: String,
    pub source: String,
    start: usize,
    dependencies: Option<String>,
}
impl Document {
    pub fn plain(text: &str) -> Self {
        Self {
            entry: text.to_owned(),
            source: text.to_owned(),
            start: 0,
            dependencies: None,
        }
    }
    pub fn load(path: &Path) -> Result<Self> {
        let path = path.canonicalize()?;
        let mut bundle = Sources::load(&path)?;
        let name = Path::new(path.file_name().context("missing entry name")?);
        let entry = fs::read_to_string(&path)?;
        ensure!(
            bundle.files.remove(name) == Some(digest(&entry)),
            "entry changed during resolution"
        );
        let start = bundle.entry_start;
        let dependencies = if bundle.imports[name].is_empty() {
            None
        } else {
            // Include edges, every imported file and the actual standard library.
            Some(digest(serde_json::to_vec(&(
                &bundle,
                &bundle.text[..start],
            ))?))
        };
        Ok(Self {
            entry,
            source: bundle.text,
            start,
            dependencies,
        })
    }
    pub fn fingerprint(&self, entry: &str) -> String {
        match &self.dependencies {
            Some(key) => digest(format!("trame-entry-v1:{key}:{entry}")),
            None => digest(entry),
        }
    }
    pub fn entry_lines(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let first = self.source[..self.start].lines().count() + 1;
        (first..).zip(
            self.entry
                .lines()
                .enumerate()
                .filter_map(|(i, line)| import(line).is_none().then_some(i + 1)),
        )
    }
    // A replacement may not cross an import or touch a declaration in
    // another file. Calculate offsets in bytes, including CRLF and UTF-8.
    pub fn local_range(&self, range: Range<usize>) -> Result<Range<usize>> {
        ensure!(
            range.start >= self.start,
            "imported declaration is read-only"
        );
        let mut start = range.start - self.start;
        let mut offset = 0;
        for line in self.entry.split_inclusive('\n') {
            if offset > start {
                break;
            }
            if import(line).is_some() {
                start += line.len();
            }
            offset += line.len();
        }
        let local = start..start + range.len();
        ensure!(
            self.entry.get(local.clone()) == Some(&self.source[range]),
            "edit crosses an import"
        );
        Ok(local)
    }
    pub fn resolve_candidate(&self, entry: &str) -> Result<String> {
        ensure!(
            self.entry
                .lines()
                .filter_map(import)
                .eq(entry.lines().filter_map(import)),
            "proposal must preserve imports"
        );
        let mut expanded = self.source[..self.start].to_owned();
        expanded.extend(
            entry
                .split_inclusive('\n')
                .filter(|line| import(line).is_none()),
        );
        Ok(expanded)
    }
}
