# Local development

Install the Visual Studio Build Tools with the C++ workload and the Windows SDK, and rustup. `rust-toolchain.toml` selects the toolchain.

GeppIO builds its component libraries from GeppUI's repository, [`GeppLabs/GeppUI`](https://github.com/GeppLabs/GeppUI), cloned beside this one as `../GeppUI` and checked out at the commit `xtask/geppui-commit.txt` records; `cargo run --locked -p xtask -- check geppui` confirms the folder, its commit and that it has no uncommitted change. A change to the libraries is made, checked and delivered in GeppUI first, by its own `AGENTS.md`; the GeppIO delivery that uses it then records its commit in `xtask/geppui-commit.txt` (and refreshes the root lockfile when GeppUI's version or dependencies changed).

Before running cargo, load the environment:

```powershell
. scripts/env.ps1      # PowerShell
```

```sh
source scripts/env.sh  # Git Bash
```

The scripts select the MSVC toolchain, limit build parallelism and turn incremental caches off. They look for the toolchain in `GEPPIO_TOOLCHAIN_HOME`, then in `../toolchains/rust` beside the repository, then on `PATH`.

Enable the commit check once per clone: `git config core.hooksPath scripts/hooks`. It refuses a commit whose staged change has whitespace errors or a finding of the secret scanner.

The release build (`cargo build --locked --release -p geppio`) optimises the whole program when it links it (`[profile.release]` in the root `Cargo.toml`), so it takes longer than the others: on a 4-core machine about 8 minutes from scratch and about 5.5 after a change to the workspace alone. It writes `geppio.pdb` beside the executable, from which a crash report's backtrace takes function names and lines. The `dev` and `uitest` builds are not affected. `cargo run --locked -p xtask -- check release-binary target/release/geppio.exe` then reports the executable's [size](testing.md#release-executable-size).

The optimised test build (`cargo build --locked --profile perf -p geppio --features automation`, into `target/perf/`) is the release build with debug assertions and the [automation channel](testing.md#automation-channel), for timed measurements only. It shares nothing with `target/release/`, so it compiles every dependency again and takes as long as the release build from scratch; it is never shipped, and `check release-binary` fails on it.

Run one cargo command at a time, and do not build while the application is running. Keep a single `target/` folder.

`cargo fmt --all` also reaches GeppUI's libraries, because cargo formats a workspace's local path dependencies with it: `cargo fmt --all --check` (the checks) only reads them, but `cargo fmt --all` would rewrite their files in `../GeppUI`, which change only in GeppUI's own deliveries. Format GeppIO's code with `cargo fmt`, without `--all`: it covers every member of the workspace and nothing of GeppUI's.

## The plugin engine's module

Building, testing and running the application never builds the plugin engine's module: the repository holds it precompiled (`src/geppio-plugin-engine/module/engine.cwasm`), pinned by its SHA-256 in `src/geppio-platform/src/engine/mod.rs`. Only a change to the module (its sources under `src/geppio-plugin-engine/module/`, its lockfile, the WebAssembly runtime's release or the engine configuration in `geppio_platform::engine::config`) or a new version of Rust needs it rebuilt, with `scripts/engine.sh` from Git Bash:

```sh
rustup target add wasm32-unknown-unknown   # once for each version of Rust
bash scripts/engine.sh sdk     # once: the pinned C compiler, into ../toolchains/wasi-sdk-33 (or $GEPPIO_WASI_SDK)
bash scripts/engine.sh write   # rebuild the module and the artefact; prints the SHA-256 to pin
bash scripts/engine.sh check   # what the checks run: rebuild and compare byte for byte with the pin
bash scripts/engine.sh lint    # the module workspace's format and lints (`fmt`: the format only)
```

`sdk` downloads the WASI SDK, release 33, over HTTPS (about 655 MB), checks the archive's SHA-256 before unpacking it, keeps only the compiler, the archiver and their headers (about 68 MB), checks each kept file by its own SHA-256 and removes the archive; every build checks those files again. Every cargo command of the script runs in the module's folder with the variables that could change the compiler, the linker, their flags or the profile removed (`CC`, `CFLAGS`, `AR` and their per-target forms, `RUSTC` and its wrappers, `RUSTFLAGS`, `CARGO_ENCODED_*`, `CARGO_BUILD_*` but the jobs limit, `CARGO_PROFILE_*`, `CARGO_TARGET_*`), and refuses to run when a cargo configuration file would apply (`.cargo/config.toml` in the module's folder or above it, or `config.toml` in the cargo home). A new artefact changes the pin in the same change, and the engine crate's build script refuses one that is not the pinned one. The builds go to `target/engine/` (about 1 GB with the precompiler, which only a change to the module needs; remove it afterwards). The module's workspace has its own lockfile, refreshed with the others when the version changes (`cargo metadata --format-version 1 --offline --manifest-path src/geppio-plugin-engine/module/Cargo.toml`).

Use a disposable profile for tests. Never point the application at a folder that belongs to another program.
