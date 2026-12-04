# PreToolUse hook for shell commands. It runs nothing heavy.
# Machine rule: one cargo command at a time, and no build while the application runs.
# The hook denies a cargo command while another cargo, rustc or application process is
# alive. Processes started by an editor's language server are ignored.
# Any internal error allows the command: a broken hook must never block work.
$ErrorActionPreference = 'Stop'
try {
    $payload = [Console]::In.ReadToEnd() | ConvertFrom-Json
    $command = [string]$payload.tool_input.command
    if ($command -notmatch '(^|[\s;&|(])cargo(\.exe)?\s') { exit 0 }

    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name
    $byId = @{}
    foreach ($p in $all) { $byId[[int]$p.ProcessId] = $p }

    function Test-FromLanguageServer($process) {
        $seen = 0
        $current = $process
        while ($current -and $seen -lt 8) {
            if ($current.Name -like 'rust-analyzer*') { return $true }
            $current = $byId[[int]$current.ParentProcessId]
            $seen++
        }
        return $false
    }

    $busy = @($all | Where-Object {
            ($_.Name -in 'cargo.exe', 'rustc.exe', 'geppio.exe') -and -not (Test-FromLanguageServer $_)
        })
    if ($busy.Count -eq 0) { exit 0 }

    $names = ($busy | ForEach-Object { $_.Name } | Sort-Object -Unique) -join ', '
    $reason = "Machine rule: one cargo command at a time, and no build while the application runs. Still running: $names. Wait for it to finish (do not start a second build), then retry."
    $result = @{
        hookSpecificOutput = @{
            hookEventName            = 'PreToolUse'
            permissionDecision       = 'deny'
            permissionDecisionReason = $reason
        }
    }
    $result | ConvertTo-Json -Depth 4 -Compress
    exit 0
}
catch {
    exit 0
}
