---
name: verifying-changes
description: Selects and runs the right checks for a GeppIO change and reports their results honestly. Use before calling any change done, before a commit, when a test, clippy, format or dependency check fails, or when deciding which tests a change needs.
---

# Verifying a change

Read first: `docs/development/testing.md` and `docs/development/local.md`.

## Machine limits (always)

- Load the environment first: `source scripts/env.sh` (Git Bash) or `. scripts/env.ps1` (PowerShell). It selects the right toolchain, 4 build jobs and 2 test threads.
- **One cargo command at a time.** Never start a second while one runs, and never build while the application runs. A hook refuses the command if you try; wait, then retry.
- Keep one `target/`. In `../GeppUI`, build with `CARGO_TARGET_DIR` set to this repository's `target/`.

## Pick the checks

| Change | Minimum |
| --- | --- |
| Any Rust change | `cargo fmt --all --check`, then `cargo test --locked -p <crate>` for each touched crate |
| Before a commit | `cargo fmt --all --check`; `cargo clippy --locked --workspace --all-targets -- -D warnings`; `cargo clippy --locked -p geppio --all-targets --features automation -- -D warnings` (the checks on GitHub run it too); `cargo test --locked --workspace`; `cargo test --locked -p geppio --features automation test_plugins` (what only the test build has); `cargo run --locked -p xtask -- check` |
| Manifest or lockfile | also `cargo deny --locked check -W unmaintained`, in the folder of each lockfile that changed (the root and `src/geppio-plugin-engine/module`; a version change touches both) |
| A `geppui` library | in `../GeppUI`, GeppUI's own checks (its `AGENTS.md`); here, the new commit in `xtask/geppui-commit.txt`, then `cargo run --locked -p xtask -- check` and the tests |
| Screens or interaction | also the `testing-ui` skill |
| A security boundary | also the `reviewing-security` skill |
| The automation channel or anything timed with it | also `cargo clippy --locked -p geppio --all-targets --features automation -- -D warnings`; the optimised test build is `cargo build --locked --profile perf -p geppio --features automation` (as slow as the release build, into `target/perf/`), and `check release-binary` must refuse it; `scripts/uitest.sh perf` times the budgets' scenarios on it ("Timed runs" in `docs/development/testing.md`) |
| Release-only risk (assets, window, startup), or anything that can change the executable's size | also `cargo build --locked --release -p geppio` (whole-program optimisation: about 8 minutes from scratch, about 5.5 after a workspace change) and `cargo run --locked -p xtask -- check release-binary target/release/geppio.exe`, which also reports the size against the recorded one |

Run focused tests while iterating and the full set once on the final candidate.

## Reading failures

- Fix the cause; never weaken or delete a test to pass.
- A recorded result that differs from `src/geppio-core/tests/golden/` means behaviour changed: stop and decide whether that is intended. If so, run `cargo run --locked -p xtask -- bless`, review `git diff -- src/geppio-core/tests/golden` like code and say why in the Issue; never edit a golden file by hand.
- A failing invariant test names its seed or case: a broken invariant is a bug, not a result to bless.
- A flaky test is a bug: find the nondeterminism (time, order, threads).

## Report

List **passed**, **failed**, **blocked** and **not executed** separately, with the exact commands. An unexecuted check is never reported as passed.
