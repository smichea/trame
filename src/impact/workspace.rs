//! Workspace campaigns share one Cargo build. A small manifest points to
//! immutable, per-package snapshots. An interrupted recording never promotes
//! a partial baseline. The original, contract-only daily mode remains available.
use super::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};

type Files = BTreeMap<PathBuf, String>;
type Catalog = BTreeMap<String, Receipt>;

pub(super) struct Config<'a> {
    pub root: &'a Path,
    pub graph: &'a Graph,
    pub mode: &'a str,
    pub selected: &'a [String],
    pub inputs: Vec<PathBuf>,
    pub excluded: BTreeSet<PathBuf>,
    pub contracts: BTreeMap<&'a str, Value>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Receipt {
    fingerprint: String,
    snapshot: Option<String>,
    active: usize,
    ignored: usize,
    covered_lines: usize,
    executable_lines: usize,
    targets: BTreeMap<String, usize>,
}

struct Inputs {
    own: Files,
    other: String,
    fingerprint: String,
}

impl Inputs {
    fn index(&self, ctx: &Config<'_>, name: &str, old: Option<&Index>) -> Result<Index> {
        let dir = &ctx.graph.packages[name].directory;
        syntax_index(
            ctx.root,
            name,
            dir,
            BTreeSet::from([dir.clone()]),
            self.own.clone(),
            self.other.clone(),
            old,
        )
    }
}

fn inventory(ctx: &Config<'_>) -> Result<BTreeMap<String, Inputs>> {
    let root = ctx.root;
    let mut shared = Files::new();
    global_inputs(root, &mut shared)?;
    let mut extra = vec![root.join("trame.workspace")];
    for path in &ctx.inputs {
        ensure!(
            !path.is_symlink() && path.canonicalize()?.starts_with(root),
            "invalid shared input"
        );
        if path.is_dir() {
            collect(path, &mut extra)?;
        } else {
            extra.push(path.to_owned())
        }
    }
    for p in extra {
        shared.insert(p.strip_prefix(root)?.into(), digest(fs::read(&p)?));
    }
    let rustc = output(Command::new("rustc").arg("-vV").current_dir(root))?;
    let env = std::env::vars()
        .filter(|(k, _)| {
            k.starts_with("CARGO_PROFILE_")
                || k.starts_with("CARGO_FEATURE_")
                || matches!(
                    k.as_str(),
                    "TRAME_DEP_OPT" | "JOLTC_LIB_DIR" | "RUSTC_WRAPPER" | "RUSTC_WORKSPACE_WRAPPER"
                )
        })
        .collect::<BTreeMap<_, _>>();
    let common = digest(serde_json::to_vec(&(
        "daily-workspace-v1",
        settings(&rustc, ctx.graph)?,
        shared,
        env,
    ))?);
    let mut contents = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    for (name, p) in &ctx.graph.packages {
        let dir = root.join(&p.directory);
        ensure!(
            dir.canonicalize()?.starts_with(root),
            "package outside workspace"
        );
        let mut paths = Vec::new();
        collect_except(&dir, &mut paths, &ctx.excluded)?;
        let mut own = Files::new();
        for path in paths {
            own.insert(path.strip_prefix(root)?.into(), digest(fs::read(&path)?));
        }
        hashes.insert(name, digest(serde_json::to_vec(&own)?));
        contents.insert(name, own);
    }
    let mut result = BTreeMap::new();
    for (name, own) in contents {
        let mut deps = BTreeMap::new();
        let mut todo = vec![name];
        while let Some(p) = todo.pop() {
            for dep in &ctx.graph.packages[p].dependencies {
                if dep != name && deps.insert(dep, &hashes[dep]).is_none() {
                    todo.push(dep);
                }
            }
        }
        let other = digest(serde_json::to_vec(&(&common, deps))?);
        let fingerprint = digest(format!("{other}:{}", hashes[name]));
        result.insert(
            name.clone(),
            Inputs {
                own,
                other,
                fingerprint,
            },
        );
    }
    Ok(result)
}

struct Harness {
    id: String,
    dir: PathBuf,
    path: PathBuf,
    active: Names,
    ignored: Names,
    integration: bool,
}
impl Harness {
    fn key(&self, test: &str) -> String {
        format!("{}::{test}", self.id)
    }
    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.path);
        cmd.current_dir(&self.dir)
            .args(["--format", "pretty", "--test-threads=1"]);
        cmd
    }
    fn run(&self, names: &Names) -> Result<Names> {
        let names: Names = self
            .active
            .iter()
            .filter(|n| names.contains(&self.key(n)))
            .cloned()
            .collect();
        if names.is_empty() {
            return Ok(Names::new());
        }
        let mut cmd = self.command();
        if names != self.active {
            cmd.arg("--exact").args(&names);
        }
        let failures = parse_result(cmd.output()?, Some(&names))?.1;
        Ok(failures.iter().map(|n| self.key(n)).collect())
    }
}

fn cargo(root: &Path) -> Result<Command> {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root).args(["test", "--frozen"]);
    if let Ok(opt) = std::env::var("TRAME_DEP_OPT") {
        ensure!(
            matches!(opt.as_str(), "0" | "1" | "2" | "3"),
            "invalid TRAME_DEP_OPT"
        );
        cmd.arg("--config")
            .arg(format!(r#"profile.test.package."*".opt-level={opt}"#));
    }
    Ok(cmd)
}

fn build(ctx: &Config<'_>, names: &Names, record: bool) -> Result<BTreeMap<String, Vec<Harness>>> {
    let root = ctx.root;
    let mut cmd = cargo(root)?;
    let scratch = tempfile::tempdir()?;
    if names.len() == ctx.graph.packages.len() {
        cmd.arg("--workspace");
    } else {
        for name in names {
            cmd.arg("-p").arg(name);
        }
    }
    if record {
        if let Some(wrapper) = std::env::var_os("TRAME_COVERAGE_WRAPPER") {
            let path = Path::new(&wrapper).canonicalize()?;
            ensure!(path.is_file(), "missing coverage wrapper");
            cmd.env("RUSTC_WORKSPACE_WRAPPER", path);
        } else {
            ensure!(
                std::env::var_os("CARGO_ENCODED_RUSTFLAGS").is_none(),
                "set TRAME_COVERAGE_WRAPPER with encoded rustflags"
            );
            cmd.env(
                "RUSTFLAGS",
                format!(
                    "{} -C instrument-coverage",
                    std::env::var("RUSTFLAGS").unwrap_or_default()
                ),
            );
        }
        cmd.env(
            "LLVM_PROFILE_FILE",
            scratch.path().join("build-%p-%m.profraw"),
        );
        let metadata: Value =
            serde_json::from_slice(&output(Command::new("cargo").current_dir(root).args([
                "metadata",
                "--frozen",
                "--no-deps",
                "--format-version",
                "1",
            ]))?)?;
        let mut lib = false;
        let mut bin = false;
        for package in metadata["packages"]
            .as_array()
            .context("missing packages")?
        {
            if !names.contains(package["name"].as_str().context("missing package")?) {
                continue;
            }
            for t in package["targets"].as_array().context("missing targets")? {
                match t["kind"][0].as_str() {
                    Some("lib" | "rlib" | "cdylib" | "staticlib" | "dylib" | "proc-macro") => {
                        lib = true
                    }
                    Some("bin") => bin = true,
                    _ => {}
                }
            }
        }
        if lib {
            cmd.arg("--lib");
        }
        if bin {
            cmd.arg("--bins");
        }
        if !lib && !bin {
            return Ok(BTreeMap::new());
        }
    } else {
        cmd.arg("--tests");
    }
    let result = cmd
        .args(["--no-run", "--message-format=json-render-diagnostics"])
        .output()?;
    ensure!(
        result.status.success(),
        "Cargo test build failed\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut all = BTreeMap::<String, Vec<Harness>>::new();
    let by_dir = ctx
        .graph
        .packages
        .iter()
        .map(|(n, p)| (root.join(&p.directory), n))
        .collect::<BTreeMap<_, _>>();
    for line in result
        .stdout
        .split(|v| *v == b'\n')
        .filter(|l| !l.is_empty())
    {
        let r: Value = serde_json::from_slice(line)?;
        if r["reason"] != "compiler-artifact" || r["profile"]["test"] != true {
            continue;
        }
        let Some(exe) = r["executable"].as_str() else {
            continue;
        };
        let path = PathBuf::from(exe);
        let dir = Path::new(r["manifest_path"].as_str().context("missing manifest")?)
            .parent()
            .context("missing directory")?
            .to_owned();
        let name = by_dir.get(&dir).context("unknown test package")?;
        ensure!(names.contains(*name), "unexpected test target");
        let kind = r["target"]["kind"][0].as_str().context("missing kind")?;
        let target = r["target"]["name"]
            .as_str()
            .context("missing target name")?;
        let id = format!("{kind}:{target}");
        let group = all.entry((*name).clone()).or_default();
        ensure!(
            !group.iter().any(|h| h.id == id),
            "duplicate test target {id}"
        );
        let ignored = coverage::list(&path, scratch.path(), true)?;
        let listed = coverage::list(&path, scratch.path(), false)?;
        let active = listed.difference(&ignored).cloned().collect();
        group.push(Harness {
            id,
            dir,
            path,
            active,
            ignored,
            integration: kind == "test",
        });
    }
    Ok(all)
}

// Use one profile per invocation, never an old raw file left by another test.
fn measure(root: &Path, name: &str, harnesses: &[Harness]) -> Result<Coverage> {
    let work = tempfile::tempdir()?;
    let raw = work.path().join("test.profraw");
    let merged = work.path().join("test.profdata");
    let mut coverage = Coverage {
        version: 1,
        package: name.to_string(),
        ..Coverage::default()
    };
    for h in harnesses {
        coverage.ignored.extend(h.ignored.iter().map(|t| h.key(t)));
        for t in &h.active {
            let id = h.key(t);
            let start = std::time::Instant::now();
            let log = output(
                h.command()
                    .args(["--exact", t])
                    .env("LLVM_PROFILE_FILE", &raw),
            )?;
            let elapsed = start.elapsed().as_nanos() as u64;
            ensure!(
                String::from_utf8_lossy(&log).contains("test result: ok. 1 passed"),
                "expected one test {id}"
            );
            ensure!(
                raw.is_file(),
                "missing LLVM profile for {id}, check the coverage wrapper"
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
                    .args([
                        "export",
                        "-format=lcov",
                        "--skip-functions",
                        "--skip-branches",
                        "--num-threads=1",
                    ])
                    .arg(&h.path)
                    .arg("-instr-profile")
                    .arg(&merged),
            )?;
            coverage.ingest(root, &String::from_utf8(lcov)?, &id)?;
            coverage.elapsed_ns.insert(id, elapsed);
        }
    }
    ensure!(
        coverage.tests.is_empty() || !coverage.files.is_empty(),
        "no workspace coverage for {name}"
    );
    Ok(coverage)
}

fn record_member(
    ctx: &Config<'_>,
    dir: &Path,
    name: &str,
    inputs: &Inputs,
    targets: &[Harness],
) -> Result<Receipt> {
    let cv = measure(ctx.root, name, targets)?;
    let total = cv.tests.len();
    let mut receipt = Receipt {
        fingerprint: inputs.fingerprint.clone(),
        snapshot: None,
        active: total,
        ignored: cv.ignored.len(),
        covered_lines: cv
            .files
            .values()
            .flat_map(|r| r.values())
            .filter(|tests| !tests.is_empty())
            .count(),
        executable_lines: cv.files.values().map(BTreeMap::len).sum(),
        targets: targets
            .iter()
            .map(|t| (t.id.clone(), t.active.len()))
            .collect(),
    };
    if total != 0 {
        let index = inputs.index(ctx, name, None)?;
        let snapshot = Snapshot {
            version: 1,
            index,
            coverage: cv,
        };
        let data = serde_json::to_vec(&snapshot)?;
        let key = digest(&data);
        save(&dir.join(format!("{key}.json")), &data)?;
        receipt.snapshot = Some(key);
    }
    Ok(receipt)
}

fn snapshot_bytes(dir: &Path, receipt: &Receipt, name: &str) -> Result<Vec<u8>> {
    let key = receipt.snapshot.as_ref().context("missing snapshot")?;
    ensure!(
        key.len() == 64 && key.as_bytes().iter().all(u8::is_ascii_hexdigit),
        "invalid snapshot id"
    );
    let data = fs::read(dir.join(format!("{key}.json")))?;
    ensure!(
        digest(&data) == *key,
        "corrupt coverage snapshot for {name}"
    );
    Ok(data)
}

fn baseline(dir: &Path, receipt: &Receipt, name: &str) -> Result<Snapshot> {
    let snapshot: Snapshot = serde_json::from_slice(&snapshot_bytes(dir, receipt, name)?)?;
    ensure!(
        snapshot.version == 1
            && snapshot.index.package == name
            && snapshot.coverage.package == name
            && snapshot.coverage.tests.len() == receipt.active,
        "mismatched coverage for {name}"
    );
    Ok(snapshot)
}

fn record_all(
    ctx: &Config<'_>,
    dir: &Path,
    names: &Names,
    inputs: &BTreeMap<String, Inputs>,
) -> Result<Catalog> {
    let targets = build(ctx, names, true)?;
    let mut order = names.iter().collect::<Vec<_>>();
    order.sort_by_key(|name| {
        std::cmp::Reverse(
            targets
                .get(*name)
                .into_iter()
                .flatten()
                .map(|h| h.active.len())
                .sum::<usize>(),
        )
    });
    let next = AtomicUsize::new(0);
    let count = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(3)
        .min(order.len());
    let result = std::thread::scope(|scope| -> Result<Catalog> {
        let mut jobs = vec![];
        for _ in 0..count {
            jobs.push(scope.spawn(|| -> Result<Catalog> {
                let mut rows = Catalog::new();
                while let Some(&name) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let harnesses = targets.get(name).map_or(&[][..], Vec::as_slice);
                    let receipt = record_member(ctx, dir, name, &inputs[name], harnesses)
                        .with_context(|| format!("recording {name}"))?;
                    eprintln!(
                        "{name}: {} active, {} ignored, {}/{} lines",
                        receipt.active,
                        receipt.ignored,
                        receipt.covered_lines,
                        receipt.executable_lines
                    );
                    rows.insert(name.clone(), receipt);
                }
                Ok(rows)
            }));
        }
        let mut records = Catalog::new();
        for job in jobs {
            records.extend(
                job.join()
                    .map_err(|_| anyhow::anyhow!("coverage worker failed"))??,
            );
        }
        Ok(records)
    })?;
    // A package can consist solely of integration tests, or expose a binary
    // without unit tests. Require Cargo to validate those packages as well.
    let unmeasured = result
        .iter()
        .filter(|(_, r)| r.active == 0)
        .map(|(name, _)| name)
        .collect::<Vec<_>>();
    if !unmeasured.is_empty() {
        let mut cmd = cargo(ctx.root)?;
        for name in unmeasured {
            cmd.arg("-p").arg(name);
        }
        output(cmd.args(["--", "--test-threads=4"]))?;
    }
    Ok(result)
}

fn run_all(targets: &[Harness], names: &Names) -> Result<Names> {
    let mut failures = Names::new();
    for h in targets {
        failures.extend(h.run(names)?);
    }
    Ok(failures)
}

fn test_member(
    ctx: &Config<'_>,
    dir: &Path,
    name: &str,
    input: &Inputs,
    reference: Option<&Receipt>,
    targets: &[Harness],
) -> Result<Value> {
    let mut units = Names::new();
    let mut integration = Names::new();
    for h in targets {
        let set = if h.integration {
            &mut integration
        } else {
            &mut units
        };
        set.extend(h.active.iter().map(|t| h.key(t)));
    }
    let all: Names = units.union(&integration).cloned().collect();
    let compare = matches!(ctx.mode, "certify" | "qualify");
    let mut fallback = None;
    let mut chosen = all.clone();
    let mut changed = Names::new();
    if ctx.mode != "full" {
        match reference {
            None => fallback = Some("missing reference".to_owned()),
            Some(r) if r.snapshot.is_none() => fallback = Some("no active unit tests".to_owned()),
            Some(r) => {
                let old = baseline(dir, r, name)?;
                if old.coverage.tests != units {
                    fallback = Some("active tests changed".into());
                } else if input.fingerprint != r.fingerprint {
                    let current = input.index(ctx, name, Some(&old.index))?;
                    let plan = select(&old, &current);
                    changed = plan.changed;
                    fallback = plan.fallback;
                    if fallback.is_none() && !plan.tests.is_empty() {
                        chosen = plan.tests.union(&integration).cloned().collect();
                    }
                }
            }
        }
    }
    // Integration harnesses are always included for packages under test.
    let failures = run_all(targets, &chosen)?;
    let reference_failures = if compare {
        run_all(targets, &all)?
    } else {
        failures.clone()
    };
    let missed: Names = reference_failures.difference(&failures).cloned().collect();
    let unstable: Names = failures.difference(&reference_failures).cloned().collect();
    Ok(
        json!({"ok":failures.is_empty()&&reference_failures.is_empty(),"selected_run":chosen.len(),
        "total":all.len(),"integration_run":integration.len(),"fallback":fallback,"changed":changed,
        "reference_run":compare.then_some(all.len()),"failures":failures,"missed":missed,"unstable":unstable,
        "compiled_only":all.is_empty(),"selected":chosen}),
    )
}
fn verify_inputs(ctx: &Config<'_>, before: &BTreeMap<String, Inputs>, names: &Names) -> Result<()> {
    let after = inventory(ctx)?;
    for name in names {
        ensure!(
            after[name].fingerprint == before[name].fingerprint,
            "inputs changed for {name}"
        );
    }
    Ok(())
}

pub(super) fn run(ctx: Config<'_>) -> Result<Value> {
    let names = if ctx.selected.is_empty() {
        ctx.graph.packages.keys().cloned().collect::<Names>()
    } else {
        let selected = ctx.selected.iter().cloned().collect::<Names>();
        ensure!(selected.len() == ctx.selected.len(), "duplicate package");
        for name in &selected {
            ensure!(
                ctx.graph.packages.contains_key(name),
                "unknown package {name}"
            );
        }
        selected
    };
    let dir = ctx.root.join("target/trame/workspace");
    let file = dir.join("catalog.json");
    let mut tasks = BTreeMap::<String, Value>::new();
    for name in &names {
        let mut row = ctx
            .contracts
            .get(name.as_str())
            .cloned()
            .unwrap_or_else(|| json!({}));
        row["directory"] = json!(ctx.graph.packages[name].directory);
        tasks.insert(name.clone(), row);
    }
    let mut ok = true;
    if ctx.mode != "check" {
        let inputs = inventory(&ctx)?;
        if ctx.mode == "record" {
            fs::create_dir_all(&dir)?;
        }
        let lock = if ctx.mode == "record" {
            let lock = fs::File::open(&dir)?;
            lock.lock()?;
            Some(lock)
        } else {
            None
        };
        let mut catalog: Catalog = if file.try_exists()? {
            serde_json::from_slice(&fs::read(&file)?)?
        } else {
            Catalog::new()
        };
        if ctx.mode == "record" {
            let entries = record_all(&ctx, &dir, &names, &inputs)?;
            verify_inputs(&ctx, &inputs, &names)?;
            if ctx.selected.is_empty() {
                catalog.clear();
            }
            catalog.extend(entries);
            save(&file, &serde_json::to_vec_pretty(&catalog)?)?;
        }
        drop(lock);
        let mut pending = Names::new();
        for name in &names {
            let row = tasks.get_mut(name).unwrap();
            let receipt = catalog.get(name);
            let unchanged = receipt.is_some_and(|r| r.fingerprint == inputs[name].fingerprint);
            if let Some(record) = receipt {
                if record.active > 0
                    && unchanged
                    && matches!(ctx.mode, "status" | "quick" | "local")
                {
                    snapshot_bytes(&dir, record, name)?;
                }
                row["coverage"] = json!(record);
            }
            row["strategy"] = json!(match receipt {
                Some(r) if r.active > 0 => "per-test",
                Some(_) => "cargo",
                None => "unrecorded",
            });
            match ctx.mode {
                "record" => row["tests"] = json!({"ok":true,"recorded":true}),
                "status" => row["unchanged"] = json!(unchanged),
                "quick" | "local" if unchanged => {
                    row["tests"] = json!({"ok":true,"selected_run":0,"unchanged":true})
                }
                _ => {
                    pending.insert(name.clone());
                }
            }
        }
        if !pending.is_empty() {
            let targets = build(&ctx, &pending, false)?;
            for name in &pending {
                let tests = test_member(
                    &ctx,
                    &dir,
                    name,
                    &inputs[name],
                    catalog.get(name),
                    targets.get(name).map_or(&[][..], Vec::as_slice),
                )?;
                ok &= tests["ok"] == true;
                tasks.get_mut(name).unwrap()["tests"] = tests;
            }
            verify_inputs(&ctx, &inputs, &names)?;
        }
    }
    Ok(
        json!({"ok":ok,"mode":ctx.mode,"workspace":ctx.graph.packages.len(),"count":names.len(),"packages":tasks}),
    )
}
