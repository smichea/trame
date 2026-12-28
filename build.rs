use std::{env, path::PathBuf, process::Command};

fn main() {
    // Bootstrap the runtime once. Compiling a Trame program needs no Rust toolchain.
    for path in [
        "runtime/native.rs",
        "src/application/runtime.rs",
        "Cargo.lock",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("libtrame_rt.a");
    let status = Command::new(env::var_os("RUSTC").unwrap())
        .args([
            "--edition=2024",
            "--crate-type=staticlib",
            "--crate-name=trame_rt",
            "-Copt-level=2",
            "-Cpanic=abort",
            "-Crelocation-model=pic",
            "--target",
        ])
        .arg(env::var_os("TARGET").unwrap())
        .arg("runtime/native.rs")
        .arg("-o")
        .arg(out)
        .status()
        .expect("build native runtime");
    assert!(status.success(), "cannot build Trame runtime");
}
