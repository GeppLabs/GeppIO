# PostToolUse hook for file edits. It only reads the edited file and adds a reminder to the
# conversation when the edit breaks a repository rule that is cheap to detect:
#   1. `unsafe`, FFI or a lowered `unsafe_code` lint outside the platform crate
#      (`src/geppio-platform/`);
#   2. an absolute machine path in a tracked text file (tests excluded);
#   3. a file that grew past the hard size limit, or grew while above the target of 500 lines
#      of code.
# It never blocks and never runs a build. Any internal error is ignored.
$ErrorActionPreference = 'Stop'
try {
    $payload = [Console]::In.ReadToEnd() | ConvertFrom-Json
    $path = [string]$payload.tool_input.file_path
    if (-not $path -or -not (Test-Path -LiteralPath $path -PathType Leaf)) { exit 0 }

    $root = $env:CLAUDE_PROJECT_DIR
    if (-not $root) { exit 0 }
    $full = [System.IO.Path]::GetFullPath($path)
    $rootFull = [System.IO.Path]::GetFullPath($root).TrimEnd('\') + '\'
    if (-not $full.StartsWith($rootFull, [System.StringComparison]::OrdinalIgnoreCase)) { exit 0 }
    $relative = $full.Substring($rootFull.Length).Replace('\', '/')
    if ($relative -match '^(\.local|target|\.git)/') { exit 0 }

    $extension = [System.IO.Path]::GetExtension($full).ToLowerInvariant()
    $textKinds = '.rs', '.toml', '.md', '.yml', '.yaml', '.json', '.ps1', '.sh'
    if ($extension -notin $textKinds) { exit 0 }

    $lines = [System.IO.File]::ReadAllLines($full)
    $notes = New-Object System.Collections.Generic.List[string]

    if ($extension -eq '.rs') {
        $isPlatform = $relative -match '^src/geppio-platform/'
        if (-not $isPlatform) {
            $hit = $lines | Where-Object {
                $_ -notmatch '^\s*//' -and $_ -match '(\bunsafe\s*(\{|fn|impl|extern)|\bextern\s+"|#\[\s*(no_mangle|link|export_name)|\b(allow|warn|expect)\s*\([^)]*\bunsafe_code\b)'
            } | Select-Object -First 1
            if ($hit) {
                $notes.Add("$relative contains unsafe code or FFI, or lowers the unsafe_code lint. Only the platform crate (src/geppio-platform) may; move it there behind a safe, typed function (docs/architecture/crates.md).")
            }
        }
        # Lines of code as `check size` counts them (xtask/src/size): not blank, not a `//`
        # comment, up to the first line that is exactly `#[cfg(test)]`, unless the next line
        # that is not an attribute or a comment declares a module without a body: then those
        # lines are skipped and the count goes on.
        $countCode = {
            param($all)
            $all = @($all)
            $count = 0
            $index = 0
            while ($index -lt $all.Count) {
                $line = [string]$all[$index]
                $index++
                if ($line -ceq '#[cfg(test)]') {
                    while ($index -lt $all.Count -and $all[$index] -match '^\s*(#\[|//)') { $index++ }
                    if ($index -lt $all.Count -and $all[$index] -cmatch '^\s*(pub(\([^)]*\)\s*|\s+))?mod\s+[^\W\d]\w*\s*;\s*$') {
                        $index++
                        continue
                    }
                    break
                }
                if ($line.Trim() -ne '' -and $line -notmatch '^\s*//') { $count++ }
            }
            $count
        }
        $isTestFile = $relative -cmatch '(^|/)tests/' -or $relative -cmatch '(^|/)(tests|tests_[^/]+|[^/]+_tests)\.rs$'
        $codeLines = & $countCode $lines
        if ($codeLines -gt 500 -and -not $isTestFile) {
            # Compare with the committed version: only growth earns a reminder.
            $before = 0
            $ErrorActionPreference = 'Continue'
            $committed = & cmd.exe /c "git -C `"$root`" show `"HEAD:$relative`" 2>nul"
            if ($LASTEXITCODE -eq 0 -and $committed) {
                $before = & $countCode $committed
            }
            $ErrorActionPreference = 'Stop'
            if ($codeLines -gt $before -and $codeLines -gt 800) {
                $notes.Add("$relative now has $codeLines lines of code (it had $before). The hard limit is 800 and larger files may only shrink (docs/development/modules.md): move the new code to its own module.")
            }
            elseif ($codeLines -gt $before) {
                $notes.Add("$relative now has $codeLines lines of code (it had $before), above the target of 500. List it in the delivery with its one responsibility, or move code that is a responsibility of its own to its own module; never split a file only to pass the count (docs/development/modules.md).")
            }
        }
    }
    else {
        $drivePath = $lines | Where-Object { $_ -match '(?i)\b[a-z]:\\(dev|users)\\' } | Select-Object -First 1
        if ($drivePath) {
            $notes.Add("$relative contains an absolute machine path. Tracked files must not depend on where the repository or the toolchain lives.")
        }
    }

    if ($notes.Count -eq 0) { exit 0 }
    $result = @{
        hookSpecificOutput = @{
            hookEventName     = 'PostToolUse'
            additionalContext = ($notes -join ' ')
        }
    }
    $result | ConvertTo-Json -Depth 4 -Compress
    exit 0
}
catch {
    exit 0
}
