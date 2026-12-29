# Rust demo in five tests

A parcel weighing exactly 500 grams qualifies for the lower postage rate.
What happens if an edit changes `<=` to `<`? This small, dependency-free
[Cargo workspace](../examples/parcel) shows how a change in one function
can affect a downstream package and leave unrelated tests untouched.

## Run the demo

From a Trame checkout on Linux x86-64, use stable Rust, Python 3 and the
LLVM tools that match rustc. No Osage checkout or GPU is required.

```sh
cargo build --locked --release
rustup component add llvm-tools-preview
host=$(rustc -vV | sed -n 's/^host: //p')
export PATH="$(rustc --print sysroot)/lib/rustlib/$host/bin:$PATH"
python3 scripts/parcel_demo.py
```

The [driver](../scripts/parcel_demo.py) copies the workspace to a temporary
directory. It records five passing tests, makes two edits in the copy and
compares each local run with all five tests. The command succeeds only if
the equivalent edit passes, the faulty edit is caught in both packages,
and the comparison finds no missed or unstable failures.

## Read the result

| Package | Active tests | Selected | Why |
| --- | ---: | ---: | --- |
| [parcel-rates](../examples/parcel/rates/src/lib.rs) | 3 | 1 | Only `weight_boundary` exercised `postage`. |
| [parcel-checkout](../examples/parcel/checkout/src/lib.rs) | 1 | 1 | `order_total` calls the changed package. |
| [parcel-labels](../examples/parcel/labels/src/lib.rs) | 1 | 0 | This unchanged package has no pricing dependency. |

For unsigned whole grams, `grams < 501` preserves the original
`grams <= 500` rule. Both selected tests pass. With `grams < 500`,
the fee at the boundary jumps from 390 to 650 cents. Both selected tests
fail, and the complete suite finds exactly the same two failures.

This checks selection behavior on one small example. Five fast tests may
run more quickly with plain Cargo. Measure the feedback time on your
own project before changing its workflow.

## Try your own edit

Use the following commands in one shell from the Trame repository root.
A private copy avoids changing your checkout.

```sh
t="$PWD/target/release/trame"
d=$(mktemp -d)
cp -R examples/parcel "$d/parcel"
cd "$d/parcel"
"$t" plan . rates/src/lib.rs
"$t" daily . record
```

Edit `rates/src/lib.rs` in this copy. For example, change the signature
charge in `tracking_fee` from 200 to 220 cents. The package plan includes
checkout because it depends on rates. Inside rates, the selection now
points to `signed_delivery`.

```sh
"$t" daily . local
"$t" daily . certify
```

Review `selected`, `fallback`, `missed` and `unstable` in the JSON.
A selection can miss an effect outside the graph. Keep full project
checks in CI. To use your own project, follow the
[workspace setup](workspace.md).
