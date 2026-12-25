---
name: adopting-dependencies
description: Describes how GeppIO adds, upgrades or widens the use of an external crate, tool or CI action. Use before editing any Cargo.toml dependency, enabling a new feature of an existing dependency, upgrading the UI framework pin, adding a build or test tool, or when a task seems to need a new library.
---

# Adopting or changing a dependency

Every new external library, tool or CI action, and every wider use of an existing one, needs the owner's individual approval **before** it enters a manifest. Proposing is free; adding is not.

## First ask

Can a small project-owned component do it? Prefer that. Never copy or adapt external source code.

## The proposal (in the Issue)

| Item | What to state |
| --- | --- |
| Need | What it is for and what breaks without it |
| Alternatives | Including "write it ourselves", with the cost of each |
| Provenance | Who maintains it, release cadence, security process, recent advisories |
| Licence | SPDX expression; must fit the allowlist in `deny.toml` |
| Cost | New packages in the lockfile (list them), build time, binary size, platforms |
| Scope | Exactly which features are enabled and which crate may use it |
| Exit | How to remove it later |

Measure outside the repository or in ignored `.local/`; do not touch a tracked manifest to try something.

## After approval

- Add it to `[workspace.dependencies]` with an exact version (`=x.y.z`) and the minimal feature set; members reference it with `workspace = true`.
- No `[patch]`, no git source, no `package = "..."` (a dependency has its own name), no `.cargo` configuration.
- Run `cargo deny --locked check -W unmaintained` in the folder of each lockfile that changed (the root and `src/geppio-plugin-engine/module`; GeppUI's lockfiles are checked in GeppUI).
- The UI framework is one unit pinned at a published release (`=x.y.z`) from the registry, never its main branch and never a fork; it moves only from one release to another, in its own Issue, in GeppUI and here together (both pin the same release; `check geppui` refuses a difference), with GeppUI's example program and the interface tests re-run.
- Name the dependency only where it is technically or legally required (manifests, lockfiles, licence notices, dependency policy). Add its notice under `docs/legal/` when it ships in the application.
