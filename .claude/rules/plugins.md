---
paths:
  - "src/geppio-plugin*/**"
  - "src/geppio/src/plugins_panel.rs"
  - "tests/plugins/**"
---

# Plugin code

- Every effect a plugin can cause goes through the capability broker. No other path to a host service.
- Caller identity comes from the broker, never from a message.
- Frames move between a runtime and the broker only through `PluginHost`; a runtime never reaches a grant, a service or another instance.
- The host crate reads no clock and no environment (time comes from the injected `Clock`), and only its `grants_file` and `data_file` modules name the disk; `xtask check policy` enforces it.
- Plugin code runs only in `PluginHost::pump`, which is bounded; nothing else may start or deliver to a runtime. Scheduling counts on the monotonic clock, never on the time of day.
- A technical choice about plugins or security is recorded in its Issue as taken by recommendation; anything a person sees or feels goes to the owner first.
- The plugin API and manifest are a stable public contract: add, do not change.
- Test plugins are tiny and headless; no product plugins here.
- See the `developing-plugins` skill, `docs/architecture/plugins.md` and the `plugin-reviewer` agent.
