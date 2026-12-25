# Dot-source this file from PowerShell before running cargo:  . scripts/env.ps1
# It selects the MSVC Rust toolchain without relying on any absolute path in the repository.
# Lookup order: $env:GEPPIO_TOOLCHAIN_HOME, then ..\toolchains\rust beside the repository,
# then whatever rustup is already on PATH.
$geppioRoot = Split-Path -Parent $PSScriptRoot
$geppioTc = $env:GEPPIO_TOOLCHAIN_HOME
if (-not $geppioTc) {
    $geppioCandidate = Join-Path (Split-Path -Parent $geppioRoot) 'toolchains\rust'
    if (Test-Path (Join-Path $geppioCandidate 'rustup')) { $geppioTc = (Resolve-Path $geppioCandidate).Path }
}
if ($geppioTc) {
    $env:RUSTUP_HOME = Join-Path $geppioTc 'rustup'
    $env:CARGO_HOME = Join-Path $geppioTc 'cargo'
}
$geppioBin = Join-Path (Split-Path -Parent $geppioRoot) 'toolchains\bin'
if (Test-Path $geppioBin) { $env:PATH = "$((Resolve-Path $geppioBin).Path);$env:PATH" }
# Force the MSVC host for the channel pinned in rust-toolchain.toml (a GNU default host
# would build a different binary). The rustup proxies usually live in ~\.cargo\bin.
$geppioChannel = (Select-String -Path (Join-Path $geppioRoot 'rust-toolchain.toml') -Pattern '^channel = "(.*)"').Matches[0].Groups[1].Value
$env:RUSTUP_TOOLCHAIN = "$geppioChannel-x86_64-pc-windows-msvc"
if (-not (Get-Command rustc -ErrorAction SilentlyContinue)) {
    $geppioUserBin = Join-Path $env:USERPROFILE '.cargo\bin'
    if (Test-Path $geppioUserBin) { $env:PATH = "$geppioUserBin;$env:PATH" }
}
$env:RUSTUP_AUTO_INSTALL = '0'
$env:CARGO_TERM_COLOR = 'never'
$env:CARGO_NET_GIT_FETCH_WITH_CLI = 'true'
# Machine limits: bounded parallelism and no incremental caches (they grow without bound).
if (-not $env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = '4' }
$env:CARGO_INCREMENTAL = '0'
if (-not $env:RUST_TEST_THREADS) { $env:RUST_TEST_THREADS = '2' }
# Without these two, the UI framework's build compiles the shaders of its own package, with the
# compiler of the Windows SDK.
Remove-Item Env:GPUI_SHADERS_DIR, Env:GPUI_FXC_PATH -ErrorAction SilentlyContinue
$geppioHost = ''
if (Get-Command rustc -ErrorAction SilentlyContinue) {
    $geppioHost = ((rustc -vV) | Where-Object { $_ -like 'host: *' }) -replace '^host: ', ''
}
if ($geppioHost -ne 'x86_64-pc-windows-msvc') {
    Write-Warning "scripts/env.ps1: expected the x86_64-pc-windows-msvc toolchain, found '$geppioHost'."
    Write-Warning 'Set GEPPIO_TOOLCHAIN_HOME to a folder containing rustup\ and cargo\, or install the MSVC toolchain.'
}
Remove-Variable geppioRoot, geppioTc, geppioBin, geppioHost, geppioChannel, geppioCandidate, geppioUserBin -ErrorAction SilentlyContinue
