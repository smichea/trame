# Trame 1.0 measurements

December 28, 2026, Intel Core i5-1335U, Linux x86-64, Rust 1.99.0,
Clang 23.1.3 and Intel Iris Xe. Other compilations were active.
See the [raw samples](mesures-1.0.json),
[revision 940683e](https://github.com/smichea/trame/commit/940683e82484b5b4b7ce3393345d3005ae6a6efc)
and [1.0 guide](guide.md) for variability, source and prerequisites.

## Validation after an edit

The driver used temporary copies of two Osage libraries. It measured
end-to-end latency including compilation after three equivalent body edits
per strategy. Coverage was recorded once before timing. Each edit
invalidated the test binary and each strategy saw each variant once.
Cargo ran the test profile with `opt-level=2` and one test thread.

| Library and function | Selected | Trame `quick` | Full Cargo |
| --- | ---: | ---: | ---: |
| Geometry, `resident_bytes` | 2 of 13 | 2.84 s | 2.47 s |
| Audio analysis, `pcm16` | 1 of 76 | 28.69 s | 43.66 s |

Median time fell 34% for audio and rose 15% for geometry. For short suites,
selection and binary setup can cost more than the skipped tests. Three
runs under load cannot establish a stable speedup on another machine.

`qualify` checked a valid edit and a faulty one against every active
library unit test through Cargo. Omitting descriptors from memory
accounting broke two tests. Corrupting the WAV signature broke one.
The selection found all three failures. Keep full project suites in CI
because these two faults cover only a small portion of possible changes.

## Repeated runs without edits

After qualification the server keeps a private binary and reruns the tests
on every request. Comparing `quick` with `full` isolates selection on that
binary. The Cargo column includes Cargo startup. Run order rotated over
five repetitions per mode. Values are medians.

| Library | Resident selection | Resident full suite | Full Cargo |
| --- | ---: | ---: | ---: |
| Geometry | 6.47 ms | 9.60 ms | 96.18 ms |
| Audio analysis | 14.55 ms | 15.94 s | 18.52 s |

## Rust coverage and mutations

The 13 active `osage-geometry` tests exercised 42 of 44 instrumented
condition and operand outcomes. Eight of ten comparison mutations
triggered failures. Survivors at lines 167 and 183 of `indexed.rs` changed
a guard on the number of indices or vertices produced. Test an extra item
right at the buffer boundary. The final length check may hide the effect.
Probes cover only the decisions supported by `audit`.

Two additional packages produced indexes and offline HTML reports.
`osage-procedural` had 98 symbols and 69 tracked files. `osage-render`
had 401 symbols and 137 files. This experiment excluded their complete
suites and those of the remaining Osage packages.

## Incremental compilation

The first two rows include startup and cache access. The first uses a
new source path with identical content each time. The final two measure
resident typed-module updates including JSON communication. Each
experiment had 31 runs.

| Experiment | Median | p95 |
| --- | ---: | ---: |
| First Rust output for `view.trame` | 5.141 ms | 14.669 ms |
| New invocation with cache | 4.956 ms | 7.389 ms |
| Edit `retained_threshold` in the service | 0.172 ms | 0.278 ms |
| Edit `pick_500` among 1,000 functions | 3.224 ms | 3.440 ms |

Each resident update rechecked one declaration. The modules reused 14
and 1,000 declarations respectively. Timing excludes object generation,
linking and rustc.

A separate native invalidation test copied `budget.trame` functions
without the expected-result examples. A cold build compiled `remaining`
and `frame`. Identical code skipped linking. Replacing the calculation
in `remaining` with the initial limit recompiled only that function and
relinked. For inputs 12,000 and 4,300, the static program's output changed
from 7,700 to 12,000 as expected.

## CPU and GPU selection

The Iris Xe test used a development build with `--features gpu` and
262,147 input pairs for `retained_threshold`. Maximum relative error on
the `f32` GPU was 2.03 × 10⁻⁷. Strict `adaptive` rejected it and picked AVX.
Under `adaptive-f32` the GPU qualified, but the scalar CPU had the lowest
median over five runs per variant, including preparation and checks.
Machine load varied considerably. Profile a release build on the target
data and hardware before choosing a production path.

## Contracts, native programs and editor

- All 42 Trame Rust tests passed, including Clang and LLVM tests. They
  exercised rejection of contradictory contracts, incorrect examples
  and stale generated code.
- Native runs of all 84 pure calls in three example modules agreed with
  the interpreter, including absent results. Environment reads were excluded.
- A temporary manifest with Osage's `view.trame` and `contracts.rs` checked
  generated Rust and 11 more native calls. A static `retained_threshold`
  returned `3` for `12 4` in an empty environment.
- Neovim 0.12.6 connected to LSP, stopped at a breakpoint, displayed
  variables and stepped through the calculation. The script also checked
  verification, profiling and context panels. Local protocol tests exercised
  MCP tools.
- In a control library, `smart` selected one of two tests after editing,
  then ran all three after adding a test without refreshing coverage.

## Reproduce

Run from the repository root with tools from the [1.0 guide](guide.md).
The examples and Trame tests run independently of Osage.

```sh
cargo fetch --locked
cargo fmt --all --check
cargo clippy --frozen --all-features --all-targets -- -D warnings
cargo test --frozen --all-targets -- --include-ignored --test-threads=2
cargo test --frozen --doc
cargo build --frozen --release
t=target/release/trame
$t validate examples --native
TRAME_EXE="$PWD/$t" nvim --headless --clean -n examples/budget.trame \
  -c 'luafile scripts/check_editor.lua'
python3 scripts/measure.py --samples 31
```

The pilot needs `crates/osage-sound-analysis` and `crates/osage-geometry`
including the geometry contract. The script stops if the expected edit
locations no longer match the source checkout.

```sh
python3 scripts/validate.py ../osage --samples 5 --package osage-sound-analysis
python3 scripts/validate.py ../osage --samples 5 --package osage-geometry
f=../osage/crates/osage-geometry/view.trame
python3 scripts/measure.py --samples 31 --source "$f"
target/release/trame audit ../osage osage-geometry 10
cargo build --frozen --features gpu
for mode in adaptive-f32 adaptive gpu; do
  target/debug/trame profile "$f" retained_threshold 262147 "$mode"
done
```
