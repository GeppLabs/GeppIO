#!/usr/bin/env bash
# Runs the application cases, or the timed scenarios, on a separate desktop that is never
# shown (see uitest.ps1).
#   scripts/uitest.sh run [case...] | bless [case...] | list | perf [scenario...] | perf-list
set -euo pipefail
exec powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(cd "$(dirname "$0")" && pwd -W)/uitest.ps1" "$@"
