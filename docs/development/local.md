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

Run one cargo command at a time, and do not build while the application is running. Keep a single `target/` folder; the example builds into it with `--target-dir ../../target`.

Use a disposable profile for tests. Never point the application at a folder that belongs to another program.
