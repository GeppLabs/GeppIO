//! `cargo run --locked -p geppio-uitest -- <command>`: runs the application cases against
//! `target/uitest/geppio.exe` (see `docs/development/testing.md`, "Application cases"), and
//! the timed scenarios against `target/perf/geppio.exe` ("Timed runs").
use std::process::ExitCode;

use geppio_uitest::{cases, paths, perf, run};

const USAGE: &str = "\
Usage: cargo run --locked -p geppio-uitest -- <command>

Commands:
  run [case...]        run the cases (all when none is named) and compare their snapshots
                       with tests/ui/baselines
  bless [case...]      run the cases and rewrite their baselines
  list                 the cases, one line each
  perf [scenario...]   run the timed scenarios (when none is named, all but those that take
                       minutes; a budget such as t1, or by-name for those that take minutes,
                       names its scenarios) on the optimised test build, print a table and
                       write .local/perf/<date>-<version>.json; never fails on a budget
  perf-list            the timed scenarios, one line each

Options:
  --captures       also write an image of every snapshot to .local/ui/<run>/ (about 4 MB
                   each; the two newest runs are kept)

The runner builds nothing; build the application first with:
  cargo build --locked --profile uitest -p geppio --features automation
and, for perf:
  cargo build --locked --profile perf -p geppio --features automation

Exit status: 0 every case passed or was skipped (perf: every scenario ran), 1 a case failed
or differs (perf: a scenario could not be driven), 2 the command could not run.";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((command, names)) if command == "perf" => {
            let root = paths::Paths::repository();
            return ExitCode::from(perf::command(&root, names));
        }
        Some((command, [])) if command == "perf-list" => {
            for line in perf::list() {
                println!("{line}");
            }
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let captures = args.iter().any(|arg| arg == "--captures");
    args.retain(|arg| arg != "--captures");
    let (bless, names) = match args.split_first() {
        Some((command, names)) if command == "run" => (false, names),
        Some((command, names)) if command == "bless" => (true, names),
        Some((command, [])) if command == "list" => {
            for line in cases::list() {
                println!("{line}");
            }
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let chosen = match cases::select(names) {
        Ok(chosen) => chosen,
        Err(failure) => {
            eprintln!("geppio-uitest: {failure}");
            return ExitCode::from(2);
        }
    };
    let root = paths::Paths::repository();
    let run_name = paths::run_name();
    let paths = paths::Paths::new(&root, captures.then_some(run_name.as_str()));
    if let Some(folder) = &paths.captures {
        paths::prune_runs(folder);
        println!("captures: {}", folder.display());
    }
    let outcomes = run::run(&chosen, &paths, bless, |outcome| {
        for line in run::describe(outcome, bless) {
            println!("{line}");
        }
    });
    match outcomes {
        Ok(outcomes) => {
            println!("{}", run::summary(&outcomes));
            if !outcomes.iter().any(run::Outcome::failed) {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(failure) => {
            eprintln!("geppio-uitest: {failure}");
            ExitCode::from(2)
        }
    }
}
