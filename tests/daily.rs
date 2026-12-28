use std::{fs, process::Command};
#[test]
fn daily_checks_every_package_and_rejects_stale_generated_rust() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    fs::write(
        p.join("Cargo.toml"),
        "[workspace]\nresolver='3'\nmembers=['a','b']",
    )
    .unwrap();
    for name in ["a", "b"] {
        let pkg = p.join(name);
        fs::create_dir_all(pkg.join("src")).unwrap();
        fs::write(
            pkg.join("Cargo.toml"),
            format!("[package]\nname='{name}'\nversion='1.0.0'\nedition='2024'"),
        )
        .unwrap();
        let code = "type Count = finite(0) unit frame\ntype Rate = finite(1) unit frame_per_second\ntype Time = finite(0) unit second\nfn seconds(x:Count,y:Rate)->Time=x/y\ncase seconds(2,2)=1";
        fs::write(pkg.join("time.trame"), code).unwrap();
        fs::write(
            pkg.join("src/lib.rs"),
            trame::language::compile(code).unwrap(),
        )
        .unwrap();
        assert!(
            trame::language::compile(&code.replace("frame_per_second", "metre_per_second"))
                .is_err()
        );
    }
    fs::write(
        p.join("trame.workspace"),
        "a time.trame src/lib.rs\nb time.trame src/lib.rs",
    )
    .unwrap();
    assert!(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(p)
            .status()
            .unwrap()
            .success()
    );
    let r = trame::impact::daily(p, "check").unwrap();
    assert_eq!(r["packages"].as_object().unwrap().len(), 2);
    fs::write(p.join("b/src/lib.rs"), "").unwrap();
    assert!(trame::impact::daily(p, "check").is_err());
}
