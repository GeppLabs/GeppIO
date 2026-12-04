# Testing

| Tier | What it covers | How it runs |
| --- | --- | --- |
| Unit | Pure functions and models in each crate | `cargo test --locked --workspace` |
| Recorded results | Layout, codec, session, documents and recovery cases replayed against the files in `src/geppio-core/tests/fixtures/` | part of the workspace tests |
| View | GeppUI components and the Workbench in a test window: pointer, keys, focus, time and state, by automation id | part of the workspace tests ([View tests](#view-tests)) |
| Application cases | Flows across features on the automation build of the application, compared with tracked semantic baselines | `cargo run --locked -p geppio-uitest -- run` ([Application cases](#application-cases)) |
| Visual review | Frame captures of the application cases, compared by eye between two local runs | the captures in `.local/ui/` ([Visual comparison](#visual-comparison)) |

Rules:

- Tests are deterministic: no sleeps, no wall clock, no dependence on the order of other tests.
- Tests address interface elements by automation id, never by screen coordinates.
- A change to a recorded result is an intended behaviour change: say why in the Issue.
- Record passed, failed, blocked and unexecuted checks separately. An unexecuted check is not a pass.
- One cargo command at a time; one running application instance; no build while it runs.

## View tests

`geppui::testing::ViewTest` opens a real view in a window of the UI framework's test platform: no OS window, no GPU. GeppUI's own tests use it directly (`src/geppui/src/testing/tests.rs`); another crate enables `geppui`'s `test-support` feature as a dev-dependency only. The application's fixture, `src/geppio/src/testkit/`, opens the real Workbench at 1280×800 without a profile.

```rust
#[gpui::test]
fn edit_layout_enters_edit_mode(cx: &mut gpui::TestAppContext) {
    let mut app = crate::testkit::open(cx);
    app.click("edit-layout");
    assert!(app.read(|workbench, _| workbench.editing()));
}
```

| Call | Does |
| --- | --- |
| `ViewTest::open(cx, (width, height), build)` | installs GeppUI (light theme, zoom 1, reduced motion on, motion clock at 0 ms) and opens the root view at scale 1.0 |
| `exists(id)`, `bounds(id)`, `ids()` | find elements by automation id in the last frame |
| `elements()` | every element with an automation id the last frame drew, with bounds, role, name and states; a duplicate appears twice (needs GeppUI's `automation` feature, on in the application's tests) |
| `click(id)`, `hover(id)` | pointer input at the element's centre |
| `press("ctrl-z")`, `type_text("abc")` | keystrokes, pressed and released, and typed text |
| `advance(duration)` | moves GeppUI's motion clock and the executor's clock, which fires the timers due by then |
| `settle()` | runs pending tasks and the animation frames views asked for; `open`, the input calls, `advance` and `update` end with it |
| `read`, `update`, `update_appearance`, `focused_control` | the root view's state, GeppUI's appearance and the focused control |

Rules:

- Find elements by automation id, never by coordinates. An interactive element gets one with `.automation_id(id)` (`geppui::automation`), which also exposes it to assistive technology; GeppUI primitives use the id their caller gives them, and controls with several instances (text fields, code editors and their find widgets, toasts) take it in their constructor. Ids are kebab-case names, unique within a window, and never renamed. Role, name and states are set with `geppui::Accessible` after the id, so the automation tree reports them too.
- An element that scrolls its own content keeps its automation id on a wrapper that does not scroll.
- Drive time with `advance`, never sleep: timers fire and motion moves only when a test advances the clock.
- Never minimize or maximize the window: the test platform implements neither.
- Assert on ids and state, not on positions or text widths: the test text system has fixed glyph metrics, and icons and images are not drawn because the test application takes no asset source.
- A lookup of a missing id fails with the ids on screen.
- A test of a change the application saves at once (a region shown or hidden) opens with a disposable profile, `testkit::Profile`, which is removed afterwards.

## Repository checks

`xtask` checks the repository's rules offline, in a few seconds. Exit status 0 is clean, 1 lists one `path: message` line per violation, grouped by check.

| Command | Checks |
| --- | --- |
| `cargo run --locked -p xtask -- check` | all three below |
| `cargo run --locked -p xtask -- check policy` | crate directions, manifest tables and pins (one extra profile, `uitest`, inheriting `dev`), test support enabled only by `test-support` and `automation` features, lockfile sources, `unsafe` and FFI only in the platform module, no `.cargo` directory |
| `cargo run --locked -p xtask -- check repo` | required files, the licence text, the changelog against the workspace version, relative Markdown links, symbolic links, absolute machine paths, the Git authority paragraph |
| `cargo run --locked -p xtask -- check size` | lines of code per file against the [module rules](modules.md) and `xtask/size-allowances.txt` |
| `cargo run --locked -p xtask -- check release-binary <path>` | the executable does not contain the automation channel's protocol name (`geppio-automation-v…`) |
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
| `GEPPIO_TEST_LANGUAGE` | `pt-BR` or `en`: the interface language, whatever the stored preference and the system say |
| `GEPPIO_TEST_PROJECT` | A `geppio-test-*` folder directly under the system temp folder, other than the profile: "Abrir pasta" opens it instead of the system's folder dialog |
| `GEPPIO_TEST_AUTOMATION` | `1`: serve the [automation channel](#automation-channel) (automation builds only) |

Remove the `geppio-test-*` folders you create.

## Automation channel

The automation build of the application serves a line-delimited JSON protocol, `geppio-automation-v1`, on its standard input and output. It exists only in that build:

```sh
cargo build --locked --profile uitest -p geppio --features automation   # target/uitest/geppio.exe
```

and starts only with a validated `GEPPIO_TEST_PROFILE` and `GEPPIO_TEST_AUTOMATION=1`. Its first line is `{"protocol":"geppio-automation-v1","ready":true}`. Each request is one JSON object with an integer `id` and a `cmd`; each reply carries that `id` and either `"ok"` or `"error": {"message": …}`. Requests are handled one at a time, in order.

| Request | Reply `ok` |
| --- | --- |
| `{"id":1,"cmd":"tree"}` | `{"elements":[{"id":"edit-layout","bounds":[x,y,w,h],"role":"button","name":"…","states":["expanded"]}…]}` in paint order; bounds in logical pixels (the element's padding box); states among `selected`, `expanded`, `collapsed`, `on`, `off`, `mixed`, `disabled` |
| `{"id":2,"cmd":"click","target":"edit-layout"}` | `{}` after a primary click at the element's centre and the next frame |
| `{"id":3,"cmd":"hover","target":"rail-settings"}` | `{}` after the pointer moved to the element's centre and the next frame (hover takes effect when a frame is drawn) |
| `{"id":4,"cmd":"press","keys":"ctrl-z shift-tab"}` | `{}` after each keystroke was pressed and released (the framework's keystroke syntax, at most 32) and the next frame |
| `{"id":5,"cmd":"type","text":"abc"}` | `{}` after one keystroke per character went to the focused element (no control characters) and the next frame |
| `{"id":6,"cmd":"state"}` | the application state the trace writes (Edit, the catalog, the App Host, the Explorer, the documents, Git, search and more; names and counts, never a path or file content) |
| `{"id":7,"cmd":"wait_idle","timeout_ms":10000}` | `{"frames":n}` once two consecutive frames found the window idle; the default and largest waits are 10 s and 60 s |
| `{"id":8,"cmd":"capture","path":"captures/1.png"}` | `{"path":…,"width":…,"height":…}` after the last frame was written as PNG inside the test profile |
| `{"id":9,"cmd":"quit"}` | `{}`, then the application closes |

Idle means: the Workbench's last frame asked for no further frame (no region motion, catalog or chevron transition, splitter hover, edit gesture, drop flight, composition motion, autoscroll or pending panel), and no operation is in flight (the Explorer, the documents, Git and the plugin manager are not busy, no Git query waits for the disk to be free, and no project search is starting, running or cancelling). Timers are not tracked: a case waits for what a timer does with `wait_for`. `wait_idle` draws a frame, waits until it is drawn and checks again; it never sleeps. An error reply names what was still busy.

`click` and `hover` find the element in the last frame; an id that is missing, outside the window or on screen twice is an error reply whose `ids` lists the ids on screen. Input goes through the window's own event dispatch, never to the operating system; a real pointer over the window can still move the hover.

Safety rules: a line longer than 64 KiB, malformed JSON, an unknown command, a missing, unexpected or out-of-range argument and a capture path that is not a relative `name/name.png` path of letters, digits, `-` and `_` (at most four levels, no device name such as `nul.png`, a new file, no link or junction on the way) are error replies with no effect. A wait for a frame gives up after 5 s with an error, and the application quits when its input ends. An optimised build with the `automation` feature fails to compile, and the release job runs `cargo run --locked -p xtask -- check release-binary target/release/geppio.exe`, which fails when any version of the protocol name (`geppio-automation-v…`) is in the executable; `check policy` keeps the protocol name and that marker in step. The driven interface keeps the user's own authority: cases never start the terminal or use the clipboard. The boundary's review is in [security](../architecture/security.md).

## Application cases

`geppio-uitest` (the `uitest/` crate) runs the cases in `uitest/src/cases/` against `target/uitest/geppio.exe`; it builds nothing and names the build command when the executable is missing.

```sh
cargo build --locked --profile uitest -p geppio --features automation
cargo run --locked -p geppio-uitest -- run                  # every case
cargo run --locked -p geppio-uitest -- run settings edit-mode
cargo run --locked -p geppio-uitest -- bless code-search    # rewrite its baselines
cargo run --locked -p geppio-uitest -- list
```

Each launch of a case starts the application with a new `geppio-test-*` profile (and, when the case has one, the project folder `geppio-test-ui-project`, whose name snapshots show as `<project>`), the content size 1280×800, reduced motion, the case's theme and scale (`GEPPIO_TEST_ZOOM` 1.0 or 1.25) and the interface language pt-BR; it always quits the application and removes both folders. One application runs at a time; run no cargo command meanwhile.

A case is a function over a `Session`: `click(id)`, `hover(id)`, `press(keys)`, `type_text(text)`, `wait_for(description, |state| …)` (re-reads the state after each idle frame, for at most 15 s), `wait_idle()`, `tree()`, `state()` and `snapshot(name)`. A failure names the step, the last state and the ids on screen.

`snapshot(name)` waits for idle and records a semantic snapshot: the elements on screen (id, bounds, role, name, states), sorted by id, and the state fields the case keeps (`keep_state`), as pretty JSON with sorted keys. Baselines are tracked in `tests/ui/baselines/<case>/<name>.json` (a case with several launches adds the launch to the name, such as `rest-dark-125`). `run` compares: ids, roles, names, states and the kept state must match exactly, bounds within 1 logical pixel, and differences print one line each. A changed baseline is an intended visible change: `bless`, review the diff like code and say why in the Issue.

## Visual comparison

Each `snapshot` also writes a capture to `.local/ui/<run>/<case>/<name>.png` (ignored by Git). Captures are not tracked: pixels depend on the graphics adapter and its driver, so compare two local runs on the same machine. To review a change:

1. On the baseline commit, in a separate worktree, build the automation build and `run` the cases; note the run folder it prints.
2. On the current tree, build and `run` again.
3. Compare the two run folders case by case (both themes, 100% and 125%), and ask the `visual-reviewer` agent for a second look.

## Continuous integration

`.github/workflows/checks.yml` runs on every push and pull request:

| Job | Runs |
| --- | --- |
| Lint and policy | format, the repository checks, the dependency policy (workspace and example), clippy |
| Tests | the workspace tests |
| Release build and example | the release build of the application, the check that it holds no automation channel (`check release-binary`) and the example outside the workspace |
| Secrets | a whitespace check and a secret scan of the whole history |
| Required | succeeds only when every job above succeeded; this is the check to require |

The three Windows jobs run in parallel, one per compile profile. Each restores a cache of dependency artefacts whose key (`scripts/ci/deps-key.sh`) covers the toolchain and the dependency part of the lockfiles only, so a version change of the workspace does not invalidate it. Caches are saved from `main`, after `scripts/ci/prune-target.sh` removes the workspace's own artefacts. The target is six minutes with a warm cache.

Run the same commands locally before a commit; the workflow adds nothing a local run cannot do.
