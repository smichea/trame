//! End-to-end process durations. A fixed reference prevents a succession
//! of individually small regressions from moving the baseline unnoticed.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize)]
struct Record {
    version: u8,
    unix_seconds: u64,
    case: String,
    platform: String,
    command: Vec<String>,
    samples_ns: Vec<u64>,
    median_ns: u64,
    p95_ns: u64,
    reference_ns: u64,
    tolerance_percent: f64,
    regression: bool,
}

fn elapsed(command: &[String]) -> Result<u64> {
    let begin = Instant::now();
    let status = Command::new(&command[0])
        .args(&command[1..])
        .stdout(Stdio::null())
        .status()?;
    ensure!(status.success(), "benchmark command exited with {status}");
    Ok(begin.elapsed().as_nanos().try_into()?)
}

fn statistics(samples: &[u64]) -> (u64, u64) {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let median = sorted[(n - 1) / 2].midpoint(sorted[n / 2]);
    (median, sorted[(n * 95).div_ceil(100) - 1])
}

pub fn bench(
    file: &Path,
    case: &str,
    runs: usize,
    tolerance: f64,
    command: &[String],
) -> Result<()> {
    ensure!(
        (1..=10000).contains(&runs) && !command.is_empty() && !case.is_empty(),
        "need a case, 1..10000 samples and a command"
    );
    ensure!(
        tolerance.is_finite() && tolerance >= 0.0,
        "invalid tolerance"
    );
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let mut db = OpenOptions::new()
        .read(true)
        .create(true)
        .append(true)
        .open(file)?;
    db.try_lock().context("history already in use")?;
    let reference = reference(&db, case, &platform, command)?;
    elapsed(command)?; // untimed warm-up
    let samples_ns = (0..runs)
        .map(|_| elapsed(command))
        .collect::<Result<Vec<_>>>()?;
    let (median_ns, p95_ns) = statistics(&samples_ns);
    ensure!(median_ns > 0, "duration below clock resolution");
    let reference_ns = reference.unwrap_or(median_ns);
    let delta = (median_ns as f64 / reference_ns as f64 - 1.) * 100.;
    let regression = median_ns as f64 > reference_ns as f64 * (1. + tolerance / 100.);
    let record = Record {
        version: 1,
        unix_seconds: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        case: case.to_owned(),
        platform,
        command: command.to_vec(),
        samples_ns,
        median_ns,
        p95_ns,
        reference_ns,
        tolerance_percent: tolerance,
        regression,
    };
    let mut line = serde_json::to_vec(&record)?;
    line.push(b'\n');
    db.write_all(&line)?;
    db.sync_data()?;
    println!(
        "{case}: n={runs}, p50 {:.3} ms, p95 {:.3} ms, baseline {:.3} ms, {delta:+.2}%",
        median_ns as f64 / 1e6,
        p95_ns as f64 / 1e6,
        reference_ns as f64 / 1e6
    );
    ensure!(!regression, "regression exceeds {tolerance}%");
    Ok(())
}

fn reference(db: &File, case: &str, platform: &str, command: &[String]) -> Result<Option<u64>> {
    let mut value = None;
    for line in BufReader::new(db).lines() {
        let record: Record = serde_json::from_str(&line?).context("invalid history")?;
        ensure!(
            record.version == 1 && record.median_ns > 0,
            "unsupported history"
        );
        if record.case == case {
            ensure!(
                record.command == command && record.platform == platform,
                "command or platform changed, use a new case"
            );
            value.get_or_insert(record.median_ns);
        }
    }
    Ok(value)
}

/// Inclusive quartiles of paired ratios, with linear interpolation.
fn quartiles(mut ratios: Vec<f64>) -> [f64; 3] {
    ratios.sort_unstable_by(f64::total_cmp);
    [1, 2, 3].map(|i| {
        let rank = (ratios.len() - 1) * i;
        let a = ratios[rank / 4];
        let b = ratios[rank.div_ceil(4)];
        a + (b - a) * ((rank % 4) as f64 / 4.0)
    })
}

/// Keep AB and BA counts balanced. Store every row in [base, candidate]
/// order irrespective of which subprocess was started first.
pub fn compare(pairs: usize, tolerance: f64, commands: &[String]) -> Result<()> {
    ensure!(
        (2..=10000).contains(&pairs) && pairs.is_multiple_of(2),
        "use an even number of pairs between 2 and 10000"
    );
    ensure!(
        tolerance.is_finite() && tolerance >= 0.0,
        "invalid tolerance"
    );
    let split = commands
        .iter()
        .position(|v| v == "--vs")
        .context("missing --vs")?;
    let a = &commands[..split];
    let b = &commands[split + 1..];
    ensure!(!a.is_empty() && !b.is_empty(), "need two commands");
    elapsed(a)?;
    elapsed(b)?;
    let mut samples = Vec::with_capacity(pairs);
    for i in 0..pairs {
        let row = if i % 2 == 0 {
            [elapsed(a)?, elapsed(b)?]
        } else {
            let second = elapsed(b)?;
            [elapsed(a)?, second]
        };
        ensure!(row[0] > 0 && row[1] > 0, "duration below clock resolution");
        samples.push(row);
    }
    let ratio = quartiles(
        samples
            .iter()
            .map(|row| row[1] as f64 / row[0] as f64)
            .collect(),
    );
    let medians = [0, 1].map(|i| statistics(&samples.iter().map(|s| s[i]).collect::<Vec<_>>()).0);
    let regression = ratio[1] > 1. + tolerance / 100.;
    let report = serde_json::json!({
        "version":1,"unix_seconds":SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        "baseline":a, "candidate":b, "order":"AB BA", "samples_ns":samples,
        "medians_ns":medians,"ratio_quartiles":ratio,"tolerance_percent":tolerance,"regression":regression
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    eprintln!(
        "{pairs} pairs, medians {:.3} / {:.3} ms, paired ratios {:.4} / {:.4} / {:.4}",
        medians[0] as f64 / 1e6,
        medians[1] as f64 / 1e6,
        ratio[0],
        ratio[1],
        ratio[2]
    );
    ensure!(!regression, "median paired regression exceeds {tolerance}%");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quartiles_interpolate() {
        assert_eq!(quartiles(vec![4., 1., 3., 2.]), [1.75, 2.5, 3.25]);
        assert_eq!(quartiles(vec![1., 2.]), [1.25, 1.5, 1.75]);
    }
    #[test]
    fn quantiles() {
        assert_eq!(statistics(&[3, 1, 7, 5]), (4, 7));
        assert_eq!(statistics(&(1..=100).rev().collect::<Vec<_>>()), (50, 95));
        assert_eq!(statistics(&[u64::MAX, u64::MAX]), (u64::MAX, u64::MAX));
    }
}
