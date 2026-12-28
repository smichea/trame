use serde_json::json;
use std::{fs, process::Command};
use trame::validation::validate;

#[test]
fn initialized_project_catches_retrospective_change_and_rejects_bad_manifests() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let init = || {
        Command::new(env!("CARGO_BIN_EXE_trame"))
            .arg("init")
            .arg(&root)
            .output()
            .unwrap()
    };
    assert!(init().status.success());
    assert!(!init().status.success());
    let report = validate(&root, false).unwrap();
    assert_eq!(report["ok"], true);
    assert_eq!(
        report["modules"][0]["replayed"],
        report["modules"][0]["observations"]
    );
    let src = root.join("main.trame");
    fs::write(
        &src,
        include_str!("../examples/geometry.trame").replace("8192", "8191"),
    )
    .unwrap();
    assert!(validate(&root, false).is_err());
    let manifest = root.join("trame.json");
    for content in [
        json!({"version":1,"modules":[]}),
        json!({"version":2,"modules":[{"source":"main.trame"}]}),
        json!({"version":1,"modules":[{"source":"../hidden"}]}),
        json!({"version":1,"modules":[{"source":"main.trame","run":"invalid"}]}),
        json!({"version":1,"modules":[{"source":"main.trame"},{"source":"main.trame"}]}),
    ] {
        fs::write(&manifest, content.to_string()).unwrap();
        assert!(validate(&root, false).is_err());
    }
}

#[test]
#[ignore = "requires system linker"]
fn native_validation_checks_all_pure_calls_and_generated_file() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = include_str!("../examples/budget.trame");
    fs::write(root.join("main.trame"), source).unwrap();
    fs::write(
        root.join("trame.json"),
        json!({"version":1,"modules":[{"source":"main.trame","rust":"output.rs"}]}).to_string(),
    )
    .unwrap();
    let rs = root.join("output.rs");
    fs::write(&rs, "old").unwrap();
    assert!(validate(root, false).is_err());
    fs::write(rs, trame::language::compile(source).unwrap()).unwrap();
    let report = validate(root, true).unwrap();
    assert!(report["modules"][0]["native_comparisons"].as_u64().unwrap() > 10);
}
