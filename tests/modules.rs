use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};
use trame::{emit, kernel, language::Program, project::Session};
const EXAMPLE: &str = include_str!("../examples/geometry.trame");
const SOURCE: &str = "type V = finite(0, 4)\nfn choose(x: V,y: V)->_ = x\nfn outer(x: V,y: V)->_ = choose(x,y)\ncase outer(2, 1) = 2\n";

#[test]
fn rejects_invalid_proofs_and_checks_boundary_values() {
    for s in [
        "type V = finite(1,0)",
        "type V = extended(0,42)",
        "fn bad(x: Pixels, y: Pixels) -> _ = x+y",
        "fn bad(x: Pixels, y: Ratio) -> _ = x/y",
        "fn bad(x: Pixels, y: Factor) -> _ ensures result <= 8191 = x/y",
        "fn bad(x: Pixels, y: Pixels) -> _ = x/y",
        "fn bad(x: Pixels) -> _ requires x >= 8193 = x",
        "fn bad(x: Pixels) -> _ = x\ncase bad(1) = none",
        "case target() = 0",
        "enum Bad(A,A)",
        "struct Bad(v: NotDeclared)",
    ] {
        assert!(Program::parse(&format!("{EXAMPLE}{s}")).is_err(), "{s}");
    }
    let module = Program::parse(EXAMPLE).unwrap();
    let run = |x: &str, f: &str| module.run("guarded", &[x.into(), f.into()], false);
    assert_eq!(run("10", "0.9").unwrap(), "none");
    assert_eq!(run("8192", "1").unwrap(), "8192");
    assert!(run("8193", "1").is_err());
    assert!(module.run("target", &[], false).is_err());
    let (stats, replay) = module.verify(true).unwrap();
    assert_eq!(stats["outcomes_covered"], stats["outcomes_total"]);
    assert_eq!(stats["killed"], 12);
    assert_eq!(stats["survived"], 0);
    assert!(module.replay(&replay).unwrap() > 40);
    let modified = Program::parse(&EXAMPLE.replace("8192", "8191")).unwrap();
    assert!(modified.replay(&replay).is_err());
}

#[test]
fn mutations_report_survivors_without_an_arithmetic_oracle() {
    let source = "type V = finite(0)\ntype R = finite(1)\nfn scale(x:V,y:R)->_ = x/y\n";
    let count =
        |src: &str| Program::parse(src).unwrap().verify(true).unwrap().0["survived"].clone();
    assert_eq!(count(source), 2);
    assert_eq!(count(&format!("{source}case scale(12, 4) = 3")), 0);
}

#[test]
fn incremental_relinking_and_atomic_reload() {
    let base = Program::parse(SOURCE).unwrap();
    let changed = SOURCE.replace("= x\n", "= y\n");
    let (m, stats) = Program::update(&changed, &base).unwrap();
    assert_eq!(stats.checked, ["choose"]);
    assert_eq!(stats.reused, 3);
    assert!(stats.changed_interfaces.is_empty());
    assert_eq!(m.rust(), Program::parse(&changed).unwrap().rust());
    assert_eq!(
        m.run("outer", &["2".into(), "1".into()], false).unwrap(),
        "1"
    );
    assert!(m.verify(false).is_err());
    let (_, stats) = Program::update(&SOURCE.replace("0, 4", "0, 5"), &base).unwrap();
    assert_eq!(stats.checked.len(), 4);
    let mut s = Session::default();
    s.handle(&json!({"op":"update","source":SOURCE})).unwrap();
    assert!(
        s.handle(&json!({"op":"update","source":changed,"verify":true}))
            .is_err()
    );
    assert_eq!(
        s.handle(&json!({"op":"run","name":"outer","args":["2","1"]}))
            .unwrap(),
        "2"
    );
}

#[test]
fn persistent_build_recovers_from_cache_loss_and_does_not_touch_good_output_on_error() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let cache = root.join("cache");
    let path = root.join("sample.trame");
    let build = || {
        Command::new(env!("CARGO_BIN_EXE_trame"))
            .env("XDG_CACHE_HOME", &cache)
            .arg("build")
            .arg(&path)
            .output()
            .unwrap()
    };
    let stats = || {
        let r = build();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        serde_json::from_slice::<Value>(&r.stdout).unwrap()
    };
    fs::write(&path, SOURCE).unwrap();
    assert_eq!(stats()["written"], true);
    let warm = stats();
    assert_eq!(warm["stats"]["reused"], 4);
    assert_eq!(warm["written"], false);
    fs::remove_dir_all(&cache).unwrap();
    assert_eq!(stats()["stats"]["reused"], 0);
    fs::write(&path, "type V = finite(-1)").unwrap();
    assert!(!build().status.success());
    assert_eq!(
        fs::read_to_string(Path::new(warm["output"].as_str().unwrap())).unwrap(),
        Program::parse(SOURCE).unwrap().rust()
    );
}

#[test]
fn batch_modes_match_including_tail_and_signed_zero() {
    let module = Program::parse(EXAMPLE).unwrap();
    for size in [1, 3, 4, 5, 129] {
        let pairs = (0..size)
            .map(|i| [if i == 0 { -0. } else { i as f64 }, 3.])
            .collect::<Vec<_>>();
        let run = |mode| kernel::execute(&module, "retained", mode, None, pairs.clone()).unwrap();
        let expected = run("scalar");
        for mode in ["parallel", "auto"] {
            let answer = run(mode);
            assert_eq!(answer["values"], expected["values"]);
            assert!(answer["values"][0].as_f64().unwrap().is_sign_negative());
        }
    }
    assert!(kernel::execute(&module, "retained", "auto", None, vec![[1., 0.]]).is_err());
    assert!(emit::wgsl(&module, "guarded").is_err());
    assert!(
        emit::wgsl(&module, "retained")
            .unwrap()
            .contains("arrayLength")
    );
}

#[test]
fn standalone_rust_and_examples_agree() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("test");
    let src = dir.path().join("test.rs");
    fs::write(&src, Program::parse(EXAMPLE).unwrap().rust()).unwrap();
    assert!(
        Command::new("rustc")
            .args(["--edition=2024", "-Dwarnings", "--test"])
            .arg(src)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap()
            .success()
    );
    assert!(Command::new(exe).status().unwrap().success());
}

#[test]
#[ignore = "requires clang"]
fn llvm_ir_executes_without_rust_and_preserves_input_checks() {
    // This optional test is for the LLVM export only.
    if Command::new("clang").arg("--version").output().is_err() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let module = Program::parse(&format!(
        "{EXAMPLE}fn wrap(x: Pixels,y: Ratio) -> _ = guarded(x,y)"
    ))
    .unwrap();
    let ir = emit::llvm(&module).unwrap();
    assert!(!ir.contains("trame_target"));
    fs::write(dir.path().join("module.ll"), ir).unwrap();
    fs::write(
        dir.path().join("test.c"),
        r#"
#include <math.h>
extern double trame_retained(double,double), trame_wrap(double,double), trame_default_pixels(void);
int main(void) {
    return !(trame_retained(12,4)==3 && trame_default_pixels()==4 && trame_wrap(8192,1)==8192
      && isnan(trame_wrap(12,0)) && isnan(trame_wrap(-1,1)) && isnan(trame_wrap(NAN,3))
      && isnan(trame_retained(INFINITY,4)) && isnan(trame_retained(8193,4)));
}
"#,
    )
    .unwrap();
    assert!(
        Command::new("clang")
            .current_dir(dir.path())
            .args(["-O2", "module.ll", "test.c", "-o", "check"])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new(dir.path().join("check"))
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn arithmetic_proves_units_nominal_roles_and_signed_exponents() {
    let source = "type M = finite(0, 1e+1) unit metre\ntype Dist = finite(0, 20) unit metre\ntype Ratio = finite(0,1)\ntype Value = finite(0, 10)\nfn sum(value:M,input:M)->Dist=value+input\nfn scaled(x:M,y:Ratio)->_=x*y\nfn diff(x:M,y:M)->M requires y <= 0 = x-y\ncase sum(2, 3) = 5\ncase scaled(6,5e-1)=3\ncase diff(4,0)=4";
    let p = Program::parse(source).unwrap();
    p.verify(false).unwrap();
    assert!(Program::parse(&format!("{source}\nfn mix(x:M,y:Ratio)->Dist=x+y")).is_err());
    assert!(Program::parse(&format!("{source}\nfn mix(x:Ratio,y:Ratio)->Value=x*y")).is_err());
    assert!(Program::parse(&format!("{source}\nfn bad(x:Value,y:Value)->Value=x-y")).is_err());
}
