# Cargo workspaces

Trame 2.1 can track every library and binary in a Cargo workspace.
Create `trame.workspace` at the workspace root. A single line enables
automatic discovery.

```text
@workspace
```

Trame reads members and local dependencies from `cargo metadata`. New
members appear at the next check. Local dependencies outside that set
are rejected. You can also keep existing numeric contracts, declare
shared inputs and skip large generated outputs.

```text
@workspace
@input spec/proto
@exclude tools/render/out
geometry view.trame src/contracts.rs
```

Directive paths are relative to the workspace root. Use `@input` for files
and directories shared across packages or read by external build scripts.
Reserve `@exclude` for a generated `out` directory directly under a package.
Trame already skips `target`, `.git` and `.trame`.

On a contract line, both paths are relative to the named package. Trame
checks the contract and its generated Rust even when you select a different
package. Without `@workspace`, the [contract-only workflow](guide-2.0.md#11-contracts-in-osage)
remains available.

## Record a baseline

Install the [Trame CLI](guide-2.0.md#setup) and use stable Rust with
an up-to-date `Cargo.lock`. Trame runs Cargo in `--frozen` mode.
Fetch dependencies and put the matching LLVM tools on your path.

```sh
cargo fetch --locked
rustup component add llvm-tools-preview
host=$(rustc -vV | sed -n 's/^host: //p')
export PATH="$(rustc --print sysroot)/lib/rustlib/$host/bin:$PATH"
trame daily . check
trame daily . status
trame daily . record
```

Record a known-good revision. A single Cargo invocation builds the
instrumented unit tests for libraries and binaries. Trame then runs
each active test with a separate LLVM profile. Packages without active
unit tests go through `cargo test`. Trame replaces the catalog under
`target/trame/workspace` only after a successful run and a second check
of the inputs. Keep it local to this worktree.

## Check an edit

Replace the example path and package name with your own. Use the plan to
find downstream consumers. Iterate with `local`, then compare the selected
tests with all active test targets using `certify`.

```sh
trame plan . crates/geometry/src/lib.rs
trame daily . local
trame daily . certify geometry
trame daily . full geometry
```

Each `daily` command accepts an optional **exact** list of package names.
Include all consumers from the plan or omit the list to cover the
workspace. A targeted recording preserves the other baselines.

| Mode | Behavior |
| --- | --- |
| `check` | Enumerate Cargo packages and verify contracts against their generated Rust. |
| `status` | Show each package's strategy, counters and whether its baseline still matches. |
| `record` | Collect a per-test coverage map on the reference revision. |
| `local`, `quick` | Reuse unchanged packages and select tests for changed or unrecorded ones. |
| `certify`, `qualify` | Run the selection, then all active tests in the same profile, even for an unchanged package. |
| `full` | Run all active test targets once. |

## Read the report

The JSON separates the number of workspace members (`workspace`) from
the number under review (`count`). Each entry in `packages` has a
`strategy` of `unrecorded`, `per-test` or `cargo`. Line counts under
`coverage` describe files observed during instrumentation. Multiple
targets can reach the same line. Ignored tests have a separate count.

For a package under test, `tests.selected_run` includes active integration
tests. `tests.total` counts the active set. Identifiers such as
`bin:demo::tests::read` include the target kind and name. `compiled_only`
means no active tests ran. In comparison mode, `missed` lists failures
seen only in the full run and `unstable` lists failures seen only in the
first pass. Any failure makes the command exit unsuccessfully.

Changes to dependencies, configuration, signatures or the set of tests
can expand the selection. Missing references and uncovered bodies also
trigger a fallback. Ambiguous names can add tests. Coverage describes
previous executions, so retain the project's Cargo checks for doctests,
feature combinations, platforms and custom harnesses. Undeclared
external inputs and service state are outside the graph.

## Control the build cost

By default, `record` adds `-C instrument-coverage` to `RUSTFLAGS`.
On a large project, set `TRAME_COVERAGE_WRAPPER` to a
`RUSTC_WORKSPACE_WRAPPER` that instruments only `--test` compilations.
List the wrapper under `@input`. Set `TRAME_DEP_OPT` to an optimization
level from 0 to 3 for test-profile dependencies. Keep these settings
consistent across runs.

## See it in Osage

The [Osage manifest](https://github.com/smichea/osage/blob/main/trame.workspace)
combines automatic discovery with geometry and audio contracts. Its
[wrapper](https://github.com/smichea/osage/blob/main/tools/trame)
sets up the instrumentation profile. At
[revision 6041526](https://github.com/smichea/osage/commit/6041526b8d4e59452c96e4535f397b15681d4cbd),
the recorded workspace contained 62 packages, 80 library and binary test
harnesses, 1,520 active unit tests and 71 ignored tests. The line map
covered 83,588 of 129,516 instrumented lines (64.54%), including test and
generated code. This is separate from the [two-library timing study](validation-2.0.md).
