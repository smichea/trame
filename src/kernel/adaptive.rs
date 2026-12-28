//! Compare complete checked execution paths. Cache a choice, never the data.
//! Warm GPU timing includes conversion, transfers and host validation.
use super::*;
use crate::{digest, language, save};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Serialize, Deserialize)]
struct Choice {
    best: String,
    samples_ns: BTreeMap<String, Vec<u64>>,
    excluded: BTreeMap<String, String>,
    device: Option<String>,
}
fn cache_path(program: &Program, name: &str, policy: &str, n: usize) -> Result<PathBuf> {
    let cpu = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let model = cpu.lines().find(|line| line.starts_with("model name"));
    let parallelism = thread::available_parallelism().map_or(1, usize::from);
    let graphics: Vec<_> = (0..8)
        .filter_map(|i| fs::read_to_string(format!("/sys/class/drm/card{i}/device/uevent")).ok())
        .collect();
    let key = digest(serde_json::to_vec(&(
        env!("CARGO_PKG_VERSION"),
        cfg!(debug_assertions),
        std::env::consts::ARCH,
        cfg!(feature = "gpu"),
        avx(),
        parallelism,
        model,
        graphics,
        &program.nodes[name].key,
        policy,
        n,
        digest(concat!(
            include_str!("adaptive.rs"),
            include_str!("../kernel.rs"),
            include_str!("../gpu.rs")
        )),
    ))?);
    Ok(language::cache_root()?
        .join("tuning")
        .join(format!("{key}.json")))
}

// Pack one 8 KiB tile at a time instead of allocating two entire input columns.
fn tiles(op: Operator, pairs: &[[f64; 2]], out: &mut [f64]) {
    let (mut x, mut y) = ([0.; 512], [0.; 512]);
    for (part, dest) in pairs.chunks(512).zip(out.chunks_mut(512)) {
        for (i, p) in part.iter().enumerate() {
            x[i] = p[0];
            y[i] = p[1];
        }
        local(op, &x[..part.len()], &y[..part.len()], dest);
    }
}

struct Batch<'a> {
    program: &'a Program,
    name: &'a str,
    kernel: &'a Kernel<'a>,
    input: &'a [[f64; 2]],
    approximate: bool,
}
impl Batch<'_> {
    fn run(&self, mode: &str, values: bool) -> Result<Value> {
        if mode == "gpu" {
            #[cfg(feature = "gpu")]
            {
                let report =
                    crate::gpu::run(self.program, self.name, self.kernel, self.input, !values)?;
                ensure!(
                    self.approximate || report["bit_exact"] == true,
                    "GPU differs from f64 reference"
                );
                return Ok(report);
            }
            #[cfg(not(feature = "gpu"))]
            {
                let _ = (self.program, self.name, self.approximate);
                bail!("GPU support disabled");
            }
        }
        let mut out = vec![0.; self.input.len()];
        let op = self.kernel.operator;
        match mode {
            "direct" => {
                for (dst, [a, b]) in out.iter_mut().zip(self.input) {
                    *dst = op.apply(*a, *b);
                }
            }
            "tiled" | "parallel-tiled" => {
                let jobs = if mode == "parallel-tiled" {
                    thread::available_parallelism()
                        .map_or(1, usize::from)
                        .min(8)
                } else {
                    1
                };
                let n = out.len().div_ceil(jobs);
                if jobs == 1 {
                    tiles(op, self.input, &mut out);
                } else {
                    thread::scope(|s| {
                        for (pairs, dst) in self.input.chunks(n).zip(out.chunks_mut(n)) {
                            s.spawn(move || tiles(op, pairs, dst));
                        }
                    });
                }
            }
            _ => {
                let (x, y): (Vec<_>, Vec<_>) = self.input.iter().map(|p| (p[0], p[1])).unzip();
                compute(mode, op, &x, &y, &mut out)?;
            }
        }
        for (&v, p) in out.iter().zip(self.input) {
            ensure!(
                self.kernel.output.accepts(v)
                    && v.to_bits() == self.kernel.operator.apply(p[0], p[1]).to_bits(),
                "{mode} failed exact comparison"
            );
        }
        let mut report = json!({"mode":mode,"precision":"f64","rows":out.len(),"bit_exact":true});
        if values {
            report["values"] = json!(out);
        }
        Ok(report)
    }
    fn calibrate(&self) -> Result<Choice> {
        let mut modes = vec!["scalar", "parallel", "direct", "tiled", "parallel-tiled"];
        if avx() {
            modes.push("avx");
        }
        let mut excluded = BTreeMap::new();
        if cfg!(feature = "gpu") {
            modes.push("gpu");
        } else {
            excluded.insert("gpu".into(), "not compiled with --features gpu".into());
        }
        let mut samples = BTreeMap::<String, Vec<u64>>::new();
        let mut device = None;
        for round in 0..6 {
            for j in 0..modes.len() {
                let candidate = modes[(round + j) % modes.len()];
                if excluded.contains_key(candidate) {
                    continue;
                }
                let start = Instant::now();
                match self.run(candidate, false) {
                    Ok(result) => {
                        let elapsed = start.elapsed().as_nanos() as u64;
                        if candidate == "gpu" {
                            device = result["device"].as_str().map(String::from);
                        }
                        if round > 0 {
                            samples.entry(candidate.into()).or_default().push(elapsed);
                        }
                    }
                    Err(e) => {
                        ensure!(candidate != "scalar", "scalar reference failed: {e}");
                        samples.remove(candidate);
                        excluded.insert(candidate.into(), format!("{e:#}"));
                    }
                }
            }
        }
        let best = samples
            .iter()
            .min_by_key(|(_, times)| {
                let mut s = (*times).clone();
                s.sort_unstable();
                s[s.len() / 2]
            })
            .unwrap()
            .0
            .clone();
        Ok(Choice {
            best,
            samples_ns: samples,
            excluded,
            device,
        })
    }
}

pub(super) fn choose(
    module: &Program,
    name: &str,
    kernel: &Kernel<'_>,
    input: &[[f64; 2]],
    policy: &str,
    profile: bool,
) -> Result<Value> {
    let batch = Batch {
        program: module,
        name,
        kernel,
        input,
        approximate: policy == "adaptive-f32",
    };
    let path = cache_path(module, name, policy, input.len())?;
    let cached = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Choice>(&b).ok())
        .filter(|c| {
            !profile
                && matches!(
                    c.best.as_str(),
                    "scalar" | "parallel" | "avx" | "gpu" | "direct" | "tiled" | "parallel-tiled"
                )
        });
    let hit = cached.is_some();
    let mut choice = match cached {
        Some(c) => c,
        None => batch.calibrate()?,
    };
    let mut result = match batch.run(&choice.best, !profile) {
        Ok(row) => row,
        Err(e) if choice.best != "scalar" => {
            choice
                .excluded
                .insert(choice.best.clone(), format!("{e:#}"));
            choice.best = "scalar".into();
            batch.run("scalar", !profile)?
        }
        Err(e) => return Err(e),
    };
    fs::create_dir_all(path.parent().unwrap())?;
    if !hit || choice.best == "scalar" && !choice.excluded.is_empty() {
        let bytes = serde_json::to_vec(&choice)?;
        if fs::read(&path).ok().as_deref() != Some(&bytes) {
            save(&path, &bytes)?;
        }
    }
    result["policy"] = json!(policy);
    result["cache_hit"] = json!(hit);
    result["calibration"] = json!(choice);
    Ok(result)
}
