//! `run` and `bless`: every launch of every chosen case, one application at a time.
use std::time::{Duration, Instant};

use crate::{
    Failure,
    cases::{Case, Selected},
    launch::Launch,
    paths::{BUILD_COMMAND, Paths},
    session::{Recording, Session},
};

#[cfg(test)]
mod tests;

/// A step that takes longer is named in the report, also when its launch passes: the cases wait
/// far longer than what they wait for usually takes, and a slow answer is not to go unseen.
const SLOW: Duration = Duration::from_secs(10);

/// How one launch of a case ended.
#[derive(Debug)]
pub enum Verdict {
    /// The steps ran; the snapshots that differ from their baseline, if any.
    Ran(Vec<(String, Vec<String>)>),
    Failed(Failure),
    /// The case cannot run on this machine (a tool it needs is missing): not a pass.
    Skipped(String),
}

/// What one launch of a case did.
#[derive(Debug)]
pub struct Outcome {
    pub case: &'static str,
    pub launch: Launch,
    pub took: Duration,
    /// Its steps, and how long each took.
    pub steps: Vec<(String, Duration)>,
    pub verdict: Verdict,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        matches!(&self.verdict, Verdict::Ran(mismatches) if mismatches.is_empty())
    }

    pub fn failed(&self) -> bool {
        !self.passed() && !matches!(self.verdict, Verdict::Skipped(_))
    }
}

/// Runs `cases` against the automation build; `bless` records the baselines instead of
/// comparing them. `report` receives each outcome as it ends.
pub fn run(
    cases: &[Selected],
    paths: &Paths,
    bless: bool,
    mut report: impl FnMut(&Outcome),
) -> Result<Vec<Outcome>, Failure> {
    if !paths.executable.is_file() {
        return Err(Failure::new(format!(
            "{} is missing; build it with: {BUILD_COMMAND}",
            paths.executable.display()
        )));
    }
    let mut outcomes = Vec::new();
    for selected in cases {
        let case = &selected.case;
        let missing = case.skip.and_then(|skip| skip());
        for launch in selected.launches() {
            let started = Instant::now();
            let (verdict, steps) = match &missing {
                Some(reason) => (Verdict::Skipped(reason.clone()), Vec::new()),
                None => run_launch(case, launch, paths, bless),
            };
            let outcome = Outcome {
                case: case.name,
                launch: *launch,
                took: started.elapsed(),
                steps,
                verdict,
            };
            report(&outcome);
            outcomes.push(outcome);
        }
    }
    Ok(outcomes)
}

/// How the launch ended, and its steps with how long each took.
fn run_launch(
    case: &Case,
    launch: &Launch,
    paths: &Paths,
    bless: bool,
) -> (Verdict, Vec<(String, Duration)>) {
    let folder = launch.folder(case.name);
    let recording = Recording {
        bless,
        baselines: paths.baselines.join(&folder),
        captures: paths
            .captures
            .as_ref()
            .map(|captures| captures.join(&folder)),
        declared: case.snapshots,
    };
    let mut steps = Vec::new();
    let result = Session::open(&paths.executable, *launch, recording).and_then(|mut s| {
        let ran = (case.run)(&mut s).and_then(|()| all_taken(case, launch, &s.taken));
        let mismatches = std::mem::take(&mut s.mismatches);
        steps = std::mem::take(&mut s.steps);
        let closed = s.close();
        ran.and(closed).map(|()| mismatches)
    });
    let verdict = match result {
        Ok(mismatches) => Verdict::Ran(mismatches),
        Err(failure) => Verdict::Failed(failure),
    };
    (verdict, steps)
}

/// Every snapshot the launch records was taken exactly once.
fn all_taken(case: &Case, launch: &Launch, taken: &[&str]) -> Result<(), Failure> {
    let missing: Vec<&str> = case
        .snapshots
        .iter()
        .copied()
        .filter(|name| launch.records(name) && !taken.contains(name))
        .collect();
    let mut repeated: Vec<&str> = taken
        .iter()
        .copied()
        .filter(|name| taken.iter().filter(|t| *t == name).count() > 1)
        .collect();
    repeated.dedup();
    if missing.is_empty() && repeated.is_empty() {
        Ok(())
    } else {
        Err(Failure::new(format!(
            "snapshots not taken: [{}]; taken twice: [{}]",
            missing.join(", "),
            repeated.join(", ")
        )))
    }
}

/// The report lines of one outcome: how it ended, then each step that took longer than [`SLOW`].
pub fn describe(outcome: &Outcome, bless: bool) -> Vec<String> {
    let folder = outcome.launch.folder(outcome.case);
    let name = match outcome.launch.tag {
        Some(tag) => format!("{folder} [{tag}]"),
        None => folder,
    };
    let took = format!("{:.1} s", outcome.took.as_secs_f64());
    let mut lines = match &outcome.verdict {
        Verdict::Failed(failure) => vec![format!("FAIL  {name}  ({took})"), format!("  {failure}")],
        Verdict::Skipped(reason) => vec![format!("SKIP  {name}  (skipped: {reason})")],
        Verdict::Ran(mismatches) if mismatches.is_empty() => {
            let verb = if bless { "BLESS" } else { "ok   " };
            vec![format!("{verb} {name}  ({took})")]
        }
        Verdict::Ran(mismatches) => {
            let mut lines = vec![format!("DIFF  {name}  ({took})")];
            for (snapshot, diff) in mismatches {
                lines.push(format!("  {snapshot}:"));
                lines.extend(diff.iter().map(|line| format!("    {line}")));
            }
            lines
        }
    };
    let slow = outcome.steps.iter().filter(|(_, took)| *took > SLOW);
    lines.extend(
        slow.map(|(step, took)| format!("  slow: `{step}` took {:.1} s", took.as_secs_f64())),
    );
    lines
}

/// The closing line: launches, failures, skips and the time of the whole run.
pub fn summary(outcomes: &[Outcome]) -> String {
    let failed = outcomes.iter().filter(|o| o.failed()).count();
    let skipped = outcomes
        .iter()
        .filter(|o| matches!(o.verdict, Verdict::Skipped(_)))
        .count();
    let total: Duration = outcomes.iter().map(|o| o.took).sum();
    format!(
        "{} launches, {failed} failed or differ, {skipped} skipped, {:.1} s in all",
        outcomes.len(),
        total.as_secs_f64()
    )
}
