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
- The host crate reads no clock and no environment (time is a parameter), and only its `grants_file` module names the disk; `xtask check policy` enforces it.
- A technical choice about plugins or security is recorded in its Issue as taken by recommendation; anything a person sees or feels goes to the owner first.
- The plugin API and manifest are a stable public contract: add, do not change.
- Test plugins are tiny and headless; no product plugins here.
- See the `developing-plugins` skill, `docs/architecture/plugins.md` and the `plugin-reviewer` agent.
