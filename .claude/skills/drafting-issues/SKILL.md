---
name: drafting-issues
description: Explains how GeppIO Issues are written, both as local drafts and on GitHub. Use when planning work that needs a new Issue, splitting an epic, turning a backlog idea into scoped work, or updating an Issue with decisions and evidence.
---

# Drafting Issues

Issues own scope, decisions, checks and manual acceptance. No tracked change starts without one.

## Where

- Until the repository has its GitHub home, Issues are Markdown drafts in `.local/issues-draft/` (ignored by Git), one file per Issue, listed in `index.md` with stable draft ids (`B-07`, `R-03`, `E-PLUGINS`). Commit subjects and reports cite the draft id.
- When the GitHub repository exists, drafts are created in the order of the index and cross-references are rewritten to the real numbers.

## Shape

Use the fields of `.github/ISSUE_TEMPLATE/*.yml`, in this order:

1. **Goal / observed problem** - one paragraph; for a bug, reproduction and expected versus actual.
2. **Target Version** - assigned when work starts.
3. **Repository basis** - branch and commit observed.
4. **In scope / non-goals** - both, explicitly.
5. **Decisions** - what is already decided and binds the work, restated in a sentence each.
6. **Acceptance** - a checklist of **observable outcomes**, not files to create.
7. **Validation and remaining owner smoke** - which checks, in which environment, and what only the owner can observe.
8. **Authorized actions and sensitive boundaries** - what may be done, any Git opt-out, any security boundary touched.
9. **Related** - epic and dependencies.

Title prefixes and labels: `[Epic]` `type:epic`, `[Feature]` `type:feature`, `[Task]` `type:task`, `[Refactor]` `type:refactor`, `[Bug]` `type:bug`, `[Investigation]` `type:investigation`. Add the `area:` labels that say what the Issue is about (zero or more; `area:accessibility` on anything about the keyboard, focus, screen readers or contrast), a `status:` label while it waits for something, and `attention:critical` as below. The prefixes and their rules are in `docs/development/github.md` (Labels); the labels themselves in `.github/labels.json`.

## Rules

- **Critical Issues.** An Issue that needs meticulous work because a mistake costs security or performance (a trust boundary, a parser of untrusted input, stored formats, plugin code, process or file authority, a render or editing hot path) is marked: in a draft, a header line `Critical: yes (security|performance) - <reason>`; on GitHub, the label `attention:critical` and the reason in the first lines of the body. Whoever picks it up tells the owner before starting and again when it is delivered. Every other draft says `Critical: no`.
- One Issue, one outcome. If acceptance needs "and" between unrelated things, split it.
- State which items need the owner: anything visible (text, appearance, behaviour), any stored-format change, any new dependency. Everything else is a technical choice: decide, and record the reason.
- Record delivery evidence in the Issue: commit, commands, results split into passed, failed, blocked and not executed.
- Follow the `writing-in-project-voice` skill: English, GeppIO's own terms, no other products.
- Backlog epics list ideas; each idea becomes its own Issue before work starts.
