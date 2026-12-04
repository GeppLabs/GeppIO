# Security boundaries

| Boundary | Rule | Where |
| --- | --- | --- |
| Data folder | The application reads and writes only `%APPDATA%\GeppLabs\GeppIO`. A profile that is a link or junction, or that resolves inside another program's folder, is refused and the application runs without persistence. A project may not contain the profile. | `src/geppio/src/options.rs`, `explorer_view.rs` (`protected_folders`) |
| File system | Views never hold paths: they hold node ids issued for a granted root. Every operation revalidates the identity of the folders it walks, refuses links, junctions and cloud placeholders, and writes through a staged file, rename and read-back. | `src/geppio-core/src/explorer`, `src/geppio/src/*_fs.rs` |
| Native code | FFI and `unsafe` live only in `src/geppio/src/platform.rs`; each block states why it is sound. | workspace lint `unsafe_code = "deny"` |
| Processes | The terminal is the user's own shell, started explicitly, with the test hooks removed from its environment. Git runs only as fixed operations of the located `git` executable on a private copy of the metadata, with a fixed environment and a deadline. No other process is started. | `src/geppio-core/src/terminal.rs`, `src/geppio/src/git_process.rs` |
| Input | Stored files, project files and process output are parsed with size, depth and count limits before any effect. An unreadable file is kept untouched. | the codecs in `src/geppio-core` |
| Test hooks | Accepted only with a validated disposable profile under the system temp folder; they never reach the owner's data. | `src/geppio/src/options.rs` |
| Dependencies | Individually approved, pinned, checked by `cargo deny` for licences, advisories and sources. | `Cargo.toml`, `deny.toml` |
| Plugins | Plugin code reaches the host only through the capability broker. | [plugins.md](plugins.md) |

A change at any of these boundaries gets an independent review and states its negative tests in the Issue.
