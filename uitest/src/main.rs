//! `cargo run --locked -p geppio-uitest -- <command>`: runs the application cases against
//! `target/uitest/geppio.exe` (see `docs/development/testing.md`, "Application cases").
use std::process::ExitCode;

use geppio_uitest::{cases, paths, run};

const USAGE: &str = "\
Usage: cargo run --locked -p geppio-uitest -- <command>

Commands:
  run [case...]    run the cases (all when none is named) and compare their snapshots with
                   tests/ui/baselines; captures go to .local/ui/<run>/
  bless [case...]  run the cases and rewrite their baselines
  list             the cases and their launches

The runner builds nothing; build the application first with:
  cargo build --locked --profile uitest -p geppio --features automation

Exit status: 0 every case passed, 1 a case failed or differs, 2 the command could not run.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (bless, names) = match args.split_first() {
        Some((command, names)) if command == "run" => (false, names),
        Some((command, names)) if command == "bless" => (true, names),
        Some((command, [])) if command == "list" => {
            for case in cases::all() {
                let tags: Vec<&str> = case.launches.iter().filter_map(|l| l.tag).collect();
                println!("{}  {}", case.name, tags.join(" "));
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
    let paths = paths::Paths::new(&root, &run_name);
    paths::prune_runs(&paths.captures);
    println!("captures: {}", paths.captures.display());
    let outcomes = run::run(&chosen, &paths, bless, |outcome| {
        for line in run::describe(outcome, bless) {
            println!("{line}");
        }
    });
    match outcomes {
        Ok(outcomes) => {
            let failed = outcomes.iter().filter(|o| !o.passed()).count();
            println!("{} launches, {failed} failed or differ", outcomes.len());
            if failed == 0 {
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
