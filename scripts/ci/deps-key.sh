#!/usr/bin/env bash
# Prints `toolchain=<hash>` and `key=<toolchain hash>-<dependency hash>` for the CI caches.
# The dependency hash covers only lockfile entries that have a `source`, so the workspace's
# own crates (and therefore its version) do not change the key, and the build profiles of the
# root manifest, which change how every dependency is compiled.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
hash() { sha256sum | cut -c1-16; }
dependencies() {
  awk 'BEGIN { RS = ""; ORS = "\n\n" } /\nsource = / { print }' "$1"
}
# From the first `[profile.` table to the end of the manifest (the profiles come last).
profiles() {
  awk '/^\[profile\./ { found = 1 } found { print }' "$1"
}
toolchain="$(hash < "$root/rust-toolchain.toml")"
deps="$( { dependencies "$root/Cargo.lock"; dependencies "$root/examples/geppui-consumer/Cargo.lock"; profiles "$root/Cargo.toml"; } | hash)"
echo "toolchain=$toolchain"
echo "key=$toolchain-$deps"
