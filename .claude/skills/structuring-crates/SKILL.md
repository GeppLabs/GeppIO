---
name: structuring-crates
description: Decides where new or moved code belongs in the GeppIO workspace and checks crate directions and module shape. Use when adding a module, type or crate, moving code between crates, splitting a large file, extracting something into a geppui library, or when a dependency edge or an `impl` block feels misplaced.
---

# Structuring crates and modules

Read first: `docs/architecture/crates.md` (current crates, rules, planned structure) and `docs/development/modules.md` (size and shape rules).

## Decide where code goes

1. **Is it reusable without GeppIO?** It belongs in a `geppui-*` library, in GeppUI (`../GeppUI`, delivered there first, then recorded here): no product names, no fixed user-facing text (take a labels struct from the caller), no product colours, no `unsafe`.
2. **Does it call the operating system through FFI?** Only the platform crate, `geppio-platform`, may contain `unsafe` or FFI. Expose a safe, typed function there and call that. **Does it touch a file or a folder?** File names, paths, size limits, the data folder and atomic writes belong to `geppio-fs`; use its types instead of joining paths or calling `std::fs` in a feature. Its granted folder (`Root`) and deny set are not adopted yet: read their module documentation first.
3. **Is it a rule or a calculation?** It belongs in the model: no UI framework, no I/O, no clock, no randomness. Pass file systems, clocks and id sources in.
4. **Is it a screen or an interaction?** It belongs in a feature UI. Features reach each other through events and the shared services, never through each other's fields or methods. What several of them share, and the thread plugins run on, is in `geppio-app-core`.
5. **Not built yet?** Use the "Planned structure" table: put the code where it will live, creating the crate when the first module moves in.

## Shape

- One responsibility per module. 500 lines of code is the target and 800 the limit: a file between the two is listed in its delivery with its one responsibility, a file is never split only to pass the count (a split gives two modules with responsibilities of their own), and larger existing files may only shrink. What counts and what does not: `docs/development/modules.md`.
- A function has at most 100 lines.
- A type's `impl` blocks stay in the module directory that defines the type.
- An entity is a folder: `mod.rs` (type, public API, docs), `state.rs`, `actions.rs`, `render.rs`, `tests.rs`.
- Errors are typed enums; no `String` errors across a crate boundary.

## Adding a crate or a dependency edge

- Add the member to the root `Cargo.toml`; take dependencies only from `[workspace.dependencies]`; inherit `[lints] workspace = true`.
- A new edge must follow: libraries ← platform ← model ← application. If it does not, the design is wrong; do not add the edge.
- A new external dependency is a separate decision: use the `adopting-dependencies` skill.
- Update `docs/architecture/crates.md` and the README table in the same change, then the `maintaining-agent-guidance` skill.

## Before finishing

Ask the `architecture-reviewer` agent to check the diff when a crate boundary, a public library API or a module split changed.
