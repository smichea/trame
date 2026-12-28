use serde_json::{Value, json};
use std::{fs, process::Command};
const CLI: &str = env!("CARGO_BIN_EXE_trame");

#[test]
#[ignore = "requires system linker"]
fn cli_runs_with_no_toolchain_and_linking_skips_unchanged_programs() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path();
    let source = dir.join("budget.trame");
    let exe = dir.join("frame");
    let build = || {
        Command::new(CLI)
            .env("XDG_CACHE_HOME", dir)
            .arg("native")
            .arg(&source)
            .arg("frame")
            .arg(&exe)
            .output()
            .unwrap()
    };
    let ok = || {
        let r = build();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        serde_json::from_slice::<Value>(&r.stdout).unwrap()
    };
    fs::write(&source, include_str!("../examples/budget.trame")).unwrap();
    let cold = ok();
    assert_eq!(cold["compiled"], json!(["remaining", "frame"]));
    assert_eq!(ok()["linked"], false);
    let run = |a: &str, b: &str| {
        Command::new(&exe)
            .env_clear()
            .env("PATH", "")
            .args([a, b])
            .output()
            .unwrap()
    };
    assert_eq!(run("10", "4").stdout, b"6\n");
    assert_eq!(run("10", "10").stdout, b"0\n");
    assert_eq!(run("10", "11").stdout, b"none\n");
    for invalid in ["NaN", "-1", "1e600", "abc", "0xap1", "1000001", " 2"] {
        assert_eq!(run(invalid, "1").status.code(), Some(2));
    }
    fs::write(&source, "type V = finite(-1)").unwrap();
    assert!(!build().status.success());
    assert_eq!(run("10", "3").stdout, b"7\n");
    let update = include_str!("../examples/budget.trame")
        .split("case ")
        .next()
        .unwrap()
        .replace("limit - spent", "limit");
    fs::write(&source, update).unwrap();
    let next = ok();
    assert_eq!(next["compiled"], json!(["remaining"]));
    assert_eq!(next["linked"], true);
    assert_eq!(run("10", "4").stdout, b"10\n");
    fs::write(&exe, "unrelated").unwrap();
    assert!(!build().status.success());
    assert_eq!(fs::read_to_string(exe).unwrap(), "unrelated");
}

#[test]
#[ignore = "requires system linker"]
fn zero_argument_constants_and_inf_are_valid_and_effects_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("input.trame");
    fs::write(&src,"type V = extended(0)\nconst MAX: V = inf\nfn high() -> _ = MAX\nfn same(x:V) -> _ = x\nfn effect() -> V ! env = env(DATA)").unwrap();
    for entry in ["high", "same", "effect"] {
        let dest = tmp.path().join(entry);
        let result = Command::new(CLI)
            .env("XDG_CACHE_HOME", tmp.path())
            .arg("native")
            .arg(&src)
            .arg(entry)
            .arg(&dest)
            .output()
            .unwrap();
        if entry == "effect" {
            assert!(!result.status.success());
            continue;
        }
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let mut cmd = Command::new(dest);
        if entry == "same" {
            cmd.arg("inf");
        }
        assert_eq!(cmd.output().unwrap().stdout, b"inf\n");
    }
}
