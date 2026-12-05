#!/usr/bin/env bash
# Checks the staged change before a commit: whitespace errors and a secret scan.
# It runs as the pre-commit hook (scripts/hooks/pre-commit) and can be run by hand:
#   bash scripts/precommit.sh        exit status 0 only when both checks pass
# The scanner (gitleaks) is looked up on PATH, then in ../toolchains/bin beside the repository.
# Never hide this script's exit status behind a pipe.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
git diff --cached --check
scanner="$(command -v gitleaks || true)"
if [ -z "$scanner" ] && [ -x "$root/../toolchains/bin/gitleaks.exe" ]; then
  scanner="$root/../toolchains/bin/gitleaks.exe"
fi
if [ -z "$scanner" ]; then
  echo "precommit: gitleaks not found (PATH or ../toolchains/bin). The commit is refused." >&2
  exit 2
fi
"$scanner" git --staged --pre-commit --redact --no-banner .
echo "precommit: staged change is clean"
