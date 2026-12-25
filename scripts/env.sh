# Source this file from Git Bash before running cargo:  source scripts/env.sh
# It selects the MSVC Rust toolchain without relying on any absolute path in the repository.
# Lookup order: $GEPPIO_TOOLCHAIN_HOME, then ../toolchains/rust beside the repository,
# then whatever rustup is already on PATH.
_geppio_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
_geppio_tc="${GEPPIO_TOOLCHAIN_HOME:-}"
if [ -z "$_geppio_tc" ] && [ -d "$_geppio_root/../toolchains/rust/rustup" ]; then
  _geppio_tc="$(cd "$_geppio_root/../toolchains/rust" && pwd)"
fi
if [ -n "$_geppio_tc" ]; then
  if command -v cygpath >/dev/null 2>&1; then _geppio_tc="$(cygpath -w "$_geppio_tc")"; fi
  export RUSTUP_HOME="$_geppio_tc\\rustup"
  export CARGO_HOME="$_geppio_tc\\cargo"
fi
if [ -d "$_geppio_root/../toolchains/bin" ]; then
  PATH="$(cd "$_geppio_root/../toolchains/bin" && pwd):$PATH"
fi
# Force the MSVC host for the channel pinned in rust-toolchain.toml (a GNU default host
# would build a different binary). The rustup proxies usually live in ~/.cargo/bin.
_geppio_channel="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$_geppio_root/rust-toolchain.toml")"
export RUSTUP_TOOLCHAIN="${_geppio_channel}-x86_64-pc-windows-msvc"
if ! command -v rustc >/dev/null 2>&1 && [ -d "$HOME/.cargo/bin" ]; then
  PATH="$HOME/.cargo/bin:$PATH"
fi
export RUSTUP_AUTO_INSTALL=0
export CARGO_TERM_COLOR=never
export CARGO_NET_GIT_FETCH_WITH_CLI=true
# Machine limits: bounded parallelism and no incremental caches (they grow without bound).
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
export CARGO_INCREMENTAL=0
export RUST_TEST_THREADS="${RUST_TEST_THREADS:-2}"
# Without these two, the UI framework's build compiles the shaders of its own package, with the
# compiler of the Windows SDK.
unset GPUI_SHADERS_DIR GPUI_FXC_PATH
_geppio_host="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')"
if [ "$_geppio_host" != "x86_64-pc-windows-msvc" ]; then
  echo "scripts/env.sh: expected the x86_64-pc-windows-msvc toolchain, found '${_geppio_host:-none}'." >&2
  echo "Set GEPPIO_TOOLCHAIN_HOME to a folder containing rustup/ and cargo/, or install the MSVC toolchain." >&2
fi
unset _geppio_root _geppio_tc _geppio_host _geppio_channel
