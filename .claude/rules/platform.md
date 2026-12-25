---
paths:
  - "src/geppio-platform/**"
---

# Platform code

- This is the only place for `unsafe` and FFI in the application. Keep it behind safe, typed functions. The one recorded exception is the plugin engine's guest module (`src/geppio-plugin-engine/module`): its sources may use `unsafe`, compile only for WebAssembly and run only inside the sandbox; the repository checks list it.
- The `engine` feature loads the plugin engine's precompiled module: `engine::load` refuses any bytes whose SHA-256 is not the pin kept in this crate before the one `unsafe` deserialize; the pin, the engine configuration and the features are never chosen by a caller. Changing the module, the run-time's release, the version of Rust or the configuration means rebuilding the artefact and its pin with `scripts/engine.sh write` and reproducing it with `scripts/engine.sh check`.
- Every `unsafe` block states why it is sound. Safe signatures take no raw handles and no unchecked strings.
- No product policy here: it offers operating-system services; callers decide.
- Handles are owned and closed; a child process ends with its owner when its spec says so (the terminal's programs do not).
- A change here is a security boundary change: use the `reviewing-security` skill and the `security-reviewer` agent.
