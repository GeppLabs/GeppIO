use std::{
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime},
};

use serde_json::json;

use super::*;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

fn selected(list: &[&str]) -> Vec<&'static str> {
    select(&names(list))
        .unwrap()
        .into_iter()
        .map(|s| s.name)
        .collect()
}

#[test]
fn percentiles_take_the_nearest_rank() {
    let fifty: Vec<u64> = (1..=50).rev().collect();
    assert_eq!(numbers::percentile(&fifty, 50), Some(25));
    assert_eq!(numbers::percentile(&fifty, 95), Some(48));
    assert_eq!(numbers::percentile(&fifty, 100), Some(50));
    let ten: Vec<u64> = (1..=10).collect();
    assert_eq!(numbers::percentile(&ten, 50), Some(5));
    assert_eq!(numbers::percentile(&ten, 95), Some(10));
    assert_eq!(numbers::percentile(&[7], 95), Some(7));
    assert_eq!(numbers::percentile(&[], 50), None);
    assert_eq!(numbers::percentile(&ten, 0), None);
    let summary = numbers::summary(&[3, 1, 2]).unwrap();
    assert_eq!(
        (summary.count, summary.p50, summary.p95, summary.max),
        (3, 2, 3, 3)
    );
    assert_eq!(numbers::summary(&[]), None);
}

#[test]
fn own_frames_are_what_the_command_does_not_account_for() {
    // 50 keystrokes: a draw before each clock and one inside each sample.
    assert_eq!(
        numbers::own_frames(100, 200, 50, 50, numbers::KEYS_FIXED),
        0
    );
    // The editor drew once more after the last keystroke.
    assert_eq!(
        numbers::own_frames(100, 201, 50, 50, numbers::KEYS_FIXED),
        1
    );
    // A wheel's move over its target draws once; a drag's press and release twice.
    assert_eq!(numbers::own_frames(10, 31, 10, 10, numbers::WHEEL_FIXED), 0);
    assert_eq!(numbers::own_frames(10, 32, 10, 10, numbers::DRAG_FIXED), 0);
    // A sample that held two draws is counted in `painted`, not as the application's own.
    assert_eq!(numbers::own_frames(0, 11, 5, 6, 0), 0);
    // Readings that do not add up are reported as they are.
    assert_eq!(numbers::own_frames(10, 10, 5, 5, 0), -10);
}

#[test]
fn pages_stop_one_pixel_short_of_the_end() {
    assert_eq!(numbers::pages_within(6000.0, 600), 9);
    assert_eq!(numbers::pages_within(6001.0, 600), 10);
    assert_eq!(numbers::pages_within(599.0, 600), 0);
    assert_eq!(numbers::pages_within(0.0, 600), 0);
    assert_eq!(numbers::pages_within(-10.0, 600), 0);
    assert_eq!(numbers::pages_within(f64::NAN, 600), 0);
    assert_eq!(numbers::pages_within(6000.0, 0), 0);
}

/// Every step of `runs` from position `at`, checked to stay within `0..=capacity`.
fn walk(capacity: u32, at: &mut i64, runs: &[i32]) -> u32 {
    let mut steps = 0;
    for run in runs {
        assert_ne!(*run, 0);
        *at += i64::from(*run);
        assert!(
            (0..=i64::from(capacity)).contains(at),
            "{runs:?} left the range at {at}"
        );
        steps += run.unsigned_abs();
    }
    steps
}

#[test]
fn a_scroll_plan_stays_inside_its_range() {
    assert_eq!(
        numbers::scroll_plan(150, 5, 50),
        Some((vec![5], vec![50])),
        "a long list goes down only"
    );
    assert_eq!(
        numbers::scroll_plan(40, 5, 50),
        Some((vec![5], vec![35, -15])),
        "a shorter one comes back up"
    );
    for capacity in 1..=60 {
        let (warmup, measured) = numbers::scroll_plan(capacity, 5, 50).unwrap();
        let mut at = 0;
        assert_eq!(walk(capacity, &mut at, &warmup), 5, "{capacity}");
        assert_eq!(walk(capacity, &mut at, &measured), 50, "{capacity}");
    }
    assert_eq!(numbers::scroll_plan(0, 5, 50), None);
}

#[test]
fn a_run_of_pages_is_cut_into_short_wheel_commands() {
    assert_eq!(drive::commands(50), [10, 10, 10, 10, 10]);
    assert_eq!(drive::commands(-15), [-10, -5]);
    assert_eq!(drive::commands(7), [7]);
    assert!(drive::commands(0).is_empty());
    for pages in -60..=60 {
        let cut = drive::commands(pages);
        assert_eq!(cut.iter().sum::<i32>(), pages);
        assert!(
            cut.iter()
                .all(|c| c.signum() == pages.signum()
                    && c.unsigned_abs() <= drive::STEPS_PER_COMMAND)
        );
    }
}

#[test]
fn the_document_has_its_lines_size_and_one_fn_per_function() {
    for bytes in [
        fixtures::TYPING_BYTES,
        fixtures::CARETS_BYTES,
        fixtures::DOCUMENT_LIMIT,
    ] {
        let text = fixtures::rust_document(fixtures::DOCUMENT_LINES, bytes).unwrap();
        assert_eq!(text.len(), bytes);
        assert_eq!(text.lines().count(), fixtures::DOCUMENT_LINES);
        assert!(!text.ends_with('\n'));
        let words = text
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|word| *word == "fn")
            .count();
        assert_eq!(words, 1000);
        assert!(text.starts_with("fn f0("));
        // The find widget's query is `fn`, matched anywhere: 1,000 matches.
        assert_eq!(text.matches("fn").count(), 1000);
        assert_eq!(text.matches('{').count(), text.matches('}').count());
        assert_eq!(text.matches('[').count(), text.matches(']').count());
        assert_eq!(text.matches('(').count(), text.matches(')').count());
    }
    let again = fixtures::rust_document(fixtures::DOCUMENT_LINES, fixtures::TYPING_BYTES);
    assert_eq!(
        again,
        fixtures::rust_document(fixtures::DOCUMENT_LINES, fixtures::TYPING_BYTES)
    );
    assert_eq!(fixtures::rust_document(29, 1000), None);
    assert_eq!(fixtures::rust_document(30, 10), None);
}

#[test]
fn each_explorer_project_has_its_nodes_within_each_folders_limit() {
    for expected in [
        fixtures::EXPLORER_SMALLER[0],
        fixtures::EXPLORER_SMALLER[1],
        fixtures::EXPLORER_NODES,
    ] {
        let files = fixtures::explorer_files(expected);
        assert_eq!(files.len(), fixtures::EXPLORER_FOLDERS);
        let nodes = 1 + files.len() + files.iter().sum::<usize>();
        assert_eq!(nodes, expected);
        assert!(files.iter().all(|n| *n <= 512), "{files:?}");
        // The first folders are the fullest, by one file at most.
        assert!(files.windows(2).all(|w| w[0] >= w[1]), "{files:?}");
        assert!(files[0] - files[files.len() - 1] <= 1, "{files:?}");
    }
    assert_eq!(fixtures::EXPLORER_SMALLER, [1024, 2048]);
    assert!(
        fixtures::EXPLORER_SMALLER
            .iter()
            .all(|n| *n < fixtures::EXPLORER_NODES)
    );
}

#[test]
fn the_explorer_scenarios_come_in_order_and_share_one_budget_and_sampling() {
    let explorer: Vec<&Scenario> = SCENARIOS
        .iter()
        .filter(|s| s.name.starts_with("t2-explorer"))
        .collect();
    let names: Vec<&str> = explorer.iter().map(|s| s.name).collect();
    assert_eq!(
        names,
        [
            "t2-explorer-1024",
            "t2-explorer-2048",
            "t2-explorer",
            "t2-explorer-bar",
            "t2-explorer-folder"
        ],
        "growing, then the largest with the pointer on the scroll bar, then one large folder"
    );
    for s in explorer {
        assert_eq!(s.budget_id, "T2");
        assert_eq!(s.budget, Budget::P95Us(4_000));
        assert_eq!(s.samples, SAMPLED);
        assert!(matches!(s.drive, Drive::Run(_)), "{}", s.name);
    }
}

#[test]
fn the_search_project_holds_more_matches_than_the_search_keeps() {
    let one = fixtures::search_file(3);
    assert_eq!(one.lines().count(), 50);
    assert!(
        one.lines()
            .all(|line| line.matches(fixtures::NEEDLE).count() == 1)
    );
}

#[test]
fn a_fixture_file_is_never_written_over() {
    let scratch = crate::profile::Disposable::create("-fixture").unwrap();
    fixtures::small(scratch.path()).unwrap();
    assert!(scratch.path().join("src").join("main.rs").is_file());
    assert!(fixtures::small(scratch.path()).is_err());
}

#[test]
fn scenarios_are_selected_by_name_or_budget() {
    let slow = |s: &&Scenario| s.budget_id == super::catalog::BY_NAME;
    let slow = SCENARIOS.iter().filter(slow).count();
    assert_eq!(selected(&[]).len(), SCENARIOS.len() - slow);
    assert_eq!(
        selected(&["t1"]),
        ["t1-typing", "t1-find", "t1-carets", "t1-plugin"]
    );
    assert_eq!(
        selected(&["t2"]),
        [
            "t2-explorer-1024",
            "t2-explorer-2048",
            "t2-explorer",
            "t2-explorer-bar",
            "t2-explorer-folder",
            "t2-search",
            "t2-plugin"
        ]
    );
    assert_eq!(selected(&["t2-explorer"]), ["t2-explorer"]);
    assert_eq!(
        selected(&["T7", "t2-search"]),
        ["t2-search", "t7-rest", "t7-rest-motion", "t7-rest-code"]
    );
    assert_eq!(
        selected(&["t4-start", "t4"]),
        ["t4-start", "t4-start-project"]
    );
    assert_eq!(selected(&["t4-start", "t4-start"]), ["t4-start"]);
    assert!(select(&names(&["t8"])).is_err());
    assert!(select(&names(&["--check"])).is_err());
    let mut seen: Vec<&str> = SCENARIOS.iter().map(|s| s.name).collect();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), SCENARIOS.len());
    for id in ["T1", "T2", "T3", "T4", "T5", "T6", "T7"] {
        assert!(SCENARIOS.iter().any(|s| s.budget_id == id), "{id}");
    }
    assert_eq!(list().len(), SCENARIOS.len());
    // A sampled budget is a sampled scenario, and the reverse, but for the measures without
    // a budget yet, which are sampled.
    for s in SCENARIOS {
        let sampled = matches!(s.budget, Budget::P95Us(_) | Budget::P50Us(_))
            || ["none", super::catalog::BY_NAME].contains(&s.budget_id);
        assert_eq!(sampled, s.samples.is_some(), "{}", s.name);
    }
}

fn run_with(samples: Vec<u64>) -> Run {
    Run {
        warmup_us: vec![1; WARMUP as usize],
        samples_us: samples,
        ..Run::default()
    }
}

pub(super) fn scenario(name: &str) -> &'static Scenario {
    SCENARIOS.iter().find(|s| s.name == name).unwrap()
}

fn with_own(mut run: Run, own: i64) -> Run {
    run.commands.push(Timed {
        what: "a command".into(),
        steps: 50,
        painted: 50,
        frames: 100 + own.unsigned_abs(),
        fixed: 0,
        own,
        settled_ms: 700,
    });
    run
}

#[test]
fn a_verdict_follows_the_rerun_rule_and_names_the_frames_of_its_own_accord() {
    let fast = || Ok(run_with(vec![1_000; 50]));
    let slow = || Ok(run_with(vec![9_000; 50]));
    let typing = scenario("t1-typing");
    let verdict = |runs: Vec<Result<Run, Failure>>| {
        Outcome {
            scenario: typing,
            runs,
        }
        .verdict()
    };
    assert_eq!(verdict(vec![fast()]), Verdict::Within { own: 0 });
    assert_eq!(
        verdict(vec![slow(), fast()]),
        Verdict::WithinOnRerun { own: 0 }
    );
    assert_eq!(verdict(vec![slow(), slow()]), Verdict::Over { own: 0 });
    assert_eq!(verdict(vec![slow()]), Verdict::OverOnce { own: 0 });
    assert!(matches!(
        verdict(vec![slow(), Err(Failure::new("gone\nmore"))]),
        Verdict::Failed(why) if why == "gone"
    ));
    assert!(matches!(verdict(Vec::new()), Verdict::Failed(_)));
    // Within its budget, but drawing of its own accord: the verdict says so.
    let busy = verdict(vec![Ok(with_own(run_with(vec![1_000; 50]), 516))]);
    assert_eq!(busy, Verdict::Within { own: 516 });
    assert_eq!(busy.text(), "within, at least 516 frames of its own accord");
    assert_eq!(
        Verdict::Over { own: 1 }.text(),
        "OVER in both runs, at least 1 frame of its own accord"
    );
    assert_eq!(Verdict::Within { own: 0 }.text(), "within");
    let terminal = Outcome {
        scenario: scenario("t6-terminal"),
        runs: Vec::new(),
    };
    assert!(matches!(terminal.verdict(), Verdict::NotExecutable(_)));
    assert!(!terminal.failed());
    let memory = Outcome {
        scenario: scenario("t5-memory-empty"),
        runs: vec![Ok(Run::default())],
    };
    assert!(matches!(memory.verdict(), Verdict::Ran { .. }));
    assert!(!memory.failed());
    // A sampled run without samples fails, and so does the command.
    let empty = Outcome {
        scenario: typing,
        runs: vec![Ok(Run::default())],
    };
    assert!(matches!(empty.verdict(), Verdict::Failed(_)));
    assert!(empty.failed());
    // p95 at the budget is within it; one more microsecond is over.
    let mut at = vec![4_000; 48];
    at.extend([90_000, 90_000]);
    assert_eq!(
        Budget::P95Us(4_000).breached(&run_with(at.clone())),
        Some(false)
    );
    at[47] = 4_001;
    assert_eq!(Budget::P95Us(4_000).breached(&run_with(at)), Some(true));
    let mut rest = Run::default();
    rest.readings.push(("frames", vec![0]));
    assert_eq!(Budget::Frames(0).breached(&rest), Some(false));
    rest.readings[0].1[0] = 3;
    assert_eq!(Budget::Frames(0).breached(&rest), Some(true));
    assert_eq!(Budget::P50Us(1).breached(&Run::default()), None);
}

#[test]
fn dates_are_civil_utc_dates() {
    assert_eq!(report::date(0), "1970-01-01");
    assert_eq!(report::date(951_782_400), "2000-02-29");
    assert_eq!(report::date(951_868_800), "2000-03-01");
    assert_eq!(report::date(1_767_268_800), "2026-01-01");
    assert_eq!(report::date(1_798_761_599), "2026-12-31");
}

#[test]
fn a_result_never_overwrites_another() {
    let folder = Path::new("results");
    let taken = [
        folder.join("2026-12-09-0.2.0-beta.51.json"),
        folder.join("2026-12-09-0.2.0-beta.51-2.json"),
    ];
    let path = report::result_path(folder, "2026-12-09", "0.2.0-beta.51", |p| {
        taken.iter().any(|t| t == p)
    });
    assert_eq!(path, folder.join("2026-12-09-0.2.0-beta.51-3.json"));
    let first = report::result_path(folder, "2026-12-10", "0.2.0-beta.51", |_| false);
    assert_eq!(first, folder.join("2026-12-10-0.2.0-beta.51.json"));
}

pub(super) fn context() -> report::Context {
    report::Context {
        started: SystemTime::UNIX_EPOCH + Duration::from_secs(1_767_268_800),
        took: Duration::from_secs(90),
        machine: json!({"processor": "a processor", "unknown": {}}),
        build: json!({"version": "0.2.0-beta.51", "profile": "perf"}),
        load_after: Some(4),
        desktop: "a separate desktop",
    }
}

fn keys(v: &serde_json::Value) -> Vec<String> {
    let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

#[test]
fn the_result_holds_the_machine_the_build_and_every_run() {
    let mut run = run_with((1..=50).map(|n| n * 50).collect());
    run.launch = drive::conditions(&crate::launch::Launch::PLAIN);
    run.commands.push(Timed {
        what: "keystrokes".into(),
        steps: 50,
        painted: 51,
        frames: 102,
        fixed: 0,
        own: 1,
        settled_ms: 760,
    });
    let start = || {
        Ok(Run {
            warmup_us: vec![570_000],
            samples_us: vec![560_000; 10],
            readings: vec![("ready_line_us", (1..=10).map(|n| n * 1000).collect())],
            ..Run::default()
        })
    };
    let mut rest = Run::default();
    rest.readings.push(("frames", vec![0]));
    let outcomes = vec![
        Outcome {
            scenario: scenario("t1-typing"),
            runs: vec![Ok(run)],
        },
        Outcome {
            scenario: scenario("t6-terminal"),
            runs: Vec::new(),
        },
        Outcome {
            scenario: scenario("t7-rest"),
            runs: vec![Err(Failure::new("no frame"))],
        },
        Outcome {
            scenario: scenario("t5-memory-empty"),
            runs: vec![Ok(Run {
                readings: vec![("private_bytes", vec![93_040_000])],
                ..Run::default()
            })],
        },
        Outcome {
            scenario: scenario("t4-start"),
            runs: vec![start(), start()],
        },
        Outcome {
            scenario: scenario("t7-rest-motion"),
            runs: vec![Ok(rest)],
        },
    ];
    let value = report::json(&context(), &outcomes);
    assert_eq!(
        keys(&value),
        [
            "build",
            "date",
            "format",
            "kind",
            "machine",
            "method",
            "scenarios",
            "started_unix_s",
            "took_s"
        ]
    );
    assert_eq!(
        keys(&value["scenarios"][0]),
        ["budget", "budget_id", "covers", "name", "runs", "verdict"]
    );
    assert_eq!(
        keys(&value["scenarios"][0]["runs"][0]),
        [
            "commands",
            "late_us",
            "launch",
            "notes",
            "ok",
            "over_budget",
            "own_frames_at_least",
            "pace_us",
            "readings",
            "samples_us",
            "summary",
            "took_s",
            "warmup_us"
        ]
    );
    assert_eq!(
        keys(&value["scenarios"][0]["runs"][0]["commands"][0]),
        [
            "fixed",
            "frames",
            "own",
            "painted",
            "settled_ms",
            "steps",
            "what"
        ]
    );
    assert_eq!(
        keys(&value["method"]),
        [
            "desktop",
            "late",
            "launch",
            "measured_samples",
            "own_frames",
            "percentiles",
            "quiet_ms",
            "rerun",
            "rest",
            "steps_per_command_at_most",
            "warmup_samples"
        ]
    );
    assert_eq!(
        keys(&value["scenarios"][0]["runs"][0]["launch"]),
        [
            "hooks",
            "language",
            "reduced_motion",
            "size",
            "theme",
            "zoom"
        ]
    );
    assert!(
        value["method"]["rest"]
            .as_str()
            .is_some_and(|rest| rest.contains("wait_idle"))
    );
    assert!(
        value["method"]["own_frames"]
            .as_str()
            .is_some_and(|text| text.starts_with("at least"))
    );
    assert_eq!(value["method"]["desktop"], "a separate desktop");
    assert_eq!(value["scenarios"][2]["runs"][0]["failure"], "no frame");
    assert_eq!(
        value["scenarios"][3]["runs"][0]["readings"]["private_bytes"],
        json!([93_040_000])
    );
    // Each kind of budget, and no comparison where there is no budget.
    assert!(value["scenarios"][3]["budget"]["none"].is_string());
    assert_eq!(
        value["scenarios"][3]["runs"][0]["over_budget"],
        serde_json::Value::Null
    );
    assert_eq!(value["scenarios"][4]["budget"]["p50_us_at_most"], 300_000);
    assert_eq!(value["scenarios"][5]["budget"]["frames_at_most"], 0);
    assert_eq!(value["scenarios"][5]["runs"][0]["over_budget"], false);
    assert_eq!(value["kind"], "geppio-perf-result");
    assert_eq!(value["format"], report::FORMAT);
    assert_eq!(value["date"], "2026-01-01");
    assert_eq!(value["machine"]["processor"], "a processor");
    assert_eq!(value["machine"]["load_percent_after"], 4);
    assert_eq!(value["method"]["measured_samples"], 50);
    let typing = &value["scenarios"][0];
    assert_eq!(typing["budget"]["p95_us_at_most"], 4000);
    assert_eq!(
        typing["verdict"],
        "within, at least 1 frame of its own accord"
    );
    let first = &typing["runs"][0];
    assert_eq!(first["summary"]["p50_us"], 1250);
    assert_eq!(first["summary"]["p95_us"], 2400);
    assert_eq!(first["warmup_us"].as_array().map(Vec::len), Some(5));
    assert_eq!(first["commands"][0]["painted"], 51);
    assert_eq!(first["own_frames_at_least"], 1);
    assert_eq!(first["over_budget"], false);
    assert_eq!(first["launch"]["reduced_motion"], true);
    assert!(
        value["scenarios"][1]["verdict"]
            .as_str()
            .is_some_and(|v| v.starts_with("not executable"))
    );
    assert_eq!(value["scenarios"][2]["runs"][0]["ok"], false);
    let table = report::table(&outcomes).join("\n");
    assert!(table.contains("painted 51 in 50 steps"), "{table}");
    assert!(table.contains("1 frame of its own accord"), "{table}");
    assert!(
        table.contains("budget p95 <= 4 ms: within, at least 1 frame of its own accord"),
        "{table}"
    );
    assert!(table.contains("t6-terminal"), "{table}");
    assert!(table.contains("FAILED: no frame"), "{table}");
    assert!(table.contains("private_bytes 93.0 MB"), "{table}");
    assert!(table.contains("not compared ("), "{table}");
    assert!(table.contains("p50 560.00 ms"), "{table}");
    assert!(table.contains("ready_line_us p50 5.00 ms"), "{table}");
    assert!(
        table.contains("budget p50 <= 300 ms: OVER in both runs"),
        "{table}"
    );
    assert_eq!(value["scenarios"][4]["runs"][1]["over_budget"], true);
}

/// Drives for the rerun test: each counts its runs in its own counter.
static SLOW_THEN_FAST: AtomicUsize = AtomicUsize::new(0);
static FAST: AtomicUsize = AtomicUsize::new(0);

fn slow_then_fast(_: &Path) -> Result<Run, Failure> {
    let run = SLOW_THEN_FAST.fetch_add(1, Ordering::SeqCst);
    Ok(run_with(vec![if run == 0 { 9_000 } else { 1_000 }; 50]))
}

fn fast(_: &Path) -> Result<Run, Failure> {
    FAST.fetch_add(1, Ordering::SeqCst);
    Ok(run_with(vec![1_000; 50]))
}

fn short(_: &Path) -> Result<Run, Failure> {
    Ok(run_with(vec![1_000; 49]))
}

const SAMPLED: Option<(usize, usize)> = Some((WARMUP as usize, MEASURED as usize));

static RERUN: Scenario = Scenario {
    name: "rerun",
    budget_id: "T1",
    covers: "over its budget once",
    budget: Budget::P95Us(4_000),
    samples: SAMPLED,
    drive: Drive::Run(slow_then_fast),
};
static ONCE: Scenario = Scenario {
    name: "once",
    budget_id: "T1",
    covers: "within its budget",
    budget: Budget::P95Us(4_000),
    samples: SAMPLED,
    drive: Drive::Run(fast),
};
static SHORT: Scenario = Scenario {
    name: "short",
    budget_id: "T1",
    covers: "one sample short",
    budget: Budget::P95Us(4_000),
    samples: SAMPLED,
    drive: Drive::Run(short),
};

#[test]
fn a_scenario_over_its_budget_runs_once_more() {
    let mut lines = Vec::new();
    let outcome = run_scenario(&RERUN, Path::new("geppio.exe"), &mut |line| {
        lines.push(line)
    });
    assert_eq!(outcome.runs.len(), 2);
    assert_eq!(SLOW_THEN_FAST.load(Ordering::SeqCst), 2);
    assert_eq!(outcome.verdict(), Verdict::WithinOnRerun { own: 0 });
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("(over its budget)"), "{lines:?}");
    let outcome = run_scenario(&ONCE, Path::new("geppio.exe"), &mut |_| {});
    assert_eq!(outcome.runs.len(), 1);
    assert_eq!(FAST.load(Ordering::SeqCst), 1);
    assert_eq!(outcome.verdict(), Verdict::Within { own: 0 });
}

#[test]
fn a_run_that_kept_other_samples_fails() {
    let outcome = run_scenario(&SHORT, Path::new("geppio.exe"), &mut |_| {});
    assert!(outcome.failed());
    assert!(
        matches!(outcome.verdict(), Verdict::Failed(why) if why.contains("kept 49 samples")),
        "{:?}",
        outcome.verdict()
    );
}
