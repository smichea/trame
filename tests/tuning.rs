use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};
#[test]
fn adaptive_execution_caches_only_validated_choices_and_rechecks_values() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("test.trame");
    fs::write(&path, include_str!("../examples/geometry.trame")).unwrap();
    let run = |pairs: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_trame"))
            .arg("batch")
            .arg(&path)
            .args(["retained", "adaptive"])
            .env("XDG_CACHE_HOME", t.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(pairs.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let cold = run("[[5,3],[16,8]]");
    assert_eq!(cold["cache_hit"], false);
    assert_eq!(
        cold["calibration"]["samples_ns"]["scalar"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    let warm = run("[[8,2],[9,3]]");
    assert_eq!(warm["cache_hit"], true);
    assert_eq!(warm["bit_exact"], true);
    assert_eq!(warm["values"], json!([4.0, 3.0]));
    assert_eq!(run("[[5,1]]")["cache_hit"], false);
    fs::write(
        &path,
        "type P = finite(0, 100)\ntype R = finite(1, 10)\nfn retained(x:P,y:R)->_=x/y",
    )
    .unwrap();
    assert_eq!(run("[[5,1]]")["cache_hit"], false);
}
#[test]
fn memory_layout_variants_qualify_tails_and_preserve_order() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_trame"))
        .env("XDG_CACHE_HOME", tmp.path())
        .args(["stream", "examples/geometry.trame", "retained", "adaptive"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let data = (0..1031).map(|n| [n as f64, 2.0]).collect::<Vec<_>>();
    let mut w = c.stdin.take().unwrap();
    writeln!(w, "{}", json!(data)).unwrap();
    writeln!(w, "invalid").unwrap();
    writeln!(w, "[[10,2]]").unwrap();
    drop(w);
    let r = c.wait_with_output().unwrap();
    assert!(r.status.success());
    let lines: Vec<Value> = String::from_utf8(r.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    for key in ["tiled", "direct", "parallel-tiled"] {
        assert_eq!(
            lines[0]["calibration"]["samples_ns"][key]
                .as_array()
                .unwrap()
                .len(),
            5
        )
    }
    for (i, v) in lines[0]["values"].as_array().unwrap().iter().enumerate() {
        assert_eq!(v.as_f64(), Some(i as f64 / 2.0));
    }
    assert!(lines[1]["error"].is_string());
    assert_eq!(lines[2]["values"], json!([5.0]));
}
