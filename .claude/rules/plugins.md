---
paths:
  - "src/geppio-plugin*/**"
  - "src/geppio-core/src/plugins.rs"
  - "src/geppio/src/plugins_*.rs"
  - "tests/plugins/**"
---

# Plugin code

- Every effect a plugin can cause goes through the capability broker. No other path to a host service.
- Caller identity comes from the broker, never from a message.
- The plugin API and manifest are a stable public contract: add, do not change.
- Test plugins are tiny and headless; no product plugins here.
- See the `developing-plugins` skill, `docs/architecture/plugins.md` and the `plugin-reviewer` agent.
