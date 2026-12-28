//! Declared edges are a conservative starting point. Execution coverage is
//! used separately to rank individual tests, never to drop an edge here.
use crate::output;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Graph {
    version: u32,
    pub packages: BTreeMap<String, Package>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Package {
    pub(crate) directory: PathBuf,
    pub(crate) dependencies: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    packages: Vec<Member>,
}
#[derive(Deserialize)]
struct Member {
    name: String,
    manifest_path: PathBuf,
    dependencies: Vec<Dependency>,
}
#[derive(Deserialize)]
struct Dependency {
    name: String,
    path: Option<PathBuf>,
}

#[derive(Debug, PartialEq)]
pub enum Plan {
    Unchanged,
    Workspace(String),
    // One shortest explanation from a changed package to each consumer.
    Packages(BTreeMap<String, Vec<String>>),
}

fn relative(p: &Path) -> bool {
    p.components().all(|c| matches!(c, Component::Normal(_)))
}

impl Graph {
    pub fn scan(root: &Path) -> Result<Self> {
        let json = output(Command::new("cargo").current_dir(root).args([
            "metadata",
            "--frozen",
            "--no-deps",
            "--format-version",
            "1",
        ]))?;
        let meta: Metadata = serde_json::from_slice(&json)?;
        let root = root.canonicalize()?;
        ensure!(
            root == meta.workspace_root,
            "use the workspace root {}",
            meta.workspace_root.display()
        );
        let by_path: BTreeMap<_, _> = meta
            .packages
            .iter()
            .map(|p| (p.manifest_path.parent().unwrap().to_owned(), p.name.clone()))
            .collect();
        let mut packages = BTreeMap::new();
        for p in meta.packages {
            let directory = p
                .manifest_path
                .parent()
                .unwrap()
                .strip_prefix(&root)?
                .to_owned();
            let mut dependencies = BTreeSet::new();
            for d in p.dependencies {
                if let Some(path) = d.path {
                    // A local dependency excluded from the workspace could hide
                    // a path back to a member. Never silently omit the edge.
                    let name = by_path.get(&path).with_context(|| {
                        format!(
                            "unsupported path dependency outside workspace members: {}",
                            path.display()
                        )
                    })?;
                    dependencies.insert(name.clone());
                } else if by_path.values().any(|name| name == &d.name) {
                    // Include same-named registry edges in case of a local patch.
                    dependencies.insert(d.name);
                }
            }
            ensure!(
                packages
                    .insert(
                        p.name,
                        Package {
                            directory,
                            dependencies
                        }
                    )
                    .is_none(),
                "ambiguous package name"
            );
        }
        let graph = Self {
            version: 1,
            packages,
        };
        graph.validate()?;
        Ok(graph)
    }

    pub fn read(bytes: &[u8]) -> Result<Self> {
        let graph: Self = serde_json::from_slice(bytes)?;
        graph.validate()?;
        Ok(graph)
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1 && !self.packages.is_empty(),
            "unknown or empty graph"
        );
        let mut seen = BTreeSet::new();
        for (name, p) in &self.packages {
            ensure!(
                !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_')),
                "invalid package name"
            );
            ensure!(
                relative(&p.directory) && seen.insert(&p.directory),
                "invalid or ambiguous directory"
            );
            for dep in &p.dependencies {
                ensure!(self.packages.contains_key(dep), "missing package {dep}");
            }
        }
        Ok(())
    }

    pub fn plan(&self, paths: &[PathBuf]) -> Plan {
        if paths.is_empty() {
            return Plan::Unchanged;
        }
        let mut changed = BTreeSet::new();
        for path in paths {
            let shared = path.iter().any(|s| {
                matches!(
                    s.to_str(),
                    Some(
                        "Cargo.toml"
                            | "Cargo.lock"
                            | ".cargo"
                            | "build.rs"
                            | "rust-toolchain"
                            | "rust-toolchain.toml"
                    )
                )
            });
            if !relative(path) || shared || path.as_os_str().is_empty() {
                return Plan::Workspace(format!("shared or ambiguous input {}", path.display()));
            }
            let owner = self
                .packages
                .iter()
                .filter(|(_, p)| path.starts_with(&p.directory))
                .max_by_key(|(_, p)| p.directory.components().count());
            let Some((name, p)) = owner else {
                return Plan::Workspace(format!("unowned input {}", path.display()));
            };
            // A workspace root may itself be a package. Only assign its
            // standard source and test trees, not arbitrary shared files.
            if p.directory.as_os_str().is_empty()
                && !["src", "tests", "examples", "benches"]
                    .iter()
                    .any(|dir| path.starts_with(dir))
            {
                return Plan::Workspace(format!("workspace input {}", path.display()));
            }
            changed.insert(name.clone());
        }
        let mut users: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (name, p) in &self.packages {
            for dep in &p.dependencies {
                users.entry(dep).or_default().push(name);
            }
        }
        let mut queue = VecDeque::from_iter(changed);
        let mut chains: BTreeMap<_, _> = queue
            .iter()
            .map(|name| (name.clone(), vec![name.clone()]))
            .collect();
        while let Some(node) = queue.pop_front() {
            for &user in users.get(node.as_str()).into_iter().flatten() {
                if !chains.contains_key(user) {
                    let mut path = chains[&node].clone();
                    path.push(user.to_owned());
                    chains.insert(user.to_owned(), path);
                    queue.push_back(user.to_owned());
                }
            }
        }
        Plan::Packages(chains)
    }
}

impl Plan {
    pub fn arguments(&self) -> Vec<String> {
        let mut args = vec!["test".to_owned(), "--frozen".to_owned()];
        match self {
            Self::Unchanged => return vec![],
            Self::Workspace(_) => args.push("--workspace".to_owned()),
            Self::Packages(chains) => {
                for name in chains.keys() {
                    args.extend(["-p".to_owned(), name.clone()]);
                }
            }
        }
        args
    }
    pub fn print(&self) {
        match self {
            Self::Unchanged => {
                println!("No changes.");
                return;
            }
            Self::Workspace(reason) => println!("Full workspace ({reason})"),
            Self::Packages(chains) => {
                for chain in chains.values() {
                    println!("{}", chain.join(" -> "));
                }
            }
        }
        println!("cargo {}", self.arguments().join(" "));
    }
}

/// Compare tracked files, including both sides of renames, and new files.
/// A repository with no HEAD has no prior revision to compare against.
pub fn from_git(root: &Path, graph: &Graph) -> Result<Plan> {
    let mut paths = Vec::new();
    for args in [
        &[
            "diff",
            "--no-ext-diff",
            "--no-renames",
            "--relative",
            "--name-only",
            "-z",
            "HEAD",
            "--",
            ".",
        ][..],
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ][..],
    ] {
        let bytes = output(Command::new("git").current_dir(root).args(args))?;
        for entry in bytes.split(|&v| v == 0).filter(|s| !s.is_empty()) {
            let Ok(path) = std::str::from_utf8(entry) else {
                return Ok(Plan::Workspace("non-UTF8 input".into()));
            };
            paths.push(PathBuf::from(path));
        }
    }
    Ok(graph.plan(&paths))
}
