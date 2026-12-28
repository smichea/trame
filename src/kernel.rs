//! Independent element-wise arithmetic, checked once at each batch boundary.
//! Measure the kernels separately from parsing and validating the arrays.
use crate::language::{Domain, Op, Operator, Program};
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::{hint::black_box, thread, time::Instant};

mod adaptive;
pub fn release() {
    #[cfg(feature = "gpu")]
    crate::gpu::release();
}
const MAX_LEN: usize = 1 << 22;
pub struct Kernel<'a> {
    pub operator: Operator,
    pub domains: [&'a Domain; 2],
    pub output: &'a Domain,
}
impl<'a> Kernel<'a> {
    pub fn new(module: &'a Program, name: &str) -> Result<Self> {
        let f = module.function(name)?;
        let Op::Binary {
            left: 0,
            operator,
            right: 1,
        } = f.op
        else {
            bail!("expected a binary function in argument order")
        };
        ensure!(
            f.params.len() == 2 && !f.fallible,
            "expected two inputs and a total function"
        );
        Ok(Self {
            operator,
            domains: [
                module.domain(&f.params[0].1)?,
                module.domain(&f.params[1].1)?,
            ],
            output: module.domain(&f.result)?,
        })
    }
    fn generate(&self, count: usize) -> Vec<[f64; 2]> {
        let mut seed = 42_u64;
        (0..count)
            .map(|_| {
                self.domains.map(|d| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    let unit = (seed >> 32) as f64 / u32::MAX as f64;
                    let max = d.max.unwrap_or(f64::MAX).min(d.min + 8192.);
                    (d.min + (max - d.min) * unit).min(max)
                })
            })
            .collect()
    }
    fn validate(&self, input: &[[f64; 2]]) -> Result<()> {
        ensure!(
            (1..=MAX_LEN).contains(&input.len()),
            "expected 1..={MAX_LEN} rows"
        );
        for (i, pair) in input.iter().enumerate() {
            ensure!(
                self.domains[0].accepts(pair[0]) && self.domains[1].accepts(pair[1]),
                "row {i} outside input domains"
            );
        }
        Ok(())
    }
}

fn scalar(op: Operator, x: &[f64], y: &[f64], out: &mut [f64]) {
    for ((a, b), dest) in x.iter().zip(y).zip(out) {
        *dest = op.apply(*a, *b);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
unsafe fn vector(op: Operator, x: &[f64], y: &[f64], out: &mut [f64]) {
    use std::arch::x86_64::*;
    let (a, tail_a) = x.as_chunks::<4>();
    let (b, tail_b) = y.as_chunks::<4>();
    let (c, tail_c) = out.as_chunks_mut::<4>();
    for ((a, b), c) in a.iter().zip(b).zip(c) {
        // SAFETY: each slice is a full four-lane array, no alignment needed.
        unsafe {
            let x = _mm256_loadu_pd(a.as_ptr());
            let y = _mm256_loadu_pd(b.as_ptr());
            let v = match op {
                Operator::Add => _mm256_add_pd(x, y),
                Operator::Sub => _mm256_sub_pd(x, y),
                Operator::Mul => _mm256_mul_pd(x, y),
                Operator::Div => _mm256_div_pd(x, y),
            };
            _mm256_storeu_pd(c.as_mut_ptr(), v);
        }
    }
    scalar(op, tail_a, tail_b, tail_c);
}

fn avx() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

fn local(op: Operator, x: &[f64], y: &[f64], out: &mut [f64]) {
    #[cfg(target_arch = "x86_64")]
    if avx() {
        // SAFETY: runtime AVX detection includes OS support for vector state.
        unsafe { vector(op, x, y, out) };
        return;
    }
    scalar(op, x, y, out);
}

fn compute(mode: &str, op: Operator, x: &[f64], y: &[f64], out: &mut [f64]) -> Result<()> {
    match mode {
        "scalar" => scalar(op, x, y, out),
        "avx" if avx() => local(op, x, y, out),
        "parallel" => {
            let jobs = thread::available_parallelism()
                .map_or(1, usize::from)
                .min(8);
            let size = x.len().div_ceil(jobs);
            thread::scope(|s| {
                for ((a, b), dest) in x.chunks(size).zip(y.chunks(size)).zip(out.chunks_mut(size)) {
                    s.spawn(move || local(op, a, b, dest));
                }
            });
        }
        _ => bail!("unknown or unavailable CPU mode {mode}"),
    }
    Ok(())
}

pub fn execute(
    module: &Program,
    name: &str,
    mode: &str,
    count: Option<usize>,
    data: Vec<[f64; 2]>,
) -> Result<Value> {
    let kernel = Kernel::new(module, name)?;
    let input = if let Some(n) = count {
        ensure!((1..=MAX_LEN).contains(&n), "expected 1..={MAX_LEN} rows");
        kernel.generate(n)
    } else {
        data
    };
    kernel.validate(&input)?;
    if matches!(mode, "adaptive" | "adaptive-f32") {
        return adaptive::choose(module, name, &kernel, &input, mode, count.is_some());
    }
    if mode == "gpu" {
        #[cfg(feature = "gpu")]
        return crate::gpu::run(module, name, &kernel, &input, count.is_some());
        #[cfg(not(feature = "gpu"))]
        bail!("rebuild with --features gpu for Vulkan execution");
    }
    let (x, y): (Vec<_>, Vec<_>) = input.iter().map(|p| (p[0], p[1])).unzip();
    let mut out = vec![0.; x.len()];
    let mut fastest = mode;
    let mut timings = serde_json::Map::new();
    if mode == "auto" {
        let mut reference = vec![0.; x.len()];
        scalar(kernel.operator, &x, &y, &mut reference);
        let mut modes = vec!["scalar", "parallel"];
        if avx() {
            modes.push("avx");
        }
        let mut samples = vec![vec![]; modes.len()];
        for round in 0..10 {
            for j in 0..modes.len() {
                let i = (round + j) % modes.len();
                let start = Instant::now();
                compute(modes[i], kernel.operator, &x, &y, black_box(&mut out))?;
                let ns = start.elapsed().as_nanos() as u64;
                ensure!(
                    out.iter()
                        .zip(&reference)
                        .all(|(a, b)| a.to_bits() == b.to_bits()),
                    "{} disagrees with scalar",
                    modes[i]
                );
                if round > 0 {
                    samples[i].push(ns);
                }
            }
        }
        let mut best = u64::MAX;
        for (candidate, ns) in modes.into_iter().zip(samples) {
            let mut sorted = ns.clone();
            sorted.sort_unstable();
            let median = sorted[4];
            timings.insert(
                candidate.into(),
                json!({"median_ns":median,"samples_ns":ns}),
            );
            if median < best {
                best = median;
                fastest = candidate;
            }
        }
    }
    compute(fastest, kernel.operator, &x, &y, &mut out)?;
    ensure!(
        out.iter().all(|v| kernel.output.accepts(*v)),
        "invalid result"
    );
    let mut result =
        json!({"mode":fastest,"rows":out.len(),"timings":timings,"avx":avx(),"precision":"f64"});
    if count.is_none() {
        result["values"] = json!(out);
    }
    Ok(result)
}
