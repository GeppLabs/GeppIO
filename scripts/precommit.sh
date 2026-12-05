#!/usr/bin/env bash
# Checks the staged change before a commit: whitespace errors and a secret scan.
# Usage: bash scripts/precommit.sh   (exit status 0 only when both pass)
# The scanner (gitleaks) is looked up on PATH; scripts/env.sh adds ../toolchains/bin.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
git diff --cached --check
if ! command -v gitleaks >/dev/null 2>&1; then
  echo "scripts/precommit.sh: gitleaks not found on PATH (source scripts/env.sh first)." >&2
  exit 2
fi
gitleaks git --staged --pre-commit --redact --no-banner .
echo "precommit: staged change is clean"
