# Trame

[Website](https://smichea.github.io/trame/) · [Documentation](https://smichea.github.io/trame/docs/) · [Examples](examples) · [CI](https://github.com/smichea/trame/actions/workflows/ci.yml)

Trame helps you **test Rust changes faster**. It uses Cargo dependencies
and per-test coverage to select tests after a local edit. Try the
[five-test demo](docs/parcel.md) in an existing Rust toolchain.

Trame is also a **programming language**. Its compiler checks units and
numeric ranges at compile time and builds native command-line apps.
The Rust tools work independently of the language.

In the [Osage pilot](docs/validation-2.0.md), combined validation time
fell by **88.13%**, from **9.95 s to 1.18 s**. The figures sum the warm
medians for two isolated libraries, including compilation. The experiment
combined a lighter build profile, a resident process and test selection.

## Run your first contract

On Linux x86-64, start with stable Rust, Cargo and the host C build tools.
Run the examples from the root of this repository.

```sh
git clone https://github.com/smichea/trame.git
cd trame
cargo build --locked --release
t=target/release/trame
$t doctor
$t run examples/budget.trame frame 12000 4300
$t run examples/budget.trame frame 100 101
```

The first call returns `7700` triangles. The second returns `none` because
the request exceeds the available budget. Here is the calculation in
[budget.trame](examples/budget.trame).

```text
type Budget = finite(0, 1000000) unit triangle
fn remaining(limit: Budget, spent: Budget) -> Budget requires spent <= limit ensures result <= limit ensures result >= 0 = limit - spent
fn frame(limit: Budget, spent: Budget) -> _ = remaining(limit, spent)
case frame(12000, 4300) = 7700
case frame(100, 100) = 0
case frame(100, 101) = none
```

The compiler uses `spent <= limit` to prove that subtraction stays within
the declared range. The generated code checks that condition at the call
boundary. Remove the precondition and the compiler can no longer prove
that the result is nonnegative.

```sh
t=target/release/trame
$t verify examples/budget.trame
$t validate examples --native
mkdir -p .trame
$t native examples/budget.trame frame .trame/frame
.trame/frame 12000 4300
```

The native backend uses Cranelift and the system linker. Add `--static`
when the host has the static C libraries. For setup details, see the
[installation guide](docs/guide-2.0.md#setup).

## Try it on Rust

The [Parcel demo](docs/parcel.md) exercises a three-package Cargo
workspace with no external dependencies. With the [LLVM tools](docs/guide-2.0.md#setup)
on your path, run `python3 scripts/parcel_demo.py`. It changes a weight
limit in a temporary copy. Two of five tests run locally. Both catch the
deliberate bug, including one in a downstream package. The driver checks
that the five-test reference run finds the same failures.

Start with the current project. A plan shows how the changed file reaches
other packages. The graph can also be saved and queried offline.

```sh
t=target/release/trame
$t plan . src/graph.rs
mkdir -p .trame
$t graph . > .trame/graph.json
$t plan .trame/graph.json src/graph.rs
```

For test selection across libraries and binaries, install the CLI with
`cargo install --locked --path .` and follow the
[Cargo workspace guide](docs/workspace.md). Trame 2.1 discovers members
automatically, records which lines each test reached and can compare a
selection with the complete active test set. Keep the project's full CI
checks, including feature combinations and doctests.

## Build a command-line app

[Cadence](apps/cadence/main.trame) reads a CSV file, calculates medians
and writes a Markdown report. This example runs it through the interpreter
and then builds a standalone executable.

```sh
t=target/release/trame
mkdir -p .trame
$t app run apps/cadence/main.trame apps/cadence/sample.csv - 80
$t app build apps/cadence/main.trame .trame/cadence --static
.trame/cadence docs/editions-osage-2.0.csv - 80
```

The last argument sets the minimum percentage of time saved. On the
[recorded Osage data](docs/editions-osage-2.0.csv), geometry saved
19.78% and audio saved 91.58%. Cadence computes the aggregate result
from the samples on disk. See the [method, raw data and limits](docs/validation-2.0.md)
to reproduce the measurements.

## Choose a guide

| Task | Guide |
| --- | --- |
| Write contracts with ranges, units, preconditions and effects | [Numeric contracts](docs/langage.md) |
| Write applications with arrays, generics, structures and loops | [Block programs](docs/guide-2.0.md#15-block-programs) |
| Connect a Cargo workspace and compare selected tests | [Workspaces in 2.1](docs/workspace.md) |
| Inspect per-test coverage and measure performance regressions | [Rust workflows](docs/rust.md) |
| Reuse compiled objects, install packages and call code from Rust or C | [Practical guide](docs/guide-2.0.md) |
| Set up Neovim, the language server or CPU and GPU execution | [Development tools](docs/environnement.md) |
| Review changes with an AI client | [Editor and MCP tools](docs/guide-2.0.md#17-editor-and-ai-assistance) |
| Study the original integration and earlier measurements | [Osage](docs/osage.md), [1.0 guide](docs/guide.md), [1.0 results](docs/validation-1.0.md), [0.2 results](docs/validation.md) |

## Start a project

```sh
t=target/release/trame
$t init .trame-demo
$t validate .trame-demo
f=.trame-demo/main.trame
$t run "$f" retained 12 4
$t run "$f" guarded 12 0
$t verify "$f" .trame-demo/observations.json
$t build "$f"
$t build "$f"
$t replay "$f" .trame-demo/observations.json
$t inspect "$f" Pixels
$t report "$f" > .trame-demo/report.html
```

The calls return `3` and `none`. The second build reuses checked declarations
and preserves the generated file's timestamp. Open the HTML report locally
to explore dependencies. Use a fresh directory for `init` and a new output
file for `verify`. Both commands protect existing work.

## Verify the repository

Install matching [LLVM coverage tools](docs/guide-2.0.md#setup), a C
toolchain including static libraries and Clang for the separate LLVM
export test. Only run builds, tests and benchmarks on projects you trust.

```sh
cargo fetch --locked
cargo fmt --all --check
cargo clippy --frozen --all-targets --all-features -- -D warnings
cargo test --frozen --all-targets -- --include-ignored --test-threads=2
cargo test --frozen --doc
```

To preview the website, install Python 3 and Pandoc with GitHub Flavored
Markdown support. Build the site and open [the local preview](http://127.0.0.1:8000/).

```sh
python3 scripts/build_site.py
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/site
```
