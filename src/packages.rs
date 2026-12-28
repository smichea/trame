//! Offline, content-addressed vendoring. No build scripts or implicit network.
use crate::{digest, save, sources};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    name: String,
    version: String,
}
impl Manifest {
    fn check(&self) -> Result<()> {
        ensure!(
            !self.name.is_empty()
                && self
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')),
            "bad package name"
        );
        let v = self.version.split('.').collect::<Vec<_>>();
        ensure!(
            v.len() == 3
                && v.iter()
                    .all(|n| n.parse::<u32>().is_ok_and(|v| v.to_string() == *n)),
            "expected major.minor.patch"
        );
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    version: String,
    checksum: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lock {
    format: u32,
    packages: BTreeMap<String, Pin>,
}
fn load(root: &Path) -> Result<Lock> {
    let p = root.join("trame.lock");
    ensure!(!p.is_symlink(), "refusing lock symlink");
    if !p.try_exists()? {
        return Ok(Lock {
            format: 1,
            packages: Default::default(),
        });
    }
    let l: Lock = serde_json::from_slice(&fs::read(p)?)?;
    ensure!(l.format == 1, "unsupported lock format");
    for (name, pin) in &l.packages {
        Manifest {
            name: name.clone(),
            version: pin.version.clone(),
        }
        .check()?;
        ensure!(
            pin.checksum.len() == 64 && pin.checksum.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid checksum"
        )
    }
    Ok(l)
}
fn store(root: &Path) -> Result<PathBuf> {
    let p = root.join("trame-packages");
    ensure!(!p.is_symlink(), "refusing vendor symlink");
    Ok(p)
}
pub(crate) fn resolve(root: &Path, name: &str) -> Result<(PathBuf, String)> {
    let l = load(root)?;
    let pin = l
        .packages
        .get(name)
        .with_context(|| format!("unlocked package {name}"))?;
    let p = store(root)?.join(format!("{}.trame", pin.checksum));
    ensure!(
        !p.is_symlink() && digest(fs::read(&p)?) == pin.checksum,
        "corrupt package {name}"
    );
    Ok((p, pin.checksum.clone()))
}
pub fn command(args: &[String]) -> Result<Value> {
    let [op, project, rest @ ..] = args else {
        bail!("expected pkg command and directory")
    };
    let path = Path::new(project);
    if op == "init" {
        let [name, version] = rest else {
            bail!("expected package name and version")
        };
        let manifest = Manifest {
            name: name.clone(),
            version: version.clone(),
        };
        manifest.check()?;
        fs::create_dir(path)?;
        save(
            &path.join("trame-package.json"),
            &serde_json::to_vec_pretty(&manifest)?,
        )?;
        save(&path.join("lib.trame"), b"")?;
        return Ok(json!({"initialized":name,"version":version}));
    }
    let root = path.canonicalize()?;
    ensure!(root.is_dir(), "expected project directory");
    let guard = fs::File::open(&root)?;
    guard.lock()?;
    let mut lock = load(&root)?;
    match (op.as_str(), rest) {
        ("list", []) => return Ok(serde_json::to_value(lock)?),
        ("verify", []) => {
            for name in lock.packages.keys() {
                resolve(&root, name)?;
            }
            return Ok(json!({"ok":true,"packages":lock.packages.len()}));
        }
        ("remove", [name]) => {
            lock.packages.remove(name).context("unknown package")?;
        }
        ("add" | "update", [source]) => {
            let dir = Path::new(source).canonicalize()?;
            ensure!(dir != root, "cannot install the project into itself");
            let manifest: Manifest =
                serde_json::from_slice(&fs::read(dir.join("trame-package.json"))?)?;
            manifest.check()?;
            // Capture the complete graph, including transitive dependencies, by value.
            let text = sources::read(&dir.join("lib.trame"))?;
            ensure!(!text.trim().is_empty(), "empty package");
            let checksum = digest(&text);
            let old = lock.packages.get(&manifest.name);
            if op == "update" {
                ensure!(old.is_some(), "add the package first")
            }
            if let Some(old) = old {
                ensure!(
                    old.version != manifest.version || old.checksum == checksum,
                    "package contents changed without a version bump"
                );
                ensure!(
                    op == "update" || old.version == manifest.version,
                    "use pkg update to change the pin"
                )
            }
            let storage = store(&root)?;
            fs::create_dir_all(&storage)?;
            let dest = storage.join(format!("{checksum}.trame"));
            if dest.try_exists()? {
                ensure!(
                    !dest.is_symlink() && digest(fs::read(&dest)?) == checksum,
                    "corrupt cached package"
                )
            } else {
                save(&dest, text.as_bytes())?
            }
            lock.packages.insert(
                manifest.name,
                Pin {
                    version: manifest.version,
                    checksum,
                },
            );
        }
        _ => bail!("expected pkg init|add|update|remove|list|verify"),
    }
    save(&root.join("trame.lock"), &serde_json::to_vec_pretty(&lock)?)?;
    Ok(serde_json::to_value(lock)?)
}

pub fn standard(name: &str) -> Result<&'static str> {
    Ok(match name {
        "collections" => include_str!("../std/collections.trame"),
        "stats" => include_str!("../std/stats.trame"),
        "units" => include_str!("../std/units.trame"),
        _ => bail!("unknown standard library {name}"),
    })
}
