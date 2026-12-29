//! Link cached ELF objects and the prebuilt runtime. No external frontend.
use crate::{
    backend, digest,
    language::{self, Program},
    objects, output, save,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path, process::Command};

pub fn build(path: &Path, entry: &str, out: &Path, static_link: bool) -> Result<Value> {
    if entry == "main" && crate::proposal::blocks(&crate::sources::read(path)?) {
        return app(path, out, static_link);
    }
    link(path, Some(entry), out, static_link)
}
pub fn app(path: &Path, out: &Path, static_link: bool) -> Result<Value> {
    link(path, None, out, static_link)
}
fn link(path: &Path, entry: Option<&str>, out: &Path, static_link: bool) -> Result<Value> {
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
    let dir = language::cache_root()?.join("objects");
    let (main, recompiled, objects) = if let Some(name) = entry {
        let program = Program::parse(&source)?;
        let objects = objects::build(&program, Some(name))?;
        let f = program.function(name)?;
        let domains = f
            .params
            .iter()
            .map(|(_, t)| program.domain(t))
            .collect::<Result<Vec<_>>>()?;
        let key = serde_json::to_string(&(name, domains))?;
        let (main, written) =
            objects::materialize(&dir, &key, &objects.target, "launcher", || {
                backend::launcher(&program, name)
            })?;
        (main, written, objects)
    } else {
        let a = crate::application::Application::compile(&source)?;
        let target = objects::compiler();
        let (main, written) =
            objects::materialize(&dir, &a.names[0], &target, "app-launcher", || {
                backend::app_main(&a)
            })?;
        let mut objects = objects::Objects {
            compiled: vec![],
            reused: vec![],
            files: Default::default(),
            target,
        };
        let mut pending = vec![0];
        let mut visited = std::collections::BTreeSet::new();
        while let Some(i) = pending.pop() {
            if !visited.insert(i) {
                continue;
            }
            let name = a.names[i].clone();
            for instruction in &a.functions[i] {
                if let crate::application::Ins::Call(next) = instruction {
                    pending.push(*next)
                }
            }
            let material = backend::key(&a, i)?;
            let (file, built) =
                objects::materialize(&dir, &material, &objects.target, "block", || {
                    backend::app_unit(&a, i)
                })?;
            objects.files.insert(name.clone(), file);
            if built {
                objects.compiled.push(name)
            } else {
                objects.reused.push(name)
            }
        }
        (main, written, objects)
    };
    let entry = entry.unwrap_or("main");
    let rt = backend::RUNTIME;
    let checksum = digest(rt);
    let archive = dir.join(format!("{checksum}.a"));
    if fs::read(&archive)
        .ok()
        .is_none_or(|b| digest(b) != checksum)
    {
        save(&archive, rt)?;
    }
    let key = digest(serde_json::to_vec(&(
        &objects.files,
        &main,
        static_link,
        checksum,
    ))?);
    let linked = existing.is_none() || previous.as_ref().is_none_or(|p| p["key"] != key);
    if linked {
        let work = tempfile::tempdir_in(&parent)?;
        let dest = work.path().join("app");
        let mut cmd = Command::new("gcc");
        if static_link {
            cmd.arg("-static");
        }
        output(
            cmd.arg(main)
                .args(objects.files.values())
                .arg(archive)
                .args([
                    "-Wl,--gc-sections",
                    "-Wl,-z,noexecstack",
                    "-lm",
                    "-lpthread",
                    "-ldl",
                    "-lrt",
                    "-lutil",
                ])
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
        json!({"backend":"cranelift","entry":entry,"output":out,"static":static_link,"linked":linked,
        "compiled":objects.compiled,"reused":objects.reused,"launcher_compiled":recompiled}),
    )
}
