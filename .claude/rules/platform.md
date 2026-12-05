---
paths:
  - "src/geppio-platform/**"
---

# Platform code

- This is the only place for `unsafe` and FFI. Keep it behind safe, typed functions.
- Every `unsafe` block states why it is sound. Safe signatures take no raw handles and no unchecked strings.
- No product policy here: it offers operating-system services; callers decide.
- Handles are owned and closed; a child process ends with its owner when its spec says so (the terminal's programs do not).
- A change here is a security boundary change: use the `reviewing-security` skill and the `security-reviewer` agent.
