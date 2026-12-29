use serde_json::{Value, json};
use std::{fs, process::Command};
#[test]
#[ignore = "native object toolchain"]
fn two_projects_share_objects_and_relink_only_changed_closure() {
    let tmp = tempfile::tempdir().unwrap();
    let build = |dir: &str, body: &str| {
        let p = tmp.path().join(dir);
        fs::create_dir_all(p.join("lib")).unwrap();
        fs::write(p.join("lib/types.trame"), "type Value = finite(0, 100)").unwrap();
        fs::write(
            p.join("lib/select.trame"),
            format!("use \"types.trame\"\nfn pick(x:Value,y:Value)->_={body}"),
        )
        .unwrap();
        fs::write(p.join("main.trame"),"use \"lib/types.trame\"\nuse \"lib/select.trame\"\nfn run(x:Value,y:Value)->_=pick(x,y)").unwrap();
        let r = Command::new(env!("CARGO_BIN_EXE_trame"))
            .current_dir(&p)
            .env("XDG_CACHE_HOME", tmp.path())
            .args(["native", "main.trame", "run", "result"])
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let result = Command::new(p.join("result"))
            .args(["7", "2"])
            .output()
            .unwrap();
        assert_eq!(result.stdout, if body == "x" { b"7\n" } else { b"2\n" });
        serde_json::from_slice::<Value>(&r.stdout).unwrap()
    };
    assert_eq!(build("a", "x")["compiled"], json!(["pick", "run"]));
    assert_eq!(build("b", "x")["reused"], json!(["pick", "run"]));
    let e = build("a", "y");
    assert_eq!(e["compiled"], json!(["pick"]));
    assert_eq!(e["reused"], json!(["run"]));
    assert_eq!(build("b", "x")["linked"], false);
}
#[test]
fn rejects_cycles_conflicts_and_outside_imports() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("app");
    fs::create_dir(&p).unwrap();
    let file = p.join("main.trame");
    fs::write(t.path().join("secret.trame"), "type V = finite(0)").unwrap();
    for dep in ["main.trame", "../secret.trame"] {
        fs::write(&file, format!("use \"{dep}\"")).unwrap();
        assert!(trame::sources::read(&file).is_err());
    }
    fs::write(p.join("b.trame"), "type V = finite(1)").unwrap();
    fs::write(&file, "use \"b.trame\"\ntype V = finite(0)").unwrap();
    assert!(trame::language::compile(&trame::sources::read(&file).unwrap()).is_err());
}
#[test]
#[ignore = "host linker"]
fn application_changes_rebuild_only_the_changed_specialization() {
    let d = tempfile::tempdir().unwrap();
    let build = |dir: &str, delta: usize| {
        let p = d.path().join(dir);
        fs::create_dir_all(&p).unwrap();
        fs::write(
            p.join("main.trame"),
            "use \"lib.trame\"\nfn main(){print(adjust(7));}",
        )
        .unwrap();
        fs::write(
            p.join("lib.trame"),
            format!("fn adjust(x:Num)->Num{{x+{delta}}}\nfn spare()->Bool{{false}}"),
        )
        .unwrap();
        let r = Command::new(env!("CARGO_BIN_EXE_trame"))
            .current_dir(&p)
            .env("XDG_CACHE_HOME", d.path())
            .args(["app", "build", "main.trame", "out"])
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let run = Command::new(p.join("out")).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&run.stdout).trim(),
            (7 + delta).to_string()
        );
        serde_json::from_slice::<Value>(&r.stdout).unwrap()
    };
    assert_eq!(build("a", 1)["compiled"].as_array().unwrap().len(), 2);
    assert_eq!(build("b", 1)["compiled"], json!([]));
    let edit = build("a", 2);
    assert_eq!(edit["compiled"], json!(["adjust[Num]"]));
    assert_eq!(edit["reused"], json!(["main[]"]));
    assert_eq!(edit["launcher_compiled"], false);
    assert_eq!(build("a", 2)["linked"], false);
}
