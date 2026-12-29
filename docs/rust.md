# Rust workflows

Start with a workspace that already builds. The examples below use
[Osage](https://github.com/smichea/osage) checked out next to Trame.
Build Trame with `cargo build --locked --release` and fetch the target
workspace's dependencies with `cargo fetch --locked` in that workspace.
The examples use the repository root of Trame unless otherwise stated.

For day-to-day use across multiple packages, see the
[workspace guide](workspace.md). The commands here let you inspect
individual steps and keep a separate reference for one library.

## Find affected packages

```sh
t=target/release/trame
mkdir -p .trame
$t graph ../osage > .trame/osage.json
$t plan .trame/osage.json crates/osage-geometry/src/detail.rs
$t plan ../osage crates/osage-geometry/src/detail.rs
$t plan ../osage
$t test . src/graph.rs
```

Paths are relative to the workspace root. Without paths, Trame compares
with Git HEAD and includes untracked files unless Git ignores them. This
requires an existing commit. `plan` shows transitive consumers and one
dependency chain for each. `test` reads the live graph and runs Cargo.
Saved JSON graphs contain relative paths and support explicit offline
queries. Regenerate them after manifest changes.

Trame uses `cargo metadata --no-deps --frozen`. Optional, development,
build and target-specific local dependencies all contribute edges. This
can include extra packages. Local paths outside the workspace stop
analysis. An unknown input, a manifest, the lockfile or `build.rs` selects
the entire workspace. Check undeclared reads across packages, external
generators, feature combinations and non-Rust clients separately.

## Inspect per-test coverage

Install the [LLVM tools](guide-2.0.md#setup) for your active Rust toolchain.

```sh
t=target/release/trame
mkdir -p .trame
$t cover ../osage osage-geometry > .trame/coverage.json
$t focus .trame/coverage.json crates/osage-geometry/src/detail.rs 150
```

`cover` builds the test library in a temporary directory with
`-C instrument-coverage`. It runs active unit tests individually and
reads profiles using `llvm-profdata` and `llvm-cov`. A failure stops
collection. The report counts instrumented lines under the default Cargo
options, including test files. Branch behavior and assertion quality
need separate checks.

`focus` suggests the tests that reached the requested line, or the full
library when the line is unknown. Line numbers can move. Record coverage
on the revision under investigation. Historical coverage helps order
tests. Absence of coverage never removes a package from `trame test`.

## Check the selection

```sh
mkdir -p .trame
t=target/release/trame
$t index ../osage osage-geometry > .trame/symbols.json
$t record ../osage osage-geometry .trame/reference.json
# After editing a function in the library
$t affected ../osage .trame/reference.json
$t qualify ../osage .trame/reference.json
$t report .trame/reference.json > .trame/report.html
```

`record` combines the Rust index, file fingerprints and the lines reached
by each test. Keep the reference under `.trame` or outside tracked
packages. A function-body edit brings in the changed functions, their
transitive users and tests observed on their previous lines. `priority`
ranks tests by the number of changed bodies they reached directly.
Qualified calls use the owning type when known. Ambiguous names can
introduce extra edges.

`quick` runs the proposed tests. `qualify` also runs all active library
unit tests. It exits unsuccessfully on a regression, missed failure,
disagreement between runs or source changes during execution. Changes to
declarations, dependencies, resource files or uncovered bodies trigger a
full run. The proposed fallback list is historical. The full run discovers
the current test names again.

The syntax graph does not expand macros or fully resolve traits. External
inputs, the test environment and generated paths can change outside the
coverage map. Single-library `qualify` excludes ignored tests, integration
tests, doctests and downstream packages. Keep `cargo test --workspace` in
CI. Analysis cost can outweigh the savings for a short suite.

## Monitor runtime regressions

In Osage, with the Trame binary and its `.trame` directory already in place,
build a benchmark and collect eleven runs.

```sh
cargo build --frozen --release -p osage-geometry --example plan_cost
t=../trame/target/release/trame
$t bench ../trame/.trame/plan.jsonl plan-4096 11 20 -- target/release/examples/plan_cost
```

Timing includes process startup and excludes one warm-up run. The JSONL
history records samples in nanoseconds, median, p95, platform, command and
date. The first median for a case remains its baseline. A regression above
20% in this example is recorded and returns a failing exit code. Choose a
new case name when hardware, inputs or conditions change. Arguments are
logged in plain text, so keep secrets out of commands.

On a shared machine, keep both executables and alternate AB and BA pairs.
If possible, pin them to an available CPU.

```sh
taskset -c 2 "$t" compare 24 20 -- ./before --vs ./after > comparison.json
```

Here the threshold applies to the median of the after/before ratios. The
report includes quartiles and both timings for each pair. Check output
equivalence separately.

## Reproduce the Osage pilots

The geometry pilot requires `crates/osage-geometry/view.trame` and its
generated Rust module. The second pilot also uses `osage-sound-analysis`.
Use Python 3, Git, Rust and matching LLVM tools. The scripts introduce
faults only in temporary copies.

```sh
t=target/release/trame
$t check ../osage/crates/osage-geometry/view.trame ../osage/crates/osage-geometry/src/contracts.rs
python3 scripts/check_osage.py ../osage --trame "$t" --out .trame/complete --samples 9
python3 scripts/validate.py ../osage --trame "$t" --samples 5
```

The [geometry pilot](osage.md) checks the generated code, compares live
and saved plans, measures coverage, runs the core tests and injects three
faults. It times rebuilds and tests after equivalent edits. Set
`--max-regression` as a percentage of the first measurement in the output
directory.

The second script measures repeated runs and three equivalent edits per
strategy, including compilation. Use `--package osage-sound-analysis` to
focus on audio. Add `--local --rounds 3` for nine edits per strategy and
`--osage-profiles` with Python 3.11 or newer for Osage's optimization
levels. See the [2.0 measurements](validation-2.0.md) for the full protocol.
