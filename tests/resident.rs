use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};
const CLI: &str = env!("CARGO_BIN_EXE_trame");
const CODE: &str = "pub fn accept(a:u32)->bool {if a>0 && a<4 {return true;} false}\n#[test] fn checks(){assert!(!accept(0));assert!(accept(3));assert!(!accept(4));}\n#[test] #[should_panic] fn independent(){std::thread::sleep(std::time::Duration::from_millis(80));panic!(\"expected\");}\n";
fn fixture() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path();
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(dir.join("src/lib.rs"), CODE).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname='tiny'\nversion='1.0.0'\nedition='2024'\n",
    )
    .unwrap();
    assert!(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(dir)
            .status()
            .unwrap()
            .success()
    );
    t
}
#[test]
fn isolated_condition_probes_and_mutations() {
    let t = fixture();
    let out = Command::new(CLI)
        .args(["audit", ".", "tiny", "2"])
        .current_dir(t.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["observed"], 6);
    assert_eq!(data["possible"], 6);
    assert_eq!(data["mutations"][0]["state"], "killed");
    assert_eq!(data["mutations"][1]["state"], "killed");
    assert_eq!(
        fs::read_to_string(t.path().join("src/lib.rs")).unwrap(),
        CODE
    );
}
#[test]
#[ignore = "requires LLVM coverage tools"]
fn harness_rechecks_sources_and_never_uses_stale_success() {
    let t = fixture();
    let dir = t.path();
    fs::create_dir(dir.join(".trame")).unwrap();
    let src = dir.join("src/lib.rs");
    assert!(
        Command::new(CLI)
            .args(["record", ".", "tiny", ".trame/history.json"])
            .current_dir(dir)
            .status()
            .unwrap()
            .success()
    );
    let mut child = Command::new(CLI)
        .args(["test-server", ".", ".trame/history.json"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut request = |op: &str| {
        writeln!(child.stdin.as_mut().unwrap(), "{}", json!({"op":op})).unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    fs::write(&src, CODE.replace("a<4", "a<=3")).unwrap();
    assert_eq!(request("quick")["selected_run"], 1);
    assert_eq!(request("quick")["reused"], true);
    let local = request("local");
    assert_eq!(local["profile"], "local");
    assert_eq!(local["reused"], false);
    assert_eq!(request("local")["reused"], true);
    let full = request("full");
    assert_eq!(full["profile"], "test");
    assert_eq!(full["selected_run"], 2);
    fs::write(&src, "fn bad(").unwrap();
    assert!(request("quick")["error"].is_string());
    fs::write(&src, CODE.replace("a<4", "a<=4")).unwrap();
    let fault = request("certify");
    assert_eq!(fault["profile"], "local");
    assert_eq!(fault["reference_run"], 2);
    assert_eq!(fault["failures"], json!(["checks"]));
    assert_eq!(fault["missed"], json!([]));
    assert_eq!(fault["reused"], false);
    fs::write(&src, CODE).unwrap();
    assert_eq!(request("quick")["selected_run"], 1);
    child.stdin.take();
    assert!(child.wait().unwrap().success());
}
