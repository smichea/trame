# Development tools

Run `trame --help` to list commands. Install the CLI with
`cargo install --locked --path .` or use `target/release/trame`.
See the [practical guide](guide-2.0.md) for applications, the integrated
editor, MCP tools, test selection and packages.

## Incremental compilation

`build SOURCE ...` compiles up to eight numeric entry points in parallel,
bounded by available CPUs. Each entry includes its imports. The output
sits next to the source under `.trame/FILE_NAME/module.rs`. The disposable
cache in `$XDG_CACHE_HOME/trame` or `$HOME/.cache/trame` is private to the
user. A per-source lock serializes writes. Each output file is replaced
atomically after verification.

A declaration's cache key includes its tokens and the interfaces of
earlier names it references. A function's parameters, types, effects and
contract clauses form its interface. Its operation belongs to the body.
When only the body changes, callers retain their type checks and find
the new definition by name. Lexical dependency discovery can cause extra
checks. A compiler revision or invalid checksum triggers recomputation.
`check` and `compile` always read the source without this cache.

`native` and `app build` also [share object files across projects](guide-2.0.md#13-modules-and-shared-objects).
The cache distinguishes function or specialization code, target and code
generator revision. The compiler verifies the fingerprint of each object
before reuse. `modules SOURCE` lists the file graph.

## Resident service

Run `trame serve` for numeric contracts. Send one JSON request per line on
standard input. For Rust libraries, use [the test server](guide-2.0.md#12-select-tests-after-an-edit).
Each response carries the same `id`, the active `generation` and either
`result` or `error`.

```sh
target/release/trame serve <<'REQUESTS'
{"id":1,"op":"update","source":"type V = finite(0)\nfn same(x: V) -> _ = x","verify":true}
{"id":2,"op":"inspect","name":"V"}
{"id":3,"op":"run","name":"same","args":["4.5"]}
{"id":4,"op":"update","source":"type V = finite(-1)"}
{"id":5,"op":"run","name":"same","args":["4.5"]}
REQUESTS
```

Request 4 fails. Request 5 still uses generation 1. `update` receives the
entire module. Setting `verify` adds example and boundary checks before
activation. `compile` returns Rust, `inspect` without a name returns the
typed module and `verify` returns a test summary. `run` arguments are
strings to preserve special values. The service stays local to the
process and rejects environment reads.

## Editor

`trame lsp` speaks the [Language Server Protocol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/)
over standard streams. It accepts full document synchronization, uses
UTF-16 positions and publishes the first compiler diagnostic. On valid
documents it provides file-level symbols, hover, definitions and
completion. Navigation excludes local names and cross-file references.
For a saved entry point, it combines the edited text with imports on disk.
A block-program diagnostic may point to the first line.

Run `trame edit apps/cadence/main.trame` to open the integrated Neovim
example. For a minimal Neovim configuration with `trame` on your path,
use this snippet.

```lua
vim.filetype.add({ extension = { trame = "trame" } })
vim.api.nvim_create_autocmd("FileType", {
  pattern = "trame",
  callback = function()
    vim.lsp.start({ name = "trame", cmd = { "trame", "lsp" }, root_dir = vim.fn.getcwd() })
  end,
})
```

## Interactive graph

`report SOURCE [HISTORY.jsonl]` writes self-contained HTML to standard
output. Pass a Trame contract or application, workspace root, saved Cargo
graph, Rust index or `record` snapshot. For imports, declaration lines
refer to the resolved text.

Select a name to show its direct dependencies, transitive impact and
observed tests when available. The filter also accepts a path. A `bench`
history adds medians, p95, baselines and warnings. Reports include
project names and declarations and exclude logged command arguments.
They load no external resources.

## Numeric execution

Trame's native path uses [Cranelift and the system linker](guide-2.0.md#16-native-executables).
Only the LLVM export example here requires Clang.

```sh
t=target/release/trame
f=examples/geometry.trame
mkdir -p .trame
$t emit "$f" llvm > .trame/geometry.ll
clang -O2 -c .trame/geometry.ll -o .trame/geometry.o
$t emit "$f" wgsl retained > .trame/retained.wgsl
$t profile "$f" retained 262147
echo '[[12,4],[12,3]]' | $t batch "$f" retained auto
```

`inspect` exposes the typed representation. The iterative interpreter and
the [LLVM](https://llvm.org/docs/LangRef.html) generator use the same
operations. LLVM output exports pure functions as `trame_NAME` using
`double`. Rejected inputs and failed preconditions return NaN. All Trame
domains exclude NaNs. Generated Rust exposes nominal types, structures,
enumerations and environment reads.

Batches accept a total function of two parameters with one arithmetic
operator in argument order. `batch` reads a JSON array of pairs and
preserves order. The original CPU modes use `f64` columns. `parallel`
splits output into disjoint slices. `avx` requires x86-64 and runtime
AVX support.

`auto` alternates variants over nine timed repetitions after warm-up.
Only paths matching the Rust reference bit for bit can win on median
time. This profiling includes thread creation and excludes reading,
array conversion and result checks. Reuse the chosen mode explicitly
to avoid recalibration.

`adaptive` and `adaptive-f32` also compare direct processing and conversion
in blocks of 512 pairs, on one or several threads. Timing includes array
preparation and result checks. The choice is cached. `profile` refreshes it.

### Optional GPU

```sh
cargo build --locked --release --features gpu
target/release/trame profile examples/geometry.trame retained 262147 gpu
echo '[[12,4],[12,3]]' | target/release/trame batch examples/geometry.trame retained gpu
printf '%s\n' '[[12,4],[12,3]]' '[[8,2],[9,3]]' |
  target/release/trame stream examples/geometry.trame retained gpu
```

The wgpu Vulkan backend runs the [WGSL](https://www.w3.org/TR/WGSL/)
produced by `emit`. The input buffer holds `vec2<f32>` pairs at group 0,
binding 0. Output uses binding 1. The host must check input domains.
See [adaptive policies](guide-2.0.md#14-cpu-and-gpu-selection) for GPU
eligibility. The original `auto` mode is CPU-only.

The GPU path rejects overflow, subnormals, conversions of nonzero inputs
to zero and outputs outside the contract. Each row is compared with its
original `f64` reference. The relative tolerance is eight times
`f32::EPSILON`. A zero reference requires numerical equality. Subtraction
with severe cancellation can therefore fail.

In `gpu` mode, timing covers upload, execution and readback. Pipeline
setup and comparison are excluded. Check the adapter type to distinguish
hardware from software rendering. The two equal-sized `stream` batches
above share the pipeline and buffers. The second reports
`"gpu_reused": true` and recomputes results on the new pairs.
