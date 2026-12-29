//! Combine historical LLVM line hits with a conservative Rust syntax index.
//! Never treat a syntax edge as proof of dynamic dispatch or macro expansion.
use crate::{
    coverage::{self, Coverage},
    digest,
    graph::Graph,
    output, save,
};
use anyhow::{Context, Result, bail, ensure};
use proc_macro2::{Span, TokenStream, TokenTree};
use quote::ToTokens;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use syn::{ImplItem, Item, spanned::Spanned};

mod audit;
pub use audit::audit;
mod daily;
mod resident;
mod workspace;
pub use daily::daily;
pub use daily::daily_packages;
pub use resident::serve;
type Names = BTreeSet<String>;
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Symbol {
    pub name: String,
    pub kind: String,
    pub file: PathBuf,
    pub first: usize,
    pub last: usize,
    pub interface: String,
    pub body: String,
    pub uses: Names,
}
#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct Index {
    pub package: String,
    pub symbols: BTreeMap<String, Symbol>,
    pub files: BTreeMap<PathBuf, String>,
    pub interfaces: BTreeMap<PathBuf, String>,
    pub settings: String,
    roots: BTreeSet<PathBuf>,
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub(crate) version: u8,
    pub(crate) index: Index,
    pub(crate) coverage: Coverage,
}

fn references(tokens: TokenStream, out: &mut Names) {
    let tokens: Vec<_> = tokens.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Group(g) => references(g.stream(), out),
            TokenTree::Ident(name) => {
                // A method declaration is not a call to every other method
                // with the same spelling. Keep actual calls in nested groups.
                if i > 0
                    && matches!(&tokens[i-1],TokenTree::Ident(prev) if
                    matches!(prev.to_string().as_str(),"fn"|"struct"|"enum"|"type"|"trait"|"static"|"const"|"mod"))
                {
                    continue;
                }
                if let [
                    ..,
                    TokenTree::Ident(owner),
                    TokenTree::Punct(a),
                    TokenTree::Punct(b),
                ] = &tokens[..i]
                    && a.as_char() == ':'
                    && b.as_char() == ':'
                {
                    out.insert(format!("{owner}::{name}"));
                } else {
                    out.insert(name.to_string());
                }
            }
            _ => {}
        }
    }
}

struct Extract<'a> {
    path: &'a Path,
    text: &'a str,
    items: &'a mut BTreeMap<String, Symbol>,
}
impl Extract<'_> {
    fn record(
        &mut self,
        scope: &str,
        name: &str,
        kind: &str,
        span: Span,
        signature: TokenStream,
        body: Option<Span>,
    ) -> Result<()> {
        let id = format!("{}#{scope}{name}", self.path.display());
        let mut uses = Names::new();
        let text = self
            .text
            .get(span.byte_range())
            .context("invalid source range")?;
        references(
            text.parse()
                .map_err(|_| anyhow::anyhow!("could not index {id}"))?,
            &mut uses,
        );
        if let Some(owner) = scope
            .trim_end_matches("::")
            .rsplit("::")
            .next()
            .filter(|s| !s.is_empty())
        {
            uses.insert(owner.to_owned());
        }
        let value = Symbol {
            name: name.into(),
            kind: kind.into(),
            file: self.path.into(),
            first: span.start().line,
            last: span.end().line,
            interface: digest(signature.to_string()),
            body: digest(
                self.text
                    .get(body.unwrap_or(span).byte_range())
                    .context("invalid function range")?,
            ),
            uses,
        };
        // cfg-gated variants can have the same qualified name.
        let mut key = id.clone();
        let mut i = 1;
        while self.items.contains_key(&key) {
            i += 1;
            key = format!("{id}@{i}");
        }
        self.items.insert(key, value);
        Ok(())
    }
    fn walk(&mut self, scope: &str, items: &mut [Item]) -> Result<()> {
        for item in items {
            let span = item.span();
            match item {
                Item::Fn(f) => {
                    self.record(
                        scope,
                        &f.sig.ident.to_string(),
                        "fn",
                        span,
                        f.sig.to_token_stream(),
                        Some(f.block.span()),
                    )?;
                    f.block.stmts.clear();
                }
                Item::Impl(i) => {
                    let ns = format!("{scope}{}::", i.self_ty.to_token_stream());
                    for method in &mut i.items {
                        if let ImplItem::Fn(f) = method {
                            self.record(
                                &ns,
                                &f.sig.ident.to_string(),
                                "fn",
                                f.span(),
                                f.sig.to_token_stream(),
                                Some(f.block.span()),
                            )?;
                            f.block.stmts.clear();
                        }
                    }
                }
                Item::Mod(m) => {
                    if let Some((_, children)) = &mut m.content {
                        self.walk(&format!("{scope}{}::", m.ident), children)?;
                    }
                }
                other => {
                    let (name, kind) = match other {
                        Item::Enum(t) => (&t.ident, "enum"),
                        Item::Struct(t) => (&t.ident, "struct"),
                        Item::Type(t) => (&t.ident, "type"),
                        Item::Const(t) => (&t.ident, "const"),
                        Item::Static(t) => (&t.ident, "static"),
                        Item::Trait(t) => (&t.ident, "trait"),
                        _ => continue,
                    };
                    let name = name.to_string();
                    self.record(scope, &name, kind, span, other.to_token_stream(), None)?;
                }
            }
        }
        Ok(())
    }
}

fn collect(dir: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    collect_except(dir, paths, &BTreeSet::new())
}

fn collect_except(
    dir: &Path,
    paths: &mut Vec<PathBuf>,
    excluded: &BTreeSet<PathBuf>,
) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if matches!(
            entry.file_name().to_str(),
            Some("target" | ".git" | ".trame")
        ) {
            continue;
        }
        if excluded.contains(&path) {
            continue;
        }
        let ty = entry.file_type()?;
        ensure!(!ty.is_symlink(), "unsupported symlink {}", path.display());
        if ty.is_dir() {
            collect_except(&path, paths, excluded)?;
        } else if ty.is_file() {
            paths.push(path);
        }
    }
    Ok(())
}

fn global_inputs(root: &Path, files: &mut BTreeMap<PathBuf, String>) -> Result<()> {
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        ".cargo/config",
        ".cargo/config.toml",
        "rust-toolchain.toml",
        "rust-toolchain",
    ] {
        if root.join(path).exists() {
            files.insert(path.into(), digest(fs::read(root.join(path))?));
        }
    }
    Ok(())
}

// Re-read all inputs after execution, including additions and deletions,
// without running Cargo, rustc and the Rust parser a second time.
fn unchanged(root: &Path, before: &Index) -> Result<bool> {
    Ok(read_inputs(root, before)? == before.files)
}

fn read_inputs(root: &Path, before: &Index) -> Result<BTreeMap<PathBuf, String>> {
    let mut paths = Vec::new();
    for dir in &before.roots {
        collect(&root.join(dir), &mut paths)?;
    }
    let mut files = BTreeMap::new();
    for path in paths {
        files.insert(
            path.strip_prefix(root)?.to_owned(),
            digest(fs::read(&path)?),
        );
    }
    global_inputs(root, &mut files)?;
    Ok(files)
}

pub fn index(root: &Path, package: &str) -> Result<Index> {
    refresh(root, package, None)
}

fn refresh(root: &Path, package: &str, old: Option<&Index>) -> Result<Index> {
    let (graph, rustc) = std::thread::scope(|s| -> Result<_> {
        let compiler = s.spawn(|| output(Command::new("rustc").arg("-vV").current_dir(root)));
        let graph = Graph::scan(root)?;
        Ok((
            graph,
            compiler
                .join()
                .map_err(|_| anyhow::anyhow!("could not read rustc version"))??,
        ))
    })?;
    let mut roots = BTreeSet::new();
    ensure!(
        graph.packages.contains_key(package),
        "unknown package {package}"
    );
    let mut todo = vec![package];
    let mut seen = BTreeSet::new();
    let mut files = BTreeMap::new();
    while let Some(name) = todo.pop() {
        if !seen.insert(name) {
            continue;
        }
        let member = &graph.packages[name];
        todo.extend(member.dependencies.iter().map(|s| s.as_str()));
        let mut all = Vec::new();
        roots.insert(member.directory.clone());
        let dir = root.join(&member.directory);
        collect(&dir, &mut all)?;
        for path in all {
            let relative = path.strip_prefix(root)?.to_path_buf();
            let bytes = fs::read(&path)?;
            files.insert(relative.clone(), digest(&bytes));
        }
    }
    global_inputs(root, &mut files)?;
    syntax_index(
        root,
        package,
        &graph.packages[package].directory,
        roots,
        files,
        settings(&rustc, &graph)?,
        old,
    )
}

fn syntax_index(
    root: &Path,
    package: &str,
    directory: &Path,
    roots: BTreeSet<PathBuf>,
    files: BTreeMap<PathBuf, String>,
    settings: String,
    old: Option<&Index>,
) -> Result<Index> {
    let mut interfaces = BTreeMap::new();
    let mut symbols = BTreeMap::new();
    let mut reused = BTreeSet::new();
    let src = directory.join("src");
    for relative in files.keys() {
        if relative.starts_with(&src) && relative.extension().is_some_and(|s| s == "rs") {
            if let Some(base) = old
                && base.files.get(relative) == files.get(relative)
                && let Some(signature) = base.interfaces.get(relative)
            {
                interfaces.insert(relative.clone(), signature.clone());
                reused.insert(relative.clone());
                continue;
            }
            let path = root.join(relative);
            let bytes = fs::read(&path)?;
            ensure!(
                digest(&bytes) == files[relative],
                "input changed during indexing"
            );
            let text = std::str::from_utf8(&bytes)?;
            let mut file =
                syn::parse_file(text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
            Extract {
                path: relative,
                text,
                items: &mut symbols,
            }
            .walk("", &mut file.items)?;
            interfaces.insert(relative.clone(), digest(file.to_token_stream().to_string()));
        }
    }
    if let Some(base) = old {
        for (id, s) in &base.symbols {
            if reused.contains(&s.file) {
                symbols.insert(id.clone(), s.clone());
            }
        }
    }
    resolve(&mut symbols, &reused);
    Ok(Index {
        package: package.into(),
        symbols,
        files,
        interfaces,
        settings,
        roots,
    })
}

// Reuse the server's previously validated Cargo graph for isolated body edits.
// Changes to manifests, paths, interface tokens or other packages go through metadata.
fn bodies(root: &Path, base: &Index) -> Result<Option<Index>> {
    let files = read_inputs(root, base)?;
    if files.keys().ne(base.files.keys()) {
        return Ok(None);
    }
    let mut reused = BTreeSet::new();
    let mut symbols = BTreeMap::new();
    for (file, hash) in &files {
        if base.files[file] == *hash {
            reused.insert(file.clone());
            continue;
        }
        let Some(expected) = base.interfaces.get(file) else {
            return Ok(None);
        };
        let text = fs::read_to_string(root.join(file))?;
        ensure!(digest(&text) == *hash, "input changed during indexing");
        let mut ast = syn::parse_file(&text)?;
        Extract {
            path: file,
            text: &text,
            items: &mut symbols,
        }
        .walk("", &mut ast.items)?;
        if digest(ast.to_token_stream().to_string()) != *expected {
            return Ok(None);
        }
    }
    symbols.extend(
        base.symbols
            .iter()
            .filter(|(_, s)| reused.contains(&s.file))
            .map(|(n, s)| (n.clone(), s.clone())),
    );
    if symbols.keys().ne(base.symbols.keys()) {
        return Ok(None);
    }
    resolve(&mut symbols, &reused);
    Ok(Some(Index {
        symbols,
        files,
        interfaces: base.interfaces.clone(),
        roots: base.roots.clone(),
        settings: base.settings.clone(),
        package: base.package.clone(),
    }))
}
fn resolve(symbols: &mut BTreeMap<String, Symbol>, reused: &BTreeSet<PathBuf>) {
    let mut names: BTreeMap<String, Names> = BTreeMap::new();
    for (id, s) in symbols.iter() {
        names.entry(s.name.clone()).or_default().insert(id.clone());
        if let Some((_, path)) = id.rsplit_once('#')
            && let Some((prefix, _)) = path.rsplit_once("::")
            && let Some(owner) = prefix.rsplit("::").next()
        {
            names
                .entry(format!("{owner}::{}", s.name))
                .or_default()
                .insert(id.clone());
        }
    }
    for (id, s) in symbols.iter_mut() {
        if reused.contains(&s.file) {
            continue;
        }
        s.uses = s
            .uses
            .iter()
            .filter_map(|n| names.get(n).or_else(|| names.get(n.rsplit("::").next()?)))
            .flatten()
            .filter(|x| *x != id)
            .cloned()
            .collect();
    }
}
fn settings(rustc: &[u8], graph: &Graph) -> Result<String> {
    let env: Vec<_> = [
        "RUSTFLAGS",
        "CARGO_BUILD_TARGET",
        "CARGO_ENCODED_RUSTFLAGS",
        "RUSTUP_TOOLCHAIN",
        "RUSTC",
    ]
    .map(|k| std::env::var(k).ok())
    .into_iter()
    .collect();
    let settings = digest(serde_json::to_vec(&("index-v2", rustc, env, graph))?);
    Ok(settings)
}

pub fn record(root: &Path, package: &str, path: &Path) -> Result<()> {
    if path.exists() {
        ensure!(
            serde_json::from_slice::<Snapshot>(&fs::read(path)?).is_ok(),
            "refusing to overwrite an unrelated file"
        );
    }
    let before = index(root, package)?;
    let coverage = coverage::collect(root, package)?;
    ensure!(
        before == index(root, package)?,
        "workspace changed during recording"
    );
    let snapshot = Snapshot {
        version: 1,
        index: before,
        coverage,
    };
    save(path, &serde_json::to_vec_pretty(&snapshot)?)
}

#[derive(Serialize, Debug)]
pub struct Selection {
    pub package: String,
    pub changed: Names,
    pub impacted: Names,
    pub tests: Names,
    pub priority: Vec<String>,
    pub fallback: Option<String>,
    pub total: usize,
    pub selected_ns: u128,
    pub total_ns: u128,
}
fn select(old: &Snapshot, new: &Index) -> Selection {
    let base = &old.index;
    let cov = &old.coverage;
    let mut plan = Selection {
        package: new.package.clone(),
        changed: Names::new(),
        impacted: Names::new(),
        tests: Names::new(),
        priority: vec![],
        fallback: None,
        total: cov.tests.len(),
        selected_ns: 0,
        total_ns: cov.elapsed_ns.values().map(|&x| u128::from(x)).sum(),
    };
    let full = |mut p: Selection, why: &str| {
        p.fallback = Some(why.into());
        p.tests = cov.tests.clone();
        p.selected_ns = p.total_ns;
        p.priority = cov.tests.iter().cloned().collect();
        p
    };
    if base.settings != new.settings {
        return full(plan, "toolchain, options or dependency graph changed");
    }
    if base.interfaces != new.interfaces || base.symbols.keys().ne(new.symbols.keys()) {
        return full(plan, "declaration, signature, layout or test set changed");
    }
    for file in base.files.keys().chain(new.files.keys()) {
        if base.files.get(file) == new.files.get(file) {
            continue;
        }
        if !base.interfaces.contains_key(file) {
            return full(plan, "dependency or non-library input changed");
        }
        let mut found = false;
        for (id, s) in &base.symbols {
            if s.file == *file && s.body != new.symbols[id].body {
                plan.changed.insert(id.clone());
                found = true;
            }
        }
        if !found {
            return full(plan, "change outside indexed bodies");
        }
    }
    plan.impacted = plan.changed.clone();
    loop {
        let n = plan.impacted.len();
        for (id, s) in base.symbols.iter().chain(&new.symbols) {
            if !s.uses.is_disjoint(&plan.impacted) {
                plan.impacted.insert(id.clone());
            }
        }
        if n == plan.impacted.len() {
            break;
        }
    }
    let mut scores = BTreeMap::<String, usize>::new();
    for id in &plan.impacted {
        let sym = &base.symbols[id];
        let mut hits = Names::new();
        if let Some(lines) = cov.files.get(&sym.file) {
            for (_, names) in lines.range(sym.first..=sym.last) {
                hits.extend(names.iter().cloned());
            }
        }
        if hits.is_empty() && plan.changed.contains(id) {
            return full(plan, "no coverage for a changed body");
        }
        if plan.changed.contains(id) {
            for name in &hits {
                *scores.entry(name.clone()).or_default() += 1;
            }
        }
        plan.tests.extend(hits);
    }
    plan.selected_ns = plan
        .tests
        .iter()
        .filter_map(|n| cov.elapsed_ns.get(n))
        .map(|&x| u128::from(x))
        .sum();
    plan.priority = plan.tests.iter().cloned().collect();
    plan.priority.sort_by_key(|test| {
        (
            std::cmp::Reverse(scores.get(test).copied().unwrap_or_default()),
            cov.elapsed_ns.get(test).copied().unwrap_or_default(),
        )
    });
    plan
}

fn execute(root: &Path, package: &str, tests: Option<&Names>) -> Result<(Names, Names)> {
    if tests.is_some_and(Names::is_empty) {
        return Ok((Names::new(), Names::new()));
    }
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root).args([
        "test",
        "--frozen",
        "--lib",
        "-p",
        package,
        "--",
        "--format",
        "pretty",
        "--test-threads=1",
    ]);
    if let Some(names) = tests {
        cmd.arg("--exact").args(names);
    }
    parse_result(cmd.output()?, tests)
}

fn parse_result(result: std::process::Output, tests: Option<&Names>) -> Result<(Names, Names)> {
    let log = String::from_utf8_lossy(&result.stdout);
    let mut ran = Names::new();
    let mut failed = Names::new();
    for line in log.lines() {
        let Some((name, result)) = line
            .strip_prefix("test ")
            .and_then(|s| s.rsplit_once(" ... "))
        else {
            continue;
        };
        let name = name.strip_suffix(" - should panic").unwrap_or(name);
        if result == "ok" || result == "FAILED" {
            ran.insert(name.to_owned());
        }
        if result == "FAILED" {
            failed.insert(name.to_owned());
        }
    }
    ensure!(
        !ran.is_empty() && result.status.success() == failed.is_empty(),
        "test harness failed or returned no results\n{}\n{log}",
        String::from_utf8_lossy(&result.stderr)
    );
    if let Some(expected) = tests {
        ensure!(&ran == expected, "test names changed during execution");
    }
    Ok((ran, failed))
}

fn load(path: &Path) -> Result<Snapshot> {
    let snapshot: Snapshot = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        snapshot.version == 1
            && snapshot.coverage.version == 1
            && snapshot.index.package == snapshot.coverage.package,
        "invalid snapshot"
    );
    ensure!(
        !snapshot.coverage.tests.is_empty()
            && snapshot
                .coverage
                .files
                .values()
                .flat_map(|lines| lines.values())
                .all(|hits| hits.is_subset(&snapshot.coverage.tests)),
        "invalid coverage"
    );
    Ok(snapshot)
}

pub fn analyze(root: &Path, path: &Path, mode: &str) -> Result<()> {
    let snapshot = load(path)?;
    let current = refresh(root, &snapshot.index.package, Some(&snapshot.index))?;
    let plan = select(&snapshot, &current);
    if mode == "affected" {
        println!("{}", serde_json::to_string_pretty(&plan)?);
        return Ok(());
    }
    let selected = if plan.fallback.is_some() {
        None
    } else {
        Some(&plan.tests)
    };
    let (ran, failures) = execute(root, &plan.package, selected)?;
    let (all, full_failures) = if mode == "qualify" {
        execute(root, &plan.package, None)?
    } else {
        (ran.clone(), failures.clone())
    };
    let missed: Names = full_failures.difference(&failures).cloned().collect();
    let unstable: Names = failures.difference(&full_failures).cloned().collect();
    let report = serde_json::json!({"selection":plan,"selected_run":ran.len(),"reference_run":if mode=="qualify"{Some(all.len())}else{None},
        "failures":failures,"missed":missed,"unstable":unstable});
    println!("{}", serde_json::to_string_pretty(&report)?);
    ensure!(
        unchanged(root, &current)?,
        "sources changed during test execution"
    );
    if mode == "qualify" && plan.fallback.is_none() && all != snapshot.coverage.tests {
        bail!("active test set changed, record again");
    }
    ensure!(
        missed.is_empty() && failures.is_empty(),
        "regression, missed failure or unstable test"
    );
    Ok(())
}
