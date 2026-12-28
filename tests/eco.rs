use std::{fs, path::Path, process::Command};
const T: &str = env!("CARGO_BIN_EXE_trame");
fn run(dir: &Path, tool: &str, args: &[&str], ok: bool) -> String {
    let r = Command::new(tool)
        .current_dir(dir)
        .args(args)
        .env("XDG_CACHE_HOME", dir)
        .output()
        .unwrap();
    assert_eq!(
        r.status.success(),
        ok,
        "{args:?} {}",
        String::from_utf8_lossy(&r.stderr)
    );
    String::from_utf8(r.stdout).unwrap()
}
#[test]
fn packages_are_pinned_checked_offline_and_replace_only_by_update() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path();
    let ok = |args: &[&str]| run(dir, T, args, true);
    ok(&["pkg", "init", "lib", "tools", "1.0.0"]);
    let lib = dir.join("lib/lib.trame");
    fs::write(&lib, "fn twice(x: Num) -> Num {x*2}").unwrap();
    ok(&["pkg", "add", ".", "lib"]);
    ok(&["pkg", "verify", "."]);
    let app = dir.join("app.trame");
    fs::write(&app,"use \"pkg:tools\"\nuse \"std:stats\"\nuse \"std:collections\"\nfn main(){let a=[7,2,1,6];print(twice(median(a)));check(first(a)==7);}").unwrap();
    assert_eq!(ok(&["app", "run", "app.trame"]), "8\n");
    fs::write(&lib, "fn twice(x: Num) -> Num {x+x}").unwrap();
    run(dir, T, &["pkg", "update", ".", "lib"], false);
    fs::write(
        dir.join("lib/trame-package.json"),
        r#"{"name":"tools","version":"1.0.1"}"#,
    )
    .unwrap();
    run(dir, T, &["pkg", "add", ".", "lib"], false);
    ok(&["pkg", "update", ".", "lib"]);
    fs::remove_dir_all(dir.join("lib")).unwrap();
    assert_eq!(ok(&["app", "run", "app.trame"]), "8\n");
    for f in fs::read_dir(dir.join("trame-packages")).unwrap() {
        fs::write(f.unwrap().path(), "changed").unwrap();
    }
    run(dir, T, &["pkg", "verify", "."], false);
    run(dir, T, &["app", "check", "app.trame"], false);
    ok(&["pkg", "remove", ".", "tools"]);
    run(dir, T, &["app", "check", "app.trame"], false);
}
#[test]
#[ignore = "host C and Rust compilers"]
fn rust_and_c_consume_the_same_native_library() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    fs::write(d.join("units.trame"), "use \"std:units\"\n").unwrap();
    run(d, T, &["export", "units.trame", "api"], true);
    run(d, T, &["export", "units.trame", "api"], false);
    fs::write(d.join("test.c"),r#"#include "api/trame.h"
#include <math.h>
int main(void){return !(trame_elapsed(120,60)==2 && isnan(trame_elapsed(12,0)) && isnan(trame_elapsed(-1,1)));}"#).unwrap();
    run(
        d,
        "gcc",
        &[
            "-Wall", "-Werror", "test.c", "-Lapi", "-ltrame", "-o", "from-c",
        ],
        true,
    );
    run(d, "./from-c", &[], true);
    fs::write(
        d.join("test.rs"),
        r#"include!("api/trame.rs");
 fn main(){assert_eq!(try_elapsed(120.,60.),Some(2.));assert_eq!(try_elapsed(10.,0.),None);}"#,
    )
    .unwrap();
    run(
        d,
        "rustc",
        &[
            "--edition=2024",
            "-Dwarnings",
            "test.rs",
            "-L",
            "api",
            "-o",
            "from-rust",
        ],
        true,
    );
    run(d, "./from-rust", &[], true);
}
