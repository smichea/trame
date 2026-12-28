//! Test instrumentation in an isolated copy of a dependency-free package.
//! Probe only ordinary boolean if expressions. Never edit the user's files.
use super::{resident::Harness, *};
use serde_json::{Value, json};
use std::ops::Range;
use syn::{
    Expr,
    visit::{self, Visit},
};

#[derive(Default)]
struct Sites {
    probes: Vec<(Range<usize>, usize, bool)>,
    edits: Vec<(Range<usize>, usize, &'static str)>,
}
fn conditional_let(e: &Expr) -> bool {
    match e {
        Expr::Let(_) => true,
        Expr::Binary(x) => conditional_let(&x.left) || conditional_let(&x.right),
        Expr::Paren(x) => conditional_let(&x.expr),
        _ => false,
    }
}
impl Sites {
    fn condition(&mut self, expr: &Expr, branch: bool) {
        let s = expr.span();
        self.probes.push((s.byte_range(), s.start().line, branch));
        match expr {
            Expr::Paren(p) => self.operands(&p.expr),
            _ => self.operands(expr),
        }
    }
    fn operands(&mut self, expr: &Expr) {
        use syn::BinOp::*;
        if let Expr::Binary(b) = expr {
            let replacement = match b.op {
                And(_) | Or(_) => {
                    self.condition(&b.left, false);
                    self.condition(&b.right, false);
                    return;
                }
                Eq(_) => "!=",
                Ne(_) => "==",
                Lt(_) => "<=",
                Le(_) => "<",
                Gt(_) => ">=",
                Ge(_) => ">",
                _ => return,
            };
            let s = b.op.span();
            self.edits
                .push((s.byte_range(), s.start().line, replacement));
        }
    }
}
impl<'a> Visit<'a> for Sites {
    fn visit_expr_if(&mut self, node: &'a syn::ExprIf) {
        if !conditional_let(&node.cond) {
            self.condition(&node.cond, true);
        }
        visit::visit_expr_if(self, node);
    }
    fn visit_item_fn(&mut self, f: &'a syn::ItemFn) {
        if f.sig.constness.is_none() && !f.attrs.iter().any(|a| a.path().is_ident("test")) {
            visit::visit_item_fn(self, f);
        }
    }
    fn visit_impl_item_fn(&mut self, f: &'a syn::ImplItemFn) {
        if f.sig.constness.is_none() {
            visit::visit_impl_item_fn(self, f);
        }
    }
    fn visit_item_mod(&mut self, m: &'a syn::ItemMod) {
        if m.ident != "tests" {
            visit::visit_item_mod(self, m);
        }
    }
    fn visit_item_const(&mut self, _: &'a syn::ItemConst) {}
    fn visit_expr_const(&mut self, _: &'a syn::ExprConst) {}
}

const PROBE: &str = r#"
#[cfg(test)]
fn __trame_outcome(i:usize,v:bool)->bool{
    use std::sync::atomic::{AtomicBool, Ordering};
    static SEEN: [AtomicBool; __SIZE__] = [const {AtomicBool::new(false)};__SIZE__];
    let id=i*2+usize::from(v);
    if !SEEN[id].swap(true,Ordering::Relaxed){eprintln!("TRAME_DECISION {id}");}
    v
}
"#;

pub fn audit(root: &Path, package: &str, limit: usize) -> Result<Value> {
    ensure!(limit <= 512, "limit is 512 mutations per invocation");
    let graph = Graph::scan(root)?;
    let dir = &graph
        .packages
        .get(package)
        .context("unknown package")?
        .directory;
    let src = root.join(dir);
    ensure!(
        src.join("src/lib.rs").is_file() && !src.join("build.rs").exists(),
        "expected a library without build.rs"
    );
    let metadata: Value =
        serde_json::from_slice(&output(Command::new("cargo").current_dir(root).args([
            "metadata",
            "--frozen",
            "--no-deps",
            "--format-version",
            "1",
        ]))?)?;
    let info = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == package)
        .context("unknown member")?;
    ensure!(
        info["dependencies"] == json!([]) && info["features"] == json!({}),
        "audit requires a library without dependencies or features"
    );
    let work = tempfile::tempdir()?;
    let copy = work.path();
    let mut paths = Vec::new();
    collect(&src, &mut paths)?;
    let mut originals = BTreeMap::new();
    for file in paths {
        let rel = file.strip_prefix(&src)?;
        if rel == Path::new("Cargo.toml")
            || rel == Path::new("Cargo.lock")
            || rel.starts_with(".cargo")
        {
            continue;
        }
        let dest = copy.join(rel);
        fs::create_dir_all(dest.parent().unwrap())?;
        fs::copy(&file, &dest)?;
        if rel.starts_with("src")
            && rel.extension().is_some_and(|s| s == "rs")
            && !rel
                .components()
                .any(|c| c.as_os_str() == "tests" || c.as_os_str() == "tests.rs")
        {
            originals.insert(rel.to_path_buf(), fs::read_to_string(&file)?);
        }
    }
    fs::write(
        copy.join("Cargo.toml"),
        format!(
            "[workspace]\n[package]\nname={}\nversion={}\nedition={}\n",
            info["name"], info["version"], info["edition"]
        ),
    )?;
    output(
        Command::new("cargo")
            .current_dir(copy)
            .args(["generate-lockfile", "--offline"]),
    )?;
    let original = Harness::compile(copy, package)?;
    ensure!(
        original.run(&original.active)?.is_empty(),
        "original tests fail in isolated build"
    );
    let mut sites = Vec::new();
    let mut edits = vec![];
    for (file, text) in &originals {
        let mut scan = Sites::default();
        scan.visit_file(&syn::parse_file(text).map_err(|e| anyhow::anyhow!("{e}"))?);
        let mut markers = vec![];
        for (span, line, branch) in scan.probes {
            let id = sites.len();
            sites.push(json!({"file":file,"line":line,"kind":if branch{"branch"}else{"operand"}}));
            markers.push((span.start, 1, id, format!("crate::__trame_outcome({id}, ")));
            markers.push((span.end, 0, usize::MAX - id, ")".to_string()));
        }
        markers.sort();
        let mut instrumented = text.clone();
        for (offset, _, _, token) in markers.into_iter().rev() {
            instrumented.insert_str(offset, &token);
        }
        fs::write(copy.join(file), instrumented)?;
        for (span, line, replacement) in scan.edits {
            edits.push((file, span, line, replacement));
        }
    }
    use std::io::Write;
    fs::OpenOptions::new()
        .append(true)
        .open(copy.join("src/lib.rs"))?
        .write_all(
            PROBE
                .replace("__SIZE__", &(2 * sites.len()).to_string())
                .as_bytes(),
        )?;
    let instrumented = Harness::compile(copy, package)?;
    ensure!(
        instrumented.active == original.active,
        "instrumentation changed test set"
    );
    let mut hits = vec![Names::new(); sites.len() * 2];
    let mut traces = BTreeMap::<String, Vec<usize>>::new();
    for test in &instrumented.active {
        let result = Command::new(&instrumented.exe)
            .current_dir(copy)
            .args(["--exact", test, "--nocapture"])
            .output()?;
        ensure!(result.status.success(), "instrumented test failed: {test}");
        for line in String::from_utf8_lossy(&result.stderr).lines() {
            if let Some(raw) = line.strip_prefix("TRAME_DECISION ") {
                let i = raw.parse::<usize>()?;
                hits.get_mut(i)
                    .context("invalid probe id")?
                    .insert(test.clone());
                traces.entry(test.clone()).or_default().push(i);
            }
        }
    }
    for (i, s) in sites.iter_mut().enumerate() {
        s["false"] = json!(hits[2 * i]);
        s["true"] = json!(hits[2 * i + 1]);
    }
    for (file, text) in &originals {
        fs::write(copy.join(file), text)?;
    }
    let mut mutations = vec![];
    for (file, range, line, op) in edits.iter().take(limit) {
        let old = &originals[*file];
        let mut body = old.clone();
        body.replace_range(range.clone(), op);
        fs::write(copy.join(file), body)?;
        let mut row = json!({"file":file,"line":line,"from":old[range.clone()],"to":op});
        match Harness::compile(copy, package) {
            Ok(m) if m.active == original.active => {
                let result = Command::new("timeout")
                    .current_dir(copy)
                    .arg("30s")
                    .arg(m.exe)
                    .args(["--format", "pretty", "--test-threads=1"])
                    .output()?;
                if result.status.code() == Some(124) {
                    row["state"] = json!("timeout");
                } else if let Ok((_, failed)) = parse_result(result, Some(&original.active)) {
                    row["state"] = json!(if failed.is_empty() {
                        "survived"
                    } else {
                        "killed"
                    });
                    row["failures"] = json!(failed);
                } else {
                    row["state"] = json!("invalid");
                }
            }
            _ => row["state"] = json!("invalid"),
        }
        mutations.push(row);
        fs::write(copy.join(file), old)?;
    }
    Ok(
        json!({"package":package,"tests":original.active.len(),"sites":sites,"first_hits":traces,
        "observed":hits.iter().filter(|x|!x.is_empty()).count(),"possible":hits.len(),
        "mutation_sites":edits.len(),"mutations":mutations}),
    )
}
