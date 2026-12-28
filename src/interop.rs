//! A stable scalar ABI shared by C and Rust callers.
use crate::{language::Program, objects, output, sources};
use anyhow::{Context, Result, ensure};
use std::{fmt::Write as _, fs, path::Path, process::Command};

pub fn export(src: &Path, out: &Path) -> Result<serde_json::Value> {
    let source = sources::read(src)?;
    let p = Program::parse(&source)?;
    let objects = objects::build(&p, None)?;
    let mut h = String::from(
        "#ifndef TRAME_API_H\n#define TRAME_API_H\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n/* Rejected input and failed guards return NaN. */\n",
    );
    let mut rs = String::from("#[link(name=\"trame\",kind=\"static\")]\nunsafe extern \"C\" {\n");
    let mut safe = String::new();
    for name in objects.files.keys() {
        let f = p.function(name)?;
        let c = if f.params.is_empty() {
            "void".to_string()
        } else {
            vec!["double"; f.params.len()].join(", ")
        };
        writeln!(h, "double trame_{name}({c});")?;
        let names = (0..f.params.len())
            .map(|i| format!("x{i}"))
            .collect::<Vec<_>>();
        let params = names
            .iter()
            .map(|n| format!("{n}: f64"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(rs, "    fn trame_{name}({params}) -> f64;")?;
        writeln!(
            safe,
            "pub fn try_{name}({params}) -> Option<f64> {{\n    // SAFETY: the generated ABI only exchanges f64 values.\n    let value = unsafe {{ trame_{name}({}) }};\n    (!value.is_nan()).then_some(value)\n}}",
            names.join(", ")
        )?;
    }
    h.push_str("#ifdef __cplusplus\n}\n#endif\n#endif\n");
    rs.push_str("}\n");
    rs.push_str(&safe);
    let dest = out.file_name().context("missing export name")?;
    let parent = out
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let out = parent.join(dest);
    ensure!(
        !out.try_exists()? && !out.is_symlink(),
        "export needs a new directory"
    );
    let t = tempfile::tempdir_in(&parent)?;
    let dir = t.path();
    fs::write(dir.join("trame.h"), h)?;
    fs::write(dir.join("trame.rs"), rs)?;
    output(
        Command::new("ar")
            .arg("crs")
            .arg(dir.join("libtrame.a"))
            .args(objects.files.values()),
    )?;
    ensure!(
        sources::read(src)? == source,
        "source changed during export"
    );
    fs::rename(dir, &out)?;
    Ok(serde_json::json!({"symbols":objects.files.keys().collect::<Vec<_>>(),"directory":out}))
}
