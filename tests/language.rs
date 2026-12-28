use std::{fs, process::Command};
use trame::language::compile;

const TYPES: &str =
    "type Target = finite(0)\ntype Retention = finite(1)\ntype Scale = extended(0)\n";

fn rejected(extra: &str, message: &str) {
    let e = compile(&format!("{TYPES}{extra}")).unwrap_err();
    let text = format!("{e:#}");
    assert!(text.contains("line ") && text.contains(message), "{text}");
}

#[test]
fn rejects_overflows_nan_underflow_and_invalid_constants() {
    rejected("const N: Target = inf", "outside Target");
    rejected("const N: Target = 1e500", "non-finite");
    rejected("const R: Retention = 0.99", "outside Retention");
    rejected("const K: Scale = nan", "outside Scale");
    rejected("type T = finite(-1)", "minimum");
    rejected("accept Target inf", "contradicts");
    rejected("reject Scale inf", "contradicts");
    assert!(compile(&format!("{TYPES}const SCALE: Scale = inf")).is_ok());
}

#[test]
fn arithmetic_requires_range_proof_and_nominal_types() {
    rejected(
        "fn bad(x: Target, y: Target) -> Target = x / y",
        "cannot prove",
    );
    rejected(
        "fn bad(x: Retention, y: Retention) -> Retention = x / y",
        "cannot prove",
    );
    rejected("fn bad(x: Scale) -> Target = x", "mismatch");
    rejected("fn bad(x: Target) -> Target = x / y", "unknown parameter");
    rejected("fn bad(x: Target, x: Target) -> Target = x", "duplicate");
    rejected(
        "fn a(x: Target) -> Target = x\nfn b(x: Scale) -> Target = a(x)",
        "argument type",
    );
    assert!(
        compile(&format!(
            "{TYPES}fn good(x: Target, y: Retention) -> Target = x / y"
        ))
        .is_ok()
    );
}

#[test]
fn effects_follow_calls_and_cannot_be_hidden() {
    rejected("fn x() -> Target = env(TEST_VALUE)", "effect mismatch");
    rejected(
        "fn x() -> Target ! env = env(TEST_VALUE)\nfn y() -> Target = x()",
        "declare ! env",
    );
    rejected("fn x(x: Target) -> Target ! env = x", "unused ! env");
    rejected("fn x() -> Target = x()", "unknown function");
}

#[test]
fn diagnostics_reject_duplicates_injection_and_reserved_names() {
    rejected("type Target = finite(0)", "duplicate name");
    rejected("type Self = finite(0)", "identifier");
    rejected("fn if(x: Target) -> Target = x", "identifier");
    rejected("type Bad;panic = finite(0)", "identifier");
    rejected("fn bad() -> Scale ! env = env(INJECT;)", "identifier");
    rejected("type Option = finite(0)", "identifier");
    rejected("const M: Missing = 1", "unknown type");
    rejected("fn a(", "missing ')'");
}

#[test]
fn generated_rust_preserves_boundaries_and_executes_effects() {
    let source = include_str!("../examples/settings.trame");
    let mut generated = compile(source).unwrap();
    assert_eq!(generated, compile(source).unwrap());
    generated.push_str(
        r#"
#[test]
fn probe(){
    assert_eq!(target().map(|t|t.get()),std::env::var("EXPECTED").ok().map(|v|v.parse().unwrap()));
    assert_eq!(retained(DEFAULT_TARGET,Retention::new(4.0).unwrap()).get(),0.25);
    for value in [0.0, -0.0, f64::MIN_POSITIVE, f64::MAX] {
        let v=Pixels::new(value).unwrap();
        for r in [1.0,1.25,2.0,f64::MAX] {
            let got=retained(v,Retention::new(r).unwrap()).get();
            assert_eq!(got.to_bits(),(value/r).to_bits());
        }
    }
}
"#,
    );
    let work = tempfile::tempdir().unwrap();
    let src = work.path().join("example.rs");
    let bin = work.path().join("probe");
    fs::write(&src, generated).unwrap();
    assert!(
        Command::new("rustc")
            .args(["--edition=2024", "--test", "-Dwarnings"])
            .arg(src)
            .arg("-o")
            .arg(&bin)
            .status()
            .unwrap()
            .success()
    );
    for value in ["2.5", "inf", "NaN", "-1", "bad"] {
        let mut cmd = Command::new(&bin);
        cmd.env("TRAME_PIXELS", value).env_remove("EXPECTED");
        if value == "2.5" {
            cmd.env("EXPECTED", value);
        }
        let result = cmd.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
    }
}
