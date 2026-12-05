---
paths:
  - "src/geppio-core/**"
  - "src/geppui-board/**"
  - "src/geppui-text/**"
---

# Model code

- Pure: no UI framework, no I/O, no clock, no randomness. File systems, clocks and id sources are passed in.
- Deterministic and testable without a window.
- Returns typed errors, a `Msg` or a `Text` (a message with arguments, `geppio-i18n`); it does not format sentences or know the language. It compares and sorts data, never display text.
- Parses untrusted input with size, depth and count limits before any effect.
- A changed golden file (`tests/golden/`) is a behaviour change: rewrite it with `cargo run --locked -p xtask -- bless`, never by hand, and explain the diff in the Issue.
- See the `structuring-crates`, `storing-data` and `verifying-changes` skills.
