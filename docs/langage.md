# Numeric contracts

Use a contract to express a calculation over named, constrained numeric
types. [Block programs](guide-2.0.md#15-block-programs) have separate
syntax for arrays, structures and generics. Use one syntax per program.

Trame translates contracts into Rust and can compile pure functions to
native objects with Cranelift. `emit` also exports LLVM IR. Write one
declaration per line. A `#` starts a comment. A name can refer only to
earlier declarations. The compiler rejects unknown references, duplicate
names and expressions whose safety it cannot establish.

```text
type PixelTarget = finite(0)
type Retention = finite(1)
type PixelScale = extended(0)
const DEFAULT_TARGET: PixelTarget = 1
fn retained(target: PixelTarget, factor: Retention) -> PixelTarget = target / factor
accept PixelScale inf
reject PixelTarget inf
reject PixelTarget nan
```

## Values and checks

Each type is nominal. Two types with identical domains are still distinct.
The domain applies to the rounded `f64` value, including signed zeros.
The lower bound must be finite and nonnegative.

| Syntax | Domain |
| --- | --- |
| `finite(m)` | Finite values greater than or equal to `m` |
| `finite(m, M)` | Finite values in the closed interval from `m` to `M` |
| `extended(m)` | The lower-bounded domain including positive infinity |

All domains exclude `nan` and `-inf`. An out-of-range constant or a
contradictory example stops code generation. `accept` and `reject` also
produce Rust assertions that check the translation against the contract.
Dynamic inputs pass through `Type::new(f64) -> Option<Type>`.
`get()` returns the checked value. The field is private to the generated
module.

## Arithmetic and function contracts

```text
type Pixels = finite(0, 8192) unit pixel
type Factor = finite(1, 16)
type Ratio = finite(0, 16)
enum Axis(Horizontal, Vertical)
struct Sample(distance: Pixels, axis: Axis)
fn retained(distance: Pixels, factor: Factor) -> _ ensures result <= 8192 = distance / factor
fn guarded(distance: Pixels, factor: Ratio) -> Pixels requires factor >= 1 ensures result >= 0 = distance / factor
case retained(12, 4) = 3
case guarded(12, 0) = none
```

The bounds in `finite(m, M)` are inclusive, finite and ordered. A label
such as `unit pixel` attaches a unit to a quantity. Addition and
subtraction require compatible units. You can declare a different output
range in the same unit. For ordinary multiplication and division, the
right operand must be dimensionless. The result retains the left unit.
Without units, the result keeps the left nominal type. Both arguments
to addition and subtraction must then share a type. Unit conversion is
never implicit.

Division by a rate has an additional rule. Given units `N` and `N_per_D`,
the result may use `D`. Neither `N` nor `D` may contain `_per_`.
In the [standard library](../std/units.trame), `elapsed(120, 60)` converts
120 frames at 60 frames per second to 2 seconds. The rate's minimum
excludes division by zero.

```text
use "std:units"
case elapsed(24000, 48000) = 0.5
reject FrameRate 0
```

A function can return a parameter, a constant or the result of calling
an earlier function. Argument types must match exactly. For `+`, `-`, `*`
and `/`, the compiler derives an interval from the endpoints of both
parameters. It requires finite input domains, a strictly positive divisor
and finite extreme results within the output domain. On nonnegative
inputs each operation is monotone in each argument, accounting for its
direction. For example, the minimum of `a - b` uses the smallest `a`
and largest `b`. Proofs relying on correlations can be rejected.

`requires param >= n` or `requires param <= n` narrows an input before
the proof. A failed runtime precondition returns `none`. The compiler
must prove `ensures result >= n` or `ensures result <= n` for every
present result. Place all preconditions before postconditions. Several
clauses can appear in sequence. You can compare two parameters of the
same nominal type or bound a result by a parameter. See
[relational proofs](guide.md#06-relations-between-arguments).
A function that can fail returns `Option<T>` in generated Rust. This
property propagates through calls.

`-> _` infers the type of the returned value, called function or left
operand. Direct environment reads require an explicit type. `struct`
and `enum` generate copyable Rust types with public fields and payload-free
variants. The contract operations themselves are scalar. Pure expressions
exclude mutable references, explicit allocation and recursion. Rust's
borrowing rules still apply in the host program.

## Test cases and replay

```sh
t=target/release/trame
f=examples/geometry.trame
mkdir -p .trame
$t verify "$f" .trame/cases-v1.json
$t mutate "$f"
$t replay "$f" .trame/cases-v1.json
```

The compiler checks `accept` and `reject` during compilation. `case`
checks input and expected types and compares the result during compilation,
verification and generated Rust tests. Function results distinguish signed
zeros.

`verify` exercises bounds, neighboring representable values, nonfinite
values and preconditions. It varies one argument at a time and counts both
outcomes of predicates actually evaluated, accounting for short-circuiting.
It reports environment reads and excludes them from replay. The JSON
observations capture behavior changes. Review them before adoption, since
a previous result can itself be wrong.

`mutate` makes inclusive bounds strict, allows infinity where finiteness
is its only obstacle and tries each alternative arithmetic operator.
Mutations run in the interpreter. An arithmetic mutant is detected by
violating a contract or a written assertion. An old automatic observation
alone cannot kill it. For domains, generated probes compare the altered
predicate with the declared domain. `example` indicates whether an explicit
assertion catches it. The command lists survivors without failing the run.
Some mutations are equivalent. This score concerns the contract, outside
the user's Rust code.

## Environment reads

```text
type Pixels = finite(0)
fn read_pixels() -> Pixels ! env = env(TRAME_PIXELS)
fn target() -> Pixels ! env = read_pixels()
```

An environment read requires the `! env` effect, which propagates to
callers. Omitting a required effect or declaring an unused one fails
compilation. Generated Rust returns `None` for a missing variable, invalid
number or value outside the domain. The compiler never reads the variable.

`! auto` infers the effect. `! pure` and an omitted annotation both require
purity. To allow an environment read explicitly, run the following command.

```sh
TRAME_PIXELS=4 target/release/trame run examples/settings.trame target --allow-env
```

Type and environment variable names start with an uppercase letter.
Function and parameter names start with a lowercase letter. Constants
use uppercase letters. Use ASCII letters, digits and underscores. Numeric
contract types are monomorphic. Recursion, nested expressions and arbitrary
Rust library effects are outside the contract language.

## Generate and check Rust

```sh
mkdir -p .trame
target/release/trame compile examples/settings.trame > .trame/settings.rs
rustc --edition 2024 --test .trame/settings.rs -o .trame/settings-test
.trame/settings-test
target/release/trame check examples/settings.trame .trame/settings.rs
```

To update the Osage geometry module, write to a temporary file and move it
into place only if translation succeeds. Run this from the Trame repository.

```sh
mkdir -p .trame
d=../osage/crates/osage-geometry
target/release/trame compile "$d/view.trame" > .trame/contracts.rs &&
  mv .trame/contracts.rs "$d/src/contracts.rs"
target/release/trame check "$d/view.trame" "$d/src/contracts.rs"
```

`check` also accepts just the source. Passing the second file detects
stale generated code. Osage commits that Rust code so that a normal
build does not require the Trame compiler.
