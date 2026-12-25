//! What a timed result records about where it ran: the machine (processor, cores, memory,
//! power plan, display refresh rate and scale, load) and the build (version, executable,
//! commit, changed files).
//!
//! The machine's facts come from the system's own tools, read with the user's rights
//! ([`super::tools`]): one PowerShell process that queries the system's management classes,
//! the user's display settings and `powercfg`. A fact that cannot be read is listed under
//! `unknown` with a fixed reason, and the run goes on; the tools' own words go to the console
//! only.
use std::{path::Path, time::SystemTime};

use serde_json::{Map, Value, json};

use super::{fresh, tools};
use crate::Failure;

/// The machine facts, as one PowerShell command line: statements separated by `;`, single
/// quotes only, fixed reasons for what fails, the native tool's output read before the
/// output turns to UTF-8.
const FACTS: &str = "$ErrorActionPreference = 'Stop'; \
    $f = [ordered]@{}; $u = [ordered]@{}; \
    try { $f.power = (& (Join-Path ([Environment]::SystemDirectory) 'powercfg.exe') \
    /getactivescheme | Out-String).Trim() } \
    catch { $u.power_plan = 'powercfg did not answer' }; \
    try { $c = @(Get-CimInstance -ClassName Win32_Processor); $f.processor = $c[0].Name.Trim(); \
    $f.cores = ($c | Measure-Object -Property NumberOfCores -Sum).Sum; \
    $f.logical = ($c | Measure-Object -Property NumberOfLogicalProcessors -Sum).Sum; \
    $f.load = ($c | Measure-Object -Property LoadPercentage -Average).Average } \
    catch { $u.processor = 'the processor query failed' }; \
    try { $f.memory = (Get-CimInstance -ClassName Win32_ComputerSystem).TotalPhysicalMemory } \
    catch { $u.memory_bytes = 'the memory query failed' }; \
    try { $f.refresh = @(Get-CimInstance -ClassName Win32_VideoController | \
    ForEach-Object { $_.CurrentRefreshRate } | Where-Object { $_ }) } \
    catch { $u.refresh_hz = 'the display adapter query failed' }; \
    try { $f.dpi = (Get-ItemProperty -Path 'HKCU:\\Control Panel\\Desktop\\WindowMetrics' \
    -Name AppliedDPI).AppliedDPI } \
    catch { $u.display_scale_percent = 'the display settings hold no applied scale' }; \
    $f.unknown = $u; \
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
    $f | ConvertTo-Json -Compress -Depth 3";

/// The processor's load now, the same way.
const LOAD: &str = "$ErrorActionPreference = 'Stop'; \
    @{ load = (Get-CimInstance -ClassName Win32_Processor | \
    Measure-Object -Property LoadPercentage -Average).Average } | ConvertTo-Json -Compress";

/// The facts a result records, each a value or a reason under `unknown`.
const FACTS_KEPT: &[&str] = &[
    "processor",
    "cores",
    "logical_processors",
    "memory_bytes",
    "load_percent",
    "power_plan",
    "refresh_hz",
    "display_dpi",
    "display_scale_percent",
];

/// The GUID and the name of the power plan in `powercfg /getactivescheme`'s line: the one
/// word shaped as a GUID, and the text in the last parentheses.
pub fn power_plan(line: &str) -> Option<(String, String)> {
    let guid = line.split_whitespace().find(|word| {
        let parts: Vec<&str> = word.split('-').collect();
        parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12])
            && parts
                .iter()
                .all(|p| p.chars().all(|c| c.is_ascii_hexdigit()))
    })?;
    let open = line.rfind('(')?;
    let close = line.rfind(')').filter(|&close| close > open)?;
    Some((guid.to_owned(), line[open + 1..close].trim().to_owned()))
}

/// The facts of the machine from what the facts' PowerShell command answered (`Err`: the
/// fixed reason it gave none): `processor`, `cores`, `logical_processors`, `memory_bytes`,
/// `load_percent` (at the start), `power_plan` (`guid`, `name`), `refresh_hz` (one per
/// display adapter), `display_dpi` and `display_scale_percent` (the user's display scale),
/// and `unknown`: each fact that could not be read, with a fixed reason.
pub fn facts(answer: Result<&Value, &str>) -> Value {
    let mut facts = Map::new();
    let mut unknown = Map::new();
    let read = match answer {
        Err(why) => {
            for key in FACTS_KEPT {
                unknown.insert((*key).to_owned(), json!(why));
            }
            facts.insert("unknown".into(), Value::Object(unknown));
            return Value::Object(facts);
        }
        Ok(read) => read,
    };
    for (key, from) in [
        ("processor", "processor"),
        ("cores", "cores"),
        ("logical_processors", "logical"),
        ("memory_bytes", "memory"),
        ("load_percent", "load"),
    ] {
        facts.insert(key.into(), read[from].clone());
    }
    let refresh = match &read["refresh"] {
        Value::Array(rates) => Value::Array(rates.clone()),
        Value::Null => Value::Array(Vec::new()),
        rate => Value::Array(vec![rate.clone()]),
    };
    facts.insert("refresh_hz".into(), refresh);
    match read["power"].as_str().map(power_plan) {
        Some(Some((guid, name))) => {
            facts.insert("power_plan".into(), json!({"guid": guid, "name": name}));
        }
        Some(None) => {
            unknown.insert(
                "power_plan".into(),
                json!("powercfg answered no plan the runner could read"),
            );
        }
        None => {}
    }
    if let Some(dpi) = read["dpi"].as_u64().filter(|dpi| *dpi > 0) {
        facts.insert("display_dpi".into(), json!(dpi));
        facts.insert("display_scale_percent".into(), json!((dpi * 100 + 48) / 96));
    }
    if let Some(found) = read["unknown"].as_object() {
        for (key, why) in found {
            // Only the fixed reasons the command itself writes.
            if let Some(why) = why.as_str().filter(|why| why.len() <= 80) {
                unknown.insert(key.clone(), json!(why));
            }
        }
    }
    facts.insert("unknown".into(), Value::Object(unknown));
    Value::Object(facts)
}

/// The machine's facts ([`facts`]) and, for the console only, what the tool said when it
/// failed.
pub fn machine() -> (Value, Vec<String>) {
    match tools::powershell(FACTS) {
        Ok(read) => (facts(Ok(&read)), Vec::new()),
        Err(failure) => (
            facts(Err(&failure.reason)),
            vec![format!("{}: {}", failure.reason, failure.detail)],
        ),
    }
}

/// How long all the threads of the process `id` have run until now, in microseconds. Reading it
/// costs that process nothing.
pub fn processor_us(id: u32) -> Result<u64, Failure> {
    let time = format!("(Get-Process -Id {id}).TotalProcessorTime.Ticks / 10");
    let asked = format!("$ErrorActionPreference = 'Stop'; @{{ us = {time} }} | ConvertTo-Json");
    let told = tools::powershell(&asked).map(|told| told["us"].as_f64());
    match told {
        Ok(Some(us)) => Ok(us as u64),
        Ok(None) => Err(Failure::new("the system does not say the processor time")),
        // The tool's own words stay out of a result.
        Err(failure) => Err(Failure::new(failure.reason)),
    }
}

/// The processor's load in percent now, if it can be read.
pub fn load_percent() -> Option<u64> {
    tools::powershell(LOAD).ok()?["load"]
        .as_f64()
        .map(|load| load.round() as u64)
}

/// The most changed files a result lists.
const CHANGED_KEPT: usize = 200;

/// The repository-relative paths of `git status --porcelain`'s lines (`XY path`, or
/// `XY from -> to` for a rename, which gives `to`), at most [`CHANGED_KEPT`].
pub fn changed_paths(porcelain: &str) -> Vec<String> {
    porcelain
        .lines()
        .filter_map(|line| line.get(3..))
        .map(|path| path.rsplit(" -> ").next().unwrap_or(path).trim_matches('"'))
        .filter(|path| !path.is_empty())
        .take(CHANGED_KEPT)
        .map(str::to_owned)
        .collect()
}

/// The build the result was taken on: the workspace version in the root manifest (the
/// executable is not older than it, [`fresh::current`]), the profile, the executable's size
/// and modification time, the commit, whether tracked files differ from it (`clean` or
/// `changed`) and which. For the console only, what a tool said when it failed.
pub fn build(root: &Path, executable: &Path) -> (Value, Vec<String>) {
    let mut console = Vec::new();
    let meta = std::fs::metadata(executable).ok();
    let modified = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    let mut unknown = Map::new();
    let mut failed = |key: &str, failure: tools::ToolError| {
        unknown.insert(key.into(), json!(failure.reason));
        console.push(format!("{}: {}", failure.reason, failure.detail));
    };
    let commit = tools::git(root, &["rev-parse", "HEAD"])
        .map(|commit| commit.trim().to_owned())
        .map_err(|failure| failed("commit", failure))
        .ok();
    let changes = tools::git(root, &["status", "--porcelain", "--untracked-files=no"])
        .map_err(|failure| failed("tree", failure))
        .ok();
    let changed = changes.as_deref().map(changed_paths);
    let tree = changed
        .as_ref()
        .map(|paths| if paths.is_empty() { "clean" } else { "changed" });
    let version = std::fs::read_to_string(root.join("Cargo.toml"))
        .ok()
        .and_then(|manifest| fresh::workspace_version(&manifest));
    if version.is_none() {
        unknown.insert(
            "version".into(),
            json!("the root manifest names no workspace version the runner accepts"),
        );
    }
    let value = json!({
        "version": version,
        "profile": "perf",
        "executable_bytes": meta.map(|m| m.len()),
        "executable_modified_unix_s": modified,
        "commit": commit,
        "tree": tree,
        "changed": changed.filter(|paths| !paths.is_empty()),
        "unknown": unknown,
    });
    (value, console)
}

/// The folders of this machine a result and the console must not show, each with the name
/// that stands for it: the repository at `root`, the temp folder (as given and resolved)
/// and the user's folder. A failure message may hold a path inside them.
pub fn private_places(root: &Path) -> Vec<(String, &'static str)> {
    let shown = |path: &Path| {
        let text = path.display().to_string();
        let plain = text.strip_prefix(r"\\?\").unwrap_or(&text);
        plain.trim_end_matches(['\\', '/']).to_owned()
    };
    let temp = std::env::temp_dir();
    let mut places = vec![(shown(root), "<repository>"), (shown(&temp), "<temp>")];
    if let Ok(resolved) = std::fs::canonicalize(&temp) {
        places.push((shown(&resolved), "<temp>"));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        places.push((shown(Path::new(&home)), "<home>"));
    }
    // A root or a drive alone would replace far more than a folder.
    places.retain(|(place, _)| place.len() > 3);
    places
}
