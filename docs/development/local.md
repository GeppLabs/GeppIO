# Local development

Install the Visual Studio Build Tools with the C++ workload and the Windows SDK, and rustup. `rust-toolchain.toml` selects the toolchain.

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

Run one cargo command at a time, and do not build while the application is running. Keep a single `target/` folder; the example builds into it with `--target-dir ../../target`.

Use a disposable profile for tests. Never point the application at a folder that belongs to another program.
