#!/usr/bin/env bash
# Builds the plugin engine's module (src/geppio-plugin-engine/module): the JavaScript engine
# compiled to WebAssembly with the pinned C compiler, then precompiled with the application's
# engine configuration. The application embeds the result, src/geppio-plugin-engine/module/
# engine.cwasm, pinned by its SHA-256 in src/geppio-platform/src/engine/mod.rs. Only a change to
# the engine module or a new version of Rust needs this script; building and testing the
# application never does.
#
#   scripts/engine.sh sdk     fetches the pinned C compiler (the WASI SDK, release 33) into
#                             $GEPPIO_WASI_SDK, by default ../toolchains/wasi-sdk-33 beside the
#                             repository: the archive's SHA-256 is checked before it is unpacked,
#                             only the compiler, the archiver and their headers are kept, every
#                             kept file's SHA-256 is checked, then the archive is removed.
#   scripts/engine.sh check   rebuilds the module and the artefact from the sources and compares
#                             the artefact byte for byte with the one the repository holds, and
#                             that one's SHA-256 with the pin.
#   scripts/engine.sh write   rebuilds them, replaces the repository's artefact and prints the
#                             SHA-256 to pin.
#   scripts/engine.sh fmt     the format of the module's workspace.
#   scripts/engine.sh lint    the format and the lints of the module's workspace (a local step
#                             when the module changes).
#   scripts/engine.sh keys    the cache key of the checks' engine job (`name=value`).
#
# Every cargo command runs in the module's folder with the variables that could change the
# compiler, the linker or their flags removed, and refuses a cargo configuration file that
# would apply there.
#
# Needs the Rust target wasm32-unknown-unknown (rustup target add wasm32-unknown-unknown) and a
# repository path without spaces. Builds in target/engine/.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

sdk_asset="wasi-sdk-33.0-x86_64-windows.tar.gz"
sdk_url="https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-33/$sdk_asset"
sdk_sha256="df14ca2a2127c2d6b6be07e6f5549b3af9c1b3c0112430c200a4749970c59f06"
# What is kept of it (clang 22.1.0, llvm-ar and clang's headers: 269 files): the SHA-256 of
# the list of each file's SHA-256 (`sha256sum --tag`, files in byte order of their paths).
sdk_tree_sha256="f816594b8ddf2cae4b4f85f0f891644077d60b88f240a51b350b7ea4e7f8bfad"
sdk_dir="$(cygpath -u "${GEPPIO_WASI_SDK:-$(dirname "$root")/toolchains/wasi-sdk-33}")"

module="$root/src/geppio-plugin-engine/module"
manifest="$module/Cargo.toml"
artefact="$module/engine.cwasm"
pin_file="$root/src/geppio-platform/src/engine/mod.rs"
out="$root/target/engine"

fail() {
  echo "scripts/engine.sh: $*" >&2
  exit 1
}

sha() { sha256sum "$1" | cut -c1-64; }

# The SHA-256 of the list of the SHA-256 of every file in the folder $1.
tree_sha() {
  (cd "$1" && find . -type f -print | LC_ALL=C sort | xargs -d '\n' sha256sum --tag) |
    sha256sum | cut -c1-64
}

check_sdk() {
  [ -f "$sdk_dir/bin/clang.exe" ] || fail "no C compiler in $sdk_dir (run scripts/engine.sh sdk)"
  [ "$(tree_sha "$sdk_dir")" = "$sdk_tree_sha256" ] ||
    fail "$sdk_dir is not the pinned C compiler (remove it and run scripts/engine.sh sdk)"
}

fetch_sdk() {
  if [ -e "$sdk_dir" ]; then
    check_sdk
    echo "The pinned C compiler is in $sdk_dir."
    return
  fi
  local archive
  archive="$(dirname "$sdk_dir")/$sdk_asset"
  if [ ! -f "$archive" ]; then
    mkdir -p "$(dirname "$archive")"
    curl --fail --location --proto '=https' --tlsv1.2 --max-time 1800 --silent --show-error \
      --output "$archive.part" "$sdk_url"
    mv "$archive.part" "$archive"
  fi
  [ "$(sha "$archive")" = "$sdk_sha256" ] || fail "$archive does not have the pinned SHA-256"
  local unpacking="$sdk_dir.part"
  rm -rf "$unpacking"
  mkdir -p "$unpacking"
  local prefix="${sdk_asset%.tar.gz}"
  tar -xzf "$archive" -C "$unpacking" --strip-components 1 \
    "$prefix/bin/clang.exe" "$prefix/bin/llvm-ar.exe" "$prefix/lib/clang/22/include"
  [ "$(tree_sha "$unpacking")" = "$sdk_tree_sha256" ] ||
    fail "what $archive unpacked is not the pinned C compiler"
  mv "$unpacking" "$sdk_dir"
  rm -f "$archive"
  echo "The pinned C compiler is in $sdk_dir."
}

load_env() {
  # shellcheck source=env.sh
  source "$root/scripts/env.sh"
  # The module holds the standard library of the compiler that builds it, and another `rustc` first
  # in PATH would build another module without a word.
  local wanted found
  wanted="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$root/rust-toolchain.toml" | tr -d '\r')"
  found="$(rustc -V 2>/dev/null | cut -d' ' -f2)"
  if [ -z "$wanted" ] || [ "$found" != "$wanted" ]; then
    echo "scripts/engine.sh: rustc is ${found:-missing}, and rust-toolchain.toml names ${wanted:-no version}." >&2
    exit 1
  fi
}

# The environment variables that could swap the compiler, the linker, a wrapper around them,
# their flags or the build's profile: removed from every cargo command below, so only the
# script's own settings and the verified compiler apply. The jobs limit is kept.
isolated=()
isolate() {
  isolated=()
  local entry name
  while IFS= read -r -d '' entry; do
    name="${entry%%=*}"
    case "$name" in
      CARGO_BUILD_JOBS) ;;
      CC | CC_* | TARGET_CC | HOST_CC | CFLAGS | CFLAGS_* | TARGET_CFLAGS | HOST_CFLAGS | \
        CXX | CXX_* | CXXFLAGS | CXXFLAGS_* | AR | AR_* | TARGET_AR | ARFLAGS | ARFLAGS_* | \
        CRATE_CC_* | CC_SHELL_ESCAPED_FLAGS | RUSTC | RUSTC_* | RUSTFLAGS | RUSTDOCFLAGS | \
        CARGO_ENCODED_* | CARGO_BUILD_* | CARGO_PROFILE_* | CARGO_TARGET_*)
        isolated+=(-u "$name") ;;
    esac
  done < <(env -0)
}

# A cargo configuration file that would apply to a build started in the module's folder (in
# it or a folder above it, or in the cargo home) is refused: it could change the compiler,
# its flags or the build.
refuse_cargo_config() {
  # The folders cargo looks in, as the system names them: the module's, then each one above
  # it up to the drive.
  local folder file
  folder="$(cygpath -m "$module")"
  while :; do
    for file in "$folder/.cargo/config.toml" "$folder/.cargo/config"; do
      [ ! -e "$file" ] || fail "$file would change how cargo builds the module; remove it"
    done
    case "$folder" in
      */*) folder="${folder%/*}" ;;
      *) break ;;
    esac
  done
  local home
  home="$(cygpath -u "${CARGO_HOME:-$HOME/.cargo}")"
  for file in "$home/config.toml" "$home/config"; do
    [ ! -e "$file" ] || fail "$file would change how cargo builds the module; remove it"
  done
}

# Runs cargo in the module's folder in the isolated environment, with `$@` for `env`.
module_cargo() {
  refuse_cargo_config
  isolate
  (cd "$module" && env "${isolated[@]}" "$@")
}

# The folder of the JavaScript engine's binding crate (its C sources and its C library), as
# cargo resolves it for the module's lockfile.
binding_folder() {
  local found
  found="$(module_cargo cargo metadata --locked --format-version 1 --manifest-path "$manifest" |
    grep -o '"manifest_path":"[^"]*rquickjs-sys-0\.15\.0[^"]*Cargo\.toml"' | sort -u)"
  [ "$(printf '%s\n' "$found" | grep -c .)" = 1 ] ||
    fail "cargo does not resolve exactly one copy of the engine's binding crate"
  found="${found#\"manifest_path\":\"}"
  found="${found%\"}"
  found="$(printf '%s' "$found" | sed 's/\\\\/\\/g')"
  dirname "$(cygpath -u "$found")"
}

# Runs the cargo command `$1` for the module (wasm32-unknown-unknown) with the pinned C
# compiler, with the rest of the arguments after the module's; the build folder is $out.
guest_cargo() {
  case "$root" in *' '*) fail "the repository's path contains a space" ;; esac
  check_sdk
  module_cargo cargo fetch --locked --manifest-path "$manifest"
  local sys
  sys="$(binding_folder)"
  [ -d "$sys/vendor/wasi-libc/include" ] || fail "the engine's C sources were not fetched"
  # The engine's build names its two include folders in a verbatim form in which nested
  # includes fail on Windows; unchanged copies are given first, with -I.
  rm -rf "$out/include"
  mkdir -p "$out/include"
  cp -r "$sys/vendor/wasi-libc/include" "$out/include/libc"
  cp -r "$sys/wasm-shim/include" "$out/include/shim"
  local target_w target_m home_w
  target_w="$(cygpath -w "$out")"
  target_m="$(cygpath -m "$out")"
  home_w="$(cygpath -w "${CARGO_HOME:-$HOME/.cargo}")"
  # No path of this machine reaches the module: the C sources' and the Rust sources' paths are
  # rewritten to fixed prefixes, so the module is the same wherever it is built.
  module_cargo \
    CC_wasm32_unknown_unknown="$(cygpath -w "$sdk_dir/bin/clang.exe")" \
    AR_wasm32_unknown_unknown="$(cygpath -w "$sdk_dir/bin/llvm-ar.exe")" \
    CFLAGS_wasm32_unknown_unknown="--no-default-config -I$target_m/include/libc -I$target_m/include/shim -ffile-prefix-map=$target_w=/target -ffile-prefix-map=$target_m=/target" \
    RUSTFLAGS="--remap-path-prefix=$home_w=/cargo --remap-path-prefix=$target_w=/target" \
    SOURCE_DATE_EPOCH=0 \
    CARGO_TARGET_DIR="$target_w" \
    cargo "$1" --locked --target wasm32-unknown-unknown --manifest-path "$manifest" \
      -p geppio-plugin-engine-guest "${@:2}"
}

# Runs the cargo command `$1` for the precompiler (this machine's target), with the rest of the
# arguments after the precompiler's; the build folder is $out.
tool_cargo() {
  module_cargo CARGO_TARGET_DIR="$(cygpath -w "$out")" \
    cargo "$1" --locked --manifest-path "$manifest" -p geppio-plugin-engine-precompile "${@:2}"
}

# The engine's module from its sources, then the artefact, in $out.
build() {
  guest_cargo build --release
  local wasm="$out/wasm32-unknown-unknown/release/geppio_plugin_engine_guest.wasm"
  tool_cargo run --profile tool -- "$(cygpath -w "$wasm")" "$(cygpath -w "$out/engine.cwasm")"
}

# The pin, as `src/geppio-platform/src/engine/mod.rs` writes it; fails when there is none.
pinned() {
  local pin
  pin="$(sed -n 's/^pub const MODULE_SHA256: &str = "\([0-9a-f]\{64\}\)";$/\1/p' "$pin_file")"
  [ "${#pin}" = 64 ] || fail "no SHA-256 pin found in $pin_file"
  echo "$pin"
}

case "${1:-}" in
  sdk)
    fetch_sdk
    ;;
  check)
    load_env
    pin="$(pinned)"
    build
    cmp -s "$out/engine.cwasm" "$artefact" ||
      fail "the artefact rebuilt from the sources differs from $artefact (scripts/engine.sh write)"
    [ "$(sha "$artefact")" = "$pin" ] ||
      fail "$artefact does not have the SHA-256 pinned in $pin_file"
    echo "The engine's artefact is reproduced from its sources byte for byte and is the pinned one."
    ;;
  fmt)
    load_env
    module_cargo cargo fmt --all --check --manifest-path "$manifest"
    ;;
  write)
    load_env
    build
    cp "$out/engine.cwasm" "$artefact"
    echo "Pin in $pin_file: MODULE_SHA256 = \"$(sha "$artefact")\""
    ;;
  lint)
    load_env
    module_cargo cargo fmt --all --check --manifest-path "$manifest"
    guest_cargo clippy --release -- -D warnings
    tool_cargo clippy --all-targets -- -D warnings
    ;;
  keys)
    # The only cache the checks keep for the module's job: the compiler tree, checked again
    # by its digest before every use. Nothing the reproduction compares is cached.
    echo "sdk=$sdk_sha256-$sdk_tree_sha256"
    ;;
  *)
    echo "usage: scripts/engine.sh sdk | check | write | fmt | lint | keys" >&2
    exit 2
    ;;
esac
