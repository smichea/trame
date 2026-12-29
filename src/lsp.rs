//! Single-file LSP server with full-text synchronization and UTF-16 offsets.
use crate::language::{Item, Program};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Write},
};

#[derive(Default)]
struct Document {
    text: String,
    program: Program,
    valid: bool,
    // Source resolution prepends dependencies and removes the entry's use
    // directives. Map resolved contract rows back to open document rows.
    entry_rows: BTreeMap<usize, usize>,
    blocks: BTreeMap<String, (usize, usize, String, usize)>,
}
fn range(line: usize, start: usize, end: usize) -> Value {
    json!({"start":{"line":line,"character":start},"end":{"line":line,"character":end}})
}

impl Document {
    fn change(&mut self, source: &str, uri: &str) -> Vec<Value> {
        self.text = source.to_owned();
        self.valid = false;
        self.blocks.clear();
        let resolved = if source.lines().any(|l| l.trim_start().starts_with("use ")) {
            uri.strip_prefix("file://")
                .context("save file before resolving imports")
                .and_then(|path| {
                    crate::sources::Sources::unsaved(
                        std::path::Path::new(&path.replace("%20", " ")),
                        source,
                    )
                })
        } else {
            Ok(source.to_string())
        };
        if let Ok(ref text) = resolved
            && crate::proposal::blocks(text)
        {
            if let Err(e) = crate::application::Application::compile(text) {
                return vec![
                    json!({"severity":1,"source":"trame","message":format!("{e:#}"),"range":range(0,0,1)}),
                ];
            }
            for (line, row) in source.lines().enumerate() {
                if let Some((kind, rest)) = row.trim().split_once(char::is_whitespace)
                    && matches!(kind, "fn" | "struct")
                {
                    let name = rest
                        .trim()
                        .split(|c: char| !c.is_alphanumeric() && c != '_')
                        .next()
                        .unwrap_or("");
                    if !name.is_empty() {
                        let start = row[..row.len() - rest.trim_start().len()]
                            .encode_utf16()
                            .count();
                        self.blocks.insert(
                            name.to_string(),
                            (
                                line,
                                start,
                                row.to_string(),
                                if kind == "fn" { 12 } else { 23 },
                            ),
                        );
                    }
                }
            }
            self.valid = true;
            return vec![];
        }
        self.entry_rows.clear();
        if let Ok(ref text) = resolved {
            let rows = source
                .lines()
                .enumerate()
                .filter_map(|(i, line)| (!line.trim().starts_with("use ")).then_some(i))
                .collect::<Vec<_>>();
            let first = text.lines().count().saturating_sub(rows.len());
            self.entry_rows.extend((first..).zip(rows));
        }
        match resolved
            .and_then(|text| Program::update(&text, &self.program))
            .and_then(|(p, stats)| {
                p.check_cases()?;
                Ok((p, stats))
            }) {
            Ok((next, _)) => {
                self.program = next;
                self.valid = true;
                vec![]
            }
            Err(error) => {
                let line = error
                    .to_string()
                    .strip_prefix("line ")
                    .and_then(|s| s.split_once(':'))
                    .and_then(|(n, _)| n.parse::<usize>().ok())
                    .unwrap_or(1)
                    .saturating_sub(1);
                let line = self.entry_rows.get(&line).copied().unwrap_or_default();
                let width = source
                    .lines()
                    .nth(line)
                    .unwrap_or_default()
                    .encode_utf16()
                    .count();
                vec![
                    json!({"severity":1,"source":"trame","message":format!("{error:#}"),"range":range(line,0,width)}),
                ]
            }
        }
    }

    fn lookup(&self, position: &Value) -> Option<&str> {
        let row = self.text.lines().nth(position["line"].as_u64()? as usize)?;
        let offset = position["character"].as_u64()? as usize;
        let mut start = None;
        let mut cols = 0;
        for (byte, c) in row.char_indices().chain([(row.len(), ' ')]) {
            if c.is_ascii_alphanumeric() || c == '_' {
                if start.is_none() {
                    start = Some((byte, cols));
                }
            } else if let Some((begin, col)) = start.take()
                && (col..=cols).contains(&offset)
            {
                return Some(&row[begin..byte]);
            }
            if c == '#' {
                break;
            }
            cols += c.len_utf16();
        }
        None
    }
    fn definition(&self, name: &str) -> Option<Value> {
        let row = *self.entry_rows.get(&(self.program.nodes[name].line - 1))?;
        let line = self.text.lines().nth(row).unwrap_or_default();
        let start = line
            .trim_start()
            .find(char::is_whitespace)
            .map(|p| {
                let rest = line.trim_start()[p..].trim_start();
                line[..line.len() - rest.len()].encode_utf16().count()
            })
            .unwrap_or(0);
        Some(range(row, start, start + name.encode_utf16().count()))
    }
    fn query(&self, method: &str, uri: &str, params: &Value) -> Value {
        if !self.valid {
            return Value::Null;
        }
        if !self.blocks.is_empty() {
            let mut list = vec![];
            for (name, (line, col, signature, kind)) in &self.blocks {
                let pos = range(*line, *col, *col + name.encode_utf16().count());
                match method {
                    "textDocument/completion" => {
                        list.push(json!({"label":name,"detail":signature}))
                    }
                    "textDocument/documentSymbol" => {
                        list.push(json!({"name":name,"kind":kind,"range":pos,"selectionRange":pos}))
                    }
                    _ if self.lookup(&params["position"]) == Some(name.as_str()) => {
                        return if method == "textDocument/definition" {
                            json!({"uri":uri,"range":pos})
                        } else {
                            json!({"contents":{"kind":"plaintext","value":signature}})
                        };
                    }
                    _ => {}
                }
            }
            return if method == "textDocument/completion" || method == "textDocument/documentSymbol"
            {
                Value::Array(list)
            } else {
                Value::Null
            };
        }
        if method == "textDocument/documentSymbol" || method == "textDocument/completion" {
            let mut list = vec![];
            for name in &self.program.order {
                let node = &self.program.nodes[name];
                let kind = match &node.item {
                    Item::Type(_) => 16,
                    Item::Function(_) => 12,
                    Item::Constant { .. } => 14,
                    Item::Struct(_) => 23,
                    Item::Enum(_) => 10,
                    _ => continue,
                };
                if method == "textDocument/completion" {
                    list.push(json!({"label":name,"detail":node.source}));
                } else if let Some(span) = self.definition(name) {
                    list.push(json!({"name":name,"kind":kind,"range":span,"selectionRange":span}));
                }
            }
            return Value::Array(list);
        }
        let Some(name) = self.lookup(&params["position"]) else {
            return Value::Null;
        };
        let Some(node) = self.program.nodes.get(name) else {
            return Value::Null;
        };
        match method {
            "textDocument/hover" => json!({"contents":{"kind":"plaintext","value":node.source}}),
            "textDocument/definition" => self
                .definition(name)
                .map_or(Value::Null, |span| json!({"uri":uri,"range":span})),
            _ => Value::Null,
        }
    }
}

fn frame(reader: &mut impl BufRead) -> Result<Option<Value>> {
    let mut length = None;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            ensure!(length.is_none(), "incomplete LSP header");
            return Ok(None);
        }
        if header.trim().is_empty() {
            break;
        }
        let (key, value) = header.split_once(':').context("invalid LSP header")?;
        if key.eq_ignore_ascii_case("Content-Length") {
            length = Some(value.trim().parse::<usize>()?);
        }
    }
    let size = length.context("missing Content-Length")?;
    ensure!(size <= 16 * 1024 * 1024, "frame too large");
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}
fn send(writer: &mut impl Write, data: Value) -> Result<()> {
    let data = serde_json::to_string(&data)?;
    write!(writer, "Content-Length: {}\r\n\r\n{data}", data.len())?;
    writer.flush()?;
    Ok(())
}

pub fn serve() -> Result<()> {
    let mut reader = io::stdin().lock();
    let mut writer = io::stdout().lock();
    let mut docs = BTreeMap::<String, Document>::new();
    let mut shutdown = false;
    while let Some(request) = frame(&mut reader)? {
        let params = &request["params"];
        let doc = &params["textDocument"];
        let uri = doc["uri"].as_str().unwrap_or_default();
        let id = &request["id"];
        let method = request["method"].as_str().unwrap_or_default();
        let result = match method {
            "exit" => {
                if shutdown {
                    break;
                } else {
                    bail!("exit before shutdown")
                }
            }
            "initialize" => json!({"capabilities":{"textDocumentSync":1,"hoverProvider":true,
                "positionEncoding":"utf-16","definitionProvider":true,"documentSymbolProvider":true,"completionProvider":{}},
                "serverInfo":{"name":"trame","version":env!("CARGO_PKG_VERSION")}}),
            "shutdown" => {
                shutdown = true;
                Value::Null
            }
            "textDocument/didOpen" | "textDocument/didChange" | "textDocument/didClose" => {
                let diagnostics = if method == "textDocument/didClose" {
                    docs.remove(uri);
                    vec![]
                } else {
                    let text = if method == "textDocument/didOpen" {
                        &doc["text"]
                    } else {
                        &params["contentChanges"][0]["text"]
                    };
                    let Some(source) = text.as_str() else {
                        continue;
                    };
                    docs.entry(uri.to_owned()).or_default().change(source, uri)
                };
                let mut params = json!({"uri":uri,"diagnostics":diagnostics});
                if let Some(version) = doc.get("version") {
                    params["version"] = version.clone();
                }
                send(
                    &mut writer,
                    json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":params}),
                )?;
                continue;
            }
            "textDocument/hover"
            | "textDocument/definition"
            | "textDocument/documentSymbol"
            | "textDocument/completion" => docs
                .get(uri)
                .map_or(Value::Null, |d| d.query(method, uri, params)),
            _ => {
                if request.get("id").is_some() {
                    send(
                        &mut writer,
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}}),
                    )?;
                }
                continue;
            }
        };
        if request.get("id").is_some() {
            send(
                &mut writer,
                json!({"jsonrpc":"2.0","id":id,"result":result}),
            )?;
        }
    }
    Ok(())
}
