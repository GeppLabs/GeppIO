#!/usr/bin/env bash
# Prints `commit=<commit>`, the GeppUI commit xtask/geppui-commit.txt records, for the CI jobs
# that check GeppUI out at that commit beside GeppIO. Fails unless the file holds exactly one
# value line after its `#` comment lines: 64 lowercase hexadecimal digits.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
record="$root/xtask/geppui-commit.txt"
values="$(tr -d '\r' < "$record" | grep -v -e '^#' -e '^[[:space:]]*$' || true)"
if [[ ! "$values" =~ ^[0-9a-f]{64}$ ]]; then
  echo "xtask/geppui-commit.txt must hold one GeppUI commit: 64 lowercase hexadecimal digits" >&2
  exit 1
fi
echo "commit=$values"
