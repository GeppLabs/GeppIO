# Module rules

- **One responsibility per module.** 500 lines of code is the target, not an acceptance criterion, and 800 is the limit: a file between the two is listed in its delivery with its one responsibility. A file is never split only to pass the count; a split gives two modules with responsibilities of their own. Tests live beside a module in their own file. Existing larger files are listed in `xtask/size-allowances.txt` and may only shrink. What `check size` counts:
  - Lines of code are the lines that are not blank and not `//` comments, up to the first line that is exactly `#[cfg(test)]` at column 0. When the next line that is not an attribute or a comment declares a module without a body (`mod tests;`, with or without a visibility), those lines are not counted and the count goes on. Any other test-only item ends the count, so it goes at the end of the file, beside the tests.
  - Test files are not counted: `tests.rs`, `tests_<name>.rs`, `<name>_tests.rs` and every file under a `tests/` folder.
  - A test file outside a `tests/` folder, and a `tests/` folder that is a module rather than a crate's integration tests beside its `Cargo.toml`, are declared by their parent only for tests: `mod <name>;` right after `#[cfg(test)]` or `#[cfg(all(test, ...))]`, with only attributes and comments between.
- **Functions** are at most 100 lines.
- **A type's `impl` blocks** live in the module directory that defines the type.
- **Errors** are typed enums, one per crate. Text shown to the user is produced at the view from a message id.
- **No panics** outside a documented invariant: no `unwrap`, `panic!`, `todo!` or `unimplemented!` in non-test code; an `expect` states the invariant it relies on.
- **No I/O on the UI thread:** rendering and event handlers never read or write files, start processes or wait.
- **Model code is deterministic:** file systems, clocks and id sources are passed in. Its features take name, path and size rules from `geppio-fs`, never from one another, so each could become a crate of its own.
- **File code never depends on a view:** the application's modules that touch the disk (`host_fs`, `document_fs`, `explorer_fs` and the other `*_fs` modules, `disk_watch`, `document_follow::disk`, `explorer_follow::disk`, `writes`, `layout_store`, `prefs`) depend on one another in one direction only (`explorer_fs` → `document_fs` → `host_fs`, and the Explorer's listings `explorer_fs` → `explorer_listing` → `host_fs`), on the model, and on what in `geppio-app-core` draws nothing: `signal`, a wake-up, and for `prefs` the language preference (`text::Preference`); what they show goes through a view (`writes_ui` shows the writer's failures).
- **Comments** are English and say what the code does and why, for a reader who knows only this repository.
- **Tests** address interface elements by id, never by screen coordinates.
