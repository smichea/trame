use anyhow::{Result, bail, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
use trame::graph::{Graph, from_git};

const HELP: &str = concat!("Trame ",env!("CARGO_PKG_VERSION"),"
  trame graph WORKSPACE                  Write the portable graph to stdout
  trame plan WORKSPACE [PATH ...]        Explain the test plan (default: Git vs HEAD)
  trame plan GRAPH.json PATH ...         Use an explicit snapshot offline
  trame test WORKSPACE [PATH ...]        Run the selected Cargo packages

  trame audit WORKSPACE PACKAGE LIMIT     Isolated Rust branch probes and mutations
  trame index WORKSPACE PACKAGE           Rust item graph and fingerprints
  trame record WORKSPACE PACKAGE FILE     Record the graph and per-test coverage
  trame affected WORKSPACE FILE           Explain the proposed library tests
  trame quick WORKSPACE FILE              Run the proposed tests only
  trame daily WORKSPACE check|status|record|quick|local|certify|qualify|full [PACKAGE ...]    Validate trame.workspace
  trame test-server WORKSPACE FILE        Repeat or qualify tests over JSON lines
  trame qualify WORKSPACE FILE            Compare selection to the complete library
  trame cover WORKSPACE PACKAGE           Write per-test LLVM coverage JSON
  trame focus REPORT.json FILE LINE       Suggest the first tests for a line
  trame bench LOG.jsonl CASE RUNS MAX_PCT -- PROGRAM [ARG ...]

  trame compare PAIRS MAX_PCT -- BASE [ARG ...] --vs CANDIDATE [ARG ...]

  trame app build SOURCE OUTPUT [--static]  Generate a native application
  trame app check|run SOURCE [ARGS]         Check or execute a block program
  trame pkg init|add|update|remove|list|verify DIR [ARGS]
  trame export SOURCE NEW_DIRECTORY        Static C and Rust library
  trame doctor                             Report installed tools and built features
  trame validate DIRECTORY [--native]      Check project, replay and native results
  trame init NEW_DIRECTORY                 Create a runnable project
  trame native SOURCE ENTRY OUTPUT [--static]   Build a standalone executable
  trame modules SOURCE                     List resolved files and imports
  trame objects SOURCE [FUNCTION]          Compile changed native objects only
  trame build SOURCE ...                  Reuse checked declarations, write Rust
  trame inspect SOURCE [NAME]             Typed operations, dependencies, impact
  trame emit SOURCE llvm                  Standalone LLVM IR for pure functions
  trame emit SOURCE wgsl FUNCTION         WGSL compute shader for a binary kernel
  trame profile SOURCE FUNCTION COUNT [gpu|adaptive|adaptive-f32]
  trame stream SOURCE FUNCTION MODE       Reuse devices across JSON-line batches
  trame batch SOURCE FUNCTION scalar|avx|parallel|auto|gpu|adaptive|adaptive-f32   Read JSON pairs on stdin
  trame run SOURCE FUNCTION [VALUES ...] [--allow-env]
  trame verify SOURCE [NEW_REPLAY.json]   Exercise examples and boundary conditions
  trame mutate SOURCE [NEW_REPLAY.json]   Test altered guards and arithmetic
  trame replay SOURCE REPLAY.json         Check observations from a prior version
  trame report GRAPH_OR_SOURCE [LOG.jsonl]   Offline HTML on stdout
  trame edit SOURCE                       Open the integrated Neovim editor
  trame debug SOURCE FUNCTION [VALUES ...]   Step, break, continue, restart
  trame hotspots SOURCE FUNCTION RUNS [VALUES ...]    Timed interpreter steps
  trame context SOURCE [NAME]              Compact dependency and impact JSON
  trame propose SOURCE EDIT.json           Review an entry edit against its imports
  trame apply SOURCE EDIT.json DIGEST      Apply a reviewed candidate
  trame mcp SOURCE                         Read-only tools over stdio
  trame lsp                               Language server over stdin and stdout
  trame serve                             Incremental service over JSON lines
  trame compile SOURCE.trame              Compile to Rust on stdout
  trame check SOURCE.trame [OUTPUT.rs]    Validate declarations and optionally check generated code

All paths to changes are relative to the workspace root. Use qualify to check quick against all active library tests.");

fn module(file: &str) -> Result<trame::language::Program> {
    trame::language::Program::parse(&trame::sources::read(Path::new(file))?)
}
fn main() -> Result<()> {
    let status = cli();
    trame::kernel::release();
    status
}
fn cli() -> Result<()> {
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
        ("--version", []) => println!("trame {}", env!("CARGO_PKG_VERSION")),
        ("daily", [root, mode, packages @ ..]) => {
            let row = trame::impact::daily_packages(Path::new(root), mode, packages)?;
            println!("{row}");
            ensure!(row["ok"] == true, "daily validation failed");
        }
        ("test-server", [root, path]) => trame::impact::serve(Path::new(root), Path::new(path))?,
        ("audit", [root, package, count]) => println!(
            "{}",
            trame::impact::audit(Path::new(root), package, count.parse()?)?
        ),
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
        ("emit", [file, backend]) if backend == "llvm" => {
            print!("{}", trame::emit::llvm(&module(file)?)?)
        }
        ("emit", [file, backend, name]) if backend == "wgsl" => {
            print!("{}", trame::emit::wgsl(&module(file)?, name)?)
        }
        ("profile", [file, name, count, rest @ ..])
            if rest.is_empty()
                || (rest.len() == 1
                    && matches!(rest[0].as_str(), "gpu" | "adaptive" | "adaptive-f32")) =>
        {
            let mode = rest.first().map_or("auto", String::as_str);
            println!(
                "{}",
                trame::kernel::execute(&module(file)?, name, mode, Some(count.parse()?), vec![])?
            );
        }
        ("stream", [file, name, mode]) => {
            use std::io::{BufRead, Write};
            let program = module(file)?;
            let mut out = std::io::stdout().lock();
            for line in std::io::stdin().lock().lines() {
                let row = serde_json::from_str(&line?)
                    .map_err(anyhow::Error::from)
                    .and_then(|pairs| trame::kernel::execute(&program, name, mode, None, pairs))
                    .unwrap_or_else(|e| serde_json::json!({"error":format!("{e:#}")}));
                writeln!(out, "{row}")?;
                out.flush()?;
            }
        }
        ("batch", [file, name, mode]) => {
            let pairs = serde_json::from_reader(std::io::stdin().lock())?;
            println!(
                "{}",
                trame::kernel::execute(&module(file)?, name, mode, None, pairs)?
            );
        }
        ("app", [op, file, out, rest @ ..])
            if op == "build" && (rest.is_empty() || rest == ["--static"]) =>
        {
            println!(
                "{}",
                trame::native::app(Path::new(file), Path::new(out), !rest.is_empty())?
            );
        }
        ("app", [op, file, rest @ ..]) => {
            let source = trame::sources::read(Path::new(file))?;
            let app = trame::application::Application::compile(&source)?;
            match op.as_str() {
                "check" if rest.is_empty() => println!("{}", app.summary()),
                "run" => app.run(rest)?,
                _ => bail!("expected app check or app run"),
            }
        }
        ("pkg", rest) => println!("{}", trame::packages::command(rest)?),
        ("export", [file, dir]) => println!(
            "{}",
            trame::interop::export(Path::new(file), Path::new(dir))?
        ),
        ("doctor", []) => println!(
            "{}",
            serde_json::to_string_pretty(&trame::validation::doctor())?
        ),
        ("validate", [dir, rest @ ..]) if rest.is_empty() || rest == ["--native"] => println!(
            "{}",
            serde_json::to_string_pretty(&trame::validation::validate(
                Path::new(dir),
                !rest.is_empty()
            )?)?
        ),
        ("init", [dir]) => trame::project::init(Path::new(dir))?,
        ("native", [source, name, out, rest @ ..]) if rest.is_empty() || rest == ["--static"] => {
            println!(
                "{}",
                trame::native::build(Path::new(source), name, Path::new(out), !rest.is_empty())?
            )
        }
        ("modules", [file]) => println!(
            "{}",
            serde_json::to_string_pretty(&trame::sources::Sources::load(Path::new(file))?)?
        ),
        ("objects", [source, rest @ ..]) if rest.len() <= 1 => println!(
            "{}",
            serde_json::to_string(&trame::objects::build(
                &module(source)?,
                rest.first().map(String::as_str)
            )?)?
        ),
        ("build", files) => trame::project::build_modules(files)?,
        ("report", [path, rest @ ..]) if rest.len() <= 1 => print!(
            "{}",
            trame::report::render(Path::new(path), rest.first().map(Path::new))?
        ),
        ("edit", [file]) => {
            let source = Path::new(file).canonicalize()?;
            ensure!(source.is_file(), "expected a file");
            let temp = tempfile::tempdir()?;
            let script = temp.path().join("trame.lua");
            fs::write(&script, include_str!("../editor/trame.lua"))?;
            let status = Command::new("nvim")
                .args(["--clean", "-c", "lua dofile(vim.env.TRAME_LUA)", "--"])
                .arg(source)
                .env("TRAME_LUA", script)
                .env("TRAME_EXE", env::current_exe()?)
                .status()?;
            ensure!(status.success(), "editor exited with {status}");
        }
        ("debug", [file, name, values @ ..]) => {
            trame::language::debug::serve(&module(file)?, name, values)?
        }
        ("hotspots", [file, name, runs, values @ ..]) => println!(
            "{}",
            trame::language::debug::hotspots(&module(file)?, name, values, runs.parse()?)?
        ),
        ("context", [file, rest @ ..]) if rest.len() <= 1 => println!(
            "{}",
            trame::assistant::file_context(Path::new(file), rest.first().map(String::as_str))?
        ),
        ("propose", [file, edit]) => println!(
            "{}",
            trame::proposal::edit(Path::new(file), Path::new(edit), None)?
        ),
        ("apply", [file, edit, approval]) => println!(
            "{}",
            trame::proposal::edit(Path::new(file), Path::new(edit), Some(approval))?
        ),
        ("mcp", [file]) => trame::assistant::mcp(Path::new(file))?,
        ("lsp", []) => trame::lsp::serve()?,
        ("serve", []) => trame::project::serve()?,
        ("inspect", [file, query @ ..]) if query.len() <= 1 => {
            let m = module(file)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&trame::project::inspect(
                    &m,
                    query.first().map(String::as_str)
                )?)?
            );
        }
        ("run", [file, name, values @ ..])
            if name == "main"
                && trame::proposal::blocks(&trame::sources::read(Path::new(file))?) =>
        {
            trame::application::Application::compile(&trame::sources::read(Path::new(file))?)?
                .run(values)?;
        }
        ("run", [file, name, values @ ..]) => {
            let allow = values.last().is_some_and(|s| s == "--allow-env");
            println!(
                "{}",
                module(file)?.run(name, &values[..values.len() - usize::from(allow)], allow)?
            );
        }
        ("check" | "verify", [file])
            if trame::proposal::blocks(&trame::sources::read(Path::new(file))?) =>
        {
            let a =
                trame::application::Application::compile(&trame::sources::read(Path::new(file))?)?;
            println!("{}", serde_json::json!({"static":a.summary()}));
        }
        ("verify" | "mutate", [file, rest @ ..]) if rest.len() <= 1 => {
            let (summary, replay) = module(file)?.verify(cmd == "mutate")?;
            if let Some(path) = rest.first() {
                ensure!(!Path::new(path).exists(), "replay file already exists");
                trame::save(Path::new(path), &serde_json::to_vec_pretty(&replay)?)?;
            }
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        ("replay", [file, path]) => {
            let cases = module(file)?.replay(&serde_json::from_slice(&fs::read(path)?)?)?;
            println!("{cases} observations match");
        }
        ("compile" | "check", [file]) => {
            let generated = trame::language::compile(&trame::sources::read(Path::new(file))?)?;
            if cmd == "compile" {
                print!("{generated}");
            } else {
                println!("OK {file}");
            }
        }
        ("check", [file, compiled]) => {
            let generated = trame::language::compile(&trame::sources::read(Path::new(file))?)?;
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
