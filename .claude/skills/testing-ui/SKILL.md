---
name: testing-ui
description: Explains how GeppIO's screens and interactions are tested by element id, how application cases record semantic baselines and how captures are compared. Use when writing or changing a UI test or an application case, adding an interactive element, checking a screen after a change, blessing a baseline, recording or comparing captures, or when tempted to click by coordinates or add a sleep.
---

# Testing the interface

Read first: `docs/development/testing.md`, sections "View tests", "Counted work", "Automation channel", "Application cases" and "Visual comparison".

## Rules

- **Address elements by id, never by coordinates.** Every interactive element carries a stable, language-independent automation id such as `rail-home` or `edit-undo`. Ids are kebab-case names unique per window.
- **Wait on conditions, never sleep.** In view tests `advance` moves time: the executor's timers and GeppUI's motion clock together. In application cases `wait_for` re-reads the state after each idle frame and `wait_idle` follows the frames.
- **View tests install the default keymap** (`ViewTest::open_with_keymap` for another one): a component's keys are keymap actions, so a test without a keymap presses keys that do nothing.
- **A click waits until its target is on screen and enabled** (application cases; a hover waits for it to be on screen): do not add a wait for "shown" or "enabled" by hand, and do not click a disabled element on purpose.
- **Count work, never time it** (view tests): a view at rest passes `assert_quiet`, or `assert_quiet_except_timers` with the one known timer named by its due time; frames, timers, shaped lines, renders and rows built are exact numbers with no margin and no clock (`frames_requested`, `fire_timers`, `shaped_lines` in an application made by `testing::counted`, `RenderProbe`). `advance` redraws the window; `elapse` moves time without a redraw, for a view that must repaint itself.
- **A view test's window opens not active.** A test of something that depends on the active window (a caret that blinks) calls `activate()` first, and turns reduced motion off when it tests motion; `deactivate()` is the person turning to another program.
- **Never minimize or maximize the window in a view test**: the test platform implements neither.
- **Disposable profile always:** a `geppio-test-*` folder directly under the system temp folder (`GEPPIO_TEST_PROFILE` for the built application, `testkit::Profile` in view tests). Never the owner's data folder. Remove the folder afterwards.
- One application instance at a time, and no cargo command while it runs.

## Adding or changing an element

1. Give it an automation id in the vocabulary of its area (`rail-home`, `edit-undo`), plus its accessibility role and name. GeppUI primitives take it from the `id` their caller passes (text fields, code editors and toasts in their constructor); a raw interactive `div()` writes `.automation_id("id")` in place of `.id("id")` and then `.accessible(role, name)` and the other `geppui::Accessible` setters, so the automation tree reports them. Dynamic parts of an id are numbers or kebab-case model keys, never user text.
2. Never put an automation id on an element that scrolls its own content; put it on a wrapper that does not scroll.
3. If the element existed, keep its id: ids are the tests' contract.
4. Add or update the test that reaches it by id; the view test `the_ids_on_screen_are_unique_and_well_formed_in_the_main_states` checks ids in the main states.

## Tiers

| Tier | Use it for | Where |
| --- | --- | --- |
| View tests | behaviour of a view: keys, pointer, focus, time, state | `geppui::testing::ViewTest` (`click`, `press`, `press_held` for a held key, `drag` along a path, `advance` for time, `assert_quiet` and the counts of "Counted work"): GeppUI components beside each component, the Board in GeppUI's `src/geppui-board-view/src/tests.rs` (`../GeppUI`), the Workbench through `src/geppio/src/testkit/`; no OS window, no GPU |
| Application cases | flows across features on the automation build | `uitest/src/cases/`, run by `scripts/uitest.sh run` (on a separate desktop that is never shown) after `cargo build --locked --profile uitest -p geppio --features automation` and `cargo build --locked -p geppio-uitest` |
| Timed runs | the scenarios of the performance budgets, timed on the optimised test build | `uitest/src/perf/`, run by `scripts/uitest.sh perf` (same separate desktop) after `cargo build --locked --profile perf -p geppio --features automation` and `cargo build --locked -p geppio-uitest`; numbers only, no baselines ("Timed runs" in `docs/development/testing.md`) |
| Semantic baselines | ids, bounds, roles, names, how a message is said, states and kept state fields of known states | tracked in `tests/ui/baselines/<case>/<name>.json` (English launches in `<case>@en/`); `bless` rewrites them |
| Captures | a PNG of each snapshot, for visual review | `.local/ui/<run>/<case>/<name>.png`, never tracked |

## Baselines

- A semantic baseline changes only with an intended visible change that the owner decided, or with how results are recorded: `bless`, review the diff like code and say why in the Issue.
- `run` twice in a row must pass before a baseline counts.
- A case declares every snapshot it records; a baseline file no case writes is stale and fails the runner's tests.
- A case never opens a system dialog (file pickers, message boxes): the channel cannot answer it. Stop at the button that opens one.
- A case that needs widgets to arrange launches with the sample widgets (`hooks: &[("GEPPIO_TEST_SAMPLES", "1")]`); model tests use `geppio_core::workbench::samples`. Neither exists outside test builds (`docs/development/testing.md`, "Sample widgets"). A case over a plugin's widget launches with `GEPPIO_TEST_PLUGINS` ("Test plugins" there) and waits for `state`'s `plugins`: what a plugin does on its own thread is no part of idle. View tests turn the plugins' host by hand (`src/geppio/src/areas/tests/shown.rs`).
- Captures depend on the graphics adapter, so they are compared between two local runs, never against tracked images: run the cases with `--captures` on the baseline commit (a separate worktree) and on the current tree, then compare the two `.local/ui/<run>/` folders and ask the `visual-reviewer` agent for a second look.
- Compare at 100% and 125% scale, both themes, and reduced motion when motion is involved.

## Before finishing

Ask the `test-reviewer` agent to check new tests for coordinates, sleeps and nondeterminism.
