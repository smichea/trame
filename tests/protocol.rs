use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};
const CLI: &str = env!("CARGO_BIN_EXE_trame");

fn exchange(mode: &str, requests: &[Value]) -> Vec<Value> {
    let mut child = Command::new(CLI)
        .arg(mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writer = child.stdin.take().unwrap();
    for req in requests {
        let text = req.to_string();
        if mode == "lsp" {
            write!(writer, "Content-Length: {}\r\n\r\n{text}", text.len()).unwrap();
        } else {
            writeln!(writer, "{text}").unwrap();
        }
    }
    drop(writer);
    let response = child.wait_with_output().unwrap();
    assert!(response.status.success());
    let data = String::from_utf8(response.stdout).unwrap();
    if mode != "lsp" {
        return data
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
    }
    let mut rest = data.as_str();
    let mut results = vec![];
    while !rest.is_empty() {
        let (header, message) = rest.split_once("\r\n\r\n").unwrap();
        let size = header
            .strip_prefix("Content-Length: ")
            .unwrap()
            .parse::<usize>()
            .unwrap();
        results.push(serde_json::from_str(&message[..size]).unwrap());
        rest = &message[size..];
    }
    results
}

#[test]
fn editor_serves_diagnostics_definitions_hover_and_completion() {
    let doc = json!({"uri":"file:///sample.trame","version":1,"text":"# 🧮\n  type Length = finite(0)\nfn identity(x: Length) -> _ = x"});
    let query = json!({"textDocument":doc,"position":{"line":2,"character":16}});
    let answers = exchange(
        "lsp",
        &[
            json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":doc}}),
            json!({"jsonrpc":"2.0","id":1,"method":"textDocument/definition","params":query}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":query}),
            json!({"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":query}),
            json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":doc,"contentChanges":[{"text":"# hello\ntype T = finite(-1) # 🧮"}]}}),
            json!({"jsonrpc":"2.0","id":4,"method":"textDocument/definition","params":query}),
            json!({"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":doc}}),
            json!({"jsonrpc":"2.0","id":5,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ],
    );
    assert_eq!(answers[0]["result"]["capabilities"]["textDocumentSync"], 1);
    assert_eq!(answers[1]["params"]["diagnostics"], json!([]));
    assert_eq!(
        answers[2]["result"]["range"]["start"],
        json!({"line":1,"character":7})
    );
    assert_eq!(
        answers[3]["result"]["contents"]["value"],
        "type Length = finite(0)"
    );
    assert_eq!(answers[4]["result"][1]["label"], "identity");
    let range = &answers[5]["params"]["diagnostics"][0]["range"];
    assert_eq!(range["start"]["line"], 1);
    assert_eq!(
        range["end"]["character"],
        "type T = finite(-1) # 🧮".encode_utf16().count()
    );
    assert!(answers[6]["result"].is_null());
    assert_eq!(answers[7]["params"]["diagnostics"], json!([]));
    assert_eq!(answers[8]["id"], 5);
}

#[test]
fn resident_retains_previous_generation_on_invalid_edit() {
    let responses = exchange(
        "serve",
        &[
            json!({"id":1,"op":"update","source":include_str!("../examples/geometry.trame")}),
            json!({"id":2,"op":"update","source":"type X = finite(-1)"}),
            json!({"id":3,"op":"run","name":"retained","args":["12","3"]}),
            json!({"id":4,"op":"run","name":"target","args":[]}),
        ],
    );
    assert_eq!(responses[1]["generation"], 1);
    assert!(responses[1]["error"].is_string());
    assert_eq!(responses[2]["result"], "4");
    assert!(responses[3]["error"].is_string());
}

#[test]
fn offline_html_escapes_labels_and_omits_raw_commands() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("h.jsonl");
    let label = "</script><script>window.injected=true</script>";
    std::fs::write(&log,json!({"case":label,"median_ns":3,"reference_ns":2,"p95_ns":4,"regression":true,"command":["private-argument"]}).to_string()).unwrap();
    let html = trame::report::render("examples/geometry.trame".as_ref(), Some(&log)).unwrap();
    assert!(!html.contains(label));
    assert!(!html.contains("private-argument"));
    assert!(html.contains("\\u003c/script>"));
    assert!(html.contains("retained"));
}
