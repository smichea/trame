use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn member(root: &Path, name: &str, extra: &str) {
    let dir = root.join(name);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2024'\n{extra}\n"),
    )
    .unwrap();
}

fn fixture() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nresolver='3'\nmembers=['base','app','mixed','plain']",
    )
    .unwrap();
    member(root, "base", "");
    member(root, "app", "[dependencies]\nbase={path='../base'}");
    member(root, "mixed", "");
    member(root, "plain", "");
    fs::write(root.join("shared.txt"), "v1").unwrap();
    fs::write(
        root.join("trame.workspace"),
        "@workspace\n@input shared.txt\n",
    )
    .unwrap();
    fs::write(
        root.join("base/src/lib.rs"),
        "pub fn size()->u32{2}\n#[test] fn positive(){assert!(size()>0);}\n#[test] fn extra(){}",
    )
    .unwrap();
    fs::write(
        root.join("app/src/main.rs"),
        "fn main(){}\n#[test] fn consumer(){assert!(base::size()>0);}",
    )
    .unwrap();
    for (file, function) in [("lib.rs", "library_value"), ("main.rs", "binary_value")] {
        fs::write(root.join("mixed/src").join(file),format!("{}fn {function}()->i32{{7}}\n#[test] fn same(){{assert_eq!({function}(),7);}}\n#[test] fn other(){{}}\n#[test] #[ignore] fn later(){{}}",if file=="main.rs"{"fn main(){}\n"}else{""})).unwrap();
    }
    fs::write(root.join("plain/src/lib.rs"), "pub fn flag()->bool{true}").unwrap();
    for name in ["mixed", "plain"] {
        fs::create_dir(root.join(name).join("tests")).unwrap();
        fs::write(
            root.join(name).join("tests/check.rs"),
            "#[test] fn integration(){}",
        )
        .unwrap();
    }
    assert!(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    t
}

fn cli(root: &Path, args: &[&str], ok: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_trame"))
        .current_dir(root)
        .args(["daily", "."])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        out.status.success(),
        ok,
        "{:?} {} {}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap_or_default()
}

#[test]
fn workspace_tracks_new_members_and_rejects_bad_filters() {
    let tmp = fixture();
    let root = tmp.path();
    assert_eq!(cli(root, &["check"], true)["count"], 4);
    assert_eq!(cli(root, &["check", "app"], true)["count"], 1);
    cli(root, &["local", "typo"], false);
    cli(root, &["check", "app", "app"], false);
    assert_eq!(
        cli(root, &["status"], true)["packages"]["mixed"]["strategy"],
        "unrecorded"
    );
    let cold = cli(root, &["local", "plain"], true);
    assert_eq!(cold["packages"]["plain"]["tests"]["integration_run"], 1);
    assert_eq!(
        cold["packages"]["plain"]["tests"]["fallback"],
        "missing reference"
    );
    fs::write(root.join("trame.workspace"), "@workspace\n@input ../other").unwrap();
    cli(root, &["check"], false);
    fs::write(root.join("trame.workspace"), "@workspace\n@exclude base").unwrap();
    cli(root, &["check"], false);
    for line in [
        "@input absent",
        "@exclude base/src",
        "@exclude base/src/lib.rs",
    ] {
        fs::write(
            root.join("trame.workspace"),
            format!("@workspace\n{line}\n"),
        )
        .unwrap();
        cli(root, &["check"], false);
    }
    fs::write(
        root.join("trame.workspace"),
        "@workspace\n@exclude base/out",
    )
    .unwrap();
    cli(root, &["check"], true);
}

#[test]
#[ignore = "uses llvm-cov and llvm-profdata"]
fn unit_binary_and_integration_targets_keep_distinct_names_and_failures() {
    let tmp = fixture();
    let root = tmp.path();
    let recorded = cli(root, &["record"], true);
    let pkgs = &recorded["packages"];
    assert_eq!(pkgs["mixed"]["coverage"]["active"], 4);
    assert_eq!(pkgs["mixed"]["coverage"]["ignored"], 2);
    assert_eq!(pkgs["plain"]["strategy"], "cargo");
    assert_eq!(pkgs["app"]["coverage"]["active"], 1);
    assert_eq!(
        cli(root, &["local"], true)["packages"]["mixed"]["tests"]["unchanged"],
        true
    );
    let file = root.join("mixed/src/main.rs");
    let original = fs::read_to_string(&file).unwrap();
    fs::write(&file, original.replace("{7}", "{6+1}")).unwrap();
    let r = cli(root, &["local"], true);
    let tests = &r["packages"]["mixed"]["tests"];
    assert_eq!(tests["integration_run"], 1);
    assert_eq!(tests["selected_run"], 2, "{tests}");
    assert_eq!(tests["total"], 5);
    assert_eq!(
        tests["selected"],
        serde_json::json!(["bin:mixed::same", "test:check::integration"])
    );
    assert_eq!(r["packages"]["base"]["tests"]["unchanged"], true);
    fs::write(&file, original.replace("{7}", "{6}")).unwrap();
    let r = cli(root, &["certify", "mixed"], false);
    let tests = &r["packages"]["mixed"]["tests"];
    assert_eq!(tests["failures"], serde_json::json!(["bin:mixed::same"]));
    assert_eq!(tests["missed"], serde_json::json!([]));
    assert_eq!(tests["reference_run"], 5);
    let catalog = root.join("target/trame/workspace/catalog.json");
    let before = fs::read(&catalog).unwrap();
    cli(root, &["record", "mixed"], false);
    assert_eq!(fs::read(&catalog).unwrap(), before);
    fs::write(&file, original).unwrap();
    let base = root.join("base/src/lib.rs");
    fs::write(
        &base,
        fs::read_to_string(&base).unwrap().replace("{2}", "{3}"),
    )
    .unwrap();
    let r = cli(root, &["quick"], true);
    assert_eq!(r["packages"]["base"]["tests"]["selected_run"], 1);
    assert_eq!(r["packages"]["app"]["tests"]["selected_run"], 1);
    assert!(r["packages"]["app"]["tests"]["fallback"].is_string());
    assert_eq!(r["packages"]["mixed"]["tests"]["unchanged"], true);
    fs::write(root.join("shared.txt"), "v2").unwrap();
    let r = cli(root, &["local", "mixed", "plain"], true);
    assert_eq!(r["packages"]["mixed"]["tests"]["selected_run"], 5);
    assert_eq!(r["packages"]["plain"]["tests"]["integration_run"], 1);
    cli(root, &["record", "plain"], true);
    let r = cli(root, &["status"], true);
    assert_eq!(r["packages"]["plain"]["unchanged"], true);
    assert_eq!(r["packages"]["mixed"]["unchanged"], false);
    fs::write(root.join("shared.txt"), "v1").unwrap();
    let key = pkgs["mixed"]["coverage"]["snapshot"].as_str().unwrap();
    let snapshot = root
        .join("target/trame/workspace")
        .join(format!("{key}.json"));
    fs::write(snapshot, "damaged").unwrap();
    cli(root, &["local", "mixed"], false);
}
