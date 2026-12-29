# Trame 0.2 measurements

December 28, 2026 on Intel Core i5-1335U, Linux x86-64, Rust 1.99.0,
LLVM 23.1.1 and integrated Intel Iris Xe. Other builds shared the machine.
See the [raw samples](mesures-0.2.json) for dispersion and the
[original pilot](osage.md) for earlier observations.

## Scope of version 0.2

| Area | Verified capability | Limit in this release |
| --- | --- | --- |
| Distribution | Public repository, CI on push, independent project and reproducible Osage pilot | Source builds. Public CI runs independently of Osage. |
| Dependencies | Persistent Cargo graph with methods, functions, types, constants, signatures, bodies, resource fingerprints and observed tests | Rust syntax analysis without macro expansion or complete dynamic dispatch resolution |
| Incremental builds | Per-source cache, declaration reuse, resident compiler, transactional updates and parallel files | Tokens and keys are reread. No live relinking of a native Rust process. |
| Regression testing | Per-test LLVM line coverage, fallback, qualification, mutations and replay | Automatic condition checks and mutations covered Trame. Rust selection covered active library unit tests. |
| Language | Nominal types, units, bounds, exported structures and enums, preconditions, postconditions, return and effect inference | Copyable numbers. Generics, borrowing and dynamic structures stayed in Rust. |
| Execution | Column-based CPU variants, AVX, deterministic parallelism and optional Vulkan checked against CPU | Independent binary batches. GPU use was explicit and performance varied. |
| Compiler | Typed representation, standalone interpreter, Rust, LLVM and WGSL output | LLVM for pure numeric functions and WGSL for total binary kernels |
| Environment | CLI, JSON server, LSP in Neovim and HTML report in Chromium | File-level navigation and a local report snapshot |

## Development loop

Each row uses 31 measurements. The first two include startup and cache
management for Osage's `view.trame`. A cold build uses identical source
at a new path with no prior output. The operating system file cache stays
active.

| Experiment | Median | p95 |
| --- | ---: | ---: |
| `build` without a cache entry | 8.468 ms | 29.221 ms |
| Identical `build` with disk cache | 7.308 ms | 29.283 ms |
| Resident body edit, 14 reused declarations | 0.222 ms | 0.583 ms |
| Edit one function among 1,000 in a synthetic module | 21.641 ms | 67.985 ms |

The service receives the full text, checks declarations, updates operations
and replies in JSON. Timing includes communication. The test alternates
division with returning the first parameter while preserving the interface.
These resident updates meet the 100 ms small-edit target and the one-second
module target. They exclude host Rust compilation and provide no evidence
of halving a cold Rust build.

## Osage test selection

The graph had 62 packages. A `detail.rs` edit selected ten packages
including the changed one. The driver checked generated Rust byte for byte,
then ran 13 unit tests for `osage-geometry`. The index connected 68 symbols
to observed lines. Tests reached all 225 instrumented production lines in
three files and 230 lines across two test files. That leaves room for
undetected errors.

Three faults were introduced separately in a temporary copy. For each,
`qualify` compared the selection to the full library.

| Fault | Selected | Reference failures | Missed failures |
| --- | ---: | ---: | ---: |
| Reject spending exactly the remaining budget | 7 / 13 | 5 | 0 |
| Accept an infinite pixel target | 12 / 13 | 2 | 0 |
| Exclude descriptor size from resident memory | 2 / 13 | 2 | 0 |

The proposal totaled 21 of 39 tests, avoiding 46.2% of runs when using
`quick` alone. Qualification actually ran all 21 selected tests **and**
the 39 reference tests. A separate test supplied incorrect coverage and
confirmed that qualification reports a missed failure. Three simulated
faults are insufficient evidence to retire the reference suite.

Across nine alternating pairs after an equivalent edit already compiled,
`quick` took **198 ms** at the median and `cargo test --lib` took
**128 ms**. For this short suite the fixed analysis cost exceeded the
time saved. Prefer the whole suite in this case. Skipping 90% of tests
remained an open goal. Another nine edits with rebuild, link and full
suite had a 1.545 s median and 2.749 s p95. Load mattered.

## Mutations and numeric precision

Generated probes on the Osage contract covered all ten outcomes of five
domain predicates. They detected six of eight mutations. Adding
`case retained_threshold(12, 4) = 3` to a **copy** of the contract caught
the remaining two arithmetic substitutions. Eight mutations cannot
establish a general detection rate for nonequivalent mutants.

The `retained_threshold` CPU profile used 262,147 deterministic pairs.
AVX and parallel results matched the scalar Rust reference bit for bit.
Over the final nine repetitions, medians were 2.613 ms scalar, 4.692 ms
AVX and 6.290 ms parallel. Scalar won under this load. An earlier,
less loaded run selected AVX. Calibrate for the target machine and size.

On the same inputs, `f32` WGSL on Iris Xe produced maximum relative error
of 2.03 × 10⁻⁷ versus `f64`. A single 181.7 ms development-build measurement
included transfer and readback. Its scope differs from the optimized CPU
runs. It verifies execution and tolerance only.

## Reproduce

Use Cargo, Python 3, Clang and LLVM tools matching rustc. The
`llvm-tools-preview` component provides `llvm-cov` and `llvm-profdata`.
Put their directory on your path.

```sh
rustup component add llvm-tools-preview
export PATH="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin:$PATH"
cargo fetch --locked
cargo fmt --all --check
cargo clippy --frozen --all-targets --all-features -- -D warnings
cargo test --frozen --all-targets -- --include-ignored --test-threads=2
cargo test --frozen --doc
cargo build --frozen --release
python3 scripts/measure.py --samples 31
```

The following commands require the sibling pilot package and its cached
dependencies.

```sh
t=target/release/trame
f=../osage/crates/osage-geometry/view.trame
python3 scripts/measure.py --samples 31 --source "$f"
python3 scripts/check_osage.py ../osage --samples 9 --out .trame/validation --trame "$t"
$t profile "$f" retained_threshold 262147
xdg-open "$PWD/.trame/validation/report.html"
```

This final step requires a Vulkan adapter.

```sh
cargo build --frozen --features gpu
target/debug/trame profile "$f" retained_threshold 262147 gpu
```

The complete Trame and geometry library suites ran. The experiment
covered a subset of Osage packages and hardware.
