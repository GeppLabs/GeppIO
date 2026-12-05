---
paths:
  - "src/geppio-core/**"
  - "src/geppui-board/**"
  - "src/geppui-text/**"
---

# Model code

- Pure and deterministic: no UI framework, no I/O, no clock, no randomness (file systems, clocks and id sources are passed in); testable without a window. From `geppio-fs` the model names only `limits` and `ProfileFile` (constants and names, checked by `xtask check policy`).
- Returns typed errors, a `Msg` or a `Text` (a message with arguments, `geppio-i18n`); it does not format sentences or know the language. It compares and sorts data, never display text.
- Parses untrusted input with size, depth and count limits before any effect; stored files go through `stored::read` and typed records ([data](../../docs/architecture/data.md)).
- Numbers entering the model are finite (checked where they enter); compare with `f64::total_cmp`, take extremes with `f64::max`/`min`, and order user-visible names with `crate::order`.
- A changed golden file (`tests/golden/`) is a behaviour change: rewrite it with `cargo run --locked -p xtask -- bless`, never by hand, and explain the diff in the Issue.
- See the `structuring-crates`, `storing-data` and `verifying-changes` skills.
