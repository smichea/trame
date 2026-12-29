//! Produce a portable, offline report. Only project labels and timing
//! summaries cross this boundary. Do not copy command lines into the page.
use crate::{
    graph::Graph,
    impact::{Index, Snapshot},
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};

#[derive(Deserialize)]
struct Measurement {
    case: String,
    median_ns: u64,
    p95_ns: u64,
    reference_ns: u64,
    regression: bool,
}

fn rust_items(index: &Index, snapshot: Option<&Snapshot>) -> Vec<Value> {
    index.symbols.iter().map(|(id,s)|{
        let mut tests=BTreeSet::new();
        if let Some(snap)=snapshot && let Some(lines)=snap.coverage.files.get(&s.file) && s.first<=s.last{
            for (_,names) in lines.range(s.first..=s.last){tests.extend(names);}
        }
        json!({"id":id,"name":s.name,"kind":s.kind,"location":format!("{} · {}",s.file.display(),s.first),"deps":s.uses,"tests":tests})
    }).collect()
}

fn packages(g: Graph) -> Vec<Value> {
    g.packages.into_iter().map(|(id,p)|json!({"id":id,"name":id,"kind":"Cargo","location":p.directory,"deps":p.dependencies})).collect()
}

pub fn render(path: &Path, history: Option<&Path>) -> Result<String> {
    let nodes = if path.is_dir() {
        packages(Graph::scan(path)?)
    } else if path.extension().is_some_and(|s| s == "trame") {
        let source = crate::sources::read(path)?;
        let context = crate::assistant::context(&source, None)?;
        context["declarations"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|n| {
                let id = &n["id"];
                let line = &n["line"];
                let signature = n["source"]
                    .as_str()
                    .unwrap_or_default()
                    .lines()
                    .next()
                    .unwrap_or_default();
                json!({"id":id, "name":id, "kind":signature.split_whitespace().next(),
                "location":format!("L{line} · {signature}"), "deps":n["uses"]})
            })
            .collect()
    } else {
        let data = fs::read(path)?;
        if let Ok(snapshot) = serde_json::from_slice::<Snapshot>(&data) {
            ensure!(snapshot.version == 1, "unsupported snapshot version");
            rust_items(&snapshot.index, Some(&snapshot))
        } else if let Ok(index) = serde_json::from_slice::<Index>(&data) {
            rust_items(&index, None)
        } else {
            packages(Graph::read(&data)?)
        }
    };
    ensure!(!nodes.is_empty(), "no declarations to display");
    let mut measurements = vec![];
    if let Some(history) = history {
        for line in fs::read_to_string(history)?.lines() {
            let m: Measurement = serde_json::from_str(line)?;
            ensure!(m.reference_ns > 0, "invalid reference");
            measurements.push(json!({"label":m.case,"median":m.median_ns,"p95":m.p95_ns,"baseline":m.reference_ns,"regression":m.regression}));
        }
    }
    let data = serde_json::to_string(&json!({"nodes":nodes,"times":measurements}))?
        .replace('<', "\\u003c");
    Ok(include_str!("report.html").replacen("TRAME_DATA", &data, 1))
}
