---
name: testing-ui
description: Explains how GeppIO's screens and interactions are tested by element id and how baselines are compared. Use when writing or changing a UI test, adding an interactive element, checking a screen after a change, recording or comparing captures, or when tempted to click by coordinates or add a sleep.
---

# Testing the interface

Read first: `docs/development/testing.md`, section "View tests".

## Rules

- **Address elements by id, never by coordinates.** Every interactive element carries a stable, language-independent automation id such as `rail-home` or `edit-undo`. Ids are kebab-case names unique per window.
- **Wait on conditions, never sleep.** In view tests `advance` moves time: the executor's timers and GeppUI's motion clock together.
- **Never minimize or maximize the window in a view test**: the test platform implements neither.
- **Disposable profile always:** a `geppio-test-*` folder directly under the system temp folder (`GEPPIO_TEST_PROFILE` for the built application, `testkit::Profile` in view tests). Never the owner's data folder. Remove the folder afterwards.
- One application instance at a time, and no cargo command while it runs.

## Adding or changing an element

1. Give it an automation id in the vocabulary of its area (`rail-home`, `edit-undo`), plus its accessibility role and name. GeppUI primitives take it from the `id` their caller passes; a raw interactive `div()` writes `.automation_id("id")` in place of `.id("id")` (`geppui::automation`).
2. If the element existed, keep its id: ids are the tests' contract.
3. Add or update the test that reaches it by id.

## Tiers

| Tier | Use it for | Where |
| --- | --- | --- |
| View tests | behaviour of a view: keys, pointer, focus, time, state | `geppui::testing::ViewTest`: GeppUI components in `src/geppui/src/testing/tests.rs`, the Workbench through `src/geppio/src/testkit/`; no OS window, no GPU |
| Application cases | flows across features on the built application | `tests/ui/cases/` |
| Baselines | captures and state traces of known states | `tests/ui/baselines/<case>/` |

The view-test kit exists. The real-application runner and the baselines arrive in the next slice of their Issue; until then, drive the built application through the test hooks listed in `docs/development/testing.md` and keep captures in `.local/ui/<run>/`.

## Baselines

- A baseline changes only with an intended visible change that the owner decided. Say why in the Issue.
- After a change that should not be visible, compare the candidate captures with the baselines and ask the `visual-reviewer` agent for a second look.
- Compare at 100% and 125% scale, both themes, and reduced motion when motion is involved.

## Before finishing

Ask the `test-reviewer` agent to check new tests for coordinates, sleeps and nondeterminism.
