# Module rules

- **One responsibility per module.** A file is at most 500 lines of code, and never more than 800; tests live beside it in their own file. Existing larger files are listed in `xtask/size-allowances.txt` and may only shrink. Lines of code are the lines that are not blank and not `//` comments, counted up to the first line that is exactly `#[cfg(test)]`; `tests.rs` files and `tests/` folders are not counted.
- **Functions** are at most 100 lines.
- **A type's `impl` blocks** live in the module directory that defines the type.
- **Errors** are typed enums, one per crate. Text shown to the user is produced at the view from a message id.
- **No panics** outside a documented invariant: no `unwrap`, `panic!`, `todo!` or `unimplemented!` in non-test code; an `expect` states the invariant it relies on.
- **No I/O on the UI thread:** rendering and event handlers never read or write files, start processes or wait.
- **Model code is deterministic:** file systems, clocks and id sources are passed in. Its features take name, path and size rules from `geppio-fs`, never from one another, so each could become a crate of its own.
- **File code never depends on a view:** the application's modules that touch the disk (`host_fs`, `document_fs`, `explorer_fs` and the other `*_fs` modules, `writes`, `layout_store`, `prefs`) depend on one another in one direction only (`explorer_fs` → `document_fs` → `host_fs`) and on the model; what they show goes through a view (`writes_ui` shows the writer's failures).
- **Comments** are English and say what the code does and why, for a reader who knows only this repository.
- **Tests** address interface elements by id, never by screen coordinates.
