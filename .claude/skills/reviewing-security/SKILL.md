---
name: reviewing-security
description: Guides security-sensitive work in GeppIO - file-system authority, the platform crate and unsafe code, process execution, the data folder guard, secrets, test hooks and plugin boundaries. Use when a change touches any of those, adds native authority or a new input, or needs a threat review before implementation.
---

# Working at a security boundary

Read first: `docs/architecture/security.md` (the boundaries and where they live). For plugins also `docs/architecture/plugins.md`.

## Before writing code

Answer in the Issue:

1. **Who calls it** and how is that identity established (never from the payload)?
2. **What can it reach** (files, processes, network, other components) and what scope limits it?
3. **For how long:** grant lifetime, revocation, what happens to work in flight?
4. **What is untrusted input** and where is it bounded and validated before any effect?
5. **What must never happen** (the negative tests)?

Expanding native or plugin authority, accounts, telemetry, persistent services or external integrations needs its own scope and the owner's approval.

## Rules

- `unsafe` and FFI only in the platform crate, `geppio-platform`, behind safe, typed functions (the recorded exception: the plugin engine's guest module, WebAssembly only, inside the sandbox). A precompiled engine artefact is native code once loaded: it is loaded only through the platform crate's hash-pinned call, and a change to it is reproduced from source by the checks. Each block says why it is sound. No raw handles or unchecked strings in a safe signature.
- Views hold node ids, not paths. File operations revalidate folder identity, refuse links, junctions and cloud placeholders, and never follow a path a caller composed.
- Reject before effect. When a write may already have happened, reconcile and keep the user's data.
- Only fixed, validated process executions. Never build a command line from untrusted text.
- Secrets never enter the workspace, logs, traces, Issues or commit messages. Never read `.local/private/`.
- Test hooks (`GEPPIO_TEST_*`) work only with a validated disposable profile (`src/geppio/src/options.rs`), in the released program too: there they choose how it looks and starts, a disposable project, a scripted motion, a trace or a crash, and never reach the owner's data or give it a plugin. The automation channel, the sample widgets and the test plugins (`GEPPIO_TEST_PLUGINS`, the one way that a plugin gets a permission without a person) exist only in the test builds.
- Discovery never executes project or plugin code.

## Verify

- Negative tests for every "must never happen", using disposable roots.
- Links and junctions, stale identities, concurrent change, oversized and malformed input.
- For dependencies, see the `adopting-dependencies` skill.
- Ask the `security-reviewer` agent for an independent review of the diff. Record its findings and what you did about each in the Issue.
