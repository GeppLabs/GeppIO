---
paths:
  - "src/geppio-core/**"
  - "src/geppio-format/**"
  - "src/geppio-plugin-api/**"
  - "src/geppui-board/**"
  - "src/geppui-text/**"
---

# Model code

- Pure and deterministic: no UI framework, no I/O, no clock, no randomness (file systems, clocks and id sources are passed in); testable without a window. From `geppio-fs` the model names only its pure rules: `limits`, `ProfileFile`, the name rules (`name`, `FileName`, `ListedName`), `RelPath` and `path::native`; never a disk, the data folder, a granted folder or the writer (`xtask check policy` enforces the list). A name the application creates or renames follows `name::created`; a name that already exists follows `name::shown`; a name a stored format records follows `name::recorded`.
- Returns typed errors, a `Msg` or a `Text` (a message with arguments, `geppio-i18n`); it does not format sentences or know the language. It compares and sorts data, never display text.
- Parses untrusted input with size, depth and count limits before any effect; stored files go through the strict reader (`geppio-format`, re-exported as `stored`): one pass checks size, unique keys, depth and the envelope and builds the value, then the typed record is read from it. A record type never holds the JSON library's own value types (`Value`, `Map`, `Number`, a raw value): they would let the library parse text again on its own terms. Typed records ([data](../../docs/architecture/data.md)).
- Numbers entering the model are finite (checked where they enter); compare with `f64::total_cmp`, take extremes with `f64::max`/`min`, and order user-visible names with `crate::order`.
- A changed golden file (`tests/golden/`) is a behaviour change: rewrite it with `cargo run --locked -p xtask -- bless`, never by hand, and explain the diff in the Issue.
- See the `structuring-crates`, `storing-data` and `verifying-changes` skills.
