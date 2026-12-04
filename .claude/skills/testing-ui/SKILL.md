---
name: testing-ui
description: Explains how GeppIO's screens and interactions are tested by element id and how baselines are compared. Use when writing or changing a UI test, adding an interactive element, checking a screen after a change, recording or comparing captures, or when tempted to click by coordinates or add a sleep.
---

# Testing the interface

Read first: `docs/development/testing.md`.

## Rules

- **Address elements by id, never by coordinates.** Every interactive element carries a stable, language-independent id such as `bars.rail.home`. Ids are unique per window.
- **Wait on conditions, never sleep.** Use the fake clock for motion.
- **Disposable profile always:** a `geppio-test-*` folder directly under the system temp folder, passed as `GEPPIO_TEST_PROFILE`. Never the owner's data folder. Remove the folder afterwards.
- One application instance at a time, and no cargo command while it runs.

## Adding or changing an element

1. Give it an id in the vocabulary of its area (`<area>.<part>.<element>`), plus its accessibility role and name.
2. If the element existed, keep its id: ids are the tests' contract.
3. Add or update the test that reaches it by id.

## Tiers

| Tier | Use it for | Where |
| --- | --- | --- |
| View tests | behaviour of one entity: keys, pointer, focus, state | beside the entity, in `tests.rs`; no window needed |
| Application cases | flows across features on the built application | `tests/ui/cases/` |
| Baselines | captures and state traces of known states | `tests/ui/baselines/<case>/` |

The view-test kit and the application runner are introduced by their own Issue; until they land, drive the built application through the test hooks listed in `docs/development/testing.md` and keep captures in `.local/ui/<run>/`.

## Baselines

- A baseline changes only with an intended visible change that the owner decided. Say why in the Issue.
- After a change that should not be visible, compare the candidate captures with the baselines and ask the `visual-reviewer` agent for a second look.
- Compare at 100% and 125% scale, both themes, and reduced motion when motion is involved.

## Before finishing

Ask the `test-reviewer` agent to check new tests for coordinates, sleeps and nondeterminism.
