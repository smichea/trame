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

#[test]
fn mcp_routes_only_pure_tools_to_the_bound_source() {
    let mut child = Command::new(CLI)
        .args(["mcp", "examples/geometry.trame"])
        .env("TRAME_PIXELS", "1234")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writer = child.stdin.take().unwrap();
    for request in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"trame_context","arguments":{"name":"retained"}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"trame_run","arguments":{"name":"retained","args":["12","4"]}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"trame_run","arguments":{"name":"target","args":[]}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"trame_context","arguments":{"path":"other.trame"}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"trame_verify"}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"trame_propose","arguments":{"base":trame::digest(include_str!("../examples/geometry.trame")),"action":"cases","name":"retained"}}}),
    ] {
        writeln!(writer, "{request}").unwrap();
    }
    drop(writer);
    let response = child.wait_with_output().unwrap();
    assert!(response.status.success());
    let data = String::from_utf8(response.stdout).unwrap();
    let replies = data
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(replies.len(), 8);
    assert!(
        replies[7]["result"]["structuredContent"]["generated"]
            .as_array()
            .is_some_and(|v| !v.is_empty()),
        "{:?}",
        replies[7]
    );
    assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 4);
    assert!(
        replies[2]["result"]["structuredContent"]["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "Pixels")
    );
    assert_eq!(replies[3]["result"]["structuredContent"]["result"], "3");
    assert_eq!(replies[4]["result"]["isError"], true);
    assert_eq!(replies[5]["result"]["isError"], true);
    assert_eq!(replies[6]["result"]["structuredContent"]["assertions"], 7);
}

#[test]
fn debugger_exposes_frames_conditions_and_return_values() {
    use trame::language::{
        Program,
        debug::{Debugger, hotspots},
    };
    let p = Program::parse(include_str!("../examples/budget.trame")).unwrap();
    let mut d = Debugger::new(&p, "frame", &["10".into(), "9".into()]).unwrap();
    d.command(&json!({"op":"break","name":"remaining"}))
        .unwrap();
    let state = d.command(&json!({"op":"continue"})).unwrap();
    assert_eq!(state["reason"], "breakpoint");
    assert_eq!(state["frames"][0]["locals"][1]["value"], "9");
    assert_eq!(state["frames"][1]["name"], "frame");
    assert_eq!(d.command(&json!({"op":"step"})).unwrap()["result"], "1");
    assert_eq!(
        d.command(&json!({"op":"step"})).unwrap()["reason"],
        "finished"
    );
    d.command(&json!({"op":"restart"})).unwrap();
    d.command(&json!({"op":"clear","name":"remaining"}))
        .unwrap();
    assert_eq!(d.command(&json!({"op":"next"})).unwrap()["result"], "1");
    let timed = hotspots(&p, "frame", &["1".into(), "2".into()], 11).unwrap();
    assert_eq!(timed["result"], "none");
    assert_eq!(timed["functions"].as_array().unwrap().len(), 2);
}

#[test]
fn application_diagnostics_resolve_libs_and_never_execute_io() {
    let path = std::path::Path::new("apps/cadence/main.trame")
        .canonicalize()
        .unwrap();
    let uri = format!("file://{}", path.display());
    let source = std::fs::read_to_string(path).unwrap();
    let replies = exchange(
        "lsp",
        &[
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"text":source,"version":1}}}),
            json!({"jsonrpc":"2.0","id":9,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":uri}}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":source.replace("compare_samples(samples)","compare_samples(false)")} ]}}),
        ],
    );
    assert_eq!(replies[0]["params"]["diagnostics"], json!([]));
    assert!(
        replies[1]["result"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["name"] == "main")
    );
    assert_eq!(
        replies[2]["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn application_report_traces_imported_functions_without_running_main() {
    let report = trame::report::render("apps/cadence/main.trame".as_ref(), None).unwrap();
    for label in ["parse_rows", "compare_samples", "median", "sorted", "main"] {
        assert!(report.contains(&format!(r#""id":"{label}""#)), "{label}");
    }
}

#[test]
fn editor_maps_contract_lines_after_imports_and_only_navigates_local_symbols() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("entry file.trame");
    std::fs::write(&path, "").unwrap();
    let uri = format!("file://{}", path.display()).replace(' ', "%20");
    let source = "use \"std:units\"\n\nfn scale(x:Frames)->Frames=x\ncase scale(2)=2";
    let doc = json!({"uri":uri,"text":source,"version":1});
    let responses = exchange(
        "lsp",
        &[
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":doc}}),
            json!({"jsonrpc":"2.0","method":"textDocument/documentSymbol","params":{"textDocument":doc},"id":1}),
            json!({"jsonrpc":"2.0","method":"textDocument/definition","params":{"textDocument":doc,"position":{"line":3,"character":6}},"id":2}),
            json!({"jsonrpc":"2.0","method":"textDocument/definition","params":{"textDocument":doc,"position":{"line":2,"character":12}},"id":3}),
            json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":doc,"contentChanges":[{"text":source.replace("x:Frames","x:Missing")}]}}),
        ],
    );
    assert_eq!(responses[0]["params"]["diagnostics"], json!([]));
    assert_eq!(responses[1]["result"].as_array().unwrap().len(), 1);
    assert_eq!(
        responses[2]["result"]["range"]["start"],
        json!({"line":2,"character":3})
    );
    assert!(responses[3]["result"].is_null());
    assert_eq!(
        responses[4]["params"]["diagnostics"][0]["range"]["start"]["line"],
        2
    );
}
