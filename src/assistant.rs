//! Local read-only MCP tools. The source path is fixed at startup. No
//! external commands, ambient environment access, file writes or network.
use crate::{
    digest,
    language::{Item, Program},
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    path::Path,
};

pub fn context(source: &str, query: Option<&str>) -> Result<Value> {
    if crate::proposal::blocks(source) {
        return crate::proposal::graph(source, query);
    }
    let program = Program::parse(source)?;
    let mut relevant: std::collections::BTreeSet<String> = program.nodes.keys().cloned().collect();
    let mut impacted = None;
    if let Some(name) = query {
        let affected = program.impact(name)?;
        relevant = affected.clone();
        impacted = Some(affected);
        for id in program.order.iter().rev() {
            if relevant.contains(id) {
                relevant.extend(program.nodes[id].uses.iter().cloned());
            }
        }
    }
    let rows = program
        .order
        .iter()
        .filter(|id| relevant.contains(*id))
        .map(|id| {
            let node = &program.nodes[id];
            json!({"id":id,"line":node.line,"source":node.source,"uses":node.uses,
            "effect":match &node.item{Item::Function(f) if f.env=>"env",_=>"pure"}})
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"schema":1,"digest":digest(source),"focus":query,"impacted":impacted,"declarations":rows,
        "error":program.check_cases().err().map(|e|format!("{e:#}"))}),
    )
}

fn tools() -> Value {
    json!([
        {"name":"trame_context","description":"Read declarations, dependencies, tests and impact for the configured module.",
         "inputSchema":{"type":"object","properties":{"name":{"type":"string"}},"additionalProperties":false}},
        {"name":"trame_verify","description":"Run deterministic contracts and boundary cases with no environment access.",
         "inputSchema":{"type":"object","properties":{},"additionalProperties":false}},
        {"name":"trame_propose","description":"Draft one insert or replacement, or generate regression cases. Use the context digest as base. Return the checked candidate without writing.",
         "inputSchema":{"type":"object","properties":{"name":{"type":"string"},"base":{"type":"string"},"action":{"enum":["insert","replace","cases"],"type":"string"},"code":{"type":"string"}},"required":["name","base","action"],"additionalProperties":false}},
        {"name":"trame_run","description":"Evaluate a pure numerical function.",
         "inputSchema":{"type":"object","properties":{"name":{"type":"string"},"args":{"type":"array","items":{"type":"string"}}},"required":["name","args"],"additionalProperties":false}}
    ])
}

fn call(source: &str, params: &Value) -> Result<Value> {
    let empty = json!({});
    let args = params
        .get("arguments")
        .unwrap_or(&empty)
        .as_object()
        .context("expected arguments object")?;
    let name = args
        .get("name")
        .map(|v| v.as_str().context("expected a function name"))
        .transpose()?;
    match params["name"].as_str() {
        Some("trame_context") if args.keys().all(|k| k == "name") => context(source, name),
        Some("trame_propose") => {
            crate::proposal::preview(source, serde_json::from_value(Value::Object(args.clone()))?)
        }
        Some("trame_verify") if args.is_empty() && crate::proposal::blocks(source) => {
            Ok(crate::application::Application::compile(source)?.summary())
        }
        Some("trame_verify") if args.is_empty() => Ok(Program::parse(source)?.verify(false)?.0),
        Some("trame_run") if args.len() == 2 => {
            let values: Vec<String> =
                serde_json::from_value(args.get("args").context("missing args")?.clone())?;
            Ok(
                json!({"result":Program::parse(source)?.run(name.context("missing name")?,&values,false)?}),
            )
        }
        _ => bail!("unknown tool or invalid arguments"),
    }
}

pub fn mcp(path: &Path) -> Result<()> {
    let source = crate::sources::read(path)?;
    let mut out = io::stdout().lock();
    let mut ready = false;
    for line in io::stdin().lock().lines() {
        let req = serde_json::from_str::<Value>(&line?).unwrap_or_default();
        let method = req["method"].as_str();
        if req.get("id").is_none() && method.is_some() {
            continue;
        }
        let id = &req["id"];
        let mut reply = json!({"jsonrpc":"2.0","id":id});
        match method {
            Some("initialize") => {
                ready = true;
                reply["result"] = json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{"listChanged":false}},
                    "serverInfo":{"name":"trame","version":env!("CARGO_PKG_VERSION")}});
            }
            Some("ping") => reply["result"] = json!({}),
            Some("tools/list") if ready => reply["result"] = json!({"tools":tools()}),
            Some("tools/call") if ready => {
                reply["result"] = match call(&source, &req["params"]) {
                    Ok(result) => {
                        json!({"content":[{"type":"text","text":result.to_string()}],"structuredContent":result,"isError":false})
                    }
                    Err(e) => {
                        json!({"content":[{"type":"text","text":format!("{e:#}")}],"isError":true})
                    }
                };
            }
            None => reply["error"] = json!({"code":-32700,"message":"invalid request"}),
            _ => {
                reply["error"] =
                    json!({"code":-32601,"message":"unknown method or uninitialized server"})
            }
        }
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}
