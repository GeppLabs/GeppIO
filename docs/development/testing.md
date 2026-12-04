# Testing

| Tier | What it covers | How it runs |
| --- | --- | --- |
| Unit | Pure functions and models in each crate | `cargo test --locked --workspace` |
| Recorded results | Layout, codec, session, documents and recovery cases replayed against the files in `src/geppio-core/tests/fixtures/` | part of the workspace tests |
| Application | The built application with a disposable profile | the test hooks below |

Rules:

- Tests are deterministic: no sleeps, no wall clock, no dependence on the order of other tests.
- Tests address interface elements by id, never by screen coordinates.
- A change to a recorded result is an intended behaviour change: say why in the Issue.
- Record passed, failed, blocked and unexecuted checks separately. An unexecuted check is not a pass.
- One cargo command at a time; one running application instance; no build while it runs.

## Repository checks

`xtask` checks the repository's rules offline, in a few seconds. Exit status 0 is clean, 1 lists one `path: message` line per violation, grouped by check.

| Command | Checks |
| --- | --- |
| `cargo run --locked -p xtask -- check` | all three below |
| `cargo run --locked -p xtask -- check policy` | crate directions, manifest tables and pins, lockfile sources, `unsafe` and FFI only in the platform module, no `.cargo` directory |
| `cargo run --locked -p xtask -- check repo` | required files, the licence text, the changelog against the workspace version, relative Markdown links, symbolic links, absolute machine paths, the Git authority paragraph |
| `cargo run --locked -p xtask -- check size` | lines of code per file against the [module rules](modules.md) and `xtask/size-allowances.txt` |
| `cargo run --locked -p xtask -- size --update` | lowers the allowances after a file shrank; never raises or adds one |
| `cargo run --locked -p xtask -- deps-hash` | prints a SHA-256 of the lockfile entries that are not workspace members |

## Test hooks

Normal use reads none of these. `GEPPIO_TEST_PROFILE` is accepted only for a `geppio-test-*` folder directly under the system temp folder; without a valid test profile every other hook is ignored.

| Variable | Effect |
| --- | --- |
| `GEPPIO_TEST_PROFILE` | The disposable profile folder |
| `GEPPIO_TEST_THEME` | `light` or `dark` |
| `GEPPIO_TEST_ZOOM` | Interface scale, for example `1.25` |
| `GEPPIO_TEST_SIZE` | Content size in logical pixels, for example `1280x800` |
| `GEPPIO_TEST_REDUCED_MOTION` | `1` or `0` |
| `GEPPIO_TEST_START` | `collapsed` or `peek` |
| `GEPPIO_TEST_FREEZE` | A frozen clock inside a motion, for example `collapse@0.5` |
| `GEPPIO_TEST_SCRIPT` | A scripted motion scenario |
| `GEPPIO_TEST_TRACE` | File name of a JSON-lines state trace inside the test profile (names only, never paths) |
| `GEPPIO_TEST_CRASH` | `1`: a background thread panics shortly after the window opens, to exercise the crash report |

Remove the `geppio-test-*` folders you create.

## Continuous integration

`.github/workflows/checks.yml` runs on every push and pull request:

| Job | Runs |
| --- | --- |
| Lint and policy | format, the repository checks, the dependency policy (workspace and example), clippy |
| Tests | the workspace tests |
| Release build and example | the release build of the application and the example outside the workspace |
| Secrets | a whitespace check and a secret scan of the whole history |
| Required | succeeds only when every job above succeeded; this is the check to require |

The three Windows jobs run in parallel, one per compile profile. Each restores a cache of dependency artefacts whose key (`scripts/ci/deps-key.sh`) covers the toolchain and the dependency part of the lockfiles only, so a version change of the workspace does not invalidate it. Caches are saved from `main`, after `scripts/ci/prune-target.sh` removes the workspace's own artefacts. The target is six minutes with a warm cache.

Run the same commands locally before a commit; the workflow adds nothing a local run cannot do.
