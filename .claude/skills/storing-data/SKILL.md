---
name: storing-data
description: Covers everything GeppIO persists - the data folder, file formats, versions and safe writes. Use when adding or changing a stored file or field, reading or writing the profile, touching a codec, handling a corrupt or unknown file, or when a change could alter what is written to disk.
---

# Storing data

Read first: `docs/architecture/data.md` and the "Data folder" and "File system" rows of `docs/architecture/security.md`.

## Rules

- **One folder:** `%APPDATA%\GeppLabs\GeppIO`. Never read or write another program's folder. Resolve the profile only through the profile functions in `options.rs`; never build the path by hand.
- **Formats are a public contract from the first published beta** (until then they may still change without migration). Every file starts with `kind` and `version` and is read by `geppio_core::stored::read` into a typed record (`serde` derives, `deny_unknown_fields`), then checked by its format's own rules. `docs/architecture/data.md` documents each format field by field.
- **Strict formats change only by version:** an unknown field is refused, so adding or changing a field is a new version (the lenient preferences may add an optional field with a default).
- **Store ids, never display text**; store logical values, not presentation.
- **Bounded parsing:** size, depth and count limits are checked before any effect. Unknown or oversized input is refused, not guessed.
- **Never lose user data:** an unreadable file stays untouched and is reported. It is never replaced by an empty or default one.
- **Safe write:** temporary file in the same folder, flush, rename over the target, read back. A file that changed since it was read blocks the write.
- **No write on the UI thread** (see the `guarding-performance` skill).

## Changing a format

1. State in the Issue what changes, why, the new version and the migration; get the owner's decision **before** the change.
2. Add the new version's records; keep the previous version's records and a migration from them to the model; write only the new version.
3. Add tests: round trip with the same bytes, a fixture of the previous version and its migrated result, every bound, unknown field, duplicate key, wrong kind, unsupported version, oversized, too deep, malformed, a file changed underneath.
4. Convert the stored documents in `src/geppio-core/tests/cases/` and bless (`cargo run --locked -p xtask -- bless`); review that only the format changed.
5. Update `docs/architecture/data.md` ("Changing a format").
6. Ask the `security-reviewer` agent to review.

## Tests

Use a disposable profile (`geppio-test-*` under the system temp folder) or an in-memory store. Never a real profile.
