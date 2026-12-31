//! `perf`: the timed scenarios of the performance budgets, run on the optimised test build
//! (`target/perf/geppio.exe`) through the measuring commands of the automation channel. Each
//! scenario starts the application on disposable folders, reaches its state by element id,
//! takes its samples and reports them; the table goes to standard output and the whole
//! result to `.local/perf/<date>-<version>.json`.
//!
//! - [`catalog`]: the scenarios, in run order, and choosing them by name.
//! - [`scenarios`]: what each scenario does; [`shown`], those timed from an input to the
//!   frame that shows its result (a save to its Git result, a file opened to its text);
//!   [`explorer`], the Explorer's large project (a folder of 20,000 files listed and
//!   scrolled, a file created and renamed in it, the memory of the nodes it holds, and a tree
//!   at the Explorer's ceiling listed, refreshed, unfolded and scrolled); [`follow`], what
//!   another program does: it writes the file of an open tab, changes a folder of the tree or a
//!   file of a repository, or builds in a folder that Git ignores; [`plugins`], the areas of
//!   plugins.
//! - [`drive`]: a timed command between two `stats` readings at rest, and what scenarios
//!   share.
//! - [`fixtures`]: the generated projects.
//! - [`numbers`]: percentiles, the frames an application drew of its own accord, scroll plans.
//! - [`fresh`]: whether the build may be timed (not older than its files, with the channel).
//! - [`machine`] and [`tools`]: the machine and the build, read with the system's own tools.
//! - [`report`]: the table and the JSON result, with the machine's folders hidden.
//!
//! Budgets are compared, never enforced: a scenario over its budget runs once more and both
//! runs are kept, and the command does not fail on a breach. Times to a frame taken while frames
//! came late ([`shown::LATE_US`]) are compared with nothing. `docs/development/testing.md`,
//! "Timed runs", describes how to use it.
pub mod catalog;
pub mod drive;
pub mod explorer;
pub mod fixtures;
pub mod follow;
pub mod fresh;
pub mod machine;
pub mod numbers;
pub mod plugins;
pub mod report;
pub mod scenarios;
pub mod shown;
pub mod tools;

use std::{
    path::Path,
    time::{Duration, Instant, SystemTime},
};

use serde_json::Value;

pub use catalog::{SCENARIOS, list, select};

use crate::{Failure, paths};

/// What a scenario's samples or readings must stay within.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Budget {
    /// The 95th percentile of the samples, in microseconds, at most this.
    P95Us(u64),
    /// The median of the samples, in microseconds, at most this.
    P50Us(u64),
    /// The reading `frames` at most this.
    Frames(u64),
    /// No budget the runner can compare with yet, and why.
    Unset(&'static str),
}

impl Budget {
    /// The budget in a few words.
    pub fn text(&self) -> String {
        let ms = |us: u64| us as f64 / 1000.0;
        match self {
            Self::P95Us(us) => format!("p95 <= {} ms", ms(*us)),
            Self::P50Us(us) => format!("p50 <= {} ms", ms(*us)),
            Self::Frames(n) => format!("{n} frames"),
            Self::Unset(_) => "none".to_owned(),
        }
    }

    /// Whether `run` is over this budget; `None` when there is nothing to compare, as with
    /// samples taken while frames came late ([`Run::samples_late`]).
    pub fn breached(&self, run: &Run) -> Option<bool> {
        let summary = numbers::summary(&run.samples_us).filter(|_| !run.samples_late());
        match self {
            Self::P95Us(limit) => summary.map(|s| s.p95 > *limit),
            Self::P50Us(limit) => summary.map(|s| s.p50 > *limit),
            Self::Frames(limit) => run
                .reading("frames")
                .and_then(|values| values.first())
                .map(|frames| frames > limit),
            Self::Unset(_) => None,
        }
    }
}

/// How a scenario runs.
#[derive(Clone, Copy)]
pub enum Drive {
    /// Starts the given executable and returns one run.
    Run(fn(&Path) -> Result<Run, Failure>),
    /// It cannot run on this tree, and why.
    NotExecutable(&'static str),
}

/// One timed scenario of the Issue's budgets.
#[derive(Clone, Copy)]
pub struct Scenario {
    /// Its name on the command line (`t1-typing`).
    pub name: &'static str,
    /// The budget it measures (`T1`): naming it (`t1`) selects every scenario of the budget.
    pub budget_id: &'static str,
    /// What it does, in one line.
    pub covers: &'static str,
    pub budget: Budget,
    /// The samples a run sets aside and keeps, when it is sampled: a run that keeps other
    /// numbers fails.
    pub samples: Option<(usize, usize)>,
    pub drive: Drive,
}

/// One timed command and the frames around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timed {
    pub what: String,
    /// Its steps, one sample each.
    pub steps: u64,
    /// The frames painted inside its samples, as the channel counted them.
    pub painted: u64,
    /// The frames between the `stats` readings before and after it.
    pub frames: u64,
    /// The frames its own pointer moves draw outside the samples.
    pub fixed: u64,
    /// At least this many frames the application drew of its own accord
    /// ([`numbers::own_frames`]).
    pub own: i64,
    /// How long after it the frames took to stop ([`drive::quiet`]), in milliseconds.
    pub settled_ms: u64,
}

/// What one run of a scenario measured.
#[derive(Clone, Debug, Default)]
pub struct Run {
    /// What its application started with ([`drive::conditions`]).
    pub launch: Value,
    /// Samples taken and set aside before the measured ones, in microseconds.
    pub warmup_us: Vec<u64>,
    /// The measured samples, in microseconds.
    pub samples_us: Vec<u64>,
    pub commands: Vec<Timed>,
    /// Other numbers, each with its name and unit in the name (`private_bytes`).
    pub readings: Vec<(&'static str, Vec<u64>)>,
    /// How far apart the window's frames came the last time it was at rest, in microseconds
    /// ([`drive::at_rest`]).
    pub pace_us: u64,
    /// The times to a frame taken while frames came late ([`shown::LATE_US`]): the name of their
    /// reading, or [`SAMPLES`], and how far apart the frames came at most, in microseconds.
    pub late: Vec<(&'static str, u64)>,
    /// What the scenario did and anything it found worth saying.
    pub notes: Vec<String>,
    pub took: Duration,
}

impl Run {
    /// The reading `name`, if the run has it.
    pub fn reading(&self, name: &str) -> Option<&[u64]> {
        self.readings
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, values)| values.as_slice())
    }

    /// The painted frames and the steps of all its timed commands.
    pub fn painted(&self) -> (u64, u64) {
        self.commands
            .iter()
            .fold((0, 0), |(p, s), c| (p + c.painted, s + c.steps))
    }

    /// At least this many frames the application drew of its own accord around its timed
    /// commands.
    pub fn own_frames(&self) -> i64 {
        self.commands.iter().map(|c| c.own).sum()
    }

    /// Whether its samples are times to a frame and some were taken while frames came late.
    pub fn samples_late(&self) -> bool {
        self.late.iter().any(|(name, _)| *name == SAMPLES)
    }
}

/// The name of the samples in [`Run::late`].
pub const SAMPLES: &str = "samples";
/// What frames that come late say.
pub const LATE: &str = "the display may be asleep";

/// Where a scenario ended. `own` is the frames the deciding run's application drew of its
/// own accord around its timed commands (at least), which a verdict always says when they
/// are not zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    NotExecutable(&'static str),
    /// A run could not be driven, or kept other samples than the scenario takes.
    Failed(String),
    /// Ran, with no budget to compare yet.
    Ran {
        why: &'static str,
        own: i64,
    },
    /// Its samples are times to a frame and some were taken while frames came late: they are
    /// compared with nothing, neither its budget nor another result.
    Late {
        own: i64,
    },
    Within {
        own: i64,
    },
    /// Over its budget once, within it on the rerun.
    WithinOnRerun {
        own: i64,
    },
    /// Over its budget in both runs.
    Over {
        own: i64,
    },
    /// Over its budget in its only run.
    OverOnce {
        own: i64,
    },
}

impl Verdict {
    /// The verdict in a few words, for the table and the result.
    pub fn text(&self) -> String {
        let (text, own) = match self {
            Self::NotExecutable(why) => return format!("not executable: {why}"),
            Self::Failed(why) => return format!("FAILED: {why}"),
            Self::Ran { why, own } => (format!("not compared ({why})"), *own),
            Self::Late { own } => (format!("not compared (frames came late: {LATE})"), *own),
            Self::Within { own } => ("within".to_owned(), *own),
            Self::WithinOnRerun { own } => ("over, then within on the rerun".to_owned(), *own),
            Self::Over { own } => ("OVER in both runs".to_owned(), *own),
            Self::OverOnce { own } => ("OVER in its only run (not run again)".to_owned(), *own),
        };
        match own {
            0 => text,
            1 => format!("{text}, at least 1 frame of its own accord"),
            n => format!("{text}, at least {n} frames of its own accord"),
        }
    }
}

/// A scenario and its runs: one, or two when the first was over its budget.
pub struct Outcome {
    pub scenario: &'static Scenario,
    pub runs: Vec<Result<Run, Failure>>,
}

impl Outcome {
    pub fn verdict(&self) -> Verdict {
        if let Drive::NotExecutable(why) = self.scenario.drive {
            return Verdict::NotExecutable(why);
        }
        let mut breaches = Vec::new();
        let (mut own, mut late) = (0, false);
        for run in &self.runs {
            match run {
                Err(failure) => return Verdict::Failed(first_line(&failure.0)),
                Ok(run) => {
                    breaches.push(self.scenario.budget.breached(run));
                    own = run.own_frames();
                    late |= run.samples_late();
                }
            }
        }
        match (self.scenario.budget, breaches.as_slice()) {
            (_, []) => Verdict::Failed("the scenario did not run".to_owned()),
            _ if late => Verdict::Late { own },
            (Budget::Unset(why), _) => Verdict::Ran { why, own },
            (_, [Some(false)]) => Verdict::Within { own },
            (_, [Some(true), Some(false)]) => Verdict::WithinOnRerun { own },
            (_, [Some(true), Some(true)]) => Verdict::Over { own },
            (_, [Some(true)]) => Verdict::OverOnce { own },
            _ => Verdict::Failed("the run gave nothing to compare with its budget".to_owned()),
        }
    }

    /// Whether the scenario failed: its verdict says so.
    pub fn failed(&self) -> bool {
        matches!(self.verdict(), Verdict::Failed(_))
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or("").to_owned()
}

/// Warm-up and measured samples of a sampled scenario.
pub const WARMUP: u32 = 5;
pub const MEASURED: u32 = 50;

/// A run of `scenario` that kept other numbers of samples than the scenario takes is a
/// failure.
fn kept(scenario: &Scenario, run: Run) -> Result<Run, Failure> {
    match scenario.samples {
        Some((aside, measured))
            if (run.warmup_us.len(), run.samples_us.len()) != (aside, measured) =>
        {
            Err(Failure::new(format!(
                "the run kept {} samples and set {} aside, not {measured} and {aside}",
                run.samples_us.len(),
                run.warmup_us.len()
            )))
        }
        _ => Ok(run),
    }
}

/// Runs `scenario` on `executable`: once, and once more when the first run was over its
/// budget. `report` receives progress lines.
pub fn run_scenario(
    scenario: &'static Scenario,
    executable: &Path,
    report: &mut impl FnMut(String),
) -> Outcome {
    let mut runs = Vec::new();
    if let Drive::Run(drive) = scenario.drive {
        let once = || {
            let started = Instant::now();
            drive(executable)
                .map(|mut run| {
                    run.took = started.elapsed();
                    run
                })
                .and_then(|run| kept(scenario, run))
        };
        let first = once();
        let again = matches!(&first, Ok(run) if scenario.budget.breached(run) == Some(true));
        report(report::progress(scenario, 1, &first));
        runs.push(first);
        if again {
            let second = once();
            report(report::progress(scenario, 2, &second));
            runs.push(second);
        }
    }
    Outcome { scenario, runs }
}

/// The variable `scripts/uitest.ps1` sets for the runner when it runs it on its separate
/// desktop (the runner removes every `GEPPIO_` variable from the application's).
const DESKTOP: &str = "GEPPIO_UITEST_DESKTOP";

/// `geppio-uitest perf [scenario...]` in the repository at `root`: the exit status, 0 when
/// every scenario that can run ran (over its budget or not), 1 when one failed, 2 when the
/// command could not start. Every line it prints shows the machine's folders by name
/// ([`report::redact`]).
pub fn command(root: &Path, names: &[String]) -> u8 {
    let private = machine::private_places(root);
    let say = |line: &str| println!("{}", report::redact(line, &private));
    let warn = |line: &str| eprintln!("geppio-uitest: {}", report::redact(line, &private));
    let chosen = match select(names) {
        Ok(chosen) => chosen,
        Err(failure) => {
            warn(&failure.0);
            return 2;
        }
    };
    let executable = paths::perf_executable(root);
    if let Err(failure) = fresh::current(root, &executable) {
        warn(&failure.0);
        return 2;
    }
    let started = SystemTime::now();
    let clock = Instant::now();
    let (machine, mut console) = machine::machine();
    let (build, more) = machine::build(root, &executable);
    console.extend(more);
    for line in console {
        warn(&line);
    }
    for line in report::header(&machine, &build) {
        say(&line);
    }
    let mut outcomes = Vec::new();
    for scenario in chosen {
        outcomes.push(run_scenario(scenario, &executable, &mut |line| say(&line)));
    }
    let context = report::Context {
        started,
        took: clock.elapsed(),
        machine,
        build,
        load_after: machine::load_percent(),
        desktop: match std::env::var(DESKTOP).as_deref() {
            Ok("separate") => "a separate desktop, never shown (scripts/uitest.ps1)",
            _ => "the desktop the runner was started on",
        },
    };
    for line in report::table(&outcomes) {
        say(&line);
    }
    match report::write(&paths::perf_results(root), &context, &outcomes, &private) {
        Ok(path) => say(&format!(
            "result: {}",
            path.strip_prefix(root).unwrap_or(&path).display()
        )),
        Err(failure) => warn(&format!("the result was not written: {failure}")),
    }
    say(&format!("{:.1} s in all", context.took.as_secs_f64()));
    if outcomes.iter().any(Outcome::failed) {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_checks;
#[cfg(test)]
mod tests_scroll;
#[cfg(test)]
mod tests_shown;
