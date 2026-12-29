use serde_json::json;
use std::fs;
use trame::{
    digest,
    proposal::{edit, graph, preview},
};
#[test]
fn rejects_stale_edits_and_rechecks_callers() {
    let s =
        "type V = finite(0,20)\nfn pick(x:V,y:V)->_=x\nfn f(x:V,y:V)->_=pick(x,y)\ncase f(2,3)=2";
    let input = |code: &str| {
        serde_json::from_value(
            json!({"base":digest(s),"name":"pick","action":"replace","code":code}),
        )
        .unwrap()
    };
    assert!(preview(s, input("fn pick(x:V,y:V)->_=y")).is_err());
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("f.trame");
    let r = d.path().join("patch.json");
    fs::write(&p, s).unwrap();
    fs::write(
        &r,
        json!({"base":digest(s),"name":"pick","action":"cases"}).to_string(),
    )
    .unwrap();
    let row = edit(&p, &r, None).unwrap();
    let approved = row["digest"].as_str().unwrap();
    assert!(edit(&p, &r, Some("not-reviewed")).is_err());
    assert_eq!(fs::read_to_string(&p).unwrap(), s);
    edit(&p, &r, Some(approved)).unwrap();
    assert_eq!(digest(fs::read(&p).unwrap()), approved);
    assert!(edit(&p, &r, Some(approved)).is_err());
}
#[test]
fn propose_block_code_without_running_io() {
    let s =
        "fn f(x: Num) -> Num {x}\nfn main(){ print(f(2)); print(read(\"must-not-be-opened\")); }";
    let row = graph(s, Some("f")).unwrap();
    assert_eq!(row["impacted"], json!(["f", "main"]));
    let input = |code: &str| {
        serde_json::from_value(json!({"base":digest(s),"name":"f","action":"replace","code":code}))
            .unwrap()
    };
    assert!(preview(s, input("fn f(x: Num)->Num { x+1 }")).is_ok());
    assert!(preview(s, input("fn f(x: Text)->Text { x }")).is_err());
    assert!(preview(s, input("fn f(x: Num)->Num { x } fn g(){}")).is_err());
}

#[test]
fn cadence_edits_bind_the_whole_graph_and_only_write_the_entry() {
    use serde_json::Value;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let file = path.join("main.trame");
    let dep = path.join("metrics.trame");
    let request = path.join("request.json");
    let original = include_str!("../apps/cadence/main.trame");
    let metrics = include_str!("../apps/cadence/metrics.trame");
    fs::write(&file, original).unwrap();
    fs::write(&dep, metrics).unwrap();
    let cli = |args: &[&str]| -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_trame"))
            .current_dir(path)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let context = cli(&["context", "main.trame", "main"]);
    let rows = context["declarations"].as_array().unwrap();
    let main = rows.iter().find(|row| row["id"] == "main").unwrap();
    assert_eq!(main["imported"], false);
    assert_eq!(
        main["entry_line"],
        original
            .lines()
            .position(|line| line.starts_with("fn main("))
            .unwrap()
            + 1
    );
    assert!(
        rows.iter()
            .any(|row| row["id"] == "gain" && row["imported"] == true)
    );
    let replacement = r#"fn main() { print(gain(100, 25)); write("never.txt", "never"); }"#;
    let input =
        json!({"name":"main","base":context["digest"],"action":"replace","code":replacement});
    fs::write(&request, input.to_string()).unwrap();
    let review = cli(&["propose", "main.trame", "request.json"]);
    let candidate = format!(
        "{}{replacement}\n",
        original.split_once("fn main()").unwrap().0
    );
    assert_eq!(review["candidate"], candidate);
    let digest = review["digest"].as_str().unwrap();
    let mut mcp = Command::new(env!("CARGO_BIN_EXE_trame"))
        .args(["mcp", "main.trame"])
        .current_dir(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = mcp.stdin.take().unwrap();
    for req in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"trame_context","arguments":{"name":"main"}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"trame_propose","arguments":input}}),
    ] {
        writeln!(stdin, "{req}").unwrap();
    }
    drop(stdin);
    let result = mcp.wait_with_output().unwrap();
    assert!(result.status.success());
    let replies = String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(replies[1]["result"]["structuredContent"], context);
    assert_eq!(replies[2]["result"]["structuredContent"], review);
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    fs::write(&dep, format!("{metrics}\n")).unwrap();
    assert!(edit(&file, &request, Some(digest)).is_err());
    let mut fresh = input.clone();
    fresh["base"] = cli(&["context", "main.trame"])["digest"].clone();
    fs::write(&request, fresh.to_string()).unwrap();
    assert!(edit(&file, &request, Some(digest)).is_err());
    fs::write(&dep, metrics).unwrap();
    for (name, code) in [
        ("gain", "fn gain(before:Num, after:Num)->Num{42}"),
        ("median", "fn median(xs:Array<Num>)->Num{42}"),
        ("main", "fn main(){ print(gain(true,10)); }"),
    ] {
        fs::write(
            &request,
            json!({"name":name,"base":context["digest"],"action":"replace","code":code})
                .to_string(),
        )
        .unwrap();
        assert!(edit(&file, &request, None).is_err());
    }
    fs::write(&request, input.to_string()).unwrap();
    // Even a change yielding identical expanded code invalidates a review.
    fs::write(
        &file,
        original.replace("use \"metrics.trame\"", "use \"./metrics.trame\""),
    )
    .unwrap();
    assert!(edit(&file, &request, Some(digest)).is_err());
    fs::write(&file, original).unwrap();
    let done = cli(&["apply", "main.trame", "request.json", digest]);
    assert_eq!(done["applied"], true);
    assert_eq!(fs::read_to_string(&file).unwrap(), candidate);
    assert_eq!(fs::read_to_string(&dep).unwrap(), metrics);
    assert_eq!(cli(&["context", "main.trame"])["digest"], digest);
    assert!(!path.join("never.txt").exists());
}

#[test]
fn numeric_edits_preserve_imports_and_replay_observations() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("entry.trame");
    let request = dir.path().join("request.json");
    let source = "# précision\r\nuse \"std:units\"\r\nfn sample(x:Frames,y:FrameRate)->Seconds=elapsed(x,y)\r\n";
    fs::write(&file, source).unwrap();
    let base = trame::assistant::file_context(&file, None).unwrap();
    let patch = |code: &str| {
        fs::write(
            &request,
            json!({"base":base["digest"],"name":"sample","action":"replace","code":code})
                .to_string(),
        )
        .unwrap();
        edit(&file, &request, None)
    };
    assert!(patch("fn sample(x:Frames,y:FrameRate)->Seconds=elapsed(0,y)").is_err());
    let verified = patch("fn sample(x:Frames,y:FrameRate)->Seconds=x / y").unwrap();
    assert_eq!(
        verified["candidate"],
        source.replace("elapsed(x,y)", "x / y")
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), source);
}

#[test]
fn pin_changes_invalidate_review_even_with_identical_package_contents() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let entry = path.join("main.trame");
    let patch = path.join("request.json");
    let lock = path.join("trame.lock");
    let source = "fn value() -> Num { 42 }";
    let key = digest(source);
    fs::create_dir(path.join("trame-packages")).unwrap();
    fs::write(path.join(format!("trame-packages/{key}.trame")), source).unwrap();
    let pin = |v: &str| {
        fs::write(
            &lock,
            json!({"format":1,"packages":{"calc":{"version":v,"checksum":key}}}).to_string(),
        )
        .unwrap()
    };
    pin("1.0.0");
    fs::write(&entry, "use \"pkg:calc\"\nfn main(){print(value());}").unwrap();
    let base = trame::assistant::file_context(&entry, None).unwrap();
    fs::write(&patch,json!({"base":base["digest"],"name":"main","action":"replace","code":"fn main(){print(value() + 1);}"}).to_string()).unwrap();
    let review = edit(&entry, &patch, None).unwrap();
    pin("1.0.1");
    assert!(edit(&entry, &patch, review["digest"].as_str()).is_err());
    #[cfg(unix)]
    {
        let moved = path.join("other.lock");
        fs::rename(&lock, &moved).unwrap();
        std::os::unix::fs::symlink(moved, lock).unwrap();
        assert!(trame::sources::read(&entry).is_err());
    }
}
