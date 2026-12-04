---
name: maintaining-agent-guidance
description: Keeps the repository's agent guidance true - AGENTS.md, the skills, the reviewer agents, the path rules and the hooks under .claude/. Use after any change to the crate structure, the checks, the test harness, the CI, the text system, the data folder or formats, the plugin model, or the delivery rules, and when a skill or rule turns out to be wrong or missing.
---

# Maintaining the agent guidance

The guidance is part of the product's quality: an agent that follows it must end up doing the right thing. Wrong guidance is a bug; fix it in the same change that made it wrong.

## What exists

| Piece | Where | Holds |
| --- | --- | --- |
| Project rules | `AGENTS.md` (loaded through `CLAUDE.md`) | the few rules that apply to every task |
| Path rules | `.claude/rules/*.md` | short rules loaded when a matching file is touched |
| Skills | `.claude/skills/<name>/SKILL.md` | how to do one kind of task |
| Reviewers | `.claude/agents/*.md` | read-only second opinions |
| Hooks | `.claude/settings.json`, `.claude/hooks/` | cheap automatic guards |
| Catalogue | `docs/development/agents.md` | one line per skill, agent, rule and hook |

## When the repository changes

| Change | Update |
| --- | --- |
| A crate is added, split, renamed or moved | `docs/architecture/crates.md`, README table, `structuring-crates`, path rules' `paths`, the platform path in `source-guard.ps1` |
| A check or command changes | `verifying-changes`, `docs/development/testing.md`, README |
| The interface test kit or baselines change | `testing-ui`, `visual-reviewer`, `test-reviewer` |
| The text system or the glossary changes | `writing-text`, `text-reviewer`, `docs/development/text.md` |
| The data folder or a format changes | `storing-data`, `docs/architecture/data.md` |
| The plugin model or API changes | `developing-plugins`, `plugin-reviewer`, `docs/architecture/plugins.md` |
| Git authority, versioning or the remote changes | `AGENTS.md`, `delivering-changes`, `docs/development/github.md`, the Git rules in `.claude/settings.json` |

## Writing guidance

- **Point, do not copy.** A skill says when and how, and links to the document that holds the facts. A fact lives in one place.
- **Descriptions decide triggering.** Third person, what it does and when to use it, with the words a task would use. Under 1,024 characters.
- **Short.** A skill stays under 100 lines; a path rule under 15; `AGENTS.md` under 200.
- **True now.** Describe the repository as it is; when something is planned, say so in one sentence.
- **Reviewers are read-only:** `tools: Read, Grep, Glob`. They report; the executor fixes.
- **Hooks are cheap and never run a build:** they read input, check a process list or a file, and answer. One cargo command at a time is a machine limit they protect, not something they may break.
- Follow the `writing-in-project-voice` skill.

After editing, re-read the changed description as if choosing a skill for a task: does it trigger for the right tasks and only those?
