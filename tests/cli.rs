use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::{TempDir, tempdir};

fn trame(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_trame"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}
fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn workspace() -> TempDir {
    let t = tempdir().unwrap();
    let dir = t.path();
    fs::write(
        dir.join("Cargo.toml"),
        "[workspace]\nresolver='3'\nmembers=['math','app','other']\n",
    )
    .unwrap();
    for name in ["math", "app", "other"] {
        let member = dir.join(name);
        fs::create_dir_all(member.join("src")).unwrap();
        let dep = if name == "app" {
            "[dev-dependencies]\nhelper={package='math',path='../math'}\n"
        } else {
            ""
        };
        fs::write(
            member.join("Cargo.toml"),
            format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2024'\n{dep}"),
        )
        .unwrap();
        let body = match name {
            "other" => "#[test] fn fail(){panic!(\"not selected\");}",
            "app" => "#[test] fn sample(){assert_eq!(helper::inc(1),2);}",
            _ => {
                "pub fn inc(n:u8)->u8 { n+1 }\n#[test] fn check(){assert_eq!(inc(1),2);}\n#[test] #[ignore] fn skipped(){panic!();}"
            }
        };
        fs::write(member.join("src/lib.rs"), body).unwrap();
    }
    assert!(
        Command::new("cargo")
            .current_dir(dir)
            .args(["generate-lockfile", "--offline"])
            .status()
            .unwrap()
            .success()
    );
    t
}

#[test]
fn graph_and_test_include_dev_consumers_and_propagate_failure() {
    let t = workspace();
    let p = t.path();
    let graph = ok(trame(p, &["graph", "."]));
    assert!(!graph.contains(p.to_str().unwrap()));
    fs::write(p.join("graph.json"), graph).unwrap();
    let changed = "math/src/lib.rs";
    let plan = ok(trame(p, &["plan", "graph.json", changed]));
    assert_eq!(plan, ok(trame(p, &["plan", ".", changed])));
    assert!(plan.contains("math -> app"));
    assert!(!plan.contains("other"));
    let out = ok(trame(p, &["test", ".", changed]));
    assert!(out.contains("test sample ... ok") && out.contains("test check ... ok"));
    assert!(
        !trame(p, &["test", ".", "other/src/lib.rs"])
            .status
            .success()
    );
    assert!(!trame(p, &["test", "graph.json", changed]).status.success());
}

#[test]
fn compare_generated_output_and_reject_invalid_declarations() {
    let t = tempdir().unwrap();
    let p = t.path();
    fs::write(
        p.join("rules.trame"),
        "type Rate = finite(1)\nreject Rate 0",
    )
    .unwrap();
    let code = ok(trame(p, &["compile", "rules.trame"]));
    fs::write(p.join("generated.rs"), code).unwrap();
    ok(trame(p, &["check", "rules.trame", "generated.rs"]));
    fs::write(p.join("rules.trame"), "type Rate = finite(1)\n").unwrap();
    assert!(
        !trame(p, &["check", "rules.trame", "generated.rs"])
            .status
            .success()
    );
    fs::write(
        p.join("rules.trame"),
        "type Rate = finite(1)\nconst BAD: Rate = 0",
    )
    .unwrap();
    let bad = trame(p, &["compile", "rules.trame"]);
    assert!(!bad.status.success() && bad.stdout.is_empty());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("line 2"));
}

#[test]
fn benchmarks_record_raw_samples_compare_to_fixed_baseline_and_reject_errors() {
    let t = tempdir().unwrap();
    let p = t.path();
    let log = p.join("times.jsonl");
    let cmd = [
        "bench",
        "times.jsonl",
        "demo",
        "2",
        "25",
        "--",
        "rustc",
        "--version",
    ];
    ok(trame(p, &cmd));
    let mut baseline: serde_json::Value = serde_json::from_slice(&fs::read(&log).unwrap()).unwrap();
    assert_eq!(baseline["samples_ns"].as_array().unwrap().len(), 2);
    assert_eq!(baseline["regression"], false);
    // A one nanosecond baseline makes the failure deterministic on a shared host.
    baseline["median_ns"] = 1.into();
    baseline["reference_ns"] = 1.into();
    baseline["samples_ns"] = serde_json::json!([1, 1]);
    baseline["p95_ns"] = 1.into();
    fs::write(&log, format!("{baseline}\n")).unwrap();
    assert!(!trame(p, &cmd).status.success());
    let after = fs::read_to_string(&log).unwrap();
    assert_eq!(after.lines().count(), 2);
    let next: serde_json::Value = serde_json::from_str(after.lines().last().unwrap()).unwrap();
    assert_eq!(next["regression"], true);
    assert_eq!(next["reference_ns"], 1);
    assert!(
        !trame(
            p,
            &[
                "bench",
                "times.jsonl",
                "demo",
                "1",
                "1",
                "--",
                "rustc",
                "-V"
            ]
        )
        .status
        .success()
    );
    assert!(
        !trame(
            p,
            &[
                "bench",
                "times.jsonl",
                "bad",
                "1",
                "10",
                "--",
                "rustc",
                "--invalid-trame-option"
            ]
        )
        .status
        .success()
    );
    assert_eq!(after, fs::read_to_string(&log).unwrap());
}

#[test]
#[ignore = "requires llvm-cov and llvm-profdata compatible with rustc"]
fn llvm_report_and_focus_do_not_count_ignored_tests() {
    let t = workspace();
    let p = t.path();
    let report = ok(trame(p, &["cover", ".", "math"]));
    let data: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(data["tests"], serde_json::json!(["check"]));
    assert_eq!(data["ignored"], serde_json::json!(["skipped"]));
    fs::write(p.join("coverage.json"), report).unwrap();
    let focus = ok(trame(
        p,
        &["focus", "coverage.json", "math/src/lib.rs", "1"],
    ));
    assert!(focus.ends_with("--exact check\n"), "{focus}");
    let other = ok(trame(
        p,
        &["focus", "coverage.json", "math/src/lib.rs", "100"],
    ));
    assert!(!other.contains("--exact"));
}

#[test]
fn paired_runs_use_balanced_order_and_keep_raw_samples() {
    let t = tempdir().unwrap();
    let mut args = [
        "compare", "3", "10000", "--", "rustc", "-V", "--vs", "rustc", "-V",
    ];
    assert!(!trame(t.path(), &args).status.success());
    args[1] = "2";
    let report = ok(trame(t.path(), &args));
    let rows: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(rows["samples_ns"].as_array().unwrap().len(), 2);
    assert_eq!(rows["ratio_quartiles"].as_array().unwrap().len(), 3);
    assert_eq!(rows["order"], "AB BA");
}

#[test]
#[ignore = "requires llvm-profdata and llvm-cov matching rustc"]
fn qualify_checks_real_failures_against_selection_and_falls_back() {
    use serde_json::{Value, json};
    let project = workspace();
    let dir = project.path();
    let lib = dir.join("math/src/lib.rs");
    let source = "pub fn cost() -> u32 { 12 }\n#[test] fn check(){ assert_eq!(cost(),12); }\n#[test] fn other(){ assert_eq!(1 + 1,2); }\n";
    fs::write(&lib, source).unwrap();
    ok(trame(dir, &["record", ".", "math", "history.json"]));
    let report = |mode: &str, success: bool| {
        let run = trame(dir, &[mode, ".", "history.json"]);
        assert_eq!(
            run.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        serde_json::from_slice::<Value>(&run.stdout).unwrap()
    };
    assert_eq!(report("quick", true)["selected_run"], 0);
    fs::write(&lib, source.replace("{ 12 }", "{ 6 * 2 }")).unwrap();
    let clean = report("qualify", true);
    assert_eq!(clean["selected_run"], 1);
    assert_eq!(clean["reference_run"], 2);
    assert_eq!(clean["selection"]["tests"], json!(["check"]));
    fs::write(&lib, source.replace("{ 12 }", "{ 13 }")).unwrap();
    let bad = report("qualify", false);
    assert_eq!(bad["failures"], json!(["check"]));
    assert_eq!(bad["missed"], json!([]));
    let snapshot = dir.join("history.json");
    let mut stale: Value = serde_json::from_slice(&fs::read(&snapshot).unwrap()).unwrap();
    for hits in stale["coverage"]["files"]["math/src/lib.rs"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        *hits = json!(["other"]);
    }
    fs::write(&snapshot, stale.to_string()).unwrap();
    assert_eq!(report("qualify", false)["missed"], json!(["check"]));
    fs::write(&lib, source.replace("u32", "u64")).unwrap();
    assert!(report("affected", true)["fallback"].is_string());
    fs::write(&lib, source).unwrap();
    fs::write(dir.join("math/input.trame"), "type Value = finite(0)").unwrap();
    assert!(report("affected", true)["fallback"].is_string());
}
