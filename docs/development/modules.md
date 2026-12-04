# Module rules

- **One responsibility per module.** A file is at most 500 lines of code, and never more than 800; tests live beside it in their own file. Existing larger files are listed for reduction and may only shrink.
- **Functions** are at most 100 lines.
- **A type's `impl` blocks** live in the module directory that defines the type.
- **Errors** are typed enums, one per crate. Text shown to the user is produced at the view from a message id.
- **No panics** outside a documented invariant: no `unwrap`, `panic!`, `todo!` or `unimplemented!` in non-test code; an `expect` states the invariant it relies on.
- **No I/O on the UI thread:** rendering and event handlers never read or write files, start processes or wait.
- **Model code is deterministic:** file systems, clocks and id sources are passed in.
- **Comments** are English and say what the code does and why, for a reader who knows only this repository.
- **Tests** address interface elements by id, never by screen coordinates.
