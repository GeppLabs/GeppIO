---
paths:
  - "src/geppio-fs/**"
---

# File authority code

- This crate is the path authority: every file name, path, limit, data-folder access and atomic write the application trusts is decided here. Safe Rust only; an operating-system call it lacks becomes a small typed function in `geppio-platform`.
- Three name rules, one definition each (`name`): `created` for a name the application creates or renames (the strict one), `shown` for a name that already exists and is listed or opened, `recorded` for a name a stored format records. Never use the looser rule for a new leaf.
- Act on an object through a held folder and a validated `FileName`, never through a joined string. Check on the opened handle, not on the path, whenever the platform offers it.
- A link, junction or other reparse point is refused wherever authority is checked. A hard-linked file is never written through.
- Data-folder writes run only on the writer's thread (`writer`); any other thread gets `Refused` in every build. Keep jobs free of locks held across a disk operation and of calls back into application code.
- Fail closed: an error while checking is a refusal. No `unwrap`, `expect` or panic; errors are `FsError` and carry no path.
- A module's documentation states exactly what it guarantees and what it does not. Do not widen a claim without a test on the real disk.
- `Root` and `DenySet` are not adopted by the application yet; the conditions are in their module documentation.
- Every behaviour is tested on the in-memory disk (including a failure and a kill at each step of a write) and, where the operating system matters, on the real disk.
- A change here is a security boundary change: use the `reviewing-security` skill and the `security-reviewer` agent.
