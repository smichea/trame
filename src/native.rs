//! Produce a standalone CLI for one pure entry point. The generated
//! translation unit is only for process I/O. Arithmetic comes from Trame IR.
use crate::{
    digest,
    language::{self, Program},
    objects, output, save,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fmt::Write as _, fs, io::Write as _, path::Path, process::Command};

fn launcher(module: &Program, entry: &str) -> Result<String> {
    let f = module.function(entry)?;
    ensure!(!f.env, "native entry must be pure");
    let types = if f.params.is_empty() {
        "void".to_string()
    } else {
        vec!["double"; f.params.len()].join(", ")
    };
    let mut c = format!(
        r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
extern double trame_{entry}({types});
int main(int argc, char **argv) {{
    if (argc != {}) {{ fputs("wrong argument count\n",stderr); return 2; }}
"#,
        f.params.len() + 1
    );
    let mut args = vec![];
    for (i, (name, ty)) in f.params.iter().enumerate() {
        let d = module.domain(ty)?;
        let max = if d.finite {
            format!("{:?}", d.max.unwrap_or(f64::MAX))
        } else {
            "INFINITY".to_string()
        };
        let min = d.min;
        writeln!(
            c,
            r#"    const char *s{i}=argv[{}];
    char *end{i};
    double x{i}=strtod(s{i},&end{i});
    if (s{i}==end{i} || *end{i} || (strspn(s{i},"0123456789.+-eE")!=strlen(s{i}) && strcmp(s{i},"inf"))
        || (!isfinite(x{i}) && strcmp(s{i},"inf")) || !(x{i}>={min:?} && x{i}<={max})) {{
        fputs("invalid {name} for {ty}\n",stderr); return 2;
    }}"#,
            i + 1
        )?;
        args.push(format!("x{i}"));
    }
    writeln!(
        c,
        r#"    double result=trame_{entry}({});
    if (isnan(result)) puts("none"); else printf("%.17g\n",result);
    return 0;
}}"#,
        args.join(", ")
    )?;
    Ok(c)
}

pub fn build(path: &Path, entry: &str, out: &Path, static_link: bool) -> Result<Value> {
    let path = path.canonicalize()?;
    let parent = out
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let out = parent.join(out.file_name().context("missing output name")?);
    ensure!(
        path != out && !out.is_symlink(),
        "refusing source or symlink output"
    );
    let state = parent.join(".trame").join("native");
    fs::create_dir_all(&state)?;
    let id = digest(out.as_os_str().as_encoded_bytes());
    let owner = digest(path.as_os_str().as_encoded_bytes());
    let lock = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(state.join(format!("{id}.lock")))?;
    lock.lock()?;
    let manifest = state.join(format!("{id}.json"));
    let previous = fs::read(&manifest)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let existing = if out.try_exists()? {
        Some(digest(fs::read(&out)?))
    } else {
        None
    };
    if let Some(hash) = &existing {
        ensure!(
            previous
                .as_ref()
                .is_some_and(|p| p["owner"] == owner && p["digest"] == *hash),
            "refusing to overwrite an unrelated or modified executable"
        );
    }
    let source = crate::sources::read(&path)?;
    let program = Program::parse(&source)?;
    let c = launcher(&program, entry)?;
    let objects = objects::build(&program, Some(entry))?;
    let dir = language::cache_root()?.join("objects");
    let (main, recompiled) = objects::materialize(&dir, &c, &objects.target, "c")?;
    let key = digest(serde_json::to_vec(&(&objects.files, &main, static_link))?);
    let linked = existing.is_none() || previous.as_ref().is_none_or(|p| p["key"] != key);
    if linked {
        let work = tempfile::tempdir_in(&parent)?;
        let dest = work.path().join("app");
        let mut cmd = Command::new("clang");
        if static_link {
            cmd.arg("-static");
        }
        output(
            cmd.arg(main)
                .args(objects.files.values())
                .arg("-o")
                .arg(&dest),
        )?;
        let data = fs::read(&dest)?;
        ensure!(!data.is_empty(), "linker produced empty output");
        let mut staged = tempfile::NamedTempFile::new_in(&parent)?;
        staged.write_all(&data)?;
        staged
            .as_file()
            .set_permissions(fs::metadata(dest)?.permissions())?;
        staged.as_file().sync_all()?;
        ensure!(
            crate::sources::read(&path)? == source,
            "source changed during compilation"
        );
        if let Some(hash) = existing {
            ensure!(
                !out.is_symlink() && digest(fs::read(&out)?) == hash,
                "output changed during link"
            );
            staged.persist(&out)?;
        } else {
            staged.persist_noclobber(&out)?;
        }
        save(
            &manifest,
            &serde_json::to_vec(&json!({"key":key,"owner":owner,"digest":digest(&data)}))?,
        )?;
    }
    Ok(
        json!({"entry":entry,"output":out,"static":static_link,"linked":linked,
        "compiled":objects.compiled,"reused":objects.reused,"launcher_compiled":recompiled}),
    )
}
