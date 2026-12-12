#!/usr/bin/env bash
# Removes the build artefacts of the workspace's own crates and of GeppUI's libraries from
# target/, leaving the dependencies' artefacts, so a saved cache does not change with every
# commit.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
[ -d "$root/target" ] || exit 0
find "$root/target" -type d -name incremental -prune -exec rm -rf {} +
for profile in "$root"/target/*/; do
  for kind in deps .fingerprint build; do
    [ -d "$profile$kind" ] || continue
    find "$profile$kind" -maxdepth 1 \( -name 'geppio*' -o -name 'libgeppio*' -o -name 'geppui*' -o -name 'libgeppui*' \
      -o -name 'xtask*' -o -name 'recorded-*' -o -name 'area-*' -o -name 'invariants-*' \) -exec rm -rf {} +
  done
  find "$profile" -maxdepth 1 -type f \( -name 'geppio*' -o -name 'geppui*' -o -name 'xtask*' \) -delete
done
