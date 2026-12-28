//! Model output is a proposal. Preview from immutable input; commit only by
//! explicit CLI action bound to the reviewed candidate and original digests.
use crate::{application::Application, digest, language::Program};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::Range,
    path::Path,
};
use syn::{spanned::Spanned, visit::Visit};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    base: String,
    action: String,
    name: String,
    code: Option<String>,
}
pub fn blocks(s: &str) -> bool {
    s.lines().any(|l| l.trim_start().starts_with("fn main(")) && s.contains('{')
}
#[derive(Default)]
struct Uses(BTreeSet<String>);
impl<'a> Visit<'a> for Uses {
    fn visit_path_segment(&mut self, segment: &'a syn::PathSegment) {
        self.0.insert(segment.ident.to_string());
        syn::visit::visit_path_segment(self, segment)
    }
}
struct Decl {
    range: Range<usize>,
    line: usize,
    uses: BTreeSet<String>,
}
fn declarations(s: &str) -> Result<BTreeMap<String, Decl>> {
    let mut map = BTreeMap::new();
    for item in syn::parse_file(s)?.items {
        let n = match &item {
            syn::Item::Fn(f) => &f.sig.ident,
            syn::Item::Struct(t) => &t.ident,
            _ => bail!("unexpected declaration"),
        }
        .to_string();
        let mut names = Uses::default();
        names.visit_item(&item);
        let span = item.span();
        let d = Decl {
            range: span.byte_range(),
            line: span.start().line,
            uses: names.0,
        };
        ensure!(map.insert(n, d).is_none(), "ambiguous name");
    }
    let known = map.keys().cloned().collect::<BTreeSet<_>>();
    for d in map.values_mut() {
        d.uses.retain(|n| known.contains(n))
    }
    Ok(map)
}
pub fn graph(s: &str, focus: Option<&str>) -> Result<Value> {
    let nodes = declarations(s)?;
    let mut impacted = BTreeSet::new();
    if let Some(q) = focus {
        ensure!(nodes.contains_key(q), "unknown name {q}");
        impacted.insert(q.to_string());
        loop {
            let len = impacted.len();
            for (n, d) in &nodes {
                if !d.uses.is_disjoint(&impacted) {
                    impacted.insert(n.clone());
                }
            }
            if len == impacted.len() {
                break;
            }
        }
    }
    let mut related = impacted.clone();
    let mut todo = related.iter().cloned().collect::<Vec<_>>();
    while let Some(n) = todo.pop() {
        for dep in &nodes[&n].uses {
            if related.insert(dep.clone()) {
                todo.push(dep.clone())
            }
        }
    }
    let rows = nodes
        .iter()
        .filter(|(name, _)| focus.is_none() || related.contains(*name))
        .map(
            |(name, d)| json!({"id":name,"uses":d.uses,"line":d.line,"source":&s[d.range.clone()]}),
        )
        .collect::<Vec<_>>();
    Ok(
        json!({"schema":1,"digest":digest(s),"declarations":rows,"impacted":impacted,"focus":focus,"verified":Application::compile(s)?.summary()}),
    )
}
pub fn preview(source: &str, request: Proposal) -> Result<Value> {
    let Proposal {
        base,
        action,
        name,
        code,
    } = request;
    ensure!(digest(source) == base, "stale base");
    let app = blocks(source);
    let mut candidate = source.to_owned();
    let mut generated = vec![];
    match action.as_str() {
        "replace" | "insert" => {
            let code = code.context("missing code")?;
            let range = if app {
                let mut one = declarations(&code)?;
                ensure!(
                    one.len() == 1 && one.remove(&name).is_some(),
                    "expected one named declaration"
                );
                declarations(source)?.remove(&name).map(|d| d.range)
            } else {
                ensure!(
                    code.lines().count() == 1 && !name.starts_with('@'),
                    "expected one declaration"
                );
                let p = Program::parse(source)?;
                p.nodes.get(&name).map(|node| {
                    let lines = source
                        .split_inclusive('\n')
                        .take(node.line - 1)
                        .map(str::len)
                        .sum::<usize>();
                    lines..lines + source[lines..].lines().next().unwrap().len()
                })
            };
            if action == "insert" {
                ensure!(range.is_none(), "name already exists");
                candidate.push_str(&format!("\n{code}\n"))
            } else {
                candidate.replace_range(range.context("unknown name")?, &code)
            }
        }
        "cases" => {
            ensure!(
                !app && code.is_none(),
                "cases requires a numeric function and no code"
            );
            let p = Program::parse(source)?;
            ensure!(!p.function(&name)?.env, "cannot probe environment");
            let (_, calls) = p.verify(false)?;
            for (n, args, result) in calls.calls().filter(|(n, _, _)| *n == name) {
                let assertion = format!("case {n}({}) = {result}", args.join(", "));
                if !source.lines().any(|v| v.trim() == assertion) && !generated.contains(&assertion)
                {
                    generated.push(assertion)
                }
            }
            ensure!(!generated.is_empty(), "no new cases");
            candidate.push_str(&format!("\n{}\n", generated.join("\n")));
        }
        _ => bail!("unknown action"),
    }
    ensure!(
        candidate != source && blocks(&candidate) == app,
        "empty or incompatible edit"
    );
    let (checks, impact) = if app {
        let g = graph(&candidate, Some(&name))?;
        (g["verified"].clone(), g["impacted"].clone())
    } else {
        let old = Program::parse(source)?;
        let (next, stats) = Program::update(&candidate, &old)?;
        ensure!(
            next.nodes.contains_key(&name),
            "replacement renamed the declaration"
        );
        let (checks, _) = next.verify(false)?;
        let (_, previous) = old.verify(false)?;
        let replay = next
            .replay(&previous)
            .context("proposal changes recorded behavior")?;
        (
            json!({"checks":checks,"replayed":replay,"checked":stats.checked}),
            json!(next.impact(&name)?),
        )
    };
    Ok(
        json!({"base":base,"digest":digest(&candidate),"candidate":candidate,"impacted":impact,"verified":checks,"generated":generated}),
    )
}
pub fn edit(path: &Path, request: &Path, approved: Option<&str>) -> Result<Value> {
    ensure!(
        !path.is_symlink() && path.is_file(),
        "expected regular source"
    );
    let guard = fs::File::open(path)?;
    guard.lock()?;
    let source = fs::read_to_string(path)?;
    ensure!(
        !source.lines().any(|l| l.trim().starts_with("use ")),
        "edit imported definitions in their own module"
    );
    let mut report = preview(&source, serde_json::from_slice(&fs::read(request)?)?)?;
    if let Some(expected) = approved {
        ensure!(report["digest"] == expected, "candidate was not approved");
        ensure!(
            !path.is_symlink() && source == fs::read_to_string(path)?,
            "source changed"
        );
        let data = report["candidate"].as_str().unwrap();
        let parent = path.canonicalize()?;
        let temp = tempfile::NamedTempFile::new_in(parent.parent().unwrap())?;
        std::io::Write::write_all(&mut temp.as_file(), data.as_bytes())?;
        temp.as_file()
            .set_permissions(guard.metadata()?.permissions())?;
        temp.as_file().sync_all()?;
        ensure!(
            source == fs::read_to_string(path)? && !path.is_symlink(),
            "source changed"
        );
        temp.persist(path)?;
        report["applied"] = json!(true);
    }
    Ok(report)
}
