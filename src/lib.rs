//! Rust workspace analysis and a checked numerical compiler.
mod backend;
use anyhow::{Context, Result, ensure};
use std::process::Command;

pub mod coverage;
pub mod emit;
#[cfg(feature = "gpu")]
mod gpu;
pub mod graph;
pub mod impact;
pub mod kernel;
pub mod language;
pub mod lsp;
pub mod perf;
pub mod project;
pub mod report;
pub mod sources;

fn output(cmd: &mut Command) -> Result<Vec<u8>> {
    let result = cmd
        .output()
        .with_context(|| format!("could not start {cmd:?}"))?;
    ensure!(
        result.status.success(),
        "{cmd:?} exited with {}\n{}\n{}",
        result.status,
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(result.stdout)
}

pub fn digest(bytes: impl AsRef<[u8]>) -> String {
    blake3::hash(bytes.as_ref()).to_hex().to_string()
}

pub fn save(path: &std::path::Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(data)?;
    tmp.as_file_mut().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
pub mod application;
pub mod assistant;
pub mod interop;
pub mod native;
pub mod objects;
pub mod packages;
pub mod proposal;
pub mod validation;
