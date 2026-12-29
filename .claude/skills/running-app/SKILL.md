---
name: running-app
description: Explains how to launch the GeppIO application safely for a check, a capture or a manual look. Use when asked to run, start, try or screenshot the app, to confirm a change in the real application, or to reproduce a bug by hand.
---

# Running the application

Read first: `docs/development/local.md` and the test hooks in `docs/development/testing.md`.

## Rules

- **Disposable profile, always.** Create `geppio-test-<name>` directly under the system temp folder and pass it as `GEPPIO_TEST_PROFILE`. Without it the application uses the owner's real data folder: never run it that way for a check.
- **One instance at a time**, and **no cargo command while it runs.** Build first, then run the built executable.
- **Do not take over the owner's desktop:** keep runs short, do not send input to other windows, close the application when done.
- Remove the test profile folder afterwards.

## Steps (PowerShell)

```powershell
. scripts/env.ps1
cargo build --locked -p geppio
$profile = Join-Path $env:TEMP "geppio-test-$(Get-Random)"
New-Item -ItemType Directory $profile | Out-Null
$env:GEPPIO_TEST_PROFILE = $profile
$env:GEPPIO_TEST_SIZE = '1280x800'
$env:GEPPIO_TEST_TRACE = 'trace.jsonl'
Start-Process -FilePath target\debug\geppio.exe
# ... observe; the state trace is $profile\trace.jsonl (its hover and indicator lines, and
# GEPPIO_TEST_FREEZE, exist only in the automation build) ...
Stop-Process -Name geppio
Remove-Item -Recurse -Force $profile
Remove-Item Env:GEPPIO_TEST_*
```

Use `target\release\geppio.exe` after a release build when timing or appearance matters. Theme, scale, language, reduced motion, a project folder and scripted motion have their own hooks; the sample widgets (`GEPPIO_TEST_SAMPLES=1`) and plugins to see on screen (`GEPPIO_TEST_PLUGINS=panel-form`, their widgets in the catalog under the plugin's name) exist only in the automation build.

To drive the application by element id rather than by hand, use the application cases: build `cargo build --locked --profile uitest -p geppio --features automation` (it lands in `target\uitest\`, beside the normal executable, never over it) and `cargo build --locked -p geppio-uitest`, then run `scripts/uitest.sh run [case...]`, which keeps the test windows on a separate desktop that is never shown. Never start the runner or the test application directly on the desktop in use unless the owner asked to watch: windows that open and take focus interrupt whoever is working on the machine. The runner creates and removes its own profile and quits the application; its captures go to `.local/ui/<run>/`.

## What to report

What you launched (build profile, hooks), what you observed, and what you could not observe. A run you did not do is "not executed", never "passed". Physical acceptance stays with the owner.
