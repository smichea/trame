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
        let (first, rest) = code.split_once('\n').unwrap();
        fs::write(pkg.join("types.trame"), first).unwrap();
        fs::write(
            pkg.join("time.trame"),
            format!("use \"types.trame\"\n{rest}"),
        )
        .unwrap();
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
    let types = p.join("a/types.trame");
    let original = fs::read_to_string(&types).unwrap();
    fs::write(&types, original.replace("unit frame", "unit metre")).unwrap();
    assert!(trame::impact::daily(p, "check").is_err());
    fs::write(&types, original).unwrap();
    fs::write(p.join("b/src/lib.rs"), "").unwrap();
    assert!(trame::impact::daily(p, "check").is_err());
}
