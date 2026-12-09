# Runs the application cases and the timed scenarios (geppio-uitest) on a separate desktop of
# the same Windows session that is never shown, so the windows they open neither appear on nor
# take focus from the desktop in use. Use this instead of starting the runner directly whenever
# someone is working on the machine.
#
#   scripts/uitest.ps1 run [case...]      compare with the baselines
#   scripts/uitest.ps1 bless [case...]    rewrite the baselines
#   scripts/uitest.ps1 list
#   scripts/uitest.ps1 perf [scenario...] the timed scenarios on the optimised test build
#   scripts/uitest.ps1 perf-list
#
# Build first (the runner builds nothing):
#   cargo build --locked --profile uitest -p geppio --features automation   (run, bless)
#   cargo build --locked --profile perf -p geppio --features automation     (perf)
#   cargo build --locked -p geppio-uitest
#
# The runner's output is printed when it ends and kept in .local/ui/last-run.txt.
# Exit status: the runner's own (0 passed, 1 a case failed or differs, 2 it could not run);
# 3 when this script could not create the desktop or start the runner, or the run timed out.
# The run is ended after this long (the runner has its own, much shorter, bounds per step).
$TimeoutSeconds = 1800
$RunnerArguments = @($args)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$runner = Join-Path $root 'target\debug\geppio-uitest.exe'
if (-not (Test-Path -LiteralPath $runner)) {
    Write-Output "uitest: $runner not found; build it with: cargo build --locked -p geppio-uitest"
    exit 3
}
foreach ($argument in $RunnerArguments) {
    if ($argument -notmatch '^[A-Za-z0-9@_-]+$') {
        Write-Output "uitest: unexpected argument '$argument'"
        exit 3
    }
}
$outputFolder = Join-Path $root '.local\ui'
New-Item -ItemType Directory -Force -Path $outputFolder | Out-Null
$output = Join-Path $outputFolder 'last-run.txt'
if (Test-Path -LiteralPath $output) { Remove-Item -LiteralPath $output -Force -Confirm:$false }

$source = @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class GeppioTestDesktop
{
    [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr CreateDesktopW(string name, IntPtr device, IntPtr devmode, int flags, uint access, IntPtr security);

    [DllImport("user32.dll", SetLastError = true)]
    static extern bool CloseDesktop(IntPtr desktop);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct STARTUPINFO
    {
        public int cb;
        public string lpReserved;
        public string lpDesktop;
        public string lpTitle;
        public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
        public short wShowWindow, cbReserved2;
        public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct PROCESS_INFORMATION
    {
        public IntPtr hProcess, hThread;
        public int dwProcessId, dwThreadId;
    }

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateProcessW(string app, StringBuilder commandLine, IntPtr processAttributes,
        IntPtr threadAttributes, bool inheritHandles, uint flags, IntPtr environment, string directory,
        ref STARTUPINFO startup, out PROCESS_INFORMATION process);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool GetExitCodeProcess(IntPtr process, out uint code);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool TerminateProcess(IntPtr process, uint code);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool CloseHandle(IntPtr handle);

    const uint GENERIC_ALL = 0x10000000;
    const uint CREATE_NO_WINDOW = 0x08000000;

    // Runs `application` with `commandLine` on the desktop `name`; its exit code, or -1 (no
    // desktop), -2 (the process did not start), -3 (timed out and ended).
    public static int Run(string name, string application, string commandLine, string directory,
        int timeoutMilliseconds)
    {
        IntPtr desktop = CreateDesktopW(name, IntPtr.Zero, IntPtr.Zero, 0, GENERIC_ALL, IntPtr.Zero);
        if (desktop == IntPtr.Zero) { return -1; }
        try
        {
            STARTUPINFO startup = new STARTUPINFO();
            startup.cb = Marshal.SizeOf(typeof(STARTUPINFO));
            startup.lpDesktop = "winsta0\\" + name;
            PROCESS_INFORMATION process;
            StringBuilder line = new StringBuilder(commandLine);
            if (!CreateProcessW(application, line, IntPtr.Zero, IntPtr.Zero, false, CREATE_NO_WINDOW,
                    IntPtr.Zero, directory, ref startup, out process))
            {
                return -2;
            }
            try
            {
                if (WaitForSingleObject(process.hProcess, (uint)timeoutMilliseconds) != 0)
                {
                    TerminateProcess(process.hProcess, 3);
                    return -3;
                }
                uint code;
                GetExitCodeProcess(process.hProcess, out code);
                return (int)code;
            }
            finally
            {
                CloseHandle(process.hThread);
                CloseHandle(process.hProcess);
            }
        }
        finally
        {
            CloseDesktop(desktop);
        }
    }
}
'@
Add-Type -TypeDefinition $source -Language CSharp

# A process on another desktop has no console here: its output goes to the file. The system's
# own command interpreter, by its full path, is the program started and the line's first word.
$shell = Join-Path ([Environment]::SystemDirectory) 'cmd.exe'
$line = '"' + $shell + '" /d /c ""' + $runner + '" ' + ($RunnerArguments -join ' ') + ' > "' + $output + '" 2>&1"'
# The runner records where the application's windows were (it removes every GEPPIO_ variable
# from the application's environment).
$env:GEPPIO_UITEST_DESKTOP = 'separate'
$code = [GeppioTestDesktop]::Run('geppio-uitest', $shell, $line, $root, $TimeoutSeconds * 1000)
if (Test-Path -LiteralPath $output) { Get-Content -LiteralPath $output }
if ($code -eq -3) {
    # Timed out: end what the run left behind, only these test programs, by their exact paths.
    $leftBehind = @(
        (Join-Path $root 'target\uitest\geppio.exe'),
        (Join-Path $root 'target\perf\geppio.exe'),
        $runner
    )
    Get-Process -Name geppio, geppio-uitest -ErrorAction SilentlyContinue |
        Where-Object { $path = $_.Path; $path -and ($leftBehind | Where-Object { [string]::Equals($_, $path, [System.StringComparison]::OrdinalIgnoreCase) }) } |
        Stop-Process -Force -Confirm:$false
}
if ($code -lt 0) {
    Write-Output "uitest: could not run on the separate desktop (code $code)"
    exit 3
}
exit $code
