#!/usr/bin/env bash
# Runs the application cases on a separate desktop that is never shown (see uitest.ps1).
#   scripts/uitest.sh run [case...] | bless [case...] | list
set -euo pipefail
exec powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(cd "$(dirname "$0")" && pwd -W)/uitest.ps1" "$@"
