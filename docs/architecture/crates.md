# Crates

| Crate | Responsibility | May depend on |
| --- | --- | --- |
| `geppui-board` | Pure layout engine for boards of widgets: areas with an arrangement (free, vertical stack, horizontal stack), clearance, bounded reflow, alignment guides (locks keyed by `AlignmentKey`), settlement, viewport projection, transfers between areas, whole-intention history and edit transactions. Takes finite numbers and computes with plain `f64` arithmetic and ordering. Knows no regions, bars or persistence. | nothing (`std` only) |
| `geppui` | Component library: the appearance (the built-in light and dark themes and any custom ones the host registers, font families, zoom, reduced motion, the motion clock), logical-pixel metrics, motion, the pressable element every button is built on, buttons, segmented control, text field and its frame, switch, checkbox, select, popover, dialog, scroll area and its shared scrollbar, the virtual list and the tree over it, the tab strip, the splitter, empty state, toast, the Board component and the code editor. `focus` keeps each window's focus handles by control id and forgets controls that are gone. `keymap` holds every component's keyboard commands as actions, the key context each component sets and their default keys, as a `Keymap` value the host can extend, rebind or replace before installing it. `automation` gives interactive elements their automation id and accessible role, name and states; its `automation` feature (test-only builds) records the elements on screen and keeps the test probes, and the `test-support` feature (tests only) adds `testing`, the view-test kit. Knows nothing about the programs that use it and draws with its defaults until a host sets it up; its texts come from the caller (`Labels`, `Dialog::close_label`, the validation message), English by default. | `gpui`, `geppui-board`, `regex` |
| `geppio-platform` | Operating-system services behind safe, typed functions: file identity, stamps and statuses (with the size and the reparse tag), reads opened as the object itself, folders held for a write (checked renames, removals and exclusive creation), task dialogs, the display language, reduced motion and local time, child processes that inherit only the handles they are given (in a job object when they end with their owner), and the terminal's pseudoconsole. The only crate with `unsafe` code and FFI. | nothing (`std` only) |
| `geppio-fs` | The path authority, the only route to the disk for the model and the application's stored files: validated file names (`FileName`) and the rules for the names the application lists, opens or records without creating them (`name::shown`, `name::recorded`), paths (`AbsPath`, `RelPath`) and the lexical rules of the drive paths a person picks (`path::native`), one size limit per file kind (`limits`), identity witnesses (`Witness`), the `Disk` trait with its real implementation over `geppio-platform` (and, with its `test-support` feature, an in-memory one with a fake clock and fault injection), granted folders (`Root`), the atomic versioned file (`atomic`), the data folder and its layout (`Profile`, with `Diagnostics`, the one handle that writes from any thread, into the diagnostics folder only), the one background thread every write to the data folder runs on (`Writer`: jobs keyed by file, a newer one replacing a queued one, waited jobs with or without a bound, a bounded flush, failures as typed values) and a deny set by identity (`DenySet`). Safe Rust only; errors are one typed enum (`FsError`). | `geppio-platform` |
| `geppio-i18n` | The interface text: message ids, the `en` and `pt-BR` catalogs, positional formatting, messages with arguments (`Text`), plural forms and dates. Its build script checks the catalogs and generates `Msg` with one static table per language; at run time it uses `std` only. | `serde_json` (build only) |
| `geppio-core` | Product model, testable without a window: shell geometry, regions as board areas, the workbench document and its edit session over the widget types their caller supplies (the product's in `workbench::product`; test samples only with its `samples` feature), compositions, documents and draft recovery, Explorer, Git parsing and comparison, project search, terminal rules, the order of names in lists (`order`), and the stored formats: the common reading rules (`stored`) and each format's typed records and checks ([data](data.md)), with each file's size limit, the data folder's file names and every name and path rule taken from `geppio-fs`. Its texts are message ids (`Msg`) and messages with arguments (`Text`) the view renders. No UI framework, no I/O. | `geppui-board`, `geppio-i18n`, `geppio-fs`, `regex`, `serde`, `serde_json`, `similar` |
| `geppio` | The desktop application: window, regions, title bar, bars, edit mode, GeppIO Code and the file-system layer. Its `automation` feature (`target/uitest/` only) adds the test-only automation channel and the sample widgets. | `geppui`, `geppio-i18n`, `geppio-platform`, `geppio-fs`, `geppio-core`, `gpui`, `gpui_platform`, `serde`, `serde_json`, `alacritty_terminal` |
| `xtask` | Repository checks: crate directions, unsafe location, dependency pins, version and changelog, links, file sizes, the text catalogs, the recorded results' layout, the release executable without the automation channel. | `serde`, `serde_json`, `geppio-core` |
| `geppio-uitest` (`uitest/`) | The runner of the application cases: drives the automation build through its channel and compares semantic snapshots with the tracked baselines. Starts the application as a process; links no product crate. | `serde_json` |
| `examples/geppui-consumer` | A program outside the workspace, with its own lockfile, that uses only GeppUI's public API. | `geppui`, `gpui`, `gpui_platform` |

## Rules

- Dependencies point one way: libraries never depend on product crates, and the model never depends on the UI framework. The model may depend on the text crate (model → text): it names messages, never formats them in a language.
- FFI and `unsafe` live only in `geppio-platform` (`src/geppio-platform/src/`), which lifts the workspace's `unsafe_code = "deny"` at its root and depends on no other crate. Every other crate is safe Rust and never lowers that lint.
- `geppio-fs` depends on `geppio-platform` only. The model (model → `geppio-fs`) takes from it its pure rules and types, defined there once: names (`name`, `FileName`, `NameError`, `ListedName`), relative paths (`RelPath`), the drive paths a person picks (`path::native`, `path::MAX_UNITS`), the size limit of each file kind (`limits`) and the data folder's file names (`ProfileFile`). It never names a disk, the data folder, a granted root or the writer; a later model crate receives the `Disk` trait from its caller (`check policy` refuses any other name of `geppio-fs` in `src/geppio-core/`). The model's features take these rules from `geppio-fs`, never from one another.
- Members take dependencies only from `[workspace.dependencies]`. Registry dependencies are pinned to an exact version. The only git source is the UI framework, pinned by full commit. No `[patch]`, no `.cargo` configuration directory.
- Labels shown to the user come from the application, not from the libraries: a library takes them from its caller through a labels struct or argument with English defaults, and the application takes its texts from the catalogs of `geppio-i18n` ([text](../development/text.md)).
- `geppio-i18n` links only `std` at run time: `serde_json` serves its build script.
- `cargo run --locked -p xtask -- check policy` enforces these rules; its direction table mirrors the table above.

## Planned structure

The workspace is being split into smaller crates. New code goes where this table says it will live; a crate is created when the first module moves into it. Merging two planned crates is fine while the directions hold.

| Layer | Crate | Responsibility |
| --- | --- | --- |
| Libraries | `geppui-board` | Pure layout engine. |
| | `geppui` | Components: theme, metrics, motion, controls, lists, trees, tab strips, splitters, actions and keymap. |
| | `geppui-board-view` | The Board component over `geppui-board`. |
| | `geppui-text` | Pure text model: buffer, history, commands, find, folding, syntax, line endings. |
| | `geppui-editor` | The code editor view and its find widget. |
| | `geppui-terminal` | The terminal view over a PTY trait. |
| Platform | `geppio-platform` | The only crate with `unsafe`: typed OS services. |
| | `geppio-i18n` | Message ids, the `en` and `pt-BR` catalogs, formatting. |
| | `geppio-fs` | Path authority, the profile store, versioned files. |
| Model | `geppio-workbench` | Regions, bars, compositions, presentations, the edit session. |
| | `geppio-documents` | Open documents, groups, save rules, draft recovery. |
| | `geppio-project` | Project root, Explorer model, remembered project, project reports. |
| | `geppio-git`, `geppio-search` | Git parsing and comparison; search, replace and Quick Open. |
| | `geppio-plugin-api`, `geppio-plugin-host` | The plugin contract; the capability broker, grants and lifecycle. |
| Application | `geppio-app-core` | Services shared by feature UIs: project, locks, overlays, toasts, close coordinator, surfaces. |
| | `geppio-shell`, `geppio-workbench-ui`, `geppio-code`, `geppio-plugins-ui` | Feature UIs as entities. |
| | `geppio` | The binary: window creation and wiring only. |

Directions: libraries ← platform ← model ← application. Model crates do not depend on the UI framework. A feature UI crate never depends on another feature UI crate; they meet in `geppio-app-core`.
