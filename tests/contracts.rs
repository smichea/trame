use std::fs;
use std::process::Command;
use trame::language::{Program, compile};
const BUDGET: &str = include_str!("../examples/budget.trame");
fn rejects(code: &str, why: &str) {
    let error = compile(&format!("{BUDGET}{code}")).unwrap_err();
    assert!(format!("{error:#}").contains(why), "{error:#}");
}
#[test]
fn rejects_false_promises_impossible_inputs_and_wrong_examples() {
    rejects("fn bad(x:Budget,y:Budget)->_=x-y", "cannot prove");
    rejects(
        "fn bad(x:Budget,y:Budget)->_ requires x>=y ensures result >= x = x-y",
        "cannot prove",
    );
    rejects(
        "fn bad(x:Budget,y:Budget)->_ requires x>=10 requires x<=5 = x",
        "unsatisfiable",
    );
    rejects(
        "fn bad(x:Budget,y:Budget)->_ requires x<=y requires x>=8 requires y<=6 = x",
        "unsatisfiable",
    );
    rejects(
        "type Rate = finite(1,8)\nfn bad(x:Budget,y:Rate)->_ requires x<=y = x",
        "incompatible",
    );
    rejects("case frame(10,9)=2", "expected 2");
    rejects("case frame(10,11)=0", "got none");
}
#[test]
fn order_is_transitive_and_required_guards_always_run() {
    let p=Program::parse(&format!("{BUDGET}fn chain(x:Budget,y:Budget,z:Budget)->_ requires x>=y requires z<=y requires z>=2 ensures result<=x = x-z")).unwrap();
    let run = |x: &str, y: &str, z: &str| {
        p.run("chain", &[x.into(), y.into(), z.into()], false)
            .unwrap()
    };
    assert_eq!(run("10", "4", "2"), "8");
    assert_eq!(run("9", "8", "9"), "none");
    assert_eq!(run("9", "4", "1"), "none");
    assert_eq!(run("7", "7", "7"), "0");
    assert!(p.verify(true).is_ok());
    let rust = compile(BUDGET).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("budget.rs"), rust).unwrap();
    assert!(
        Command::new("rustc")
            .current_dir(tmp.path())
            .args(["--edition=2024", "--test", "-Dwarnings", "budget.rs"])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new(tmp.path().join("budget"))
            .status()
            .unwrap()
            .success()
    );
}
#[test]
fn failed_case_preserves_the_last_successful_build() {
    let t = tempfile::tempdir().unwrap();
    let source = t.path().join("source.trame");
    let build = || {
        Command::new(env!("CARGO_BIN_EXE_trame"))
            .env("XDG_CACHE_HOME", t.path())
            .arg("build")
            .arg(&source)
            .output()
            .unwrap()
    };
    fs::write(&source, BUDGET).unwrap();
    assert!(build().status.success());
    fs::write(&source, BUDGET.replace("= 7700", "= 8000")).unwrap();
    assert!(!build().status.success());
    assert_eq!(
        fs::read_to_string(t.path().join(".trame/source.trame/module.rs")).unwrap(),
        compile(BUDGET).unwrap()
    );
}
