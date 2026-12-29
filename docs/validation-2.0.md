# Trame 2.0 measurements

For two Osage libraries, the sum of median validation times after editing
fell by **88.13%** with Osage optimization levels and **87.97%** with the
[Trame 1.0 protocol](validation-1.0.md). Audio accounts for most of the
difference. Geometry alone fell short of the aggregate 80% target.

Tests ran December 29, 2026 on Linux x86-64, Intel Core i5-1335U,
Intel Iris Xe and Rust 1.99.0, alongside other builds. The optimized
Trame process, Python driver and child processes used logical CPUs 0–3
for latency measurements. These two independent experiments cannot
isolate the effect of profile settings.

## Validation after an edit

Each time is the median of **nine edits per strategy per library**,
including compilation. All times are in milliseconds. Each selected
test ran again.

| Reference Cargo profile | Library | Selected | Full Cargo | Trame local | Time saved |
| --- | --- | ---: | ---: | ---: | ---: |
| Osage, level 0 | Geometry | 2 of 13 | 477.98 | 383.42 | 19.78% |
| Osage, level 3 | Audio analysis | 1 of 78 | 9,470.27 | 797.83 | 91.58% |
| **Sum of medians** | **Osage** | | **9,948.25** | **1,181.25** | **88.13%** |
| 1.0 pilot, level 2 | Geometry | 2 of 13 | 1,168.07 | 374.36 | 67.95% |
| 1.0 pilot, level 2 | Audio analysis | 1 of 78 | 9,302.80 | 885.55 | 90.48% |
| **Sum of medians** | **1.0 pilot** | | **10,470.87** | **1,259.91** | **87.97%** |

[Cadence](../apps/cadence/metrics.trame) computes
`100 × (1 − total_after / total_before)`. This represents one typical
edit per case. As a sensitivity check, summing all 18 raw durations gives
89.42 to 11.18 s with Osage levels (87.49%) and 93.58 to 11.01 s with the
1.0 pilot (88.24%).

### Replay the report without Osage

The logs include nanosecond timings and test counts. Local paths and
individual test names were removed. The [converter](../scripts/to_csv.py)
checks differential results and matches the same variants within each cycle.

| Experiment | Samples and controls | Cadence input |
| --- | --- | --- |
| Osage levels | [JSONL](mesures-osage-2.0.jsonl) | [CSV](editions-osage-2.0.csv) |
| 1.0 pilot | [JSONL](mesures-2.0.jsonl) | [CSV](editions-2.0.csv) |

```sh
cargo build --locked --release
t=target/release/trame
mkdir -p .trame
$t app build apps/cadence/main.trame .trame/cadence --static
for suffix in osage-2.0 2.0; do
  python3 scripts/to_csv.py "docs/mesures-$suffix.jsonl" > .trame/editions.csv
  diff -u "docs/editions-$suffix.csv" .trame/editions.csv
  env -i .trame/cadence .trame/editions.csv - 80
done
```

Cadence checks the threshold before rounding. A failed threshold check
still leaves the report available for review.

### Repeat the source measurements

Use Python 3.11 or later, Cargo, matching LLVM coverage tools and a
sibling checkout of Osage containing both libraries. The
[driver](../scripts/validate.py) stops if the expected source fragments
have changed. It copies each library into its own temporary workspace.
`--osage-profiles` takes optimization levels from the Osage manifest.
The copy omits the other packages and workspace linker settings.

```sh
set -eu
mkdir -p .trame
t="$PWD/target/release/trame"
nice -n 10 ionice -c3 taskset -c 0-3 python3 scripts/validate.py ../osage \
  --trame "$t" --local --samples 5 --rounds 3 --osage-profiles > .trame/osage.jsonl
nice -n 10 ionice -c3 taskset -c 0-3 python3 scripts/validate.py ../osage \
  --trame "$t" --local --samples 5 --rounds 3 > .trame/pilot.jsonl
for run in osage pilot; do
  python3 scripts/to_csv.py ".trame/$run.jsonl" > ".trame/$run.csv"
  "$t" app run apps/cadence/main.trame ".trame/$run.csv" - 80
done
```

1. `record` builds the index and per-test coverage. `certify` compares the
   first valid edit with the full reference suite. This setup, excluded
   from the measured edits, costs 3.05 s for geometry and 15.18 s for audio
   with the Osage levels.
2. Five repetitions without edits measure test binary reuse. These samples
   are excluded from the reported savings.
3. Three cycles alternate six equivalent body edits. Each strategy sees
   each of three variants once per cycle. Timing begins after writing the
   file and ends at the server response or Cargo exit. The driver rejects
   reuse of the previous test binary after editing.
4. The control runs `cargo test --frozen --lib -p PACKAGE -- --test-threads=1`.
   Trame uses the resident server and graph with a separate incremental
   profile that disables optimization and debug information for the
   package. Overflow checks remain active. Timings combine these changes
   with test selection, so the contribution of selection alone is unknown.
5. The driver injects a geometry placement accounting error and a WAV
   header error into copies. The first breaks two tests and the second
   breaks one. The selection and the full suite find all three failures
   in both experiments. Neither valid nor faulty controls show a mismatch.

This experiment covers two previously measured functions. A signature,
configuration or dependency change can require the complete suite.
Run ignored tests, integration tests and downstream consumers separately.
These resident timings exclude the cost of a cold `daily` invocation.

## Compute path selection

The Osage geometry [calibration](calibration-2.0.json) used 262,147
pairs, one warm-up and five timed passes. Timing includes data layout,
transfers where applicable and host checks. Variant order rotates.

| Policy | Winner | Median | GPU |
| --- | --- | ---: | --- |
| `adaptive` | `tiled`, blocks of 512 pairs | 2.95 ms | Disagreed with f64 reference |
| `adaptive-f32` | `parallel-tiled`, blocks across cores | 6.91 ms | 34.17 ms |

Calibrations were independent. Forced execution on Iris Xe showed maximum
relative error of 2.03 × 10⁻⁷. The strict policy requires bitwise agreement.
For the three small streaming batches below, values are exact. Batch two
reuses the pipeline and buffers. Batch three changes size and rebuilds them.

```sh
cargo build --locked --release --features gpu
t=target/release/trame
f=../osage/crates/osage-geometry/view.trame
for mode in adaptive adaptive-f32 gpu; do
  "$t" profile "$f" retained_threshold 262147 "$mode"
done
printf '%s\n' '[[12,4],[12,3]]' '[[8,2],[9,3]]' '[[6,2]]' |
  "$t" stream examples/geometry.trame retained gpu
```

## Compiler and tooling checks

[Import tests](../tests/imports.rs) use two project roots and a shared
private cache. The second project compiles zero additional function
objects. An edit inside an import recompiles only `pick` for the contract
or `adjust[Num]` for the application. Callers are reused. An identical
repeat also skips linking.

[Native tests](../tests/app.rs) build with a search path restricted to
GCC and ld, then run static executables in an empty environment. Across
three numeric examples, 84 pure calls match the interpreter. The
[C and Rust clients](../tests/eco.rs) use one archive. [Cadence tests](../tests/cadence.rs)
compare reports, errors, thresholds and protection against file overwrite.

```sh
cargo fmt --all --check
cargo clippy --frozen --all-features --all-targets -- -D warnings
cargo test --frozen --all-targets -- --include-ignored --test-threads=2
cargo test --frozen --doc
target/release/trame validate examples --native
target/release/trame validate apps/cadence --native
export TRAME_EXE="$PWD/target/release/trame"
for app in examples/budget.trame apps/cadence/main.trame; do
  nvim --clean --headless "$app" -c 'luafile scripts/check_editor.lua'
done
```

Including ignored tests also exercises the separate LLVM export with
Clang. Checks of Cadence in the editor, MCP and `validate` stay static
to avoid application I/O during review. See the [practical guide](guide-2.0.md)
for each mode's commands and limits.
