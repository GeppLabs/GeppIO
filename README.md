# GeppIO

![GeppIO](docs/assets/geppio-cover.png)

GeppIO is a desktop workbench: a board of widgets that you arrange in regions, custom bars and saved compositions. It includes GeppIO Code, an app for working on a project folder with an editor, an Explorer, a terminal, Git changes and project search.

This is a beta. Windows is the supported system; Linux and macOS come later.

## Build and run

You need the Visual Studio Build Tools with the C++ workload and the Windows SDK, and rustup. `rust-toolchain.toml` selects the Rust version.

```powershell
. scripts/env.ps1
cargo run --locked -p geppio
```

The first build downloads the dependencies, including about 1.2 GB of source for the UI framework.

Checks:

```powershell
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo run --locked -p xtask -- check
cargo deny --locked check -W unmaintained
```

## Workspace

| Crate | What it is |
| --- | --- |
| `src/geppui-board` | GeppUI Board: a pure layout engine for boards of widgets (areas, arrangements, reflow, guides, transfers, edit transactions). No dependencies. |
| `src/geppui` | GeppUI: a component library (theme, controls, text field, popover, dialog, scroll, lists, tab strip, splitter and a code editor). |
| `src/geppui-board-view` | The Board component: draws a board of widgets and runs its drag, resize, guide and transfer gestures over the layout engine. |
| `src/geppio-platform` | The operating-system services behind safe, typed functions: the only crate with `unsafe` code. No dependencies, except the WebAssembly runtime for loading the plugin engine. |
| `src/geppio-fs` | The path authority: file names, paths, size limits, the data folder and the atomic file every stored file is written with. |
| `src/geppio-format` | The strict reading rules every stored and exchanged JSON file follows: size, unique keys, depth, kind and version, typed records. |
| `src/geppio-plugin-api` | The plugin contract: the manifest, the capability vocabulary, the protocol between plugins and the host, budgets. |
| `src/geppio-plugin-host` | The plugin host: the grants the person gives plugins, their stored file, the activity log, the authority check, the broker every message of a plugin passes, and the lifecycle and budgets of instances behind a runtime trait. Nothing runs plugins yet. |
| `src/geppio-plugin-engine` | The plugin engine: a JavaScript engine compiled to WebAssembly, precompiled and pinned by its hash, run one sandboxed instance per plugin. Not used by the application yet. |
| `sdk` | The declaration file for plugin authors, generated from the plugin contract. |
| `src/geppio-i18n` | The interface text: message ids, the English and pt-BR catalogs, messages with arguments, plural forms and dates. |
| `src/geppio-core` | The product model, with no window and no I/O, and the stored formats. |
| `src/geppio` | The desktop application. |
| `examples/geppui-consumer` | A small program that uses GeppUI from outside the workspace. |
| `xtask` | The repository checks, and `bless`, which rewrites the model's recorded results. |
| `uitest` | The runner of the application cases (`geppio-uitest`). |

More in [docs](docs/README.md).

## Data

GeppIO keeps its data in `%APPDATA%\GeppLabs\GeppIO`.

## License

Apache License 2.0. See [LICENSE](LICENSE) and the [third-party notices](docs/legal/README.md).
