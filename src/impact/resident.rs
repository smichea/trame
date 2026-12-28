//! Keep a private harness for a single frozen workspace generation. Commands
//! that alter the inputs invalidate it. Never cache a pass or a failure.
use super::*;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

pub(super) struct Harness {
    _work: tempfile::TempDir,
    pub(super) exe: PathBuf,
    pub(super) cwd: PathBuf,
    pub(super) active: Names,
}
impl Harness {
    pub(super) fn compile(root: &Path, package: &str) -> Result<Self> {
        Self::profile(root, package, false)
    }
    fn profile(root: &Path, package: &str, local: bool) -> Result<Self> {
        let mut cargo = Command::new("cargo");
        cargo.current_dir(root);
        if local {
            // Keep the normal Cargo target and its complete reference executable warm.
            // Only this library gets cheaper codegen. Do not disable overflow checks.
            ensure!(
                package
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')),
                "bad package name"
            );
            for option in ["opt-level=0", "debug=0", "incremental=true"] {
                cargo
                    .arg("--config")
                    .arg(format!("profile.test.package.{package}.{option}"));
            }
            cargo.env(
                "CARGO_TARGET_DIR",
                root.canonicalize()?.join("target/trame/local"),
            );
        }
        let build = output(cargo.args([
            "test",
            "--frozen",
            "--lib",
            "-p",
            package,
            "--no-run",
            "--message-format=json-render-diagnostics",
        ]))?;
        let (original, cwd) = coverage::test_executable(&build)?;
        let work = tempfile::tempdir()?;
        let exe = work.path().join("suite");
        fs::copy(original, &exe)?;
        let listed = coverage::list(&exe, work.path(), false)?;
        let ignored = coverage::list(&exe, work.path(), true)?;
        let active: Names = listed.difference(&ignored).cloned().collect();
        ensure!(!active.is_empty(), "no active tests");
        Ok(Self {
            _work: work,
            exe,
            cwd,
            active,
        })
    }
    pub(super) fn run(&self, names: &Names) -> Result<Names> {
        if names.is_empty() {
            return Ok(Names::new());
        }
        let mut cmd = Command::new(&self.exe);
        cmd.current_dir(&self.cwd)
            .args(["--format", "pretty", "--test-threads=1"]);
        if names != &self.active {
            cmd.arg("--exact").args(names);
        }
        Ok(parse_result(cmd.output()?, Some(names))?.1)
    }
}

struct Generation {
    fast: bool,
    local: bool,
    index: Index,
    harness: Harness,
    plan: Selection,
    failed: Names,
}
struct Server<'a> {
    root: &'a Path,
    snapshot: Snapshot,
    generation: Option<Generation>,
    counter: usize,
}
impl Server<'_> {
    fn handle(&mut self, req: &Value) -> Result<Value> {
        let mode = req["op"].as_str().context("missing op")?;
        ensure!(
            matches!(
                mode,
                "quick" | "full" | "qualify" | "smart" | "reload" | "local" | "certify"
            ),
            "unknown test operation"
        );
        let start = std::time::Instant::now();
        let local = matches!(mode, "local" | "certify");
        let reuse = mode != "reload"
            && match &self.generation {
                Some(g) => g.local == local && unchanged(self.root, &g.index)?,
                None => false,
            };
        if !reuse {
            let base = &self.snapshot.index;
            let known = local
                && self
                    .generation
                    .as_ref()
                    .is_some_and(|g| g.index.settings == base.settings);
            let failed = self.generation.take().map(|g| g.failed).unwrap_or_default();
            let index = match if known {
                bodies(self.root, base)?
            } else {
                None
            } {
                Some(index) => index,
                None => refresh(self.root, &base.package, Some(base))?,
            };
            let mut plan = select(&self.snapshot, &index);
            let use_local = local
                && plan.fallback.is_none()
                && !plan.tests.is_empty()
                && plan.selected_ns * 4 < plan.total_ns * 3;
            let mut harness = Harness::profile(self.root, &plan.package, use_local)?;
            let mut fast = use_local;
            if fast && harness.active != self.snapshot.coverage.tests {
                plan.fallback = Some("test set differs with local profile".into());
                harness = Harness::compile(self.root, &plan.package)?;
                fast = false;
            }
            ensure!(
                unchanged(self.root, &index)?,
                "inputs changed while compiling tests"
            );
            if harness.active != self.snapshot.coverage.tests {
                plan.fallback = Some("active tests changed, record again".into());
            }
            if plan.fallback.is_some() {
                plan.tests = harness.active.clone();
                plan.priority = plan.tests.iter().cloned().collect();
            }
            self.counter += 1;
            self.generation = Some(Generation {
                fast,
                local,
                index,
                harness,
                plan,
                failed,
            });
        }
        let g = self.generation.as_mut().unwrap();
        let mut names = g.plan.tests.clone();
        names.extend(g.failed.intersection(&g.harness.active).cloned());
        // Small expected savings do not justify filtering or its risk.
        if mode == "full"
            || mode == "reload"
            || (local && !g.fast)
            || (mode == "smart"
                && (names.is_empty() || g.plan.selected_ns * 4 >= g.plan.total_ns * 3))
        {
            names = g.harness.active.clone();
        }
        let failures = g.harness.run(&names)?;
        let reference = if matches!(mode, "qualify" | "certify") {
            let (all, failed) = execute(self.root, &g.index.package, None)?;
            ensure!(
                all == g.harness.active,
                "harnesses disagree on active tests"
            );
            Some(failed)
        } else {
            None
        };
        ensure!(
            unchanged(self.root, &g.index)?,
            "inputs changed during test run"
        );
        let missed: Names = reference
            .as_ref()
            .map(|r| r.difference(&failures).cloned().collect())
            .unwrap_or_default();
        let unstable: Names = reference
            .as_ref()
            .map(|r| failures.difference(r).cloned().collect())
            .unwrap_or_default();
        g.failed = failures.union(&missed).cloned().collect();
        let mut priority: Vec<_> = g
            .plan
            .priority
            .iter()
            .filter(|n| names.contains(*n))
            .cloned()
            .collect();
        priority.extend(names.iter().filter(|n| !g.plan.tests.contains(*n)).cloned());
        priority.sort_by_key(|n| !g.failed.contains(n));
        Ok(
            json!({"profile":if g.fast{"local"}else{"test"},"ok":g.failed.is_empty(),"generation":self.counter,"reused":reuse,
            "elapsed_ns":start.elapsed().as_nanos(),"selected_run":names.len(),"total":g.harness.active.len(),
            "reference_run":reference.map(|_|g.harness.active.len()),"failures":failures,"missed":missed,
            "unstable":unstable,"priority":priority,"fallback":g.plan.fallback,"changed":g.plan.changed}),
        )
    }
}

pub fn serve(root: &Path, path: &Path) -> Result<()> {
    let mut server = Server {
        root,
        snapshot: load(path)?,
        generation: None,
        counter: 0,
    };
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let request = serde_json::from_str::<Value>(&line);
        let id = request.as_ref().ok().map(|r| &r["id"]);
        let answer = match &request {
            Ok(req) => server.handle(req),
            Err(err) => Err(anyhow::anyhow!("{err}")),
        };
        let mut row = answer.unwrap_or_else(|e| json!({"ok":false,"error":format!("{e:#}")}));
        row["id"] = json!(id);
        writeln!(out, "{row}")?;
        out.flush()?;
    }
    Ok(())
}

pub(super) fn once(root: &Path, snapshot: Snapshot, mode: &str) -> Result<Value> {
    Server {
        root,
        snapshot,
        generation: None,
        counter: 0,
    }
    .handle(&json!({"op":mode}))
}
