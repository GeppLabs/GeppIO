# GeppIO documentation

| Topic | Where |
| --- | --- |
| Crates, their responsibilities, allowed directions and the planned structure | [architecture/crates.md](architecture/crates.md) |
| Stored data and its versioning | [architecture/data.md](architecture/data.md) |
| Security boundaries | [architecture/security.md](architecture/security.md) |
| Plugins: security model and structure | [architecture/plugins.md](architecture/plugins.md) |
| Plugin API: manifest, vocabulary, protocol, stability | [architecture/plugin-api.md](architecture/plugin-api.md) |
| Module size and shape rules | [development/modules.md](development/modules.md) |
| Building and running locally | [development/local.md](development/local.md) |
| Testing and the test hooks | [development/testing.md](development/testing.md) |
| User-facing text | [development/text.md](development/text.md) |
| Git, versioning and acceptance | [development/github.md](development/github.md) |
| Skills, reviewers, path rules and hooks for agents | [development/agents.md](development/agents.md) |
| Product vocabulary in code and in the interface | [product/glossary.md](product/glossary.md) |
| Third-party notices | [legal/README.md](legal/README.md) |

Code map: the reusable libraries (`geppui-board`, `geppui`, `geppui-board-view`) are GeppUI's, in its own repository, checked out beside this one as `../GeppUI` at the commit `xtask/geppui-commit.txt` records ([crates](architecture/crates.md)); `src/geppio-platform` holds the operating-system calls and `src/geppio-fs` the path authority; `src/geppio-i18n` holds the interface text; `src/geppio-format` holds the strict reading rules of stored and exchanged files; `src/geppio-plugin-api` is the plugin contract (its declaration file for authors is `sdk/geppio-plugin.d.ts`) and `src/geppio-plugin-host` the plugin host that enforces it (grants, their file, the activity log, the authority check, the broker's dispatch, the lifecycle and budgets of instances behind a runtime trait with its clocks and bounded pump, and plugins' own data on disk) and `src/geppio-plugin-engine` the sandboxed JavaScript engine that runs plugin code (its WebAssembly module in `module/`, built by `scripts/engine.sh`) and `src/geppio-plugin-ui` what a plugin's area looks like, drawn with GeppUI; `src/geppio-core` is the product model; `src/geppio-app-core` holds what the parts of the interface share, the plugins' thread among it (`src/geppio/src/plugins_start.rs` starts it, only for a plugin that is enabled, and nothing installs one yet); `src/geppio` is the application, with the plugins' areas in `src/geppio/src/areas`, which show the widgets of plugins; only the test build has a plugin yet.
