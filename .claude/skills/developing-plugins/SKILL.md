---
name: developing-plugins
description: Explains GeppIO's plugin model and how to work on the plugin API, the capability broker, grants, exposures between plugins, background plugins and the test plugins. Use when touching anything under the plugin crates, the plugin manifest, a host capability, the permissions or plugin manager screens, or a plugin test.
---

# Working on plugins

Read first: `docs/architecture/plugins.md`. It is the model; this skill is how to keep to it.

The contract exists: `geppio-plugin-api` (identifiers, the manifest reader, the capability vocabulary with its tiers, reserved and never names, scopes and `within`, endpoints, budgets, the protocol frames and their `Channel`, the generated declaration file `sdk/geppio-plugin.d.ts`), read with the strict rules of `geppio-format`; its description is `docs/architecture/plugin-api.md`. The engine exists too: `geppio-plugin-engine` runs a plugin's JavaScript in the sandbox behind `PluginRuntime` (one instance per plugin, bytecode only the engine's compile step can create, memory and time decided by the host, the prelude installing the frozen `geppio` global); its guest module and precompiled artefact are rebuilt and re-pinned with `scripts/engine.sh` (see `docs/development/local.md`). A change to the guest or the prelude changes the artefact and its pin. Assume plugin code is hostile and the interpreter inside the sandbox may be compromised by it: every frame, status, pointer, length and text coming out of an instance is untrusted input. Nothing in the application starts a plugin yet: the Plugins panel (`src/geppio/src/plugins_panel.rs`) only says that plugins arrive in a future version. The broker is `geppio-plugin-host`: the grant store and its stored file, the activity log, the authority decision, the dispatch (the one door every plugin effect passes), calls between plugins with host-computed chains, events, immediate revocation, the lifecycle (activation on demand, idle suspension, Stop, Pause, Disable, suspension after three failures), the budgets and the runtime seam: `trait PluginRuntime` (start, deliver, stop), driven only by `PluginHost`, which owns the binding between an instance and its runtime handle; a runtime builds a turn only through the bounded `Frames`; a plugin's own data sits behind `DataStore`, injected through `Setup`. The in-memory runtime for tests is `testing::MemoryRuntime` (feature `test-support`). Build on it and on the contract's types; build the plugin manager new, from the model.

Rules the host crate already enforces, to keep: what is allowed is always manifest ∩ grant ∩ tier and advanced mode ∩ trust ∩ policy, and the decision returns the scope to apply (the narrower of the grant and the current declaration); an allowed decision can only come from the decision functions and cannot be copied; anything with an effect goes through `authorize`, which spends a once grant in the same step; a grant remembers the purpose and the protection the person saw, and waits for the person when either changed; a plugin cannot tell a missing, waiting or expired grant, or a provider that is not installed, from one another; grants and advanced mode never come back with a reinstall; every time comes from the injected clock; a frame's chain holds from its delivery until the next delivery to that instance, whether or not the plugin has already replied; only a breach (memory, time, trap), a bad frame or a failed start counts as a failure, a refused request never does; log lines never end an instance; uninstalling takes the person's choice about the plugin's data and keeps it by default.

Rules the contract already enforces, to keep when extending it: every vocabulary item carries the API minor that introduced it; a name on the never-list is never anything else; the distribution level is never a manifest field (the assembly decides it); a plugin's text reaches a person only through `PluginText::escaped()` or as an isolated, clipped run of its own, never concatenated into host text; a value is sized as the host writes it; a guest frame with an identity field ends the instance; nothing untrusted goes through the JSON library's own value type (`Plain` and the checked documents of `geppio-format` instead); the project rule: a plugin is never on the path of a keystroke, a frame or scrolling.

## Invariants (never trade these away)

1. A plugin starts with computation and its own storage, nothing else.
2. **One door:** every effect goes through `Broker::dispatch`. No host service is reachable from a runtime any other way.
3. Caller identity is the instance the broker created. Identity in a payload is ignored.
4. An edge between plugins needs: declared by the provider, declared by the consumer, granted by the user for that directed pair.
5. Grants are checked at every dispatch; revocation ends calls in flight with `Revoked`.
6. Nothing a plugin does can change its own grants or modes, synthesize input or draw over host chrome.
7. The Never tier stays never: no generic process or shell, no raw file or socket access, no clipboard read, no native code, no other plugin's data.

## Stability

The plugin API and the manifest are a public contract from the first published beta: authors must not have to rewrite a plugin because the host updated. Add, do not change; a breaking change needs a new API version, a migration path and the owner's decision.

## Adding a capability

1. Name, tier, scope, purpose text, what data it exposes, lifetime, budget, revocation behaviour: write them in the Issue.
2. Add it to the capability vocabulary in the plugin API crate.
3. Implement the host service behind the broker; file access goes through the path authority with the deny-set.
4. Tests: undeclared, declared but not granted, granted, revoked in flight, over budget, wrong tier or mode.
5. Update `docs/architecture/plugins.md`.

## Test plugins

Tiny, headless, used only by tests: a manifest and a few dozen lines. Each proves one property (activation and background, a granted exposure, a refusal, a budget). No product plugins and no plugin features for users in the foundation.

## Before finishing

Ask the `plugin-reviewer` agent to check the diff against the invariants, and `security-reviewer` for any new host capability.
