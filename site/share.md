# Share Trame 2.1

[Project site](https://smichea.github.io/trame/) · [Five-test demo](https://smichea.github.io/trame/docs/parcel/) · [Preview image](https://smichea.github.io/trame/social.png) · [Release notes](https://github.com/smichea/trame/releases/tag/v2.1.0)

## Project announcement

A one-character change in a Rust shipping rule can break checkout in another package. Which tests would you run?

I built Trame to explore that question. Trame 2.1 combines Cargo’s dependency graph with per-test coverage to select tests after a local edit. You can compare the selection with the full active suite and see what it missed.

In the demo, a parcel weighing exactly 500 g should ship at the lower rate. Delete the equals sign from the weight check and the fee jumps from 390 to 650 cents. Trame selects two of five tests. Both fail, one in pricing and one in checkout. The full run finds the same two failures.

You can try this on a small Rust workspace without adopting the Trame language. Keep full CI in place. I’d especially like to hear about edits where the selection misses a failure or runs more tests than you expected.

https://smichea.github.io/trame/

#RustLang #SoftwareTesting #DeveloperTools

## Short post

Which Rust tests can one edit break? Trame 2.1 combines Cargo dependencies and per-test coverage. Try changing a 500 g shipping rule and compare the selected tests with the full run across three packages. https://smichea.github.io/trame/

## Show HN

**Show HN: Trame – Trace a Rust edit to the tests it can affect**

https://smichea.github.io/trame/

I built Trame while working on a multi-package Rust project called Osage.
The part I'd like other Rust developers to try is test selection. You
can use it without writing any Trame code.

The demo copies a three-package workspace, records coverage, makes two
edits to a postage function and checks the selected tests against all five
tests. One edit preserves behavior. The other changes the rate at exactly
500 g and breaks a downstream checkout test.

Coverage reflects previous runs. External state, custom harnesses and
feature combinations still need separate checks. The demo is deliberately
tiny, so it tests the selection logic. The site also links to separate
timing data from two larger libraries and describes the build-profile
differences.

I'd welcome examples that expose a missed failure, an unnecessary full
run or a case where recording coverage costs more than it saves.

## Rust community

**Testing a Cargo workspace after a local edit with Trame 2.1**

I'm looking for feedback from people who maintain Rust workspaces.
Trame builds a package graph from Cargo metadata and records the lines
each test covers. After a change, `trame daily . local` runs the selection
and `trame daily . certify` compares it with the active suite.

[Try the example](https://smichea.github.io/trame/docs/parcel/) on Linux
x86-64 with stable Rust, matching LLVM tools and Python 3.
[The workspace guide](https://smichea.github.io/trame/docs/workspace/)
covers the limits and fallback behavior. I'd like to know which edits
you'd use to test the selector and what you'd want to see in the report.
