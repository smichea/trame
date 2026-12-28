//! Local development tools for Rust workspaces.
use anyhow::{Context, Result, ensure};
use std::process::Command;

pub mod coverage;
pub mod graph;
pub mod language;
pub mod perf;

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
