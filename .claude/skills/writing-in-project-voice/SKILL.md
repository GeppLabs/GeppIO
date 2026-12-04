---
name: writing-in-project-voice
description: Sets the voice for everything written in the GeppIO repository - comments, docs, README, CHANGELOG, Issues, commit messages and test names. Use when writing or editing any of those, when tempted to explain something by comparison with another product, or when describing where an idea or a piece of code came from.
---

# Writing in the project's voice

GeppIO describes itself in its own terms.

## Rules

- **English** for code, identifiers, comments, tests, docs, Issues and commit messages. User-facing text is the `writing-text` skill's job. Reports to the owner are pt-BR.
- **Never name, compare with or credit another product** - no other editor, development environment, shell, terminal, browser, interface toolkit, plugin platform or assistant - in any tracked file, Issue, commit message or test name. Not "like X", not "as X does", not "inspired by X", not "compatible with X's behaviour".
- **No history of where code came from.** Describe what the code does and why, for a reader who knows only this repository. No mentions of earlier implementations, earlier repositories or earlier numbering.
- **Dependencies are named only where technically or legally required:** manifests, lockfiles, licence notices and the dependency policy. Elsewhere say what it is ("the UI framework", "the terminal emulator crate").
- **Open standards may be named** when they define the behaviour: JSON, UTF-8, UTF-16, SemVer, SHA-256, operating-system API names, Git.
- **Never copy external code or text.**
- Research and comparisons are welcome, but they live in ignored `.local/` notes and in reports to the owner, never in the repository.

## Style

- Comments say what and why, briefly. No narration of the edit you just made, no TODO without an Issue.
- Docs are short and point to code; they describe what is true now. Plans live in Issues, except the "Planned structure" table.
- Commit subject: `[version] Imperative summary`. Body only when the reason is not obvious.
- CHANGELOG entries describe the effect for a user or a plugin author.
- No absolute machine paths in tracked files.

## Check yourself

Before finishing, reread what you wrote and ask: would a reader learn the name of any other product, or that this code ever had a different origin? If yes, rewrite it.
