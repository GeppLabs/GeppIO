---
name: developing-plugins
description: Explains GeppIO's plugin model and how to work on the plugin API, the capability broker, grants, exposures between plugins, background plugins and the test plugins. Use when touching anything under the plugin crates, the plugin manifest, a host capability, the permissions or plugin manager screens, or a plugin test.
---

# Working on plugins

Read first: `docs/architecture/plugins.md`. It is the model; this skill is how to keep to it.

The contract exists: `geppio-plugin-api` (identifiers, the manifest reader, what a plugin adds to the interface (`contribute`: widgets, panels, a status item, listed without running its code) with its text tables (`table`), icons and bindings, the tree of nodes an area of it shows (`view`: the vocabulary in `view::kind`, a strict reader, an immutable `Tree`), the capability vocabulary with its tiers, reserved and never names, scopes and `within`, endpoints, budgets, the protocol frames and their `Channel`, the interface's requests and events (`protocol::ui`), the generated declaration file `sdk/geppio-plugin.d.ts`), read with the strict rules of `geppio-format`; its description is `docs/architecture/plugin-api.md`. The engine exists too: `geppio-plugin-engine` runs a plugin's JavaScript in the sandbox behind `PluginRuntime` (one instance per plugin, bytecode only the engine's compile step can create, memory and time decided by the host, the prelude installing the frozen `geppio` global and holding requests back at a pace, each with the thing it was made for, and the answer to a call behind what was asked for it); its guest module and precompiled artefact are rebuilt and re-pinned with `scripts/engine.sh` (see `docs/development/local.md`). A change to the guest or the prelude changes the artefact and its pin. Assume plugin code is hostile and the interpreter inside the sandbox may be compromised by it: every frame, status, pointer, length and text coming out of an instance is untrusted input. Nothing in the application starts a plugin yet: the Plugins panel (`src/geppio/src/plugins_panel.rs`) only says that plugins arrive in a future version. The broker is `geppio-plugin-host`: the grant store and its stored file, the activity log, the authority decision, the dispatch (the one door every plugin effect passes), calls between plugins with host-computed chains, events, immediate revocation, the lifecycle (activation on demand, idle suspension, Stop, Pause, Disable, suspension after three failures), the budgets and the runtime seam: `trait PluginRuntime` (start, deliver, stop), driven only by `PluginHost`, which owns the binding between an instance and its runtime handle; a runtime builds a turn only through the bounded `Frames`; a plugin's own data sits behind `DataStore`, injected through `Setup`: `DataFiles` (`data_file/`) keeps it on disk, one file per installation in the data folder's `plugin-data` folder, named only from the installation's identity, read once per run with the strict reader, handed to the background writer at most once per interval (and always when the host is dropped), never written over when it could not be read, and deleted only by an uninstall that asks for it. The in-memory runtime for tests is `testing::MemoryRuntime` (feature `test-support`). Build on it and on the contract's types; build the plugin manager new, from the model. The broker holds no surface yet: the authority of a request of the interface is decided and recorded like any other's, and the answer is then `unavailable`. It sends no event of the source `ui` to an instance until the prelude knows that source, since the prelude takes a source it does not know for an endpoint's.

Rules the host crate already enforces, to keep: what is allowed is always manifest ∩ grant ∩ tier and advanced mode ∩ trust ∩ policy, and the decision returns the scope to apply (the narrower of the grant and the current declaration); an allowed decision can only come from the decision functions and cannot be copied; anything with an effect goes through `authorize`, which spends a once grant in the same step; a grant remembers the purpose and the protection the person saw, and waits for the person when either changed; a plugin cannot tell a missing, waiting or expired grant, or a provider that is not installed, from one another; grants and advanced mode never come back with a reinstall; every time comes from the injected clocks; a frame's chain holds from its delivery until the next delivery to that instance, whether or not the plugin has already replied, and a request is judged by the delivery it comes in, which for one that waited inside the plugin is a later one than it was made in; only a breach (memory, time, trap), a bad frame, a failed start, a flooded turn or a request that leaves more answers waiting than may (`EndCause::Owed`) counts as a failure, a refused request does not; log lines never end an instance; uninstalling takes the person's choice about the plugin's data and keeps it by default.

Rules the contract already enforces, to keep when extending it: every vocabulary item, each word of a closed set included, carries the API minor that introduced it (`since`), and one that was reserved before that minor stays `Reserved` below it (`ONCE_RESERVED`, `Capability::once_reserved`, a word that stays in its reserved list), so a name once reserved gets one answer from every host; a contribution needs the declaration of its kind's capability, and no method of it gives a text's key (`Manifest::shown` gives its texts, under the display rules), while a text of the plugin's own area follows `text::check_surface`; a tree is read whole or refused at its first problem, named by its place and never quoted, and the depth and the count are checked on the way down; a text of a tree is one of the plugin's tables, a value it sets or data, never a bare string; every control has a key and a name; an event names a node by its keys alone, a row always as `row`, and `UiHappened::fits` says whether the latest tree still has use for it, given what the node was when the person acted (`seen_in`); a name on the never-list is never anything else; the distribution level is never a manifest field (the assembly decides it); a plugin's text reaches a person only through `PluginText::escaped()` or as an isolated, clipped run of its own, never concatenated into host text; a value is sized as the host writes it; a guest frame with an identity field ends the instance; nothing untrusted goes through the JSON library's own value type (`Plain` and the checked documents of `geppio-format` instead); the project rule: a plugin is never on the path of a keystroke, a frame or scrolling.

Rules the contract only states, for the host code that will show and draw contributions: the grant of a contribution's kind authorizes every draw, never `ui.surface` alone; its texts reach GeppIO's own screens only through `Manifest::shown`, beside the plugin's name; what is drawn or announced of a text in a tree is what `drawable` or `filled` gives; which node of two trees is the same one and when a control's value is applied are in `docs/architecture/plugin-api.md`, "Trees"; when a focus or a `ui.show` is accepted, what a run is told first and what becomes of an event that waited are there too, "The interface's messages".

## Invariants (never trade these away)

1. A plugin starts with computation and its own storage, nothing else.
2. **One door:** every effect goes through `Broker::dispatch`. No host service is reachable from a runtime any other way.
3. Caller identity is the instance the broker created. Identity in a payload is ignored.
4. An edge between plugins needs: declared by the provider, declared by the consumer, granted by the user for that directed pair.
5. Grants are checked at every dispatch; revocation ends calls in flight with `Revoked`.
6. Nothing a plugin does can change its own grants or modes, synthesize input or draw over host chrome.
7. The Never tier stays never: no generic process or shell, no raw file or socket access, no clipboard read, no native code, no other plugin's data.

## Stability

The plugin API and the manifest become a public contract from the first release the owner marks as stable (until then, through the whole beta, they may still change without migration); from then on authors must not have to rewrite a plugin because the host updated. Add, do not change; a breaking change needs a new API version, a migration path and the owner's decision.

## Adding a capability

1. Name, tier, scope, purpose text, what data it exposes, lifetime, budget, revocation behaviour: write them in the Issue.
2. Add it to the capability vocabulary in the plugin API crate: out of `RESERVED`, with its `since` and `once_reserved`.
3. Implement the host service behind the broker; file access goes through the path authority with the deny-set.
4. Tests: undeclared, declared but not granted, granted, revoked in flight, over budget, wrong tier or mode.
5. Update `docs/architecture/plugin-api.md` (the table of capabilities) and `docs/architecture/plugins.md`.

## Adding a node kind or a field

1. Its row of `view::kind`, under the minor that brings it: the declaration file and most of the tests go by that table. A kind once reserved stays in `RESERVED_KINDS`, and a field or a spelling of a text once reserved is read only from its own level on, so a tree of an earlier minor still gets `Reserved`.
2. Its typed form in `view::node`, its reading in `view::read` and its writing in `view::write`, which leaves out what holds its default.
3. A case in `tests/cases/views.json`, its answer at its own minor in the recorded vocabulary (the answers recorded at 1.1 never change), and its row in `docs/architecture/plugin-api.md`, "Trees". The deepest tree still fits a frame (`the_deepest_tree_fits_a_frame`).

## Adding a method or an event of the interface

1. Out of `RESERVED_METHODS` or `RESERVED_EVENTS` and into its row of `METHODS` or `UI_EVENTS`, with its `since`: the declaration file and most of the tests go by those tables, and the broker is to go by the events' once it sends one.
2. An event's variant, reading and writing are in `protocol::ui`. A method's variant and reading are in `protocol::method`, which calls the readers of `protocol::ui`, and its writing is in `protocol::encode`. The samples of the tests do not compile without it, nor, for a method, the `match` of the broker's dispatch.
3. Cases in `tests/cases/frames.json` and `vocabulary.json`, and its row in `docs/architecture/plugin-api.md`: a method's in "Protocol", an event's in "The interface's messages".

## Test plugins

Tiny, headless, used only by tests: a manifest and a few dozen lines of plain JavaScript. Each proves one property (activation and background, a granted exposure, a refusal, a budget). No product plugins and no plugin features for users in the foundation.

They live in `src/geppio-plugin-engine/tests/plugins/<name>/` (`geppio-plugin.json` and `main.js`) and their proofs in `src/geppio-plugin-engine/tests/host/`, which drive `PluginHost` with the real engine on the thread `host_thread()` builds. A proof asserts what the broker did (the activity log, the frames, the instance's end), not what the plugin says about itself. Host-level tests without the engine use `testing::MemoryRuntime` with `ManualClock` (time moves only when the test moves it) and `Counted` (counts starts and deliveries, so a test can prove plugin code ran only in a pump).

## Time and the pump

- The host reads time only through the injected `Clock` (monotonic, time of day, the thread's processor time); the engine's `SystemClock` is the real one. Everything scheduled (rates, deadlines, timers, idle time, the time share, retries) counts on the monotonic clock; the time of day serves only grant expiry, the times shown to a person and the plugin's own time of day.
- Plugin code runs only in `PluginHost::pump(budget_ms)`. The tick, start-up and every change through `control()` only decide and queue. A pump is bounded (its deadline, `PUMP_TURNS` per plugin, `PER_ROUND` in a row) and returns `Pumped::More` only when it was cut and work is really left; the caller schedules the next pump as a new message on its thread and never loops on one (`pump(0)` runs nothing). Never add a call that runs a plugin from another path.
- The host measures each start and turn itself and the broker charges the larger of that and the runtime's report, in microseconds with no rounding per turn, to the installation's time share, which a restart does not reset. A time breach is a failure only when the thread really computed for it (`broker/turns.rs`); otherwise the instance ends as slowness, which is not a failure. A throttle is never a failure either: the start deadline counts only time in which the host owed the instance nothing.
- In the engine's tests the default clock reports the thread as computing, so a hog's breach is the plugin's on any machine; one dedicated test reads the real processor time and accepts either outcome of the rule.
- One engine per process, on one dedicated thread; the application talks to that thread by messages and never waits on it from the interface's thread.

## Before finishing

Ask the `plugin-reviewer` agent to check the diff against the invariants, and `security-reviewer` for any new host capability.
