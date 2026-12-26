---
paths:
  - "src/geppio-plugin*/**"
  - "src/geppio-app-core/src/plugins/**"
  - "src/geppio/src/plugins_*.rs"
  - "src/geppio/src/plugins_start/**"
  - "src/geppio/src/plugins_ui/**"
  - "src/geppio/src/areas/**"
  - "tests/plugins/**"
---

# Plugin code

- Every effect a plugin can cause goes through the capability broker. No other path to a host service.
- Caller identity comes from the broker, never from a message.
- Frames move between a runtime and the broker only through `PluginHost`; a runtime never reaches a grant, a service or another instance.
- The host crate reads no clock and no environment (time comes from the injected `Clock`), and only its `grants_file` and `data_file` modules name the disk; `xtask check policy` enforces it.
- Plugin code runs only in `PluginHost::pump`, which is bounded; nothing else may start or deliver to a runtime. Scheduling counts on the monotonic clock, never on the time of day, and every moment a tick or a pump waits for is one of `PluginHost::next_due` (`broker/due.rs`), or the sleeping thread misses it.
- What a plugin shows is data the host draws: contributions, trees and values in, events out, each by its table (`view::kind`, `METHODS`, `UI_EVENTS`). Its code is never on the path of a keystroke, a frame or scrolling, and `geppio::areas`, which shows it, says nothing to the plugins' thread while a frame is drawn.
- A technical choice about plugins or security is recorded in its Issue as taken by recommendation; anything a person sees or feels goes to the owner first.
- The plugin API and manifest become a stable public contract from the first release the owner marks as stable: from then on add, do not change. Until then, through the whole beta, they may still change without migration.
- Test plugins are tiny and headless; no product plugins here.
- See the `developing-plugins` skill, `docs/architecture/plugins.md` and the `plugin-reviewer` agent.
