//! The scenarios timed from an input to the frame that shows its result: their place in the
//! catalog, the projects they generate, and what a frame that came late says of a time to it.
use std::{
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::fixtures::{
    self, DOCUMENT_LIMIT, GIT_DEEP, GIT_FOLDERS, GIT_FOLLOWED, GIT_HUGE, GIT_LARGE, GIT_SMALL,
    GIT_SMALL_SHA256, OPEN_SMALL, OPEN_SMALL_LINES, noise,
};
use super::tests::{context, scenario};
use super::{
    Budget, Drive, Outcome, Run, Scenario, Verdict, catalog, explorer, follow, report,
    run_scenario, shown,
};
use crate::{Failure, measuring::Reached};

#[test]
fn the_scenarios_without_a_budget_are_chosen_together_or_by_name() {
    let names = |chosen: &[&str]| -> Vec<&str> {
        let chosen: Vec<String> = chosen.iter().map(|n| (*n).to_owned()).collect();
        catalog::select(&chosen)
            .expect("known scenarios")
            .iter()
            .map(|s| s.name)
            .collect()
    };
    assert_eq!(
        names(&["none"]),
        [
            "t-git-save",
            "t-git-save-10000",
            "t-git-save-sha256",
            "t-git-save-deep",
            "t-git-refresh",
            "t-git-refresh-10000",
            "t-git-refresh-deep",
            "t-git-refresh-folders",
            "t-git-follow",
            "t-git-follow-20000",
            "t-open-file",
            "t-open-file-1m",
            "t-follow-file",
            "t-follow-file-1m",
            "t-plugin-answer",
            "t-plugin-back",
            "t-explorer-create",
            "t-explorer-follow",
            "t-explorer-follow-20000"
        ]
    );
    assert_eq!(names(&["t-open-file-1m"]), ["t-open-file-1m"]);
    // Those that take minutes run only when they, or their group, are named.
    let slow = [
        "t-git-refresh-100000",
        "t-git-save-100000",
        "t-explorer-ceiling",
        "t-explorer-follow-297000",
    ];
    assert_eq!(names(&["by-name"]), slow);
    assert_eq!(names(&["t-git-save-100000"]), ["t-git-save-100000"]);
    assert!(!names(&[]).iter().any(|name| slow.contains(name)));
    let unbudgeted = |s: &&super::Scenario| ["none", catalog::BY_NAME].contains(&s.budget_id);
    for scenario in catalog::SCENARIOS.iter().filter(unbudgeted) {
        assert!(
            matches!(scenario.budget, Budget::Unset(_)),
            "{}",
            scenario.name
        );
        // The worst counts where the tree follows the disk, but not where each takes half a
        // minute.
        let measured = match scenario.name {
            "t-explorer-follow" | "t-explorer-follow-20000" => follow::CHANGES,
            _ => shown::MEASURED,
        };
        assert_eq!(
            scenario.samples,
            Some((shown::ASIDE, measured)),
            "{}",
            scenario.name
        );
    }
}

/// The scenario at the Explorer's ceiling of 300,000 items ends one below it, with the root,
/// its folders and every file made on the way.
#[test]
fn the_scenario_at_the_ceiling_stays_under_it() {
    let files: usize = fixtures::CEILING_FILES.iter().sum();
    let small = fixtures::SMALL_FOLDERS * (1 + fixtures::SMALL_FILES);
    let rounds = shown::ASIDE + shown::MEASURED;
    // One refresh of the second folder alone and two of both, per round.
    let made = rounds * explorer::CHANGED + 2 * rounds * 2 * explorer::CHANGED;
    assert_eq!(1 + 2 + files + small + made, 299_999);
}

/// The largest project of a tree that follows the disk stays under the ceiling too, with its
/// folder of 1,000 files unfolded and every file made on the way.
#[test]
fn the_largest_followed_tree_stays_under_the_ceiling() {
    let [_, _, files] = fixtures::FOLLOWED_FILES;
    let made = shown::ASIDE + shown::MEASURED;
    let rows = 1 + fixtures::FOLLOWED_FOLDERS + files + fixtures::GOING_FILES + made;
    assert!(rows <= 300_000, "{rows}");
}

/// The files that scenario makes in the middle of a folder come side by side halfway through
/// the folder's own, also after those of the rounds before.
#[test]
fn the_files_made_in_the_middle_of_a_folder_are_side_by_side_there() {
    for (folder, files) in fixtures::CEILING_FILES.into_iter().enumerate() {
        let own = |index| format!("{}.txt", fixtures::empty_stem(index));
        let mut names: Vec<String> = (0..files).map(own).collect();
        for round in 0..2 {
            let made = explorer::made(folder, explorer::Place::Middle, round);
            names.extend(made.clone());
            // Lowercase ASCII names sort in the Explorer as their bytes do.
            names.sort_unstable();
            let at = files / 2 + round * made.len();
            assert_eq!(names[at..at + made.len()], made, "d{folder}, round {round}");
        }
        let ends = explorer::made(folder, explorer::Place::Ends, 0);
        assert!(ends[0] < names[0] && names[names.len() - 1] < ends[1]);
    }
}

/// A result that the application had 70 ms after the input and a frame showed `us` after it.
fn reached(us: u64) -> Reached {
    Reached {
        us,
        noted_us: Some(70_000),
        frames: 1,
        longest_frame_us: 4_000,
    }
}

/// A run of samples, each `us` to its frame, taken while frames came `pace_us` apart.
fn samples_of(us: u64, pace_us: u64) -> Run {
    let mut run = Run {
        pace_us,
        ..Run::default()
    };
    for index in 0..shown::ASIDE + shown::MEASURED {
        shown::sample(&mut run, index, &reached(us));
    }
    run
}

/// The display at its usual pace, and asleep.
const AWAKE: u64 = 16_700;
const ASLEEP: u64 = 264_000;

/// The runner names the times to a frame taken while frames came more than 50 ms apart, and how
/// far apart they came; a slow result alone says nothing of the display.
#[test]
fn the_times_taken_while_frames_came_late_are_named() {
    let slow = samples_of(900_000, shown::LATE_US);
    assert_eq!(slow.reading("noted_us"), Some(&[70_000; 5][..]));
    assert!(slow.late.is_empty(), "{:?}", slow.late);
    let mut run = samples_of(90_000, shown::LATE_US + 1);
    assert_eq!(run.late, [("samples", 50_001)]);
    assert!(run.samples_late());
    // A reading keeps the most, and the sample set aside says nothing.
    let mut read = Run::default();
    for pace_us in [AWAKE, ASLEEP, 100_000] {
        read.pace_us = pace_us;
        shown::sample(&mut read, 0, &reached(90_000));
        shown::read_reached(&mut read, ["list_us", "list_noted_us"], &reached(90_000));
    }
    assert_eq!(read.reading("list_us"), Some(&[90_000; 3][..]));
    assert_eq!(read.reading("list_noted_us"), Some(&[70_000; 3][..]));
    assert_eq!(read.late, [("list_us", ASLEEP)]);
    assert!(!read.samples_late());
    // An application that does not say when it had a result: the run says so once.
    assert!(run.notes.is_empty(), "{:?}", run.notes);
    for index in 1..3 {
        let unnoted = Reached {
            noted_us: None,
            ..reached(90_000)
        };
        shown::sample(&mut run, index, &unnoted);
    }
    assert_eq!(run.reading("noted_us").map(<[u64]>::len), Some(5));
    assert_eq!(run.notes.len(), 1, "{:?}", run.notes);
    assert!(run.notes[0].contains("noted_us"), "{:?}", run.notes);
}

/// The runs of the scenario below that ran.
static RUNS: AtomicUsize = AtomicUsize::new(0);

fn while_the_display_sleeps(_: &Path) -> Result<Run, Failure> {
    RUNS.fetch_add(1, Ordering::SeqCst);
    Ok(samples_of(340_000, ASLEEP))
}

/// A scenario with a budget for times to a frame.
static TO_A_FRAME: Scenario = Scenario {
    name: "to-a-frame",
    budget_id: "T0",
    covers: "times to a frame",
    budget: Budget::P50Us(100_000),
    samples: Some((shown::ASIDE, shown::MEASURED)),
    drive: Drive::Run(while_the_display_sleeps),
};

/// Times to a frame taken while frames came late are neither within nor over a budget, ask for no
/// second run, and the result says why; other samples keep their verdict beside such a reading.
#[test]
fn times_taken_while_frames_came_late_are_compared_with_nothing() {
    let verdict = |scenario: &'static Scenario, runs: Vec<Run>| {
        let runs = runs.into_iter().map(Ok).collect();
        Outcome { scenario, runs }.verdict()
    };
    let over = || samples_of(110_000, AWAKE);
    let late = || samples_of(90_000, ASLEEP);
    let own = 0;
    for (which, runs, expected) in [
        (
            &TO_A_FRAME,
            vec![samples_of(90_000, AWAKE)],
            Verdict::Within { own },
        ),
        (&TO_A_FRAME, vec![over()], Verdict::OverOnce { own }),
        (&TO_A_FRAME, vec![late()], Verdict::Late { own }),
        (&TO_A_FRAME, vec![over(), late()], Verdict::Late { own }),
        // One without a budget.
        (scenario("t-open-file"), vec![late()], Verdict::Late { own }),
    ] {
        assert_eq!(verdict(which, runs), expected);
    }

    let mut lines = Vec::new();
    let outcome = run_scenario(&TO_A_FRAME, Path::new("geppio.exe"), &mut |line| {
        lines.push(line)
    });
    assert_eq!((outcome.runs.len(), RUNS.load(Ordering::SeqCst)), (1, 1));
    let said = "samples: compared with nothing, frames came 264.00 ms apart (the display may be \
        asleep)";
    assert!(lines[0].contains(said), "{lines:?}");
    let mut scrolled = Run {
        samples_us: vec![1_000; 50],
        pace_us: ASLEEP,
        ..Run::default()
    };
    shown::read_reached(
        &mut scrolled,
        ["list_us", "list_noted_us"],
        &reached(340_000),
    );
    let folder = Outcome {
        scenario: scenario("t2-explorer-folder"),
        runs: vec![Ok(scrolled)],
    };
    assert_eq!(folder.verdict(), Verdict::Within { own });
    let outcomes = [outcome, folder];
    let table = report::table(&outcomes).join("\n");
    for line in [
        said,
        "budget p50 <= 100 ms: not compared (frames came late: the display may be asleep)",
        "list_us: compared with nothing, frames came 264.00 ms apart",
    ] {
        assert!(table.contains(line), "{line}\n{table}");
    }
    let value = report::json(&context(), &outcomes);
    let [of_samples, of_readings] = [0, 1].map(|at| &value["scenarios"][at]["runs"][0]);
    assert_eq!(
        of_samples["late_us"],
        serde_json::json!({"samples": ASLEEP})
    );
    assert_eq!(of_samples["pace_us"], ASLEEP);
    assert_eq!(of_samples["over_budget"], serde_json::Value::Null);
    assert_eq!(
        of_readings["late_us"],
        serde_json::json!({"list_us": ASLEEP})
    );
    assert_eq!(of_readings["over_budget"], false);
}

#[test]
fn generated_text_is_fixed_and_hard_to_compress() {
    let text = noise(7, 13_600);
    assert_eq!(text.len(), 13_600);
    assert_eq!(text, noise(7, 13_600), "the same bytes every time");
    assert_ne!(text, noise(8, 13_600));
    // Lines of 76 characters from 64 letters, digits and signs.
    for line in text.split(|b| *b == b'\n') {
        assert!(line.len() <= 76);
        assert!(
            line.iter()
                .all(|b| b.is_ascii_alphanumeric() || b"+/".contains(b))
        );
    }
    let mut seen = [false; 256];
    for b in &text {
        seen[*b as usize] = true;
    }
    assert_eq!(
        seen.iter().filter(|s| **s).count(),
        64 + 1,
        "64 signs and the line break"
    );
}

#[test]
fn the_repositories_are_sized_as_the_scenarios_say() {
    assert_eq!((GIT_SMALL.tracked(), GIT_SMALL.entries()), (1_001, 11));
    assert_eq!((GIT_LARGE.tracked(), GIT_LARGE.entries()), (10_001, 21));
    // The SHA-256 repository is the small one in another object format, so its numbers sit
    // beside `t-git-save`'s.
    assert_eq!(
        fixtures::Repository {
            format: GIT_SMALL.format,
            ..GIT_SMALL_SHA256
        },
        GIT_SMALL
    );
    assert_ne!(GIT_SMALL_SHA256.format, GIT_SMALL.format);
    assert_eq!((GIT_DEEP.tracked(), GIT_DEEP.entries()), (901, 3));
    let sizes = |r: fixtures::Repository| (r.tracked(), r.entries());
    assert_eq!(sizes(GIT_FOLDERS), (10_501, 5));
    assert_eq!(sizes(GIT_FOLLOWED), (20_001, 41));
    assert_eq!(sizes(GIT_HUGE), (100_001, 10));
    // About three quarters of the text once compressed: some 10 and 50 MiB of objects.
    let mib = |r: fixtures::Repository| (r.tracked() * r.bytes) as f64 * 0.77 / 1_048_576.0;
    assert!((9.0..11.0).contains(&mib(GIT_SMALL)), "{}", mib(GIT_SMALL));
    assert!((45.0..55.0).contains(&mib(GIT_LARGE)), "{}", mib(GIT_LARGE));
}

/// A save's status is timed only as one Git program's answer about the saved file; what an
/// application from before the state named the scope says is timed as it is.
#[test]
fn only_the_saved_file_s_own_status_is_timed() {
    let last = |scope, programs| serde_json::json!({ "scope": scope, "programs": programs });
    assert!(shown::about_the_file(&last("paths", 1)).is_ok());
    assert!(shown::about_the_file(&serde_json::json!({ "programs": 8 })).is_ok());
    for (scope, programs) in [("full", 1), ("full", 8), ("paths", 2), ("paths", 0)] {
        let refused = shown::about_the_file(&last(scope, programs));
        assert!(refused.is_err(), "{scope} {programs}");
    }
}

/// The nested folders of the deep repository: each has its own way from the root, five
/// folders at most, and the saved file is in one of the deepest.
#[test]
fn the_deep_repository_nests_its_folders() {
    let ways: Vec<String> = (0..GIT_DEEP.folders)
        .map(|index| GIT_DEEP.way(index).join("/"))
        .collect();
    assert_eq!(ways[0], "d0");
    assert_eq!(ways[3], "d0/d3");
    assert_eq!(ways[224], "d1/d6/d23/d73/d224");
    let distinct: std::collections::HashSet<&String> = ways.iter().collect();
    assert_eq!(distinct.len(), GIT_DEEP.folders);
    for (index, way) in ways.iter().enumerate() {
        // Its parent is one of the folders too.
        let parent = way.rsplit_once('/').map(|(parent, _)| parent.to_owned());
        assert!(parent.is_none_or(|p| ways[..index].contains(&p)), "{way}");
    }
    let deepest = ways.iter().map(|way| way.split('/').count()).max();
    assert_eq!(deepest, Some(5));
    assert_eq!(GIT_DEEP.saved(), "d0/d3/d12/d39/d120/notes.txt");
    assert_eq!(GIT_SMALL.saved(), "notes.txt");
}

#[test]
fn the_opened_documents_fit_their_sizes() {
    let small = fixtures::rust_document(OPEN_SMALL_LINES, OPEN_SMALL).expect("64 KiB");
    assert_eq!(
        (small.len(), small.lines().count()),
        (OPEN_SMALL, OPEN_SMALL_LINES)
    );
    assert!(fixtures::rust_document(fixtures::DOCUMENT_LINES, DOCUMENT_LIMIT).is_some());
}
