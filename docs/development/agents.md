# Agent guidance

The rules every task follows are in `AGENTS.md`. The pieces below load when they are needed. Keep them true: the `maintaining-agent-guidance` skill says what to update when the repository changes.

GeppUI's component libraries live in their own repository, checked out beside this one as `../GeppUI`, with guidance of its own (its `AGENTS.md`); work on them happens there and is delivered there first ([Git](github.md#geppui)). This repository's guidance covers GeppIO and the recorded GeppUI commit.

## Skills (`.claude/skills/`)

| Skill | Use it to |
| --- | --- |
| `structuring-crates` | Decide where code belongs, keep crate directions and module shape |
| `verifying-changes` | Choose and run the checks for a change and report them honestly |
| `testing-ui` | Test screens by element id, record semantic baselines and compare captures |
| `building-ui` | Build screens with GeppUI components, focus and accessibility |
| `writing-text` | Add or change user-facing text in both languages with the glossary |
| `storing-data` | Change anything that is persisted: folder, formats, versions, safe writes |
| `reviewing-security` | Work at a security boundary and prepare its threat review |
| `developing-plugins` | Work on the plugin API, the capability broker, grants and test plugins |
| `delivering-changes` | Version, CHANGELOG, Issue evidence, commit and the owner report |
| `adopting-dependencies` | Propose, add or upgrade an external crate, tool or CI action |
| `writing-in-project-voice` | Write comments, docs, Issues and commit messages in the project's own terms |
| `drafting-issues` | Write Issues with scope, decisions and observable acceptance |
| `guarding-performance` | Keep the UI thread free, rendering cheap and idle quiet |
| `running-app` | Launch the application safely with a disposable profile |
| `maintaining-agent-guidance` | Keep rules, skills, reviewers and hooks true when the repository changes |

## Reviewers (`.claude/agents/`)

All are read-only: they report, the executor fixes.

| Agent | Reviews |
| --- | --- |
| `security-reviewer` | Changes at a security boundary |
| `architecture-reviewer` | Crate directions, placement, module shape, library APIs |
| `visual-reviewer` | Candidate captures against a baseline commit's captures |
| `text-reviewer` | User-facing text in both languages and the written voice |
| `test-reviewer` | Whether tests prove the acceptance, by id and deterministically |
| `plugin-reviewer` | Plugin work against the security model and the stability contract |
| `performance-reviewer` | UI-thread work, per-frame cost, idle activity, growth |
| `delivery-reviewer` | The staged change right before a commit |

## Path rules (`.claude/rules/`)

Short reminders that load when a matching file is touched: `libraries`, `platform`, `files`, `model`, `interface`, `text`, `plugins`, `writing`, `manifests`.

## Hooks (`.claude/settings.json`, `.claude/hooks/`)

| Hook | When | Does |
| --- | --- | --- |
| `cargo-guard.ps1` | before a shell command | Refuses a cargo command while another cargo, compiler or application process runs (one cargo at a time; no build while the application runs). Runs nothing itself. |
| `source-guard.ps1` | after a file edit | Adds a reminder when the edited file has `unsafe` or FFI outside `geppio-platform`, an absolute machine path, or grew past the size limit or while above the target of 500 lines of code. Never blocks, never builds. |

The settings allow only the plain `git push origin main`, ask before any other push, allow publishing a delivered version's pre-release through `scripts/release.sh` and reading releases, ask before any other release is created, and refuse forced or deleting pushes and pushes to another ref (any `git push` with a colon in its arguments), adding or changing a remote, rewriting history, closing or deleting Issues, editing or deleting releases or attaching files to them, repository settings, and reading secrets or Git internals.
