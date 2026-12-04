#!/usr/bin/env bash
# Downloads the pinned cargo-deny release for Windows, verifies its SHA-256 and puts it on PATH.
# Needs CARGO_DENY_VERSION, CARGO_DENY_SHA256, RUNNER_TEMP and GITHUB_PATH.
set -euo pipefail
destination="$RUNNER_TEMP/cargo-deny"
mkdir -p "$destination"
# Relative names: tar reads a Windows drive path in an archive name as a remote host.
cd "$destination"
name="cargo-deny-${CARGO_DENY_VERSION}-x86_64-pc-windows-msvc"
curl --fail --location --proto '=https' --tlsv1.2 --max-time 120 \
  "https://github.com/EmbarkStudios/cargo-deny/releases/download/${CARGO_DENY_VERSION}/${name}.tar.gz" \
  --output cargo-deny.tar.gz
printf '%s  %s\n' "$CARGO_DENY_SHA256" cargo-deny.tar.gz | sha256sum --check --status
tar -xzf cargo-deny.tar.gz "${name}/cargo-deny.exe"
echo "$destination/${name}" >> "$GITHUB_PATH"
