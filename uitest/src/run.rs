//! `run` and `bless`: every launch of every chosen case, one application at a time.
use std::time::{Duration, Instant};

use crate::{
    Failure,
    cases::Case,
    paths::{BUILD_COMMAND, Paths},
    session::{Recording, Session},
};

/// What one launch of a case did.
#[derive(Debug)]
pub struct Outcome {
    pub case: &'static str,
    pub tag: Option<&'static str>,
    pub took: Duration,
    /// `Err` when a step failed; otherwise the snapshots that differ from their baseline.
    pub result: Result<Vec<(String, Vec<String>)>, Failure>,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        matches!(&self.result, Ok(mismatches) if mismatches.is_empty())
    }
}

/// Runs `cases` against the automation build; `bless` records the baselines instead of
/// comparing them. `report` receives each outcome as it ends.
pub fn run(
    cases: &[Case],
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
    for case in cases {
        for launch in case.launches {
            let recording = Recording {
                bless,
                baselines: paths.baselines.join(case.name),
                captures: paths.captures.join(case.name),
            };
            let started = Instant::now();
            let result = Session::open(&paths.executable, *launch, recording).and_then(|mut s| {
                let ran = (case.run)(&mut s);
                let mismatches = std::mem::take(&mut s.mismatches);
                let closed = s.close();
                ran.and(closed).map(|()| mismatches)
            });
            let outcome = Outcome {
                case: case.name,
                tag: launch.tag,
                took: started.elapsed(),
                result,
            };
            report(&outcome);
            outcomes.push(outcome);
        }
    }
    Ok(outcomes)
}

/// The report lines of one outcome.
pub fn describe(outcome: &Outcome, bless: bool) -> Vec<String> {
    let name = match outcome.tag {
        Some(tag) => format!("{} [{tag}]", outcome.case),
        None => outcome.case.to_owned(),
    };
    let took = format!("{:.1} s", outcome.took.as_secs_f64());
    match &outcome.result {
        Err(failure) => vec![format!("FAIL  {name}  ({took})"), format!("  {failure}")],
        Ok(mismatches) if mismatches.is_empty() => {
            let verb = if bless { "BLESS" } else { "ok   " };
            vec![format!("{verb} {name}  ({took})")]
        }
        Ok(mismatches) => {
            let mut lines = vec![format!("DIFF  {name}  ({took})")];
            for (snapshot, diff) in mismatches {
                lines.push(format!("  {snapshot}:"));
                lines.extend(diff.iter().map(|line| format!("    {line}")));
            }
            lines
        }
    }
}
