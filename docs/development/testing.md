# Testing

| Tier | What it covers | How it runs |
| --- | --- | --- |
| Unit | Pure functions and models in each crate | `cargo test --locked --workspace` |
| Recorded results | The model's cases (layout, alignment, projection, registry, codec, commands, history, session, compositions, presentations, Explorer, remembered project, documents, editor groups, recovery) and the plugin contract's (manifests, frames, scopes, display texts, vocabulary) replayed and compared with what the crate produced for them | part of the workspace tests ([Recorded results](#recorded-results)) |
| Invariants | What must hold for any input, over the recorded cases and generated ones | part of the workspace tests ([Invariants](#invariants)) |
| View | The Workbench and the application's views in a test window (GeppUI's components have their own, in GeppUI): pointer, keys, focus, time and state, by automation id, and the work a view does, counted | part of the workspace tests ([View tests](#view-tests), [Counted work](#counted-work)) |
| Application cases | Flows across features on the automation build of the application, compared with tracked semantic baselines | `scripts/uitest.sh run` ([Application cases](#application-cases)) |
| Timed runs | The timed scenarios of the performance budgets on the optimised test build: numbers compared with the budgets, never a failed check | `scripts/uitest.sh perf` ([Timed runs](#timed-runs)) |
| Visual review | Frame captures of the application cases, compared by eye between two local runs | the captures in `.local/ui/` ([Visual comparison](#visual-comparison)) |

Rules:

- Tests are deterministic: no sleeps, no wall clock, no dependence on the order of other tests.
- Tests address interface elements by automation id, never by screen coordinates.
- A change to a recorded result is an intended behaviour change: bless it, review the diff like code and say why in the Issue.
- Record passed, failed, blocked and unexecuted checks separately. An unexecuted check is not a pass.
- One cargo command at a time; one running application instance; no build while it runs.
- The workspace's tests are GeppIO's. GeppUI's libraries, built from `../GeppUI`, have their unit, invariant and view tests in GeppUI, whose checks run them for every commit; GeppIO records only a GeppUI commit whose checks passed. Paths below that start with `../GeppUI/` are GeppUI's files.

## Sample widgets

The workbench model knows no widget type of its own: its caller supplies a `WidgetSet` (the registry, the scene a profile starts with and the presets). The product's set is `geppio_core::workbench::product::widgets`. Tests use seven sample widgets with fixed English titles, `geppio_core::workbench::samples` (`widgets`, `registry`, `start`, `presets`), which exist only in test builds:

- the model's own unit tests (`#[cfg(test)]`) and its integration tests, which enable the model's `samples` feature through a dev-dependency on the crate itself;
- the automation build of the application, whose `automation` feature enables `samples`: with `GEPPIO_TEST_SAMPLES=1` the workbench offers them and a fresh profile starts with four in Main, two in the Sidebar and one in the Bottom panel. Their content is drawn by `src/geppio/src/samples.rs`.

No other build holds them: `check release-binary` refuses an executable with the samples' description.

## Recorded results

`src/geppio-core/tests/recorded/` is one test binary with a module per area of the model. Each area replays the cases of `src/geppio-core/tests/cases/<file>.json` and compares what the model produces with `src/geppio-core/tests/golden/<file>.json`. The plugin contract keeps its own the same way in `src/geppio-plugin-api/tests/{recorded,cases,golden}/`, through the model's values and layout writer (`tests/recorded/common/`, taken by path): every example and refusal of the manifest with its problem and JSON pointer, one case per frame kind and the sequences (a frame longer than 1 KiB is recorded by its length and digest), each scope grammar and `within`, the display rules, the vocabulary; its `declaration` test holds `sdk/geppio-plugin.d.ts` to what the crate renders. A case's bytes are its `text` or a shared `base`, changed by `replace` and `fill` and given a `prefix` or `padTo`, and `{U+XXXX}` names a character the case file does not hold itself.

- **Cases** are inputs only. Every key of a case file except `shared` is a section, a list of cases; `shared` holds tables the cases refer to by name (scenes, documents, the test widget types of `cases/registry.json`, which host tab groups and offer presentations).
- **Goldens** hold the results: the same sections, each a list of `{"case": <id>, "result": <value>}` in case order, where the id is the case's `name`, or else its index. A diff stays inside the case that changed.
- **Comparison:** numbers by value (`1` and `1.0` are the same), exactly, except where an area's rules allow a tolerance (rectangles, guides and spacings within 1e-9; presentation rectangles within 1e-6); texts and serialized bytes exactly; snapshots and composition records that the model compares as values ignore property order. A failure names the file, section, case, the path inside the result and both values. Values are read and written with `serde_json`; nothing relies on the order of an object's members.
- **Layout:** two-space indent, a container on one line when it fits in 100 characters, golden keys sorted, case files in their own order, a number with no fraction below 2^53 written without one (any other as `serde_json` writes it), LF and a final newline.
- **Stored documents** in the cases are in the current version of their format ([data](../architecture/data.md)); a snapshot in a result is the workbench document of that snapshot (`workbench::snapshot_json`).

When a change to the model changes a result on purpose:

```sh
cargo run --locked -p xtask -- bless      # the recorded-result tests of both crates with GEPPIO_BLESS=1
git diff -- src/geppio-core/tests/golden src/geppio-plugin-api/tests/golden sdk  # review it like code
```

`bless` rewrites each golden section (and the declaration file) from the crates, keeping every recorded value the model still matches within its rules, then lists the golden files that differ from Git. A blessed diff is reviewed like code and explained in the Issue. A new case is added to its case file and blessed; `check golden` fails while a case has no golden entry or a golden entry no case.

## Invariants

Tests with no recorded result check what must hold for any input:

| Where | Checks |
| --- | --- |
| `../GeppUI/src/geppui-board/tests/invariants.rs` (GeppUI's tests) | over generated areas, widgets and gestures: a solved layout keeps the area's gap, the area's bounds (or its documented expansion) and the widgets' sizes; a settled layout reflows to itself; undo then redo returns to the same state; a transfer between areas keeps every widget |
| `src/geppio-core/tests/recorded/invariants/` | the same layout invariants over every layout case input and generated regions; over generated edit sessions, the view after each committed gesture, undo then redo and transfers between regions; the codec's round trips (write then read gives the same document, read then write the same bytes) over every stored document of the case files, every committed draft and the initial workbench |
| `src/geppio-plugin-api/tests/generated.rs` | over generated scopes: `within(a, b)` holds exactly when every concrete path, origin, amount or access `a` reaches in a finite universe, `b` reaches (an independent model over near names such as `src`, `src2`, `sr` and near origins: other ports, a trailing dot, the default port written), never across kinds; over mutations of every valid manifest and frame (bytes flipped, cut, repeated, nested) and over arbitrary bytes: reading never panics, and what is read round-trips |
| `src/geppio-plugin-host/src/authority/tests.rs` | over generated grants, advanced modes, policies and needs: a narrower policy never allows what the open one refuses, workspace trust changes no answer of API 1.0, and nothing the caller does not declare is allowed (a built-in capability aside) |
| `src/geppio-plugin-host/src/authority/oracle_tests.rs` | with its own expiry spans, over generated manifests, scopes, grant records (forged, waiting, expired at its span and one past, another installation's, for a changed purpose, wider or narrower than declared, approved protected), advanced modes, providers (installed, absent, another plugin, a forged manifest), policies and trust: `decide` and `authorize` give the answer an independent oracle predicts from the generator's choices, the deny reason and the scope included, and a grant for once allows one request |
| `src/geppio-plugin-host/src/broker/tests/sequences/` | over generated sequences of turns (handed to the broker as the runtime's driver does, with generated computation, breaches and bad frames, so throttles, failures and suspensions happen) and host changes (grants, modes, policies, trust, Stop, Pause, reinstalls, time, the time of day set forward and back on its own): a request the decision or an independent model of who is upstream of each call refuses is answered with an error and its call or emit reaches nobody; a call, an endpoint event or a timer reaches an instance only when the decision at that moment allows it; no plugin receives another plugin's data; nothing panics; each sequence reaches timers, refusals and restarts, and the run reaches calls, events, chain refusals, protected calls through a chain, revocations in flight, throttles and suspensions, each many times |
| `src/geppio-plugin-host/src/data_file/` | a plugin's own data: hostile files (another kind, a later version, not JSON, duplicate keys, a key or value past the contract's limits, the quota at its limit and one byte past it, another installation's, the JSON library's markers as ordinary keys) refused with their cause; on the in-memory disk, a fault and a kill at every step of a write leave the old file or the new one, never a part; a file it cannot read is never written over; two installations never see each other's file; a removal survives a write that replaces it on the writer; the file is read once per run and written only on the writer's thread; a write that may pass goes again with a growing delay; nothing is written when nothing changed |
| `src/geppio-plugin-host/src/grants_file/disk_tests.rs` | on the in-memory disk, a crash at every step of a write of the grants file leaves the previous file whole (up to the rename) or the new one |
| `src/geppio-plugin-engine/tests/host/` | the test plugins (`tests/plugins/`, plain JavaScript) through `PluginHost`, the real broker and the engine, on the plugins' thread, with the clocks set by hand and the thread's processor time counted as computing all the time that passes (one test reads the real one and checks whichever outcome the machine's load gave): each proves one property of the [plugin model](../architecture/plugins.md) end to end (the background ticker, its own data surviving a new host over the same data folder, sharing and its refusals, undeclared edges with a grant forged on disk, the deputy and the outsider, the slow provider, the four hogs, what a plugin may not have and what an update keeps, the wall clock set forward and back), and the hostile plugin proves the project rule by counting: no start or delivery in the host's frame step, none begun after a pump's deadline. Real time only where the property is a deadline, with generous bounds; a test fails instead of hanging |
| `src/geppio-plugin-api/tests/hostile.rs`, `limits.rs` | the JSON library's raw-value marker (with the precondition that the library reinterprets it in the test build), nesting far past every limit, numbers out of range, identity fields in frames, look-alike and direction characters; each limit at its value and one past it, every plugin value sized as the host encodes it (numbers the host writes longer included), the largest host frames within a frame, the answer to `storage.keys` within a value |

Generated inputs come from a seeded linear congruential generator in the test code, so every run checks the same inputs and a failure names its seed. An invariant the model does not keep today is listed as a known gap with its smallest reproducing input, which the test asserts still fails; closing the gap means removing it from the list.

## View tests

`geppui::testing::ViewTest` opens a real view in a window of the UI framework's test platform: no OS window, no GPU. GeppUI's own tests use it directly (`../GeppUI/src/geppui/src/testing/tests.rs`); another crate enables `geppui`'s `test-support` feature as a dev-dependency only, as the Board component does (`../GeppUI/src/geppui-board-view/src/tests.rs`, where pointer gestures are compared with the layout engine's own results). The application's fixture, `src/geppio/src/testkit/`, opens the real Workbench at 1280×800 without a profile and in pt-BR, whatever the machine's language; a test in English asks for it in its options. In the application's tests the language that render helpers read (`i18n::current`) belongs to the test's thread, so tests that open windows in different languages run side by side.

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
| `ViewTest::open(cx, (width, height), build)` | installs GeppUI (light theme, zoom 1, reduced motion on, motion clock at 0 ms, the default keymap) and opens the root view at scale 1.0, in a window that is not the active one; `open_with_keymap` installs another keymap (the application's fixture installs the application's, `keymap::keymap`) |
| `activate()`, `deactivate()` | make the window the active one, as when a person turns to it, or stop it being so; one window of a test is active at a time |
| `exists(id)`, `bounds(id)`, `ids()` | find elements by automation id in the last frame |
| `elements()` | every element with an automation id the last frame drew, with bounds, role, name and states; a duplicate appears twice (needs GeppUI's `automation` feature, on in the application's tests) |
| `click(id)`, `hover(id)` | pointer input at the element's centre; before its press `click` moves the pointer there and settles, and fails naming `id` when it then moved, went or takes no room, instead of pressing whatever is there (only its bounds are compared: an element drawn over it is not detected) |
| `drag(id, path)` | the primary button pressed at the element's centre, moved through each offset of `path` (logical pixels from that centre) and released at the last; the press is checked as `click`'s is |
| `press("ctrl-z")`, `press_held("enter", 5)`, `type_text("abc")` | keystrokes, pressed and released; a key held with its auto-repeats; typed text |
| `advance(duration)` | moves GeppUI's motion clock and the executor's clock, which fires the timers due by then, and redraws the window (`elapse` moves the same clocks without the redraw, [Counted work](#counted-work)) |
| `settle()` | runs pending tasks and the animation frames views asked for; `open`, the input calls, `advance` and `update` end with it |
| `read`, `update`, `update_appearance`, `focused_control` | the root view's state, GeppUI's appearance and the registered control that holds the focus (`geppui::focus`) |

Rules:

- Find elements by automation id, never by coordinates. An interactive element gets one with `.automation_id(id)` (`geppui::automation`), which also exposes it to assistive technology; GeppUI primitives use the id their caller gives them, and controls with several instances (text fields, code editors and their find widgets, toasts) take it in their constructor. Ids are kebab-case names, unique within a window, and never renamed. Role, name and states are set with `geppui::Accessible` after the id, so the automation tree reports them too.
- An element that scrolls its own content keeps its automation id on a wrapper that does not scroll.
- Drive time with `advance`, never sleep: timers fire and motion moves only when a test advances the clock. One time is the system's, and no test can move it: the change time of a folder on the disk. The tests of the Explorer's writes (`src/geppio/src/explorer_fs/tests_in_place.rs`) wait until it is a tenth of a second old, by reading it.
- Never minimize or maximize the window: the test platform implements neither.
- Assert on ids and state, not on positions or text widths: the test text system has fixed glyph metrics, and icons and images are not drawn because the test application takes no asset source.
- A lookup of a missing id fails with the ids on screen.
- A test of a change the application saves at once (a region shown or hidden) opens with a disposable profile, `testkit::Profile`, which is removed afterwards. It has no writer: the test platform refuses wake-ups from another thread, so its writes run in place (the profile is made for tests, `geppio_fs::Profile::unbound`); the writer's own behaviour is tested in `geppio-fs` and in `src/geppio/src/layout_store/`.
- No view test watches the disk either, for the same reason. A test of an open file that another program changes says itself what the watch reports (`Watching::hears`, `src/geppio/src/disk_watch.rs`); the watch is tested there, on real folders.

## Counted work

A view test checks what a view costs by counting the work, never by timing it: the same numbers on every machine. The kit counts (`../GeppUI/src/geppui/src/testing/`, its own tests in `tests_work.rs`):

| Call | Counts |
| --- | --- |
| `assert_quiet()` | settles, then fails unless the view is at rest: no task queued and no timer armed on the test's executor, no frame callback waiting in this window. The failure gives each count |
| `frames_requested()` | the frame callbacks the window was asked for since it opened, delivered by a settle or still waiting, whether or not they draw; compare two readings to count what a step asked for (a redraw of a view with a registered control asks for one, for the focus registry) |
| `fire_timers()` | fires every timer armed now and returns how many had a task still held (`awaited`), the due times at which nothing woke (`unawaited`, a lower bound) and how far time moved |
| `assert_quiet_except_timers(&[due…])` | settles, then fails unless the view is at rest but for the timers named by their due times from now: no task queued, no frame callback waiting, and the timers armed are exactly one per entry, each with its task still held. It counts them by firing them, as `fire_timers` does. The failure gives the due times found |
| `elapse(duration)` | moves time as `advance` does, without redrawing: what the window shows afterwards is what the views drew of their own accord |
| `shaped_lines()` | the lines the text system really shaped since the application started: a line drawn again unchanged counts nothing, and lines with the same text, size and fonts are shaped once. Only in an application made by `testing::counted(cx)` |
| `RenderProbe` | what a view bumps it for: a render, the rows a row closure built; `take()` reads the count and starts it again |

```rust
#[gpui::test]
fn a_100_row_list_reports_its_rows_built(cx: &mut gpui::TestAppContext) {
    let rows = Rc::new(Hundred::default()); // its `render` adds the rows it builds to `built`
    let host = rows.clone();
    let mut view = ViewTest::open(cx, (400.0, 300.0), move |_, _| Listing::new(host));
    rows.built.take();
    view.update(|_, window, _| window.refresh()); // one frame
    assert_eq!(rows.built.take(), 13); // the ten rows shown and the three kept ready
    view.assert_quiet();
}
```

Rules:

- A counted budget is an exact number with no margin, and it reads no clock: assert the count itself (`assert_eq!`, or `<=` a bound that follows from what is on screen, such as the visible rows plus the overscan), never a duration. Time a scenario only outside the test suite.
- A view is at rest when `assert_quiet` passes. A timer that must run while something is on screen is asserted by its number: both counts of `fire_timers()`, `awaited` equal to that number and `unawaited` zero, and how far time moved, so a second timer fails the test whether or not something still waits for it.
- A view that keeps a known timer which another Issue removes is held to `assert_quiet_except_timers`, with the timer's due times named once, beside the Issue that removes them: the exception is asserted, never skipped, and anything else armed fails the test (but a timer nothing waits for any more that is due at the very instant of a named one: the scheduler does not count its timers). The application's own rest is checked this way in `src/geppio/src/testkit/tests_rest.rs`.
- `advance` and `fire_timers` redraw the whole window, so a view looks right after them even when nothing of its own would have drawn it. A test of a view that must repaint itself at a moment (a caret that blinks) moves time with `elapse` and counts the redraws with a probe. `advance` and `elapse` take GeppUI's clock to the end of the step before the executor's timers inside it fire: step to the moments a test asserts, and move both clocks through the kit, never the executor's alone.
- One timer blinks every caret (`../GeppUI/src/geppui/src/blink.rs`, which also holds the rule for both controls): it is armed only while a text field or code editor with the focus draws a caret that blinks, and it is never replaced, so after the caret went it stays armed until its time, at most 500 ms, wakes nobody and ends. A test that takes the focus away asserts that last timer by its due time, then `assert_quiet`. A caret blinks only in the active window with reduced motion off; with reduced motion on, or in a window that is not the active one, it is steady (shown) and nothing is armed for it. It blinks again, from a shown phase, when the window is the active one again: the window is drawn again whenever its activation changes, and nothing watches for it meanwhile.
- The kit opens a view with reduced motion on, in a window that is not the active one. A budget that allows a timer only for motion (a caret that blinks) is asserted with reduced motion off as well (`update_appearance`), and in the active window as well as outside it (`activate`, `deactivate`): at rest in one setting says nothing about the other. A test of the blink does both first, or it tests a steady caret.
- The scheduler of the test executor tells whether a timer is armed, not how many: `fire_timers` counts them by letting them come due, which moves time to the last one (the motion clock with it) and then runs the tasks they woke, together rather than each at its own time; a timer one of those tasks arms is left for the next call. A failing `assert_quiet` does the same to name the count; one that passes moves nothing. A timer whose task was dropped stays armed until it is due, and counts as not at rest until then.
- Tasks and timers belong to the test's executor, not to one view: every window and application of the test counts, and so does a timer the test armed. Frame callbacks are counted for the view's own window only. Open every window of a test in one application.
- `assert_quiet` does not see a task that waits for something other than a timer (another thread, a channel), nor a thread a view started.
- A counter in a view (a `RenderProbe` field and the call that bumps it) compiles only for tests: `cfg(test)` in the application and in a crate's own tests, and also under the library's own `test-support` feature where another crate's tests read it. The kit is not part of the `automation` build, and no counter is part of a shipped build.
- The test text system shapes no real glyphs: count shaped lines, never time shaping. The count is of lines the framework did not already hold, so it does not show a view that asks again for lines it has, and a fixture whose lines repeat proves nothing: give every line its own text, and count what the view prepares with a probe beside it.
- `shaped_lines`, `frames_requested` and a probe count since the start or since the last `take()`, and one step may draw more than one frame: read the difference around a step, and assert the renders of that step with a probe when the budget is per frame. A view test draws once each time the pending effects are flushed and never presents, so it counts work, not frame pacing.
- A wait computed from the machine's clock makes a count depend on the machine: a view that needs one takes its time from the executor or from GeppUI's clock, so a test can drive it.

## Repository checks

`xtask` checks the repository's rules offline, in a few seconds. Exit status 0 is clean, 1 lists one `path: message` line per violation, grouped by check.

| Command | Checks |
| --- | --- |
| `cargo run --locked -p xtask -- check` | all six below |
| `cargo run --locked -p xtask -- check geppui` | GeppUI beside the repository ([crates](../architecture/crates.md)): `../GeppUI` is a folder, not a symbolic link, and a Git repository of its own whose `HEAD` is the commit `xtask/geppui-commit.txt` records, with no uncommitted change and no file marked assume-unchanged or skip-worktree (Git reads it without replacement objects, file system monitor, untracked cache or any inherited `GIT_` variable), and no symbolic link in its `src/`, a library's folder or below; its root manifest names `https://github.com/GeppLabs/GeppUI`, pins the UI framework at this workspace's commit and turns on no test-only feature in `[workspace.dependencies]`, and has no line these checks cannot read; the root manifest takes `geppui-board`, `geppui` and `geppui-board-view` from `../GeppUI/src/<crate>`. Each failure says what to do. A missing `../GeppUI` stops cargo itself before the check runs: it names the library manifest it could not read |
| `cargo run --locked -p xtask -- check policy` | crate directions, of the members and of GeppUI's libraries (and `geppio-i18n` linking only `std` at run time; a member may dev-depend on itself to turn on its own features for its tests), manifest tables and pins (a path out of the repository only for the three libraries, each from `../GeppUI/src/<crate>`, in the root manifest and in what cargo resolved; no `[package] workspace`; no test-only feature turned on in `[workspace.dependencies]`; a quoted key, in an inline table too, a string over several lines and one with an escape other than `\"` and `\\` are refused; two extra profiles and no other: `uitest`, inheriting `dev`, and `perf`, exactly the release profile with debug assertions), test support enabled only by `test-support`, `automation` and `samples` features, lockfile sources, the lockfile outside the workspace (the engine module's) recording its crates at its version, `unsafe`, FFI, `global_asm!` and any lowering of the `unsafe_code` lint only in `geppio-platform` (which depends on nothing but, with its `engine` feature, the WebAssembly runtime, and reaches nothing else) and in the engine module's sources (compiled only for WebAssembly: its root holds the compile error that refuses other targets), the WebAssembly runtime resolved without a compiler, no compiler crate in the application's lockfile, the runtime taken by every member with the root manifest's features only and no member feature turning one of the runtime's on (`wasmtime/…`, `wasmtime?/…`), the engine module's own workspace (allowed tables, exact pins, no git source, each member naming only its approved dependencies), optional dependencies only among `[dependencies]`, the model naming only the size limits (`limits`) and file names (`ProfileFile`) of `geppio-fs`, the pure crates (`geppio-format`, `geppio-plugin-api`) `no_std` outside their tests, without a build script and reaching no file, network, process, environment, thread, clock or standard stream, the plugin host (`geppio-plugin-host`) reading no clock, reaching no environment, process, network, thread or standard stream, and reaching the file system only from the modules of its grants file and of plugins' own data ([crates](../architecture/crates.md)), record types holding no value type of the JSON library (and the library never renamed, its `value` module never imported, no `type` alias naming it), the libraries (GeppUI's files under `../GeppUI/src/`) never naming the product (the owner and name of the root manifest's `repository` URL) and holding all their code in their own folders ([crates](../architecture/crates.md#rules) lists what it refuses), every Rust file read as the compiler reads it (no first line but Rust, only ASCII in the code, edition 2024), no `.cargo` directory |
| `cargo run --locked -p xtask -- check repo` | required files, the licence text, the changelog against the workspace version, relative Markdown links, symbolic links, absolute machine paths, the Git authority paragraph, the plugin contract's declaration file (`sdk/geppio-plugin.d.ts`) against what the crate renders |
| `cargo run --locked -p xtask -- check size` | lines of code per file against the [module rules](modules.md) and `xtask/size-allowances.txt`, GeppUI's libraries included (their allowances name them by their path from here, `../GeppUI/src/...`); every test file and module `tests/` folder declared only for tests |
| `cargo run --locked -p xtask -- check i18n` | the [text catalogs](text.md): canonical form, the same ids in both, no id defined twice, every id used (by a `Msg` variant, or named by the plugin contract and then present in both catalogs); no pt-BR text of the catalogs in the libraries' Rust files (GeppUI's, under `../GeppUI/src/`), and no non-ASCII literal there, without exception |
| `cargo run --locked -p xtask -- check golden` | the [recorded results](#recorded-results) of the model and of the plugin contract: a golden file per case file and the reverse, a golden entry per case in order, both files in the stable layout |
| `cargo run --locked -p xtask -- check release-binary <path>` | the executable contains neither the automation channel's protocol name (`geppio-automation-v…`) nor the sample widgets' description, so it passes on `target/release/geppio.exe` and fails on the two test builds (`target/uitest/`, `target/perf/`); then its [size](#release-executable-size) against `xtask/release-size.txt`, which warns and never fails |
| `cargo run --locked -p xtask -- release-binary --record <bytes>` | sets the recorded size of the release executable |
| `cargo run --locked -p xtask -- size --update` | lowers the allowances after a file shrank; never raises or adds one |
| `cargo run --locked -p xtask -- bless` | rewrites the golden files of the model and of the plugin contract, and the declaration file, then lists those that differ from Git |
| `cargo run --locked -p xtask -- deps-hash` | prints a SHA-256 of the lockfile entries that are not workspace members |

### Release executable size

The executable stays as small as possible: (1) reduce it whenever the only cost is the time of the checks; (2) removing code that is not used is always fine; (3) a reduction that would cost function, speed or robustness is brought to the owner to decide before anything changes (aborting on panic was refused under this rule: it would turn a failed background write into the end of the application).

`xtask/release-size.txt` records the size in bytes of `target/release/geppio.exe` as the release job in CI builds it. `check release-binary` compares the executable with it, with a margin of 64 KiB either way, and prints one line:

| The executable is | The line |
| --- | --- |
| larger than the record by more than the margin | a warning, which CI shows as an annotation on the run, with the recorded size, the new size and the difference; also in the job's summary |
| within the margin | the size and the difference, also in the job's summary |
| smaller than the record by more than the margin | a notice that suggests lowering the record |
| compared with no record (`none`) | a notice with the size to record |

None of these fails the check; only a test-only part in the executable, a missing or malformed record does. The margin absorbs what differs between two machines building the same source, a few kilobytes (the dependency paths compiled into panic locations, the linker's version, the 512-byte alignment of each section), and stays below what a typical delivery adds, so growth adds up across deliveries until one crosses it. A local build can differ from the CI build by those few kilobytes, so the record is the number the release job reports. It changes only on purpose, in the delivery that explains the change:

```sh
cargo run --locked -p xtask -- release-binary --record <bytes>   # the size from the release job's summary
```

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
| `GEPPIO_TEST_FREEZE` | A frozen clock inside a motion, for example `collapse@0.5` (automation builds only) |
| `GEPPIO_TEST_SCRIPT` | A scripted motion scenario |
| `GEPPIO_TEST_TRACE` | File name of a JSON-lines state trace inside the test profile (names only, never paths; the Explorer's first 256 rows); the hover of the Settings button and the app switcher's indicator join its frame lines in automation builds only, and so do `explorerTree` and `explorerListing` ([automation channel](#automation-channel)) in its state lines, so a traced automation build writes a state line at every frame that scrolls the Explorer |
| `GEPPIO_TEST_CRASH` | `1`: a background thread panics shortly after the window opens, to exercise the crash report |
| `GEPPIO_TEST_LANGUAGE` | `pt-BR` or `en`: the interface language, whatever the stored preference and the system say |
| `GEPPIO_TEST_PROJECT` | A `geppio-test-*` folder directly under the system temp folder, other than the profile: "Abrir pasta" opens it instead of the system's folder dialog |
| `GEPPIO_TEST_REPLACE_HOLD` | Milliseconds, 1 to 5,000, that each file of a project replacement holds its document transaction before its checks and write: the window in which a case interrupts a replacement |
| `GEPPIO_TEST_AUTOMATION` | `1`: serve the [automation channel](#automation-channel) (automation builds only) |
| `GEPPIO_TEST_SAMPLES` | `1`: the workbench offers the [sample widgets](#sample-widgets) and a fresh profile starts with them (automation builds only) |

Remove the `geppio-test-*` folders you create.

## Automation channel

The automation build of the application serves a line-delimited JSON protocol, `geppio-automation-v1`, on its standard input and output. It exists only in builds with the `automation` feature, which compiles only where debug assertions are on; two profiles exist for it, each with its own folder:

```sh
cargo build --locked --profile uitest -p geppio --features automation   # target/uitest/geppio.exe
cargo build --locked --profile perf -p geppio --features automation     # target/perf/geppio.exe
```

The first is the build the application cases run on. The second is the optimised test build, for [timed measurements](#measuring-commands) only: the release profile with debug assertions (`[profile.perf]` in the root `Cargo.toml`), so it takes as long to build as the release build, and it is never shipped. The channel starts only with a validated `GEPPIO_TEST_PROFILE` and `GEPPIO_TEST_AUTOMATION=1`. Its first line is `{"protocol":"geppio-automation-v1","ready":true}`. Each request is one JSON object with an integer `id` and a `cmd`; each reply carries that `id` and either `"ok"` or `"error": {"message": …}`. Requests are handled one at a time, in order.

| Request | Reply `ok` |
| --- | --- |
| `{"id":1,"cmd":"tree"}` | `{"elements":[{"id":"edit-layout","bounds":[x,y,w,h],"role":"button","name":"…","states":["expanded"]}…]}` in paint order; bounds in logical pixels (the element's padding box); states among `selected`, `expanded`, `collapsed`, `on`, `off`, `mixed`, `disabled` |
| `{"id":2,"cmd":"click","target":"edit-layout"}` | `{}` after a primary click at the element's centre and the next frame; an optional `"modifiers"` of `ctrl`, `shift` and `alt`, in any order, each at most once, joined by `-` (`"ctrl"`, `"ctrl-shift"`), holds those keys during the click |
| `{"id":3,"cmd":"hover","target":"rail-settings"}` | `{}` after the pointer moved to the element's centre and the next frame (hover takes effect when a frame is drawn) |
| `{"id":4,"cmd":"press","keys":"ctrl-z shift-tab"}` | `{}` after each keystroke was pressed and released (the framework's keystroke syntax, at most 32) and the next frame |
| `{"id":5,"cmd":"type","text":"abc"}` | `{}` after one keystroke per character went to the focused element (no control characters) and the next frame |
| `{"id":6,"cmd":"state"}` | the application state the trace writes (Edit, the catalog, the App Host, the Explorer, the documents, Git, search and more; names and counts, never file content, and no path but those, relative to the opened project, of the changed files the Git panel lists, in `git`'s `changes`); the Explorer's `rows` are its first 256, and `explorerTree`, which only the automation builds hold, says where its tree is: the rows it shows, the CSS pixels scrolled (`top`) and the most it scrolls (`max`), the rows the last frame showed and built (`[from, to]`), and, in microseconds, how long it kept the interface's thread outside the frames: in all since the window opened, to follow the Explorer's changes (`syncUs`) and to show and take away the listings' progress rows (`progressUs`), and, since the last operation started, the most between two frames that drew the tree, added up (`longestStopUs`); `explorerListing`, in the same builds only, says which folder shows its listing's progress (its name, or `null`) and its count, whether Stop was asked for the operation in flight (with none in flight, whether the Explorer says a listing stopped), and the count announced when the last listing that showed progress ended; `gitRun`, in the same builds only, says whether a Git status is asked for and has not started (`pending`), how many status results the window took (`applied`), and how the last one went (`last`): its number of changes or its error's code, whether it was about some files alone (`scope`: `paths` or `full`), the microseconds it waited to start, ran off the UI thread, took besides (its task's start and its way back to the window) and took to be taken there, its run's microseconds per phase (`phasesUs`: the metadata witness, the copy of the small metadata, the check of the object folder (`objects`), the setup runs, the walk, the ignore checks, the status run, its parse with what the views show of it, the verifications, what a failure cut short, the cleanup), the Git programs it started and the files and bytes of its private copy; numbers, the true or false `pending`, the `scope` and a failure's fixed code only |
| `{"id":7,"cmd":"wait_idle","timeout_ms":10000}` | `{"frames":n}` once two consecutive frames found the window idle; the default and largest waits are 10 s and 60 s |
| `{"id":8,"cmd":"capture","path":"captures/1.png"}` | `{"path":…,"width":…,"height":…}` after the last frame was written as PNG inside the test profile |
| `{"id":9,"cmd":"measure","text":"a","repeat":55}` | `{"samples_us":[…],"painted":n}`: one sample per repetition ([measuring commands](#measuring-commands)); `"keys"` in place of `"text"` repeats keystrokes |
| `{"id":10,"cmd":"wheel","target":"explorer-tree","dy":-600,"steps":10,"timed":true}` | `{"samples_us":[…],"painted":n}`, one sample per scroll step; `{}` without `"timed"` |
| `{"id":11,"cmd":"drag","target":"sidebar-splitter","path":[[10,0],[20,0]],"timed":true}` | `{"samples_us":[…],"painted":n}`, one sample per move; `{}` without `"timed"` |
| `{"id":12,"cmd":"stats"}` | `{"first_paint_us":n,"frames":n,"private_bytes":n,"working_set_bytes":n,"since_input":{"frames":n,"longest_frame_us":n,"shown":{"git":{"us":n,"noted_us":n,"frames":n,"longest_frame_us":n}}}}` |
| `{"id":13,"cmd":"quit"}` | `{}`, then the application closes |

Idle means: the Workbench's last frame asked for no further frame (no region motion, catalog or chevron transition, splitter hover, edit gesture, drop flight, composition motion, autoscroll or pending panel), and no operation is in flight (the Explorer, the documents and Git are not busy, no Git query waits for the disk to be free, no project search is starting, running or cancelling, and no write to the data folder is queued or in progress: the writer's or a copy of drafts', a copy waiting for its timer included). Other timers are not tracked: a case waits for what a timer does with `wait_for`. `wait_idle` draws a frame, waits until it is drawn and checks again; it never sleeps. An error reply names what was still busy. Every command that waits for a frame asks for it itself (it marks the window for redrawing), so a frame never depends on the application having something new to draw; one that does not come within 5 seconds is reported with what the window did meanwhile: how late the application answered, how many frames it rendered, and whether the window was shown and active.

`click` and `hover` find the element in the last frame; an id that is missing, outside the window or on screen twice is an error reply whose `ids` lists the ids on screen. Input goes through the window's own event dispatch, never to the operating system; a real pointer over the window can still move the hover.

Safety rules: a line longer than 64 KiB, malformed JSON, an unknown command, a missing, unexpected or out-of-range argument (a count above 500, a distance beyond 10,000 logical pixels or a measured text longer than 64 characters among them) and a capture path that is not a relative `name/name.png` path of letters, digits, `-` and `_` (at most four levels, no device name such as `nul.png`, a new file, no link or junction on the way) are error replies with no effect. A wait for a frame gives up after 5 s with an error, and the application quits when its input ends. A build with the `automation` feature and without debug assertions fails to compile; `check policy` admits the two profiles that build the feature (`uitest`, and `perf` as exactly the release profile with debug assertions) and no other; and the release job runs `cargo run --locked -p xtask -- check release-binary target/release/geppio.exe`, which fails when any version of the protocol name (`geppio-automation-v…`) or the sample widgets' description is in the executable, as it does on both test builds; `check policy` keeps the protocol name, the samples' description and those markers in step. The driven interface keeps the user's own authority: cases never use the clipboard, start the terminal only once the fixture project is open (the folder is the shell's working directory, not a sandbox: the shell runs with the user's account), type nothing into it and end it with "Encerrar", and never open a system dialog (file pickers, message boxes), which the channel cannot answer. The boundary's review is in [security](../architecture/security.md).

### Measuring commands

`measure`, and `wheel` and `drag` with `"timed": true`, time work on the UI thread; `stats` reports numbers about the own process. They serve timed runs on the optimised test build (`target/perf/`); no test and no application case reads a clock through them, and no build without the `automation` feature holds them.

| Command | Arguments | Does |
| --- | --- | --- |
| `measure` | `keys` (as `press`: at most 32 keystrokes) or `text` (as `type`, at most 64 characters), one of them; `repeat`, 1 to 500, 1 when absent | repeats the input; each repetition is one sample |
| `wheel` | `target`; `dx` and `dy`, whole logical pixels from -10,000 to 10,000, 0 when absent and not both 0 (a negative `dy` scrolls down); `steps`, 1 to 500, 1 when absent; `timed`; `rest`, an offset `[x, y]` from the element's centre as `drag` takes them, none when absent | moves the pointer over the element's centre and scrolls there `steps` times; each scroll step is one sample. With `rest` the pointer rests at that offset instead: it moves there first, and back there after each step's scroll (which moves it to the centre), before the step's draw; a resting point outside the window is refused |
| `drag` | `target`; `path`, 1 to 500 offsets `[x, y]` in whole logical pixels from the element's centre, each from -10,000 to 10,000; `timed` | presses the primary button at the element's centre, moves through the offsets with the button held and releases at the last; each move is one sample |
| `stats` | none | reads `first_paint_us`, the microseconds from the start of `main` to the first paint of the window (`null` before it); `frames`, the frames the window painted since it opened; `private_bytes` and `working_set_bytes`, the memory of the process as the system counts it (`geppio_platform::process_memory`); `since_input`, what the frames since the channel's last input command (`click`, `hover`, `press`, `type` or a measuring command) did, `null` before the first: how many it painted, the longest of them (from the start of the Workbench's render to the paint marker), and under `shown`, for what the application showed since, `text` (a document opened into a new editor), `git` (a Git status result taken by the window) and `explorer` (the result of an Explorer operation, such as a folder's listing), the first frame painted after it: the microseconds from the input to the end of its painting (`us`) and to the moment the application had it to show (`noted_us`), the frames to it and the longest of them |

A timed step runs on the UI thread without a pause: the window is drawn once, so that nothing is pending; the clock starts; the input is dispatched (a key goes down, the wheel turns, the pointer moves); the window is drawn once; a key comes back up; the clock stops. A sample is that time in microseconds: the dispatch of the input and one draw. It does not hold the presentation, which hands the drawn frame to the graphics device afterwards. A sample of `measure` is the sum of the steps of its keystrokes, one step each. A step whose input changes nothing still draws once: an upper bound of what its frame would have cost.

After each step the command waits for the platform's next frame, which presents what the step drew and draws again only if the application changed something meanwhile: presenting goes on as without the measurement, and a capture taken after a timed command and an idle wait shows what the same input shows without it. `painted` counts the frames painted inside the samples. It equals the number of steps when every sample holds exactly one draw, and is larger when an input drew a frame while it was dispatched (the framework draws a changed window before it dispatches a key event, and redraws the window at the first key after pointer input): such samples hold more than one draw. Frames the application draws of its own accord between two steps are in neither number; two readings of `stats` count them.

`stats` draws nothing and waits for no frame, so reading it does not change what it counts: compare two readings for the frames of a step or of a time at rest. The frames are counted by the paint marker (`src/geppio/src/channel/paint.rs`), an element with no size, no id and nothing to paint that the Workbench adds as its last child in test builds only; its first paint is the end of the first frame's painting, before that frame is presented. A frame's time runs from the start of the Workbench's render to that paint: the presentation and what is drawn deferred are not in it. What `since_input` reports starts again at each input command, and the application notes what it shows (`text`, `git`, `explorer`) where it hands it to the window, so the frame recorded for it is the first painted after the window had it. From that moment (`noted_us`) to that frame the window takes the result and then waits until the system's compositor has it draw: at most one refresh of the display (about 33 ms in a window that is not active), but about a quarter of a second while the display sleeps.

Without `"timed"`, `wheel` and `drag` dispatch each step and wait for the next frame, as `hover` does, and reply `{}`. A measuring command runs for at most 60 s: it stops between two steps with an error whose `completed` is the number of samples it finished. A timed window holds no `state`, `tree` or `wait_idle`: those build the whole state or draw frames of their own.

What a caller of the measuring commands must know:

- One keystroke per repetition when a budget is per keystroke: a sample of `measure` is the sum of the steps of its keystrokes.
- Discard the first sample after pointer input (the window is redrawn at the first key after it), and check that `painted` equals the number of steps: a larger number means some sample holds more than one draw.
- A sample holds the synchronous work only: the dispatch, what it emits and one draw. What the input schedules for later is in no sample: a frame the application draws afterwards (the editor's highlights 50 ms after a caret move, a list that measures its rows and draws again), a timer, a background result. Those frames land between two steps or in the next step's draw before the clock; two readings of `stats` around the command, less the steps, their draws before the clock and the frames of the pointer's own moves, count them.
- A step whose input can change nothing more still gives a sample (a scroll past the end, a drag against a limit): keep a scenario inside its range.
- A command stopped by the 60 s limit returns no samples, only how many it finished.
- Take a capture only after `wait_idle`: right after a timed command the application may still owe a frame of its own.
- `first_paint_us` starts at the first statement of `main` and ends when the first frame is painted: the system's work to start the process comes before it, and the presentation of that frame after it. `frames` counts draws, the timed ones and the one before each clock included; it does not count a timer that wakes the application without drawing.
- The test builds draw a little more than the released build: every element with an automation id records itself each frame, and debug assertions are on. A number near a budget is checked against the released build.
- In a view test the framework draws a changed window at every flush of its effects, so a timed step draws more than once there; in the application it draws once.

## Application cases

`geppio-uitest` (the `uitest/` crate) runs the cases in `uitest/src/cases/` against `target/uitest/geppio.exe`; it builds nothing and names the build command when the executable is missing.

```sh
cargo build --locked --profile uitest -p geppio --features automation
cargo build --locked -p geppio-uitest
scripts/uitest.sh run                  # every case
scripts/uitest.sh run settings edit-mode
scripts/uitest.sh bless code-search    # rewrite its baselines
scripts/uitest.sh run edit-mode@en     # its English launches only
scripts/uitest.sh list                 # the cases, one line each
```

On Windows, `scripts/uitest.sh` (or `scripts/uitest.ps1` from PowerShell) starts the runner on a separate desktop of the same session that is never shown: the windows the cases open do not appear on the desktop in use and never take its focus. This is the way to run the cases on a machine someone is working on; a person at the machine must not be interrupted by test windows. The runner's output is printed when it ends and kept in `.local/ui/last-run.txt`. Starting the runner directly (`cargo run --locked -p geppio-uitest -- run`) opens the windows on the desktop in use: do that only when the owner asks to watch a case, and in CI.

Each launch of a case starts the application with a new `geppio-test-*` profile (and, when the case has one, the project folder `geppio-test-ui-project`, whose name snapshots show as `<project>`), the content size 1280×800, reduced motion, the launch's theme, scale (`GEPPIO_TEST_ZOOM` 1.0 or 1.25) and interface language (pt-BR, or English for a case's English launches), and any further hooks the launch names (`GEPPIO_TEST_REPLACE_HOLD`, `GEPPIO_TEST_SAMPLES`); it always quits the application and removes both folders. A project can be prepared after its files are written: the Git repository of `code-git` and `code-git-sha256` (and those of the timed Git scenarios) is made with the system `git`, its object format and ref storage named to `init` (SHA-1, or SHA-256 for `code-git-sha256` and `t-git-save-sha256`; references in files, or in `reftable` for `code-git-sha256`) and checked, so Git's defaults never decide them, with a fixed author, committer, date and configuration, none of the runner's own `GIT_*` variables, the repository named explicitly and the search for one stopped at the folder's parent, and the case is reported as `SKIP … (skipped: git not found)` when `git` does not run from `PATH`. One application runs at a time; run no cargo command meanwhile.

A case is a function over a `Session`: `click(id)`, `click_with(id, "ctrl")` (both wait, for at most 15 s, until the element is on screen and enabled, as a person would: the elements are those of the last frame drawn, which can be one frame behind the state a step has just waited for; they fail saying so if it stays disabled, and naming the ids on screen if it never comes), `hover(id)` (waits the same way for the element to be on screen), `press(keys)`, `type_text(text)`, `wait_for(description, |state| …)` (re-reads the state after each idle frame, for at most 15 s), `wait_idle()`, `tree()`, `state()`, `snapshot(name)` and `restart()` (quits the application and starts it again on the same profile and project, as a user reopening it). A failure names the step, the last state and the ids on screen.

`snapshot(name)` waits for idle and records a semantic snapshot: the elements on screen (id, bounds, role, name, states), sorted by id, and the state fields the case keeps (`keep_state`: a top-level field such as `documents`, or a path into one such as `tools/reports`), as pretty JSON with sorted keys. Random record ids (a new bar, a saved composition) become `<uuid-1>`, `<uuid-2>`… in paint order. The numbers of Git's changes, commits and files of a commit in the panel's ids, which grow with each answer of Git, are counted in paint order too: `git-code-file-working-<change-1>`, `git-code-commit-<commit-1>`, `git-code-history-file-<file-1>`. Baselines are tracked in `tests/ui/baselines/<case>/<name>.json` (a case with several launches adds the launch to the name, such as `rest-dark-125`); English launches write to `tests/ui/baselines/<case>@en/`. `run` compares: ids, roles, names, states and the kept state must match exactly, bounds within 1 logical pixel, and differences print one line each. A changed baseline is an intended visible change, or a change in how results are recorded: `bless`, review the diff like code and say why in the Issue.

A case declares its snapshot names, and each launch records all of them (or the ones its `only` lists) exactly once; a runner test fails when two cases would write the same baseline file or a file under `tests/ui/baselines/` belongs to no case. `run edit-mode@en` (or `bless`) runs only a case's English launches. A snapshot taken in English fails, in `run` and in `bless`, when an element's name holds a character outside ASCII and a short list of typographic marks (`·`, `…`, arrows, dashes, quotes): a text left in Portuguese. Names written the same in every language (the language list's "Português (Brasil)") are exempt. Each launch prints its time; the last line gives the launches, failures, skips and the total time.

| Case | Covers |
| --- | --- |
| `workbench-rest` | a fresh profile at rest, both themes at 100% and 125%, and light 100% in English |
| `edit-mode` | edit mode with the catalog: a widget added by click, undo, redo, moved and resized by keyboard from its grip (each key one intention), cancel (the catalog also in English) |
| `sidebar-and-bottom` | the Sidebar collapses, peeks and docks; the Bottom hides and shows |
| `settings` | Settings opens from the rail and closes with Escape |
| `app-switcher` | the app switcher goes to GeppIO Code and back |
| `plugins-panel` | the Plugins panel with its empty state, closed with Escape |
| `code-explorer` | the Explorer lists the project; a file opens, is edited and saved, and opens again from its row once its tab is closed (the opened file also in English) |
| `code-explorer-files` | a file created in a folder and renamed, then two that another program writes there: one shows with the next folder created there, the other after a refresh. Each takes its sorted place, the tab follows the rename and an unchanged row stays the same one (checked on disk) |
| `code-search` | a project search lists its results and a result opens its file |
| `title-bar-menus` | the project menu, the applications list, the profile menu and the notification center (also in English) |
| `settings-sections` | every page of Settings, the language list and the about dialog (also in English) |
| `bars` | a bar created through its form, shown in the rail and the library, archived and restored (the form and the library also in English) |
| `compositions` | the composition library: presets, a composition saved and its options, a preset's format, its confirmation, the default restored (the presets and the save form also in English) |
| `presentations-and-pairs` | with the sample widgets: a pair divider moved by keyboard, two widgets swapped, a widget docked (its panel closed and opened) and one floating (the presentation choices and a docked widget also in English) |
| `maximize` | a file editor in Main maximized and restored |
| `code-documents` | two tabs, two editor groups, the tab arrangement menu, a pinned and a moved tab, the find and replace rows, a changed tab (the menu and the find and replace rows also in English) |
| `code-documents-on-disk` | another program writes an open file: a tab without changes shows the new text, one with a change keeps it and says that the file changed until the file is as before; the file deleted, its tab still there (the conflict and the deleted file also in English) |
| `code-quick-open` | Quick Open: a query's results, Enter opens one, Escape closes it (the results also in English) |
| `code-search-replace` | search options and an empty result, a replacement previewed and applied (checked on disk), one interrupted (the preview also in English) |
| `code-git` | a Git repository: Explorer decorations, the Git activity, a comparison, staging and unstaging, the history, the Git window (the activity also in English) |
| `code-git-sha256` | the same repository with Git 3.0's defaults (SHA-256 objects, `reftable` references): Explorer decorations, the Git activity, a comparison, staging and unstaging, the history |
| `code-terminal` | the terminal in the fixture project: no session, running, ended; toolbar, status and phase only (no session and running also in English) |
| `code-recovery` | an unsaved draft written, offered again after the application reopens on the same profile, and restored (the notice and the copies also in English) |
| `project-reports` | the project reports in their floating window: a report, the list of reports, another report (the first report also in English) |
| `floating-windows` | the Git, Search and Reports windows together: one raised, moved by keyboard and closed with Escape (the three windows also in English) |

## Timed runs

`geppio-uitest perf` times the scenarios of the performance budgets on the optimised test build, through the [measuring commands](#measuring-commands). Like the cases, it runs on the separate desktop and builds nothing:

```sh
cargo build --locked --profile perf -p geppio --features automation   # as long as the release build
cargo build --locked -p geppio-uitest
scripts/uitest.sh perf                 # every scenario but those that take minutes
scripts/uitest.sh perf t1 t7-rest      # every scenario of a budget, one scenario
scripts/uitest.sh perf none            # the measures without a budget yet, but those that take minutes
scripts/uitest.sh perf by-name         # those that take minutes
scripts/uitest.sh perf-list            # the scenarios, one line each
```

It refuses to start, naming the build command, when `target/perf/geppio.exe` is missing, holds no automation channel (no `geppio-automation-v`), or is older (by modification time) than a file it was built from, or when such a file is gone. Those files are the ones the dependency list the build writes beside it names (`target/perf/geppio.d`: the sources and assets), and the ones it does not: the root manifest, each member's manifest, `Cargo.lock` and `rust-toolchain.toml`.

| Scenario | Measures | Budget |
| --- | --- | --- |
| `t1-typing` | one keystroke per sample at the start of a generated Rust document of 30,000 lines and 1 MiB less 1 KiB (the room the typed characters need under the 1 MiB document limit) | p95 ≤ 4 ms |
| `t1-find` | the same with the find widget open on the 1,000 matches of `fn` (its query checked before and after), the keys back in the text | p95 ≤ 4 ms |
| `t1-carets` | the same at 1,000 carets (every `fn` selected with Ctrl+Shift+L, so the first keystroke replaces them), in a document of 1 MiB less 64 KiB, where the 53,000 typed characters fit | p95 ≤ 4 ms |
| `t2-explorer` | the Explorer with its eight folders open, 4,096 nodes with the root, one page (the list's height) per wheel step | p95 ≤ 4 ms |
| `t2-explorer-1024`, `t2-explorer-2048` | the same at 1,024 and 2,048 nodes, so the cost can be followed as the rows grow | p95 ≤ 4 ms |
| `t2-explorer-bar` | the same as `t2-explorer` with the pointer resting on the tree's scroll bar (the wheel's `rest`), so no row ever comes under it: beside `t2-explorer`, it shows what the hover of the row under a resting pointer costs | p95 ≤ 4 ms |
| `t2-explorer-folder` | a project of one folder of 20,000 empty files: the folder opened with a click, from the click to the end of its listing (`list_noted_us`) and to the end of the first frame painted after it (`list_us`), with the frames to that one (`list_frames`) and the longest of them (`list_longest_frame_us`), from `since_input.shown.explorer`; then its 20,002 rows scrolled as in `t2-explorer` | p95 ≤ 4 ms (the scroll) |
| `t2-search` | the project search's 1,000 results (of 1,250 matches), one page per wheel step | p95 ≤ 4 ms |
| `t3-drag` | Edit with the sample widgets in every region, the first widget of Main dragged to the right by its heading, 10 px per move: 55 moves in one gesture, after which the widget must have moved right and stayed in Main; Edit's toast and flight after the drop are noted | p95 ≤ 8 ms |
| `t4-start` | `first_paint_us` of 10 launches after one, each on an empty profile, read right after the channel's first line (or after an idle wait when the window had not painted yet); beside it, the time from the creation of the process to that line, an outer bound of the first paint only in the launches that had painted by then (their number is recorded) | p50 ≤ 300 ms |
| `t4-start-project` | listed as not executable: at start the application reads only the remembered project's status and opens nothing | p50 ≤ 300 ms |
| `t5-memory-empty`, `t5-memory-documents` | private bytes and working set at rest: the empty Workbench; GeppIO Code with a project and two 1 MiB documents open | at most 10% above the baseline in `tests/perf/baselines.json`; not compared by the runner yet |
| `t5-memory-explorer` | private bytes and working set at rest in GeppIO Code: with an empty project open; then, in a new launch, a project of four folders of 24,998 empty files, one folder open (25,003 nodes held) and all four (99,997) | the same |
| `t6-terminal` | listed as not executable: it needs the scripted terminal session, which does not exist yet | p95 ≤ 8 ms |
| `t7-rest`, `t7-rest-motion` | frames drawn in 10 s at rest, by two `stats` readings: the empty Workbench, the focus on its root as at start (checked), no pointer input; with reduced motion on, then off | 0 frames |
| `t7-rest-code` | the same in GeppIO Code with a small project open, reduced motion off; the focus and the pointer stay where opening the project left them (the focus is noted) | 0 frames |
| `t-git-save` | in a repository of 1,000 files of generated text with one commit (about 10 MiB of loose objects, made with the system `git`), a character typed in `notes.txt` or, in turn, deleted again, and saved with Ctrl+S, at rest: from the keystroke to the end of the first frame painted after the window took the Git result that followed the save (`since_input.shown.git`), with the frames to it, the longest of them, and the state's `gitRun` (the wait, the run per phase, the Git programs, the private copy); the status must be one Git program's answer about that file alone (`scope`) and show it modified and unmodified in turn, and a refusal other than a `limit` is noted with its code | none yet (budget `none`) |
| `t-git-save-10000` | the same in a repository of 10,000 files in 20 folders, about 50 MiB of objects in one pack, as Git leaves a repository of this size; a `limit` refusal fails it, as it does every Git scenario | none yet |
| `t-git-save-sha256` | the same as `t-git-save` in a repository of the SHA-256 object format; an `unsupported` refusal (the configuration, the metadata or the index) fails it, any other code but `limit` is noted | none yet |
| `t-git-save-deep` | the same as `t-git-save` in a repository of 900 files in 225 folders, four files in each, the folders nested three to a folder, with 80 tags and its objects in one pack; the saved file is five folders down, so the Explorer opens them first | none yet |
| `t-git-refresh` | in the repository of `t-git-save`, one file changed on disk before the project opens, then the Git panel shown, "Atualizar Git" clicked at rest: from the click to the end of the first frame painted after the window took the status it brought (`since_input.shown.git`), with the readings of a save except `modified` and `followed`; the status must be one of the whole project and show that file modified and nothing else, a `limit` refusal fails it and any other is noted with its code; the first status of the project, at its opening, is in the notes | none yet |
| `t-git-refresh-10000`, `t-git-refresh-deep` | the same in the repositories of `t-git-save-10000` and `t-git-save-deep` | none yet |
| `t-git-refresh-folders` | the same in a repository of 10,500 files in 1,500 folders, seven files in each, the folders nested five to a folder, its objects in one pack | none yet |
| `t-git-refresh-100000`, `t-git-save-100000` | the refresh and the save in a repository of 100,000 files in 10,000 folders, its objects in one pack. Making it takes minutes, so these run only when they, or their group `by-name`, are named | none yet |
| `t-open-file`, `t-open-file-1m` | six documents of 64 KiB (1,800 lines) or 1 MiB (30,000 lines), each opened once from the Explorer by a click, at rest: from the click to the end of the first frame painted after its text went into its new editor (`since_input.shown.text`), with the frames to it and the longest of them | none yet |
| `t-explorer-create` | in a folder of 20,000 empty files, open in the Explorer, six files created with "Novo arquivo", each renamed before the next one, at rest: from the click that submits a new file's name to the end of the first frame painted after the write ended (`since_input.shown.explorer`), with the frames to it and the longest of them; the same for its new name (`rename_us`), and for one file more, created after another program wrote in the folder, so the folder is listed again before the write (`create_after_change_us`) | none yet |
| `t-explorer-ceiling` | the Explorer filled to its ceiling of 300,000 items: a project of two folders of 200,936 and 98,980 empty files, under five small ones of three, the second large one opened first. With it open (about 99,000 rows), then with the first one open too (about 300,000; `list_all_*` times that folder's listing alone): from the click to the end of the first frame painted after the listing ended, how long the tree held the interface's thread before that frame (`*_tree_us`: by how much the state's `syncUs` and `progressUs` grew, added together; `*_tree_change_us`: `syncUs` alone, which comes after `*_noted_us`) and the most it did so between two frames (`*_tree_stop_us`: its `longestStopUs`), the longest frame, and the memory at rest (readings `list_one_*` and `list_all_*`, `private_bytes_*`, `working_set_*`). A sample is one refresh at about 300,000 rows after another program made two files in each large folder, one before the folder's own by name and one after them, so that every row is read again (`tree_us`, with its two parts `tree_change_us` and `tree_progress_us`, and `tree_stop_us`); `refresh_one_*` is the same for the second folder alone, and `refresh_middle_*` with the two files side by side halfway through each folder, so that every name is compared too. The cursor and the view are then at the end of the tree, where finding them again passes over every row. `refresh_small_*` is a refresh with the five small folders open as well, the most that the tree changes one by one, after another program renamed a file in each: every row below each folder moves twice. Besides: the folder of 200,936 files unfolded with the keyboard (`unfold_us`), a typed character that no name starts with, which reads every row (`key_without_match_us`), and the pages of `t2-explorer-folder`'s scroll (`page_us`). Making and deleting its files takes minutes, so it runs only when it, or its group `by-name`, is named | none yet |

How it measures:

- Every launch is a case's launch (1280×800, scale 1, light theme, pt-BR, reduced motion on unless the scenario turns it off) on new disposable folders, on the separate desktop when started by `scripts/uitest.sh`; the projects are generated, the same bytes every time, in files created new. Each run records its launch's conditions.
- A sampled scenario sets its first 5 samples aside and keeps 50 (the start scenario 1 and 10, the scenarios timed to what a frame shows 1 and 5); a run that kept other numbers fails. p50 and p95 are taken by the nearest rank (of 50 samples, the 25th and the 48th smallest). A measured keystroke is one keystroke per sample; the runner refuses more. A scroll scenario goes down as far as its list allows and then back up, so no step goes past an end, in wheel commands of at most 10 steps, and fails when a command did not move the list by exactly the pages it scrolled. The Explorer's tree builds only the rows on screen and a few more, so its scenarios read where it is from the state (`explorerTree`: the rows, `top` and `max`; they count the rows there too, as the state lists only the first 256) and note the rows it showed and built; the search lays out all its results, so its scenario follows a result's bounds and takes the last result's bottom as the end. A typing scenario checks that the keys are in the text before it types and that every character reached the document.
- Around each timed command: before it, `wait_idle`, then `stats` until the frame count stayed the same for 700 ms (longer than the delayed work an earlier input schedules: the editor's highlights, a tooltip, the project memory), `stats`; after it, with no idle wait (it draws), `stats` until the count stayed the same for 700 ms, `stats`, then `state` (which draws nothing), noting what was still in flight. The frames between the two readings less the command's steps (one draw before each step's clock), its `painted` frames and the fixed frames of its own pointer moves (one for a wheel, two for a drag) are frames the application drew of its own accord: at least that many, since a frame drawn more than 700 ms after the one before it falls between two commands. The table prints them when they are not zero, and every command whose `painted` differs from its steps; a verdict says them too (`within, at least 516 frames of its own accord`).
- A scenario timed to what a frame shows (`t-git-save`, `t-git-refresh`, `t-open-file`, `t-explorer-create`, `t-explorer-ceiling`) takes its sample from the application's own clock (`stats`' `since_input`): between its input and that frame the runner reads only `stats`, every 50 ms, which draws nothing, so the frames counted are those the application drew for the input. Its readings hold, per measured sample, when the application had the result (`noted_us`, and `*_noted_us` beside every other time to a frame), the frames to that frame and the longest of them, and for a save or a Refresh the state's `gitRun` numbers (`*_us` per phase, `wait_us`, `run_us`, `deliver_us`, `apply_us`, `programs`, `copied_files`, `copied_bytes`), for a save with `modified` (1 when the save showed the file modified, 0 when it showed it unmodified) and `followed` (1 when a status of the whole project had started when the state was read, right after that frame); the table prints a reading in microseconds by its median. Just before each input the runner measures at rest how far apart the window's frames come (the result keeps the last one as `pace_us`). When it is more than 50 ms, the display may be asleep: the table and the result (`late_us`) name the times to a frame taken then, and they are compared with nothing (a verdict on them says `not compared`, never within or over a budget). `*_noted_us`, the frames' own times and every other duration stay right.
- A scenario over its budget runs once more: the table marks it over only when both runs are, and the result keeps both. The command never fails on a budget: its exit status is 0 when every scenario ran, 1 when one failed (could not be driven, or kept the wrong samples: the step that failed, the last state and the ids on screen are printed), 2 when it could not start.

The table goes to standard output (kept in `.local/ui/last-run.txt`) and the whole result to `.local/perf/<date>-<version>.json` (the UTC date; `-2`, `-3`… for another run the same day): the machine (processor, cores, memory, power plan, the display adapters' refresh rates, the user's display scale, the processor's load at the start and at the end, read with the system's management queries, the user's display settings and `powercfg`, with the user's rights; what cannot be read is listed under `unknown` with a fixed reason), the build (version, profile, the executable's size and time, the commit, whether tracked files differ from it and which), the method with the launch conditions and the desktop, and for each run of each scenario its launch, every sample, each timed command's frames, its readings and notes. Neither the result nor the console shows a folder of the machine: a path inside the repository, the temp folder or the user's folder is written `<repository>`, `<temp>` or `<home>` (with `\` or `/`, in any letter case), the result's own path is printed relative to the repository, and a system tool's own error text goes to the console only. A result is never overwritten.

The numbers mean something on the machine class the budgets are set for, on its usual power plan, with no cargo command, no other instance of the application and no heavy program running meanwhile, and for a time to a frame with the display awake; on a machine in use they are a first look. The test builds draw a little more than the released one ([measuring commands](#measuring-commands)), and more where a frame holds thousands of automation ids, as the search's 1,000 results do (the Explorer's tree records only the rows it builds). A scroll scenario notes how many rows its frame built among how many ids it recorded. The test builds also start differently: with debug assertions on, the UI framework compiles its shaders from their source when it starts, where the released build loads them compiled, so `t4-start` times more than the released build does, and the memory of `t5` may hold the compiler's.

### Measurements on demand

A few tests measure instead of checking: they read the clock or the process's private bytes, print numbers and assert only what makes the numbers mean something (a listing listed whole, a stop that stopped). They are `#[ignore]`d with the reason, so the checks never run them, and they are run by hand on a machine at rest, one at a time:

```sh
cargo test --locked -p geppio --bin geppio measure_ -- --ignored --nocapture --test-threads=1
```

`src/geppio/src/testkit/tests_explorer_measure.rs` holds the Explorer's: the time per entry of a folder of 20,000 files (enumeration, inspection, the rest), through the folder's handle and with one or two opens per entry, the private bytes per held node at three depths and at the limits of names and paths (with the peak while a larger folder lists), the private bytes while folders of 200,000 and 99,000 files list, the time the window takes a listing of 20,000 files, and, in folders of 20,000 and 99,000 files, unchanged and just changed by another program, the time to create a file and to rename it and the time the interface's thread takes the result; and, over a volume in memory, the time and the private bytes of the grant when it is full, by count and by bytes, and when it refuses a folder. Those that need files write them in a disposable folder and remove it. Their numbers come from a test build without optimisation; what a person waits for is timed on the optimised build by the scenarios above.

`src/geppio-platform/src/listing/tests_measure.rs` holds two measurements of listing a folder, below the Explorer, on the optimised build: one compares the ways to list, the other says how a folder lists on a given drive. Both work in the temporary folder; set `TMP` to a folder on another drive to run them there.

`src/geppio-platform/src/watch/tests.rs` holds `measure_a_burst`, which the command below runs too: the requests, wake-ups and processor time of a watch while 10,000 files are written into its folder, once by one writer and once by eight.

```sh
cargo test --locked --release -p geppio-platform measure_ -- --ignored --nocapture --test-threads=1
```

`tests/perf/baselines.json` holds the baselines of the budgets that are relative to one, per machine class (format 1). Today it has one class, the owner's (an 8-core desktop, Windows 11), and for budget T5 the private bytes of `t5-memory-empty` and `t5-memory-documents`, each the median of three full runs (and of `t5-memory-explorer`, three runs of that scenario, with the bytes per held node they give) on the optimised test build, with the date, version and commit of the build they were taken on, their difference, and the conditions they hold under (the UI framework's revision, the window's size and scale, reduced motion); a baseline from a test build is compared only with a test build, and a measurement under other conditions (another framework revision, graphics adapter or driver, or Windows build) is not comparable rather than a breach. Beside them it holds the measures without a budget yet that later work is compared with: `explorer-folder` (`t2-explorer-folder`: the listing's time, frames and longest frame, and the scroll), `explorer-ceiling` (`t-explorer-ceiling`: for each reading every run's median, the median of all and the largest, in place of the samples), `git-save` (`t-git-save`, `t-git-save-10000`, `t-git-save-sha256`, `t-git-save-deep`), `git-refresh` (`t-git-refresh`, `t-git-refresh-10000`, `t-git-refresh-deep`, `t-git-refresh-folders`) and `open-file` (`t-open-file`, `t-open-file-1m`), each with the samples of three runs, their medians, for a save and a Refresh the median per Git phase, and the conditions and fixtures they were taken with (times to a frame are left out, and the note says so, when the display slept). For budget C6 it names `xtask/release-size.txt` ([release executable size](#release-executable-size)), which holds the number. The runner does not read the file yet. A baseline moves up only through an Issue that says why.

## Visual comparison

With `--captures`, each `snapshot` also writes an image to `.local/ui/<run>/<case>/<name>.png` (ignored by Git; about 4 MB each, the two newest runs are kept). Captures are not tracked: pixels depend on the graphics adapter and its driver, so compare two local runs on the same machine. To review a change:

1. On the baseline commit, in a separate worktree, build the automation build and `run --captures` the cases; note the run folder it prints.
2. On the current tree, build and `run --captures` again.
3. Compare the two run folders case by case (both themes, 100% and 125%), and ask the `visual-reviewer` agent for a second look.

## Continuous integration

`.github/workflows/checks.yml` runs on every push to a branch and every pull request; a pushed tag runs nothing, because `scripts/release.sh` tags only a commit whose run on `main` passed:

| Job | Runs |
| --- | --- |
| Lint and policy | format, the repository checks (`check geppui` included), the dependency policy of the workspace's lockfile, clippy |
| Tests | the workspace tests |
| Release build | the release build of the application, and the check that it holds no automation channel and its size against the record (`check release-binary`) |
| Engine module | the plugin engine module's pinned C compiler (`scripts/engine.sh sdk`), its workspace's format (`fmt`), the precompiled artefact rebuilt from its sources from clean and compared byte for byte with the repository's and its pin (`check`), and the dependency policy of its lockfile; its lints are a local step (`lint`) |
| Secrets | a whitespace check and a secret scan of the whole history |
| Required | succeeds only when every job above succeeded; this is the check to require |

The Windows jobs run in parallel: three, one per compile profile, and the engine module's. Each of the four checks GeppIO out into `GeppIO/` and, with the same pinned checkout action, GeppUI (`GeppLabs/GeppUI`, public, no secret) into `GeppUI/` beside it, at the commit `xtask/geppui-commit.txt` records (`scripts/ci/geppui-commit.sh` reads it) with its whole history, fails when that commit is not on GeppUI's `main`, and runs its steps in `GeppIO/`, so `../GeppUI` is the same folder as on a person's machine (the engine module's job too: its tool crate builds against the root workspace, which takes the libraries from GeppUI). Each of the three restores a cache of dependency artefacts whose key (`scripts/ci/deps-key.sh`) covers the toolchain, the dependency part of the lockfile and the build profiles of the root manifest only, so a version change of the workspace or of GeppUI does not invalidate it and a change to a profile, which recompiles every dependency, does. Caches are saved from `main`, after `scripts/ci/prune-target.sh` removes the workspace's and GeppUI's own artefacts. The engine module's job keeps one cache (`scripts/engine.sh keys`): the C compiler, keyed by the SHA-256 of its archive and of the files kept from it, so it is downloaded once and checked again by its digest on every run. Nothing the reproduction compares is cached: the module and the precompiler are built from clean every time. It never builds the application. What matters for the checks is the time a person waits for a delivery, not the machine minutes: up to 15 minutes is good; between 15 and 20 is tolerable and to be avoided; above 20 is a problem. Size is never traded for time: shorten the wait only where it costs nothing in size (a job in parallel, a repeated compilation removed, a cache that was being lost). A wait near 20 minutes goes to the owner as a proposal before anything is implemented. The release job is the slowest, because the release build optimises the whole program when it links it ([local](local.md)).

Run the same commands locally before a commit; the workflow adds nothing a local run cannot do.
