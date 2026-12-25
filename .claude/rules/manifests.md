---
paths:
  - "**/Cargo.toml"
  - "Cargo.lock"
  - "deny.toml"
  - "rust-toolchain.toml"
  - ".github/workflows/**"
---

# Manifests, toolchain and CI

- A new dependency, feature, tool or CI action needs the owner's approval first: use the `adopting-dependencies` skill.
- `rust-toolchain.toml` and `rust-version` (both workspaces) name the newest stable Rust, and GeppUI names the same; taking a new version builds the plugin engine's module again (`scripts/engine.sh write`) and is a delivery of its own.
- Members take dependencies from `[workspace.dependencies]`; registry versions are exact; no `[patch]`; no git source.
- The workspace version lives in the root `Cargo.toml` and matches the top of `CHANGELOG.md`.
- Keys are plain; a string stays on one line, with no escape but `\"` and `\\`; every crate is of edition 2024 (`xtask check policy`).
- After a manifest change run `cargo deny --locked check -W unmaintained` in the folder of each lockfile that changed.
