---
name: storing-data
description: Covers everything GeppIO persists - the data folder, file formats, versions and safe writes. Use when adding or changing a stored file or field, reading or writing the profile, touching a codec, handling a corrupt or unknown file, or when a change could alter what is written to disk.
---

# Storing data

Read first: `docs/architecture/data.md` and the "Data folder" and "File system" rows of `docs/architecture/security.md`.

## Rules

- **One folder:** `%APPDATA%\GeppLabs\GeppIO`. Never read or write another program's folder. Resolve the profile only through the profile functions in `options.rs`; never build the path by hand.
- **Formats are a public contract from `0.2.0-beta.1`.** Every file states its kind and version. A breaking change needs a new version, a migration path and the owner's decision in the Issue **before** the change.
- **Additive first:** prefer a new optional field with a default over changing the meaning of an existing one.
- **Store ids, never display text**; store logical values, not presentation.
- **Bounded parsing:** size, depth and count limits are checked before any effect. Unknown or oversized input is refused, not guessed.
- **Never lose user data:** an unreadable file stays untouched and is reported. It is never replaced by an empty or default one.
- **Safe write:** temporary file in the same folder, flush, rename over the target, read back. A file that changed since it was read blocks the write.
- **No write on the UI thread** (see the `guarding-performance` skill).

## Changing a format

1. State in the Issue what changes, why, the new version and the migration; get the owner's decision.
2. Implement reader for old and new versions; write only the new one.
3. Add tests: round trip, each older version, corrupt input, oversized input, a file changed underneath.
4. Update `docs/architecture/data.md`.
5. Ask the `security-reviewer` agent to review.

## Tests

Use a disposable profile (`geppio-test-*` under the system temp folder) or an in-memory store. Never a real profile.
