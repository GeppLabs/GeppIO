//! The result of `perf`: progress lines while it runs, a table at the end and the whole
//! result as JSON in `.local/perf/<date>-<version>.json` (the date in UTC; a second result of
//! the same day and version gets `-2`, then `-3`…).
use std::{
    io::Write as _,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use serde_json::{Map, Value, json};

use super::{
    Budget, LATE, MEASURED, Outcome, Run, Scenario, WARMUP,
    drive::{QUIET, STEPS_PER_COMMAND},
    numbers,
    shown::LATE_US,
};
use crate::Failure;

/// What a result records besides its scenarios.
pub struct Context {
    pub started: SystemTime,
    pub took: Duration,
    /// [`super::machine::machine`].
    pub machine: Value,
    /// [`super::machine::build`].
    pub build: Value,
    /// The processor's load when the scenarios ended, if it could be read.
    pub load_after: Option<u64>,
    /// Where the application's windows were.
    pub desktop: &'static str,
}

/// The format of the JSON result; it changes when a field changes meaning or goes.
pub const FORMAT: u64 = 1;

/// The date `YYYY-MM-DD` (UTC) of `seconds` after 1970-01-01.
pub fn date(seconds: u64) -> String {
    // Days to a civil date in the proleptic Gregorian calendar, by eras of 400 years.
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The result's file in `folder`: `<date>-<version>.json`, or with `-2`, `-3`… before the
/// extension when `exists` says the name is taken.
pub fn result_path(
    folder: &Path,
    date: &str,
    version: &str,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    let base = format!("{date}-{version}");
    let mut path = folder.join(format!("{base}.json"));
    let mut n = 2;
    while exists(&path) {
        path = folder.join(format!("{base}-{n}.json"));
        n += 1;
    }
    path
}

fn ms(us: u64) -> String {
    format!("{:.2}", us as f64 / 1000.0)
}

/// What one run measured, in one line: the summary of its samples (with the frames its timed
/// commands painted, against their steps, and those the application drew of its own accord),
/// then its readings (a reading in microseconds by its median).
fn measured(run: &Run) -> String {
    let mut parts = Vec::new();
    if let Some(s) = numbers::summary(&run.samples_us) {
        parts.push(format!(
            "{} samples  p50 {} ms  p95 {} ms  max {} ms",
            s.count,
            ms(s.p50),
            ms(s.p95),
            ms(s.max)
        ));
        if !run.commands.is_empty() {
            let (painted, steps) = run.painted();
            parts.push(format!(
                "painted {painted}/{steps}  own {}",
                run.own_frames()
            ));
        }
    }
    for (name, values) in &run.readings {
        let shown = match (*name, values.as_slice()) {
            ("private_bytes" | "working_set_bytes", [bytes]) => {
                format!("{:.1} MB", *bytes as f64 / 1_000_000.0)
            }
            (name, values) if name.ends_with("_us") && values.len() > 1 => {
                match numbers::percentile(values, 50) {
                    Some(p50) => format!("p50 {} ms", ms(p50)),
                    None => continue,
                }
            }
            (name, [us]) if name.ends_with("_us") => format!("{} ms", ms(*us)),
            _ => values
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        };
        parts.push(format!("{name} {shown}"));
    }
    parts.join("  ")
}

/// The times of `run` to a frame that were taken while frames came late, in one line.
fn late(run: &Run) -> Option<String> {
    let apart = run.late.iter().map(|(_, us)| *us).max()?;
    let names: Vec<&str> = run.late.iter().map(|(name, _)| *name).collect();
    Some(format!(
        "{}: compared with nothing, frames came {} ms apart ({LATE})",
        names.join(", "),
        ms(apart)
    ))
}

/// `n` frame or frames.
fn frames(n: i64) -> String {
    if n.abs() == 1 {
        format!("{n} frame")
    } else {
        format!("{n} frames")
    }
}

/// The line printed when a run ends.
pub fn progress(scenario: &Scenario, run: usize, result: &Result<Run, Failure>) -> String {
    match result {
        Ok(done) => {
            let over = match scenario.budget.breached(done) {
                Some(true) => "  (over its budget)",
                _ => "",
            };
            let late = late(done).map_or_else(String::new, |late| format!("\n  {late}"));
            format!(
                "{} run {run}: {}{over}  ({:.1} s){late}",
                scenario.name,
                measured(done),
                done.took.as_secs_f64()
            )
        }
        Err(failure) => format!("{} run {run}: FAILED\n  {failure}", scenario.name),
    }
}

/// The machine and the build, before the scenarios run.
pub fn header(machine: &Value, build: &Value) -> Vec<String> {
    let text = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => "unknown".to_owned(),
        other => other.to_string(),
    };
    vec![
        format!(
            "machine: {}, {} cores ({} logical), {} bytes of memory, power plan {}, refresh {} Hz, load {}%",
            text(&machine["processor"]),
            text(&machine["cores"]),
            text(&machine["logical_processors"]),
            text(&machine["memory_bytes"]),
            text(&machine["power_plan"]["name"]),
            text(&machine["refresh_hz"]),
            text(&machine["load_percent"]),
        ),
        format!(
            "build: {} ({}), commit {} ({})",
            text(&build["version"]),
            text(&build["profile"]),
            text(&build["commit"]),
            text(&build["tree"]),
        ),
    ]
}

/// The table: one line per run of each scenario, its budget and where it ended, and every
/// note worth reading (a command whose `painted` differs from its steps, frames the
/// application drew of its own accord, frames that came late, what the scenario found).
pub fn table(outcomes: &[Outcome]) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        format!("{:<20} {:<4} result", "scenario", "run"),
    ];
    for outcome in outcomes {
        let scenario = outcome.scenario;
        let verdict = outcome.verdict().text();
        if outcome.runs.is_empty() {
            lines.push(format!("{:<20} {:<4} {verdict}", scenario.name, "-"));
            continue;
        }
        for (index, run) in outcome.runs.iter().enumerate() {
            let what = match run {
                Ok(run) => measured(run),
                Err(_) => "could not be driven".to_owned(),
            };
            lines.push(format!("{:<20} {:<4} {what}", scenario.name, index + 1));
        }
        lines.push(format!(
            "{:<20} {:<4} budget {}: {verdict}",
            "",
            "",
            scenario.budget.text()
        ));
        let mut noted: Vec<&String> = Vec::new();
        for run in outcome.runs.iter().flatten() {
            if let Some(late) = late(run) {
                lines.push(format!("{:<25} {late}", ""));
            }
            for note in &run.notes {
                if !noted.contains(&note) {
                    noted.push(note);
                    lines.push(format!("{:<25} {note}", ""));
                }
            }
            for command in &run.commands {
                if command.painted != command.steps {
                    lines.push(format!(
                        "{:<25} painted {} in {} steps ({}): some samples hold more than one draw",
                        "", command.painted, command.steps, command.what
                    ));
                }
                if command.own != 0 {
                    lines.push(format!(
                        "{:<25} {} of its own accord around {}",
                        "",
                        frames(command.own),
                        command.what
                    ));
                }
            }
        }
    }
    lines
}

fn run_json(budget: &Budget, run: &Result<Run, Failure>) -> Value {
    let run = match run {
        Err(failure) => return json!({"ok": false, "failure": failure.0}),
        Ok(run) => run,
    };
    let summary = numbers::summary(&run.samples_us)
        .map(|s| json!({"count": s.count, "p50_us": s.p50, "p95_us": s.p95, "max_us": s.max}));
    let commands: Vec<Value> = run
        .commands
        .iter()
        .map(|c| {
            json!({
                "what": c.what,
                "steps": c.steps,
                "painted": c.painted,
                "frames": c.frames,
                "fixed": c.fixed,
                "own": c.own,
                "settled_ms": c.settled_ms,
            })
        })
        .collect();
    let readings: Map<String, Value> = run
        .readings
        .iter()
        .map(|(name, values)| ((*name).to_owned(), json!(values)))
        .collect();
    let late: Map<String, Value> = run
        .late
        .iter()
        .map(|(name, us)| ((*name).to_owned(), json!(us)))
        .collect();
    json!({
        "ok": true,
        "took_s": run.took.as_secs_f64(),
        "launch": run.launch,
        "warmup_us": run.warmup_us,
        "samples_us": run.samples_us,
        "summary": summary,
        "commands": commands,
        "own_frames_at_least": run.own_frames(),
        "readings": readings,
        "pace_us": run.pace_us,
        "late_us": late,
        "notes": run.notes,
        "over_budget": budget.breached(run),
    })
}

fn budget_json(budget: &Budget) -> Value {
    match budget {
        Budget::P95Us(us) => json!({"p95_us_at_most": us}),
        Budget::P50Us(us) => json!({"p50_us_at_most": us}),
        Budget::Frames(n) => json!({"frames_at_most": n}),
        Budget::Unset(why) => json!({"none": why}),
    }
}

/// The whole result as JSON.
pub fn json(context: &Context, outcomes: &[Outcome]) -> Value {
    let started = context
        .started
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut machine = context.machine.clone();
    machine["load_percent_after"] = json!(context.load_after);
    let scenarios: Vec<Value> = outcomes
        .iter()
        .map(|outcome| {
            let s = outcome.scenario;
            json!({
                "name": s.name,
                "budget_id": s.budget_id,
                "covers": s.covers,
                "budget": budget_json(&s.budget),
                "verdict": outcome.verdict().text(),
                "runs": outcome.runs.iter().map(|run| run_json(&s.budget, run)).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "kind": "geppio-perf-result",
        "format": FORMAT,
        "date": date(started),
        "started_unix_s": started,
        "took_s": context.took.as_secs_f64(),
        "build": context.build,
        "machine": machine,
        "method": {
            "warmup_samples": WARMUP,
            "measured_samples": MEASURED,
            "percentiles": "nearest rank",
            "rest": format!(
                "before each timed command: wait_idle, then stats until the frame count stayed \
                 the same for {} ms; after it: no idle wait (it draws), stats until the frame \
                 count stayed the same for {} ms",
                QUIET.as_millis(),
                QUIET.as_millis()
            ),
            "quiet_ms": QUIET.as_millis() as u64,
            "own_frames": "at least: the frames between the readings around a timed command \
                less its steps, the frames painted inside its samples and the fixed frames of \
                its own pointer moves; a frame drawn more than quiet_ms after the one before \
                it falls between two commands and is in no count",
            "steps_per_command_at_most": STEPS_PER_COMMAND,
            "late": format!(
                "the times to a frame taken while the window's frames came more than {} ms \
                 apart, measured at rest just before the input: late_us holds their names and \
                 how far apart the frames came at most; they are compared with nothing. \
                 pace_us: how far apart they came at the last rest",
                LATE_US / 1000
            ),
            "rerun": "a scenario over its budget runs once more; both runs are kept",
            "launch": {
                "size": crate::launch::SIZE,
                "zoom": 1.0,
                "theme": "light",
                "language": "pt-BR",
                "reduced_motion": "on, unless a run's launch says otherwise",
                "hooks": "none, unless a run's launch names them",
                "profile": "a new disposable profile per launch",
            },
            "desktop": context.desktop,
        },
        "scenarios": scenarios,
    })
}

/// `text` with every `from` replaced by `to`; with `any_case`, ASCII letters match in either
/// case (file names on Windows).
fn replace(text: &str, from: &str, to: &str, any_case: bool) -> String {
    let (hay, needle) = (text.as_bytes(), from.as_bytes());
    if needle.is_empty() {
        return text.to_owned();
    }
    let same = |a: &[u8]| {
        if any_case {
            a.eq_ignore_ascii_case(needle)
        } else {
            a == needle
        }
    };
    let mut out = String::with_capacity(text.len());
    let (mut start, mut at) = (0, 0);
    while at + needle.len() <= hay.len() {
        let end = at + needle.len();
        if text.is_char_boundary(at) && text.is_char_boundary(end) && same(&hay[at..end]) {
            out.push_str(&text[start..at]);
            out.push_str(to);
            start = end;
            at = end;
        } else {
            at += 1;
        }
    }
    out.push_str(&text[start..]);
    out
}

/// `text` with each folder of `private` replaced by the name it stands for (`<home>`), the
/// longest folder first, in each way it can be written: with `\`, with `/`, and as JSON
/// escapes `\`; on Windows, in any letter case.
pub fn redact(text: &str, private: &[(String, &str)]) -> String {
    let mut places: Vec<&(String, &str)> = private.iter().filter(|(p, _)| !p.is_empty()).collect();
    places.sort_by_key(|(place, _)| std::cmp::Reverse(place.len()));
    let mut text = text.to_owned();
    for (place, name) in places {
        for form in [
            place.replace('\\', "\\\\"),
            place.clone(),
            place.replace('\\', "/"),
        ] {
            text = replace(&text, &form, name, cfg!(windows));
        }
    }
    text
}

/// Refuses `path` when it exists as anything but a plain folder (a link or a junction).
fn plain_folder(path: &Path) -> Result<(), Failure> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => Err(Failure::new(format!(
            "{} is not a plain folder; remove it by hand",
            path.display()
        ))),
        _ => Ok(()),
    }
}

/// Writes the result into `folder` (created when missing, refused when it or its parent is a
/// link), with the machine's own folders of `private` replaced by their names, in a new file
/// that never replaces another; returns its path.
pub fn write(
    folder: &Path,
    context: &Context,
    outcomes: &[Outcome],
    private: &[(String, &str)],
) -> Result<PathBuf, Failure> {
    let value = json(context, outcomes);
    let date = value["date"].as_str().unwrap_or("unknown").to_owned();
    let version = value["build"]["version"]
        .as_str()
        .unwrap_or("unknown")
        .to_owned();
    let text = serde_json::to_string_pretty(&value)
        .map_err(|e| Failure::new(format!("the result as JSON: {e}")))?;
    let text = redact(&text, private) + "\n";
    if let Some(parent) = folder.parent() {
        plain_folder(parent)?;
    }
    plain_folder(folder)?;
    std::fs::create_dir_all(folder)
        .map_err(|e| Failure::new(format!("{}: {e}", folder.display())))?;
    plain_folder(folder)?;
    let taken = |path: &Path| std::fs::symlink_metadata(path).is_ok();
    for _ in 0..1000 {
        let path = result_path(folder, &date, &version, taken);
        let opened = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        match opened {
            Ok(mut file) => {
                return file
                    .write_all(text.as_bytes())
                    .map(|()| path.clone())
                    .map_err(|e| Failure::new(format!("{}: {e}", path.display())));
            }
            // Another run took the name meanwhile: the next one.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(Failure::new(format!("{}: {e}", path.display()))),
        }
    }
    Err(Failure::new(format!(
        "{}: no free name for the result",
        folder.display()
    )))
}
