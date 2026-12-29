//! Instrument only on explicit request. Run each library test in its own
//! process and keep historical line hits separate from the package graph.
use crate::output;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Serialize, Deserialize, Default)]
pub struct Coverage {
    pub(crate) version: u32,
    pub(crate) package: String,
    #[serde(default)]
    pub(crate) elapsed_ns: BTreeMap<String, u64>,
    pub(crate) tests: BTreeSet<String>,
    pub(crate) ignored: BTreeSet<String>,
    pub(crate) files: BTreeMap<PathBuf, BTreeMap<usize, BTreeSet<String>>>,
}

impl Coverage {
    pub(crate) fn ingest(&mut self, root: &Path, lcov: &str, test: &str) -> Result<()> {
        self.tests.insert(test.to_owned());
        let mut current = None;
        for line in lcov.lines() {
            if let Some(raw) = line.strip_prefix("SF:") {
                let p = Path::new(raw);
                current = if p.is_absolute() {
                    p.strip_prefix(root).ok()
                } else {
                    Some(p)
                };
            } else if line == "end_of_record" {
                current = None;
            } else if let (Some(p), Some(data)) = (current, line.strip_prefix("DA:")) {
                let mut fields = data.split(',');
                let number = fields.next().context("no line number")?.parse::<usize>()?;
                let count = fields
                    .next()
                    .context("no execution count")?
                    .parse::<u64>()?;
                let hits = self
                    .files
                    .entry(p.to_owned())
                    .or_default()
                    .entry(number)
                    .or_default();
                if count > 0 {
                    hits.insert(test.to_owned());
                }
            }
        }
        Ok(())
    }

    pub fn summary(&self) {
        eprintln!(
            "{} passed, {} ignored",
            self.tests.len(),
            self.ignored.len()
        );
        for (path, lines) in &self.files {
            let covered = lines.values().filter(|v| !v.is_empty()).count();
            eprintln!("{covered}/{} {}", lines.len(), path.display());
        }
    }

    pub fn focus(&self, file: &Path, line: usize) -> Result<()> {
        ensure!(
            self.version == 1 && line > 0 && !self.tests.is_empty(),
            "invalid report or line"
        );
        let matches = self
            .files
            .get(file)
            .and_then(|lines| lines.get(&line))
            .filter(|tests| !tests.is_empty());
        print!("cargo test --frozen -p {} --lib", self.package);
        if let Some(tests) = matches {
            print!(" -- --exact");
            for test in tests {
                print!(" {test}");
            }
        } else {
            eprintln!("No recorded hit. Run the whole library.");
        }
        println!();
        Ok(())
    }
}

fn binary(root: &Path, package: &str, work: &Path) -> Result<PathBuf> {
    let flags = std::env::var("RUSTFLAGS").unwrap_or_default();
    let build = output(
        Command::new("cargo")
            .current_dir(root)
            .args([
                "test",
                "--frozen",
                "--no-run",
                "--lib",
                "--message-format=json-render-diagnostics",
                "-p",
                package,
            ])
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env("RUSTFLAGS", format!("{flags} -C instrument-coverage"))
            .env("LLVM_PROFILE_FILE", work.join("build-%p-%m.profraw"))
            .env("CARGO_TARGET_DIR", work.join("target")),
    )?;
    Ok(test_executable(&build)?.0)
}

pub(crate) fn test_executable(build: &[u8]) -> Result<(PathBuf, PathBuf)> {
    let mut paths = Vec::new();
    for line in build.split(|&v| v == b'\n').filter(|l| !l.is_empty()) {
        let row: serde_json::Value = serde_json::from_slice(line)?;
        if row["reason"] == "compiler-artifact"
            && row["profile"]["test"] == true
            && let Some(s) = row["executable"].as_str()
        {
            let manifest = Path::new(row["manifest_path"].as_str().context("missing manifest")?);
            paths.push((
                PathBuf::from(s),
                manifest
                    .parent()
                    .context("missing source directory")?
                    .to_owned(),
            ));
        }
    }
    ensure!(
        paths.len() == 1,
        "expected one library test binary, got {}",
        paths.len()
    );
    Ok(paths.remove(0))
}

pub(crate) fn list(exe: &Path, work: &Path, ignored: bool) -> Result<BTreeSet<String>> {
    let mut cmd = Command::new(exe);
    cmd.current_dir(work)
        .args(["--list", "--format", "terse"])
        .env("LLVM_PROFILE_FILE", work.join("list.profraw"));
    if ignored {
        cmd.arg("--ignored");
    }
    let text = String::from_utf8(output(&mut cmd)?)?;
    Ok(text
        .lines()
        .filter_map(|s| s.strip_suffix(": test"))
        .map(String::from)
        .collect())
}

pub fn collect(root: &Path, package: &str) -> Result<Coverage> {
    let root = root.canonicalize()?;
    let work = tempfile::Builder::new().prefix("trame-cov-").tempdir()?;
    let work = work.path().canonicalize()?;
    let meta: serde_json::Value =
        serde_json::from_slice(&output(Command::new("cargo").current_dir(&root).args([
            "metadata",
            "--frozen",
            "--no-deps",
            "--format-version",
            "1",
        ]))?)?;
    ensure!(
        meta["workspace_root"].as_str().map(Path::new) == Some(root.as_path()),
        "use the workspace root"
    );
    let member = meta["packages"]
        .as_array()
        .context("missing packages")?
        .iter()
        .find(|p| p["name"] == package)
        .context("unknown workspace package")?;
    let member = Path::new(
        member["manifest_path"]
            .as_str()
            .context("missing manifest")?,
    )
    .parent()
    .context("invalid manifest")?;
    let exe = binary(&root, package, &work)?;
    let ignored = list(&exe, &work, true)?;
    let runnable = list(&exe, &work, false)?;
    let mut data = Coverage {
        version: 1,
        package: package.into(),
        ignored: ignored.clone(),
        ..Coverage::default()
    };
    let raw = work.join("case.profraw");
    let merged = work.join("case.profdata");
    for test in runnable.difference(&ignored) {
        let start = std::time::Instant::now();
        let run = output(
            Command::new(&exe)
                .current_dir(member)
                .args(["--exact", test, "--test-threads=1"])
                .env("LLVM_PROFILE_FILE", &raw),
        )?;
        data.elapsed_ns
            .insert(test.clone(), start.elapsed().as_nanos() as u64);
        ensure!(
            String::from_utf8_lossy(&run).contains("test result: ok. 1 passed"),
            "test did not run: {test}"
        );
        output(
            Command::new("llvm-profdata")
                .args(["merge", "-sparse"])
                .arg(&raw)
                .arg("-o")
                .arg(&merged),
        )?;
        fs::remove_file(&raw)?;
        let lcov = output(
            Command::new("llvm-cov")
                .args(["export", "-format=lcov"])
                .arg(&exe)
                .arg("-instr-profile")
                .arg(&merged),
        )?;
        data.ingest(&root, &String::from_utf8(lcov)?, test)?;
    }
    ensure!(
        !data.tests.is_empty() && !data.files.is_empty(),
        "no runnable tests or workspace coverage"
    );
    Ok(data)
}
