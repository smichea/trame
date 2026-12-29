# The Osage geometry pilot

On December 28, 2026 the pilot studied level-of-detail selection.
A projection can become infinite when an object crosses the camera's near
plane. The target error in pixels must stay finite. An upgrade costing
exactly the remaining budget must still be accepted. See also the
[0.2 measurements](validation.md).

## What changed

The dependency-free `osage-geometry` Rust package contains the planner
and indices. Existing rendering code continues to use re-exports from
`osage-procedural`. Public values remain `f64`. Generated code validates
them on entry and computes the detail retention threshold once per view.

The package ships `view.trame` alongside generated Rust. Normal Osage
builds run without Trame. `check` verifies byte-for-byte agreement.

## Method

Run these commands from Trame with Cargo dependencies cached and LLVM
coverage tools available.

```sh
cargo build --frozen
python3 scripts/check_osage.py ../osage --samples 9 --out .trame/complete
```

The script compares the saved graph with live selection. For
`crates/osage-geometry/src/detail.rs` the plan selected 10 of 62 workspace
packages. The script tested the core package. Renderer compatibility
was tested separately from this run.

Initially all 94 executable planner lines ran, yet the nine original tests
allowed an infinite target. A second recording exposed four untouched
lines in the indices. New tests reject infinity, inconsistent topology
declarations and vertex counts that differ from reservations.

The final 13 tests reached 89/89 planner lines, 102/102 index lines and
34/34 contract lines, including generated assertions. This count excludes
two separate test files. The tests caught two mutations on a temporary
copy, one affecting budget comparison and the other accepting infinity.
Complete line coverage alone cannot guarantee detection of a regression.

## Feedback time

Each sample starts Python, rewrites a comparison in the equivalent
opposite direction, rebuilds and runs library tests on an isolated
package copy. The two final series ran under different loads on a shared
machine. Each had one warm-up and nine samples.

| Series | Median | p95 |
| --- | ---: | ---: |
| 13 tests, initial run | 700 ms | 915 ms |
| 13 tests, repeat | 532 ms | 764 ms |

An earlier 11-test run under heavy load had a 1,060 ms median. With
nine runs the p95 is the maximum. Reaching the one-second target depends
on load. Earlier direct `rustc` tests with prebuilt Bevy used a different
protocol.

## Runtime cost

`plan_cost` evaluates 4,096 views with 128 placements. Both versions count
17,195,936 triangles. The comparison used the same optimization level and
measurement program for handwritten validation and generated code. The
first historical check reported a 29.74% increase for the candidate and
30.35% for a rerun of the baseline. The paired experiment therefore
alternated execution order on fixed logical CPUs, with 24 pairs each.

| Logical CPU | Handwritten median | Generated median | Median generated / handwritten ratio |
| --- | ---: | ---: | ---: |
| 2 | 134.22 ms | 133.10 ms | 0.9954 |
| 6 | 187.89 ms | 186.96 ms | 0.9963 |

Paired medians differ by less than 1%. This experiment does not establish
a general engine speedup. [Raw timings](mesures.json) use nanoseconds.
Each pair stores the reference first regardless of execution order.
The machine ran Linux x86-64 on an i5-1335U with Rust 1.99.0.

## Design references

Impact analysis uses paths declared by [Cargo](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html).
Coverage uses [Rust and LLVM instrumentation](https://doc.rust-lang.org/rustc/instrument-coverage.html).
The gap between reaching a line and catching a fault motivates
[mutation testing](https://mutants.rs/). The language explores
[F* refinement types](https://fstar-lang.org/tutorial/book/part1/part1_getting_off_the_ground.html)
and [Koka-style effects](https://koka-lang.github.io/koka/doc/book.html)
in a deliberately small numeric domain.
