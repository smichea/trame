use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use trame::graph::{Graph, Plan, from_git};

const GRAPH: &str = r#"{"version":1,"packages":{
"root":{"directory":"","dependencies":[]},
"base":{"directory":"parts/base","dependencies":["client"]},
"adapter":{"directory":"parts/base/adapter","dependencies":["base"]},
"client":{"directory":"apps/client","dependencies":["adapter","shared"]},
"shared":{"directory":"parts/other","dependencies":[]}}}"#;

fn plan(files: &[&str]) -> Plan {
    Graph::read(GRAPH.as_bytes())
        .unwrap()
        .plan(&files.iter().map(PathBuf::from).collect::<Vec<_>>())
}

#[test]
fn closures_are_stable_across_cycles_and_nested_packages() {
    let g = Graph::read(GRAPH.as_bytes()).unwrap();
    assert_eq!(Graph::read(&serde_json::to_vec(&g).unwrap()).unwrap(), g);
    let selected = plan(&["parts/base/adapter/src/a.rs"]);
    let Plan::Packages(ref map) = selected else {
        panic!()
    };
    assert_eq!(map.len(), 3);
    assert_eq!(map["base"], ["adapter", "client", "base"]);
    assert_eq!(
        selected.arguments(),
        [
            "test", "--frozen", "-p", "adapter", "-p", "base", "-p", "client"
        ]
    );
    let Plan::Packages(chains) = plan(&["parts/other/src/lib.rs", "parts/base/src/lib.rs"]) else {
        panic!()
    };
    assert_eq!(chains["client"], ["shared", "client"]);
    assert_eq!(chains["base"], ["base"]);
}

#[test]
fn shared_unknown_and_ambiguous_inputs_do_not_prune() {
    for file in [
        "Cargo.toml",
        "Cargo.lock",
        ".cargo/config.toml",
        "parts/base/build.rs",
        "parts/base/Cargo.toml",
        "shared.inc",
        "../src/file.rs",
        "/abs.rs",
        "rust-toolchain.toml",
        "parts/base/../../src/main.rs",
    ] {
        assert!(
            matches!(plan(&["apps/client/src/a.rs", file]), Plan::Workspace(_)),
            "{file}"
        );
    }
    assert_eq!(plan(&[]), Plan::Unchanged);
    assert_eq!(
        plan(&["src/lib.rs"]).arguments(),
        ["test", "--frozen", "-p", "root"]
    );
}

#[test]
fn invalid_snapshots_are_rejected() {
    for data in [
        GRAPH.replace("1,", "2,"),
        GRAPH.replace("parts/base", "../base"),
        GRAPH.replace("[\"adapter\",", "[\"missing\","),
        GRAPH.replace("parts/other", "parts/base"),
    ] {
        assert!(Graph::read(data.as_bytes()).is_err());
    }
}

fn git(dir: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .current_dir(dir)
            .args(args)
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn detects_cross_package_moves_untracked_and_staged_files() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    git(p, &["init", "-q"]);
    fs::create_dir_all(p.join("parts/other")).unwrap();
    fs::create_dir_all(p.join("src")).unwrap();
    fs::write(p.join("parts/other/a.rs"), "a").unwrap();
    git(p, &["add", "."]);
    git(
        p,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    let graph = Graph::read(GRAPH.as_bytes()).unwrap();
    assert_eq!(from_git(p, &graph).unwrap(), Plan::Unchanged);
    git(p, &["mv", "parts/other/a.rs", "src/b.rs"]);
    let Plan::Packages(chains) = from_git(p, &graph).unwrap() else {
        panic!()
    };
    assert!(chains.contains_key("root") && chains.contains_key("shared"));
    fs::write(p.join("new.txt"), "b").unwrap();
    assert!(matches!(from_git(p, &graph).unwrap(), Plan::Workspace(_)));
}
