# Trame 1.0 guide

> Historical guide. See [the practical guide](guide-2.0.md) for the
> current native backend, GPU reuse and four MCP tools. See
> [Cargo workspaces](workspace.md) for automatic package discovery.

Trame 1.0 targeted small numeric libraries and Rust projects with slow
tests. The supported surface covered Linux x86-64, the CLI, version 1
project files and repository examples. Compiler internals and cache
formats can change.

## Setup

```sh
cargo install --locked --path .
trame --version
trame doctor
trame init my-project
trame validate my-project
trame edit my-project/main.trame
```

The core includes the interpreter, contract verification and Rust and
LLVM generation. `doctor` reports tools on the path and compiled features.
A GPU status means the backend was compiled. Run a GPU profile to check
access to the device.

| Feature | Optional dependencies in 1.0 |
| --- | --- |
| Native objects and programs | Clang, host linker and C library |
| Static executable | Static C library archives as well |
| Rust coverage | Cargo, rustc and compatible `llvm-cov` and `llvm-profdata` |
| Rust mutations | Cargo and GNU `timeout` |
| Integrated editor | Neovim, tested with 0.12.6 |
| GPU | `--features gpu` and a Vulkan driver |
| Reproducing experiments | Python 3 and local pilot sources |

Rust builds and tests execute local code. Use trusted sources. The
temporary copy protects the originals during mutation testing. It offers
no operating system isolation.

## 0.3 Continuous Rust validation

Record a known-good revision. The following example uses Osage. Snapshot
paths are relative to the workspace root.

```sh
mkdir -p .trame
trame record ../osage osage-geometry .trame/geometry.json
trame test-server ../osage .trame/geometry.json
```

Write one JSON request per line. Each response echoes `id`.

```jsonl
{"id":1,"op":"qualify"}
{"id":2,"op":"smart"}
{"id":3,"op":"quick"}
{"id":4,"op":"full"}
{"id":5,"op":"reload"}
```

| Operation | Execution |
| --- | --- |
| `quick` | Selected tests and previous failures still active |
| `smart` | Whole library for empty selections or estimated cost of at least 75% of the total |
| `full` | All active unit tests from the same binary |
| `qualify` | Selection, then full library through Cargo, comparing failures |
| `reload` | Discard the executable, reindex and run the entire suite |

The server keeps a private copy of the Cargo test binary, enumerates
tests and checks file fingerprints before and after each run. Tests
execute again on each request. Tracked changes invalidate the binary.
`record` timings include the instrumented process and provide estimates.
`priority` can help plan reruns. The Rust harness controls actual order.

Check **`ok` in every response**. A failed request leaves the server
running. Changes to external files, tooling, environment variables or
Cargo options may require a restart and new recording. Tests depending
on paths relative to their binary or dynamic resources may require
`cargo test`. Keep the reference suite in CI.

```sh
trame audit ../osage osage-geometry 10 > .trame/audit.json
```

The audit creates a minimal package in a temporary directory, runs its
reference tests and instruments ordinary `if` decisions and the operands
of `&&` and `||`. The last argument limits comparison mutations. Zero
requests instrumentation alone. Each test runs in a separate process.
`first_hits` records the order of first observed outcomes per test.
At site `i` the indices `2*i` and `2*i+1` represent false and true.
This order omits repeated loop iterations.

The audit targets small libraries without dependencies, features or
`build.rs`. Conditional code, macros, `if let`, constant expressions and
implicit manifest dependencies limit fidelity. Compile errors and timeouts
over 30 seconds are listed separately. A surviving mutation may be
equivalent or expose a weak test.

## 0.4 Incremental compilation

```sh
trame build examples/budget.trame examples/geometry.trame
trame objects examples/budget.trame frame
trame objects examples/budget.trame frame
```

The resident service shares checked nodes when text, declaration order
and dependencies allow it. `objects` builds pure functions reachable from
the requested entry point, or all pure functions if no name is given.
In 1.0, object keys included LLVM translation, Clang version and generator
options. Integrity checks ran before reuse. Up to four independent
compilations could run in parallel. Tracking a caller's contract separately
from the body lets a symbol call survive an internal change, leaving one
object and the final link to rebuild. Rustc still controls its own decisions.

## 0.5 Choose a compute path

```sh
cargo build --locked --release --features gpu
t=target/release/trame
$t profile examples/geometry.trame retained 262147 adaptive
$t profile examples/geometry.trame retained 262147 adaptive-f32
echo '[[12,4],[12,3]]' | $t batch examples/geometry.trame retained adaptive
```

`auto` compares CPU kernels. `adaptive` and `adaptive-f32` measure complete
available paths in rotating order, with five runs after warm-up. Timings
include array preparation, computation, validation and, for Vulkan in 1.0,
pipeline creation and transfers. `excluded` records unavailable or incorrect
paths. The best median wins.

`adaptive` requires bitwise agreement with `f64` including signed zero.
`adaptive-f32` accepts the [GPU tolerance](environnement.md#optional-gpu).
Each new dataset is checked, even on reuse. A mismatch triggers scalar
execution. Selection depends on the kernel, exact size, precision policy
and detectable hardware. `profile` forces a new measurement. `batch`
reuses a saved selection. Reprofile after changes in load, drivers or
the input distribution.

## 0.6 Relations between arguments

```text
type Budget = finite(0, 1000000) unit triangle
fn remaining(limit: Budget, spent: Budget) -> Budget requires spent <= limit ensures result <= limit ensures result >= 0 = limit - spent
fn frame(limit: Budget, spent: Budget) -> _ = remaining(limit, spent)
case frame(12000, 4300) = 7700
case frame(100, 101) = none
```

Comparing parameters of the same nominal type lets Trame prove that a
difference stays nonnegative. It propagates bounds and transitive order,
detects contradictory preconditions and checks postconditions with
intervals and monotonicity. Here the first function rejects an overspent
budget and its caller propagates the absent result. Trame rejects an
expression when it cannot establish safety. `check`, `compile`, `build`,
objects and the LSP server also check explicit examples.

## 0.7 Standalone executables

```sh
mkdir -p .trame
trame native examples/budget.trame frame .trame/frame --static
.trame/frame 12000 4300
.trame/frame 100 101
```

In 1.0 Trame generated LLVM operations and a C entry point for arguments
and printing. Clang compiled and linked them. Static targets run without
Trame, Rust, Clang or dynamic libraries. Other targets require the local C
library. [Current releases use Cranelift](guide-2.0.md#16-native-executables).

Arguments are positional numbers. Standard output uses at most 17
significant digits. A failed precondition prints `none`. An out-of-domain
value or wrong arity returns exit code 2. Functions with `env` effects
are excluded. Builds refuse to overwrite unrelated files or manually
modified executables. Ownership metadata lives under `.trame/native`
beside the executable.

## 0.8 Editor, debugger, profiling and AI

```sh
trame edit examples/budget.trame
```

This starts Neovim with `--clean`, syntax highlighting, LSP and a results
pane. Debugging and profiling use the saved file. Save with `:w` and
restart debugging after an edit.

| Neovim command | Action |
| --- | --- |
| `:TrameDebug frame 12000 4300` | Pause at entry |
| F9 on `remaining` | Toggle a breakpoint |
| F5, F10, F11 | Continue, step over, step in |
| `:TrameRestart` | Restore initial arguments |
| F6 | Check examples and boundaries |
| `:TrameProfile frame 12000 4300` | Time 1,000 runs |
| `:TrameContext remaining` | View dependencies and impact |
| `:qa` | Quit |

In a terminal, `trame debug examples/budget.trame frame 12000 4300`
accepts `break remaining`, `continue`, `step`, `next`, `status`, `restart`,
`clear remaining` and `quit`. A pipe returns one JSON response per command.
`trame hotspots examples/budget.trame frame 1000 12000 4300` measures
interpreter steps with debugging overhead. Profiles group entry and
return times by function. Use a separate benchmark for native performance.

`trame context SOURCE [NAME]` returns relevant declarations, lines,
dependencies, effects and transitive impact. For clients supporting
[MCP 2025-11-25](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle),
run `trame mcp SOURCE` over [stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports).

```json
{
  "mcpServers": {
    "trame": {
      "command": "trame",
      "args": ["mcp", "/absolute/path/my-project/main.trame"]
    }
  }
}
```

The three original [tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)
are `trame_context`, `trame_verify` and `trame_run`. Restart the server to
load a new module snapshot. It rejects request-supplied paths, environment
reads and external execution. The server calls no model. Context contains
source code, so choose a client suitable for the project's privacy rules.

## 1.0 Daily validation

`init` creates a module, manifest, `golden.json` replay and Git exclusions.
Here is a `trame.json` manifest.

```json
{
  "version": 1,
  "modules": [
    {"source":"main.trame","replay":"golden.json"},
    {"source":"budget.trame","rust":"generated/budget.rs"}
  ]
}
```

Only `source` is mandatory per module. Paths must stay inside the project.
Unsupported manifests, duplicate sources and unexpected fields are
rejected. `trame validate DIRECTORY` runs assertions and probes, compares
saved observations and checks declared Rust output. `--native` rebuilds
observed pure entry points in a temporary directory and compares each call
with the executable. Environment reads are reported and skipped.

```sh
trame validate examples --native
trame validate my-project
```

After an intentional change, use `verify` to create a fresh replay, inspect
the differences and update `replay`. Version accepted observations.
A baseline alone cannot prove the absence of bugs.
