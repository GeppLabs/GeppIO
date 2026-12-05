---
name: developing-plugins
description: Explains GeppIO's plugin model and how to work on the plugin API, the capability broker, grants, exposures between plugins, background plugins and the test plugins. Use when touching anything under the plugin crates, the plugin manifest, a host capability, the permissions or plugin manager screens, or a plugin test.
---

# Working on plugins

Read first: `docs/architecture/plugins.md`. It is the model; this skill is how to keep to it.

Until the plugin API Issue lands, no plugin code, manifest handling or plugin inventory exists in the tree: the Plugins panel (`src/geppio/src/plugins_panel.rs`) only says that plugins arrive in a future version. Build the API, the broker and the plugin manager new, from the model.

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
