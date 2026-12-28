use serde_json::{Value, json};
use std::{fs, process::Command};
use trame::language::Program;
const CLI: &str = env!("CARGO_BIN_EXE_trame");
const CODE: &str = "type V = finite(0, 10)\nfn pick(x:V,y:V)->V=x\nfn wrap(x:V,y:V)->V=pick(x,y)\nfn spare(x:V)->V=x\n";

#[test]
#[ignore = "requires system linker"]
fn incremental_objects_use_call_closure_and_repair_corruption() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path();
    let run = |s: &str| {
        fs::write(dir.join("sample.trame"), s).unwrap();
        let out = Command::new(CLI)
            .args(["objects", "sample.trame", "wrap"])
            .current_dir(dir)
            .env("XDG_CACHE_HOME", dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let cold = run(CODE);
    assert_eq!(cold["compiled"], json!(["pick", "wrap"]));
    assert!(cold["files"]["spare"].is_null());
    let warm = run(&CODE.replace("spare", "unused"));
    assert_eq!(warm["reused"], cold["compiled"]);
    let edit = CODE.replace("->V=x\nfn wrap", "->V=y\nfn wrap");
    let hot = run(&edit);
    assert_eq!(hot["compiled"], json!(["pick"]));
    assert_eq!(hot["reused"], json!(["wrap"]));
    fs::write(hot["files"]["wrap"].as_str().unwrap(), b"corrupt").unwrap();
    assert_eq!(run(&edit)["compiled"], json!(["wrap"]));
    assert_eq!(
        run(&edit.replace("10", "12"))["compiled"],
        json!(["pick", "wrap"])
    );
}

#[test]
fn shared_nodes_invalidate_proofs_and_do_not_hide_deleted_names() {
    let p = Program::parse(CODE).unwrap();
    let (reused, stats) = Program::update(CODE, &p).unwrap();
    assert_eq!(stats.reused, 4);
    assert!(std::sync::Arc::ptr_eq(
        &p.nodes["wrap"],
        &reused.nodes["wrap"]
    ));
    let changed = CODE.replace("10", "12");
    let (next, stats) = Program::update(&changed, &p).unwrap();
    assert_eq!(stats.checked.len(), 4);
    assert_eq!(next.rust(), Program::parse(&changed).unwrap().rust());
    let missing = CODE.replace("fn pick(x:V,y:V)->V=x\n", "");
    assert!(Program::update(&missing, &p).is_err());
}
