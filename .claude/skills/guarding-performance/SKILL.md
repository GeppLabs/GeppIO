---
name: guarding-performance
description: Keeps GeppIO light and responsive - UI-thread rules, rendering cost, idle behaviour, memory and the performance budgets. Use when touching render paths, lists, timers, background work, the editor's hot paths, startup, or when something feels slow, janky or busy while idle.
---

# Guarding performance

The application must be light, efficient and never freeze.

## Budgets

| Measure | Target |
| --- | --- |
| Idle, window visible, nothing animating | no wake-ups from the application's own timers |
| Cold start to first frame | 300 ms or less |
| One keystroke in a 1 MiB document | 4 ms or less of UI-thread work |
| One frame while dragging a widget | 8 ms or less |
| Memory | no growth above 10% of the recorded baseline without an Issue |
| Executable size | as small as possible, by the owner's rules: reduce whenever the only cost is the time of the checks; removing unused code is always fine; a reduction that would cost function, speed or robustness goes to the owner first (unwinding stays, optimisation stays at the speed level, compression is ruled out). The release job's size is recorded in `xtask/release-size.txt`; `check release-binary` warns (never fails) when it grows by more than 64 KiB; growth is explained in the delivery that causes it and the record is then set on purpose from the number the release job reports |
| Waiting time of the checks | up to 15 minutes per delivery is good, 15 to 20 tolerable, above 20 a problem; never trade size for time; shorten the wait only where it costs no size; near 20 minutes, propose to the owner before implementing |

## Rules

- **Nothing blocking on the UI thread:** no file read or write, no flush, no process start, no waiting in `render`, event handlers or `cx.update`. Use the background executor and deliver results as events.
- **No polling.** Wait on an event, a channel or an awaited result. A timer exists only while something on screen needs it, and stops when it does not.
- **Render only what changed and what is visible.** Features are their own entities so a change repaints one of them; long lists are virtual; do not recompute layout or rebuild row lists on every frame.
- **Cost proportional to the edit, not to the document:** no whole-document pass, copy or re-lex per keystroke; batch multi-cursor edits; cap anything driven by user input (paste size, cursor count, results).
- **No per-frame allocation in hot paths:** static text lookup, reuse buffers, avoid cloning large state to read it.
- **Bounded growth:** every cache, registry, history and buffer has a limit and forgets.
- **Threads end:** every spawned thread or process has an owner, a stop signal and handles failure.

## Working on a hot path

1. Guard what can be counted with a view test that counts it (`docs/development/testing.md`, "Counted work"): a view at rest passes `assert_quiet`; rows built, renders, timers and shaped lines are exact numbers, with no margin and no clock.
2. Measure before and after: with `scripts/uitest.sh perf <scenario>` on the optimised test build when a budget's scenario covers the path ("Timed runs" in `docs/development/testing.md`), otherwise on a release build (`cargo build --locked --release -p geppio`) with a disposable profile. A number from a machine in use is a first look, not a measurement. The memory baseline (T5) is in `tests/perf/baselines.json`; it moves up only through an Issue.
3. State the numbers in the Issue.
4. Ask the `performance-reviewer` agent to check the diff.

A behaviour limit the user can hit (file size, tab count, entries) is a visible decision: propose the number in the Issue before changing it.
