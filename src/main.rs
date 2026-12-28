use anyhow::{Result, bail, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
use trame::graph::{Graph, from_git};

const HELP: &str = "Trame 0.2
  trame graph WORKSPACE                  Write the portable graph to stdout
  trame plan WORKSPACE [PATH ...]        Explain the test plan (default: Git vs HEAD)
  trame plan GRAPH.json PATH ...         Use an explicit snapshot offline
  trame test WORKSPACE [PATH ...]        Run the selected Cargo packages

  trame index WORKSPACE PACKAGE           Rust item graph and fingerprints
  trame record WORKSPACE PACKAGE FILE     Record the graph and per-test coverage
  trame affected WORKSPACE FILE           Explain the proposed library tests
  trame quick WORKSPACE FILE              Run the proposed tests only
  trame qualify WORKSPACE FILE            Compare selection to the complete library
  trame cover WORKSPACE PACKAGE           Write per-test LLVM coverage JSON
  trame focus REPORT.json FILE LINE       Suggest the first tests for a line
  trame bench LOG.jsonl CASE RUNS MAX_PCT -- PROGRAM [ARG ...]

  trame compare PAIRS MAX_PCT -- BASE [ARG ...] --vs CANDIDATE [ARG ...]

  trame compile SOURCE.trame              Compile to Rust on stdout
  trame check SOURCE.trame [OUTPUT.rs]    Validate declarations and optionally check generated code

All paths to changes are relative to the workspace root. Only test runs the planned suite.";

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let Some((cmd, args)) = args.split_first() else {
        println!("{HELP}");
        return Ok(());
    };
    match (cmd.as_str(), args) {
        ("-h" | "--help" | "help", _) => println!("{HELP}"),
        ("graph", [root]) => println!(
            "{}",
            serde_json::to_string_pretty(&Graph::scan(Path::new(root))?)?
        ),
        ("plan" | "test", [source, files @ ..]) => {
            let root = Path::new(source);
            let graph = if root.is_file() {
                ensure!(
                    cmd == "plan" && !files.is_empty(),
                    "a saved graph needs plan and explicit paths"
                );
                Graph::read(&fs::read(root)?)?
            } else {
                Graph::scan(root)?
            };
            let plan = if files.is_empty() {
                from_git(root, &graph)?
            } else {
                graph.plan(&files.iter().map(PathBuf::from).collect::<Vec<_>>())
            };
            plan.print();
            let args = plan.arguments();
            if cmd == "test" && !args.is_empty() {
                let status = Command::new("cargo")
                    .current_dir(root)
                    .args(args)
                    .status()?;
                ensure!(status.success(), "cargo test exited with {status}");
            }
        }
        ("index", [root, pkg]) => println!(
            "{}",
            serde_json::to_string_pretty(&trame::impact::index(Path::new(root), pkg)?)?
        ),
        ("record", [root, pkg, file]) => {
            trame::impact::record(Path::new(root), pkg, Path::new(file))?
        }
        ("affected" | "quick" | "qualify", [root, file]) => {
            trame::impact::analyze(Path::new(root), Path::new(file), cmd)?
        }
        ("cover", [root, name]) => {
            let report = trame::coverage::collect(Path::new(root), name)?;
            report.summary();
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        ("focus", [report, file, line]) => {
            let data: trame::coverage::Coverage = serde_json::from_slice(&fs::read(report)?)?;
            data.focus(Path::new(file), line.parse()?)?;
        }
        ("bench", [path, case, runs, limit, sep, command @ ..]) if sep == "--" => {
            trame::perf::bench(
                Path::new(path),
                case,
                runs.parse()?,
                limit.parse()?,
                command,
            )?;
        }
        ("compare", [pairs, limit, sep, commands @ ..]) if sep == "--" => {
            trame::perf::compare(pairs.parse()?, limit.parse()?, commands)?;
        }
        ("compile" | "check", [file]) => {
            let generated = trame::language::compile(&fs::read_to_string(file)?)?;
            if cmd == "compile" {
                print!("{generated}");
            } else {
                println!("OK {file}");
            }
        }
        ("check", [file, compiled]) => {
            let generated = trame::language::compile(&fs::read_to_string(file)?)?;
            ensure!(
                fs::read_to_string(compiled)? == generated,
                "{compiled} is out of date"
            );
            println!("OK {file} -> {compiled}");
        }
        _ => bail!("{HELP}"),
    }
    Ok(())
}
