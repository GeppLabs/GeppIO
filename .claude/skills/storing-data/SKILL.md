---
name: storing-data
description: Covers everything GeppIO persists - the data folder, file formats, versions and safe writes. Use when adding or changing a stored file or field, reading or writing the profile, touching a codec, handling a corrupt or unknown file, or when a change could alter what is written to disk.
---

# Storing data

Read first: `docs/architecture/data.md` and the "Data folder" and "File system" rows of `docs/architecture/security.md`.

## Rules

- **One folder:** `%APPDATA%\GeppLabs\GeppIO`. Never read or write another program's folder. Reach it only through `geppio_fs::Profile` (located by `geppio_fs::profile::locate`), which names every file and folder with `ProfileFile` and `ProfileFolder`; never build the path by hand. Every write of the data folder runs on the background writer (`geppio_fs::Writer`, reached in the application through `crate::writes`): queue a coalesced job for a frequent or implicit change, or run a waited, bounded job for a save the user asked for; a write from any other thread is refused. The job replaces the file with `Profile::write` (the atomic versioned file of `geppio_fs::atomic`), expecting the file it last read, and never writes over another program's content. A writer job is keyed by a `WriteKey`: a file of the data folder, or a file inside one of its folders (`Profile::read_in` and `write_in`; today only a plugin's own data in `plugin-data`, see `docs/architecture/data.md`); two keys never coalesce into one job, and a job that replaces a waiting one takes its place in the queue, so what must follow another write needs a key of its own (the removal of a plugin's data follows the save of its grants). Only the crash report writes elsewhere, through `Profile::diagnostics()`. Take size limits from `geppio_fs::limits`, the only definition.
- **Formats become a public contract from the first release the owner marks as stable** (until then, through the whole beta, a public repository and its pre-releases included, they may still change without migration). Every file starts with `kind` and `version` and is read by `geppio_core::stored::read` into a typed record (`serde` derives, `deny_unknown_fields`), then checked by its format's own rules. `docs/architecture/data.md` documents each format field by field.
- **Two kinds of format, one value type:** a format that tolerates unknown fields is a `LenientFormat` (only the preferences); every other one is a strict `Format`, and the two cannot be mixed up. A field that must hold "any JSON" is a `geppio_format::Plain`, never the JSON library's own value type. The reading rules are one implementation, `geppio-format` (re-exported as `geppio_core::stored`).
- **Strict formats change only by version:** an unknown field is refused, so adding or changing a field is a new version (the lenient preferences may add an optional field with a default).
- **Store ids, never display text**; store logical values, not presentation.
- **Bounded parsing:** size, depth and count limits are checked before any effect. Unknown or oversized input is refused, not guessed.
- **Never lose user data:** an unreadable file stays untouched and is reported. It is never replaced by an empty or default one, and what the person took away in it is answered as not saved.
- **Read after the writes:** who reads a file that an earlier owner in the same process may have left with the writer flushes it first, within a bound, and does not go on past it (`plugins/thread.rs`).
- **Safe write:** temporary file in the same folder, flush, rename over the target, read back. A file that changed since it was read blocks the write.
- **No write on the UI thread** (see the `guarding-performance` skill).

## Changing a format

Until the first release the owner marks as stable, a new version may replace the old one without keeping its records or a migration (step 2, and step 3's fixture of the previous version); the owner's decision and the other tests still apply.

1. State in the Issue what changes, why, the new version and the migration; get the owner's decision **before** the change.
2. Add the new version's records; keep the previous version's records and a migration from them to the model; write only the new version.
3. Add tests: round trip with the same bytes, a fixture of the previous version and its migrated result, every bound, unknown field, duplicate key, wrong kind, unsupported version, oversized, too deep, malformed, a file changed underneath.
4. Convert the stored documents in `src/geppio-core/tests/cases/` and bless (`cargo run --locked -p xtask -- bless`); review that only the format changed.
5. Update `docs/architecture/data.md` ("Changing a format").
6. Ask the `security-reviewer` agent to review.

## Tests

Use a disposable profile (`geppio-test-*` under the system temp folder) or the in-memory disk (`geppio_fs::disk::memory::MemoryDisk`, feature `test-support`: fake clock, a failure or a kill at a chosen step, a log of every path reached and of the thread of each change). A test without a writer uses `Profile::unbound`. Never a real profile.
