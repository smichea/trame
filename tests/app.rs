use std::process::Command;
use trame::application::Application;
#[test]
fn arrays_records_specialization_and_copy_on_write() {
    let r = Command::new(env!("CARGO_BIN_EXE_trame"))
        .args(["app", "run", "examples/collections.trame"])
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(r.stdout, b"new=12\n12\n");
    Application::compile(
        "fn main(){let mut x=0;while x<4{x=x+1;} check(x==4 && (true || 1/0==0));}",
    )
    .unwrap()
    .run(&[])
    .unwrap();
}
#[test]
fn rejects_bad_types_and_traps_bad_values() {
    for body in [
        "let x=[1,true];",
        "let x=[1]; x[0]=1;",
        "let x=1; x=2;",
        "let mut x=[1];push(x,false);",
        "let z=if true {1}else{false};",
        "print(f(2,true));",
        "let x=3; print(x.a);",
    ] {
        assert!(
            Application::compile(&format!("fn f<T>(x:T,y:T)->T{{x}} fn main(){{{body}}}")).is_err(),
            "{body}"
        );
    }
    for e in ["[1][1]", "[2][-1]", "1/0", "sqrt(-1)", "[0][0.5]"] {
        let src = format!("fn main(){{print({e});}}");
        assert!(Application::compile(&src).unwrap().run(&[]).is_err());
    }
}
#[cfg(target_os = "linux")]
#[test]
#[ignore = "host linker"]
fn compiler_and_static_apps_work_with_no_clang_or_rust_in_path() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    for tool in ["gcc", "ld"] {
        symlink(format!("/usr/bin/{tool}"), p.join(tool)).unwrap()
    }
    for (name, file, how, entry, args, expected) in [
        (
            "collections",
            "examples/collections.trame",
            "app",
            "build",
            vec![],
            b"new=12\n12\n".to_vec(),
        ),
        (
            "budget",
            "examples/budget.trame",
            "native",
            "frame",
            vec!["12", "4"],
            b"8\n".to_vec(),
        ),
    ] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_trame"));
        c.env("PATH", p).env("XDG_CACHE_HOME", p);
        if how == "app" {
            c.args(["app", entry, file]);
        } else {
            c.args(["native", file, entry]);
        }
        let out = c.arg(p.join(name)).arg("--static").output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let run = Command::new(p.join(name))
            .env_clear()
            .args(args)
            .output()
            .unwrap();
        assert!(run.status.success());
        assert_eq!(run.stdout, expected);
    }
}
