# Practical guide to Trame

Start with [Cadence](#20-run-cadence) to try a command-line application.
For Rust, follow the [2.1 workspace guide](workspace.md) or use the
contract-only setup below. The numbered sections follow the releases
that introduced each feature. Run examples from the Trame repository
root on Linux x86-64.

## Setup

```sh
cargo build --locked --release
t=target/release/trame
$t --version
$t doctor
```

Stable Rust and Cargo build the compiler and its runtime. `doctor` reports
the tools on your path and the features compiled into the binary.
Run `cargo install --locked --path .` to install `trame` in your Cargo bin
directory.

| Task | Additional tools |
| --- | --- |
| Build a native program | `gcc`, `ld` and the host C libraries |
| Link with `--static` | Static system library archives |
| Export Rust and C bindings | `ar` |
| Collect Rust coverage | `llvm-cov` and `llvm-profdata` matching `rustc -vV` |
| Edit with `trame edit` | Neovim, tested with 0.12.6 |
| Run a GPU kernel | Cargo feature `--features gpu` and a Vulkan driver |

With rustup, put the active toolchain's coverage tools first on the path
for this terminal.

```sh
rustup component add llvm-tools-preview
host=$(rustc -vV | sed -n 's/^host: //p')
export PATH="$(rustc --print sysroot)/lib/rustlib/$host/bin:$PATH"
```

Run tests and applications only from trusted projects. Applications can
read and write files.

## 1.1 Contracts in Osage

A contract-only `trame.workspace` at the workspace root pairs each
Cargo library with a numeric contract and a generated Rust module.
Both paths are relative to the package. These are the two contract
entries used by Osage.

```text
osage-geometry view.trame src/contracts.rs
osage-sound-analysis duration.trame src/duration.rs
```

Cargo can build the checked-in Rust without Trame. `check` verifies the
assertions, resolves imports and compares the generated Rust byte for
byte with the expected translation. A mismatch stops validation.

With a sibling Osage checkout and cached dependencies, check a known-good
revision and record a baseline.

```sh
t=target/release/trame
$t daily ../osage check
$t daily ../osage record
```

The current Osage manifest also includes `@workspace`. That makes these
commands cover all members. For the project's own instrumentation settings,
run `tools/trame check` and `tools/trame record` from Osage instead.
Set `TRAME_EXE` to select a binary. Use the same entry point for each step.

In a contract-only project, `target/trame/<package>.json` stores the
fingerprints, Rust graph and coverage for each library. The workspace
mode uses `target/trame/workspace`. After editing Rust, validate the change.

```sh
target/release/trame daily ../osage local
target/release/trame daily ../osage certify
```

The Osage wrapper equivalents are `tools/trame local` and
`tools/trame certify`.

## 1.2 Select tests after an edit

Every `daily` mode checks the contracts first. `quick` and `local` skip
unchanged libraries. The report then shows `unchanged: true` and zero
tests run. The table describes the **contract-only** mode. In
[workspace mode](workspace.md#check-an-edit), both sides of a comparison
use the same Cargo profile and include active integration tests.

| Mode | Work per library |
| --- | --- |
| `quick` | Run the selected tests with the usual test profile. |
| `qualify` | Compare their failures with those of the Cargo library suite. |
| `local` | Use a lightweight incremental profile for small selections. |
| `certify` | Compare the local run with the regular Cargo library suite. |
| `full` | Run all active library unit tests, even without a saved reference. |

The local profile uses `opt-level=0`, `debug=0` and `incremental=true`
in `target/trame/local`. Integer overflow checks retain their settings.
An empty selection, a predicted cost of at least 75% of the full suite,
or an analysis fallback triggers the regular library suite. A signature,
dependency or `Cargo.lock` change can trigger this fallback.

For repeated edits in one library, keep `test-server` running. It accepts
one JSON request per line. Use a single-library snapshot made by `record`
or by the contract-only `daily record`.

```sh
t=target/release/trame
mkdir -p .trame
ref=.trame/geometry.json
$t record ../osage osage-geometry "$ref"
$t test-server ../osage "$ref" <<'REQUESTS'
{"id":1,"op":"local"}
{"id":2,"op":"certify"}
REQUESTS
```

Check `ok` on every response. `reused` refers to the test executable.
Each request runs the selected tests again. `missed` lists failures only
seen by the reference run. `unstable` lists failures only seen in the
selection. Investigate discrepancies before recording again.

Keep integration, documentation and downstream tests in CI. The
[2.0 measurements](validation-2.0.md) cover known function-body edits
with the resident server and include compilation. A new project or
cold build can behave very differently.

## 1.3 Modules and shared objects

A line such as `use "metrics.trame"` imports a file relative to its
importer. Resolved paths must stay under the entry file's directory.
Trame loads dependencies before their users, deduplicates canonical
paths and rejects cycles. All names share a global scope.

```sh
t=target/release/trame
$t modules apps/cadence/main.trame
mkdir -p .trame
$t app build apps/cadence/main.trame .trame/cadence
$t app build apps/cadence/main.trame .trame/cadence
```

`modules` lists fingerprints, imports and standard modules. On the second
identical build, look for `compiled: []`, specializations under `reused`
and `linked: false`. Projects share a content-addressed object cache under
`$XDG_CACHE_HOME/trame` or `$HOME/.cache/trame`. A function-body change
can reuse its callers' objects and still require linking. Keep this cache
private to your account.

For numeric contracts, `objects` emits objects for the pure functions
needed by the entry point. `build` generates Rust and reuses previously
checked declarations.

```sh
target/release/trame objects examples/budget.trame frame
target/release/trame build examples/budget.trame
```

## 1.4 CPU and GPU selection

Batch execution accepts a total numeric function with two parameters
and a single arithmetic operation in parameter order. Both adaptive
modes also work on CPU-only builds.

```sh
cargo build --locked --release --features gpu
t=target/release/trame
f=examples/geometry.trame
$t profile "$f" retained 262147 adaptive
$t profile "$f" retained 262147 adaptive-f32
printf '%s\n' '[[12,4],[12,3]]' '[[8,2],[9,3]]' | $t stream "$f" retained adaptive
```

Trame compares scalar code, available AVX SIMD instructions, multiple
cores, direct reads of pairs and processing in blocks of 512 pairs on
one or several threads. The GPU joins when the build and driver support
it. `calibration` lists timings and exclusion reasons. Trame picks the
best median over five warm runs, including data layout, transfers and
numeric checks.

`adaptive` requires bitwise agreement with the `f64` reference.
`adaptive-f32` also accepts the GPU under the
[precision rules](environnement.md#optional-gpu). Each batch is checked.
If the chosen path fails, Trame falls back to scalar execution.

`profile` measures again with synthetic data. `batch` and `stream` can
reuse a choice for the same kernel, policy, size and machine. `stream`
accepts one JSON array per line. In `gpu` mode, `gpu_reused` indicates
reuse of the device, pipeline and buffers for the latest matching kernel
and size. Inspect `error` on each response.

## 1.5 Block programs

A `.trame` file contains either [numeric contracts](langage.md) or a
block program. A program defines `fn main()` without arguments or a
return value. This example labels a set of timings and computes a median
while preserving the original values.

```sh
mkdir -p .trame
cat > .trame/timings.trame <<'TRAME'
use "std:stats"
struct Series<T> { label: Text, samples: Array<T> }

fn size<T>(s: Series<T>) -> Num { len(s.samples) }

fn main() {
    let mut xs: Array<Num> = [];
    for x in [9, 3, 5] { push(xs, x); }
    let s = Series { label: "Build", samples: xs };
    xs[0] = 1;
    check(size(s) == 3);
    check(median(xs) == 3);
    print(s.label + " = " + show(median(s.samples)) + " ms");
}
TRAME
target/release/trame app check .trame/timings.trame
target/release/trame app run .trame/timings.trame
```

The output is `Build = 5 ms`. Composite values share reference-counted
storage. Writing to `xs[0]` triggers a copy, preserving the array held by
`s`. Storage is released with the last reference.

- Scalar types are `Num` (finite double precision), `Bool` and `Text`.
  Every element of `Array<T>` has the same type. Annotate empty arrays.
- `let` creates an immutable binding. `let mut` allows reassignment,
  `push` and indexed updates. Integer indices start at zero. An out-of-range
  index or nonfinite result stops execution.
- Supply structure fields in declaration order. The compiler infers
  generic parameters from values and specializes called functions for
  the types it encounters. A structure cannot contain itself directly by
  value. A tree can store `children: Array<Node>` inside `Node`.
- A block's last expression without a semicolon supplies its value.
  Both arms of an `if` must have the same type. `for` visits the original
  array's values. `while` evaluates a Boolean condition.
- `args()` returns program arguments. `lines()` reads standard input.
  `read` loads a text file. `write` creates a file and refuses to overwrite
  an existing one. `check` asserts a condition and `fail` stops with a message.

See [collections.trame](../examples/collections.trame) and the
[Cadence statistics module](../apps/cadence/metrics.trame).

## 1.6 Native executables

```sh
t=target/release/trame
mkdir -p .trame
$t native examples/budget.trame frame .trame/frame --static
.trame/frame 12000 4300
.trame/frame 100 101
$t app build apps/cadence/main.trame .trame/cadence --static
.trame/cadence --help
```

The two budget calls return `7700` and `none`. The latter fails its
precondition. For a block program, `native SOURCE main OUTPUT` is
equivalent to `app build SOURCE OUTPUT`.

Cranelift emits x86-64 Linux ELF objects. It lowers pure numeric
operations and application calls and branches. Application values use
the runtime embedded in Trame. Linking uses `gcc` and `ld`. Once Trame
is built, compiling a Trame program requires neither Clang nor rustc.
Without `--static` the executable uses the host's dynamic libraries.
Trame refuses to replace an unrelated or modified output. Executable
metadata lives under `.trame/native` in the output directory.

## 1.7 Editor and AI assistance

```sh
t=target/release/trame
$t context apps/cadence/main.trame gain
$t edit examples/budget.trame
```

In Neovim, `:TrameContext remaining` shows dependencies and the impact
of a change. F6 verifies contracts or statically checks an application.
For the budget contract, run `:TrameDebug frame 12000 4300`, press F11
to step into the call and F5 to finish. `:TrameProfile frame 12000 4300`
times the numeric interpreter's steps. Stepping and profiling apply to
contracts. Exit with `:qa`.

To connect a Model Context Protocol (MCP) client over standard input
and output, configure the binary and the file to examine. Adapt this
example to your checkout.

```json
{
  "mcpServers": {
    "trame": {
      "command": "/path/to/trame/target/release/trame",
      "args": ["mcp", "/path/to/trame/examples/geometry.trame"]
    }
  }
}
```

| MCP tool | Result |
| --- | --- |
| `trame_context` | Declarations, dependencies, impact and a `digest` |
| `trame_verify` | Contract verification or static application checks |
| `trame_run` | Evaluation of a pure numeric function |
| `trame_propose` | Checked proposal and affected declarations |

The server operates on a read-only snapshot loaded at startup.
Environment reads and application I/O are disabled. Restart it after
editing. The client supplies any model and receives source code. Review
its privacy settings before sharing a project.

### Review generated tests

This example uses `jq` and a temporary copy. It turns observed results
of a pure function into `case` declarations.

```sh
t=target/release/trame
d=$(mktemp -d)
f="$d/geometry.trame"
cp examples/geometry.trame "$f"
$t context "$f" retained |
  jq '{base: .digest, action: "cases", name: "retained"}' > "$d/edit.json"
$t propose "$f" "$d/edit.json" > "$d/preview.json"
jq '{generated, impacted, verified, digest}' "$d/preview.json"
jq -r .candidate "$d/preview.json"
```

Read the candidate carefully. An old observation may preserve a bug.
Once satisfied, apply the proposal to the copy in the same terminal.

```sh
$t apply "$f" "$d/edit.json" "$(jq -r .digest "$d/preview.json")"
$t verify "$f"
```

The `insert` and `replace` actions take a `code` field containing one
declaration of the requested name. Proposals edit the entry file.
Imported declarations remain read-only. Trame verifies the resolved
graph and replays earlier numeric observations. For an application, it
checks types without running the program. A stale base, a changed
dependency or a different approval digest stops `apply`.

## 1.8 Packages and libraries

| Import | Available functions |
| --- | --- |
| [`use "std:collections"`](../std/collections.trame) | `first`, `last`, `empty` and `contains_text` in block programs |
| [`use "std:stats"`](../std/stats.trame) | `sum`, `mean`, `sorted` and `median` on numeric arrays |
| [`use "std:units"`](../std/units.trame) | Numeric contract `elapsed` for converting frames and a rate to seconds |

Packages come from local directories. This example creates a library,
pins it in a project and uses it with `std:stats`.

```sh
t=target/release/trame
d=$(mktemp -d)
$t pkg init "$d/lib" helpers 1.0.0
echo 'fn double(x: Num) -> Num { x * 2 }' > "$d/lib/lib.trame"
mkdir "$d/project"
$t pkg add "$d/project" "$d/lib"
$t pkg list "$d/project"
$t pkg verify "$d/project"
cat > "$d/project/main.trame" <<'TRAME'
use "pkg:helpers"
use "std:stats"
fn main() { print(double(median([3, 7, 5]))); }
TRAME
$t app run "$d/project/main.trame"
```

The program prints `10`. Commit `trame.lock` and `trame-packages/`
together. Each library is copied there with its resolved dependencies.
The loader checks the fingerprint at every import. To change the
contents, increment the version in `trame-package.json` and run
`$t pkg update "$d/project" "$d/lib"`. The command
`$t pkg remove "$d/project" helpers` removes the lock entry. The package
manager works offline with exact versions.

### Call a contract from C and Rust

```sh
t=target/release/trame
d=$(mktemp -d)
echo 'use "std:units"' > "$d/time.trame"
$t export "$d/time.trame" "$d/api"
cat > "$d/demo.c" <<'C'
#include "api/trame.h"
#include <math.h>
int main(void) {
    return !(trame_elapsed(120, 60) == 2 && isnan(trame_elapsed(12, 0)));
}
C
gcc "$d/demo.c" -L"$d/api" -ltrame -o "$d/demo-c"
"$d/demo-c"
cat > "$d/demo.rs" <<'RS'
include!("api/trame.rs");
fn main() {
    assert_eq!(try_elapsed(120.0, 60.0), Some(2.0));
    assert_eq!(try_elapsed(12.0, 0.0), None);
}
RS
rustc --edition=2024 "$d/demo.rs" -L "$d/api" -o "$d/demo-rust"
"$d/demo-rust"
```

`export` requires a new destination directory. Both programs link the same
`libtrame.a` archive and exit silently on success. The interface exposes
pure double-precision numeric functions. For rejected input the C symbol
`trame_NAME` returns NaN and the Rust function `try_NAME` returns `None`.

## 2.0 Run Cadence

[Cadence](../apps/cadence/main.trame) compares two series of measurements
and writes a Markdown report. The sample saves exactly 80%. With a threshold
of 81, Cadence writes the report and exits unsuccessfully.

```sh
t=target/release/trame
$t validate apps/cadence --native
$t app run apps/cadence/main.trame apps/cadence/sample.csv - 80
mkdir -p .trame
$t app build apps/cadence/main.trame .trame/cadence --static
.trame/cadence docs/editions-2.0.csv - 80
.trame/cadence docs/editions-osage-2.0.csv - 80
printf '%s\n' 'cas,avant_ms,apres_ms' 'audio,100,15' | .trame/cadence - - 80
```

Run `cadence [input.csv|-] [report.md|-] [minimum_gain]`.
A dash selects standard input or output. For a persistent report, give
a new output path. Use one unquoted row per sample, with a case name,
a strictly positive initial duration and a nonnegative final duration in
milliseconds. Use a decimal point. The optional first line is the literal
header `cas,avant_ms,apres_ms` (case, before, after). Cadence keeps the
original French report labels.

Cadence sums the case medians for each strategy and calculates
`100 × (1 − total_after / total_before)`. The
[initial 18 pairs](editions-2.0.csv) give 87.97%. The
[18 pairs using Osage profiles](editions-osage-2.0.csv) give 88.13%.
The threshold applies to the unrounded aggregate. The
[second run's raw data](mesures-osage-2.0.jsonl) include nanosecond
timings and selection checks.

The [manifest](../apps/cadence/trame.json) declares the entry point.
For an application, `validate --native` checks types and builds the
executable with `executed: false`. Run explicit scenarios afterward.
For numeric contracts, `validate examples --native` also compares
observed pure calls with the generated programs' results.
