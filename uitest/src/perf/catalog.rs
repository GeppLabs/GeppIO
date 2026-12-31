//! The timed scenarios of the Issue's budgets, in run order, and choosing them by name.
use super::{
    Budget, Drive, MEASURED, Scenario, WARMUP, explorer, follow, plugins, scenarios, shown,
};
use crate::Failure;

/// A scenario sampled with [`WARMUP`] samples set aside and [`MEASURED`] kept.
const SAMPLED: Option<(usize, usize)> = Some((WARMUP as usize, MEASURED as usize));
/// The start scenario: one launch set aside, ten kept.
const LAUNCHES: Option<(usize, usize)> = Some((1, 10));
/// The scenarios from an input to the frame that shows its result: one input set aside, five
/// measured.
const SHOWN: Option<(usize, usize)> = Some((shown::ASIDE, shown::MEASURED));
/// The scenarios of a tree that follows the disk, whose worst sample counts: twenty.
const FOLLOWED: Option<(usize, usize)> = Some((shown::ASIDE, follow::CHANGES));
/// Their budget: none yet, and the group that names them all.
const MEASURE: Budget = Budget::Unset("no budget yet: a measure that later work is compared with");
const UNBUDGETED: &str = "none";
/// The group of the scenarios that take minutes, run only when they or it are named.
pub const BY_NAME: &str = "by-name";
/// The budget of the memory scenarios, not yet compared.
const BASELINE: Budget = Budget::Unset(
    "relative to the baseline in tests/perf/baselines.json, which the runner does not compare \
     yet",
);

/// Every scenario, in run order.
pub const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "t1-typing",
        budget_id: "T1",
        covers: "one keystroke at a time at the start of a 1 MiB, 30,000-line Rust document",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(scenarios::typing),
    },
    Scenario {
        name: "t1-find",
        budget_id: "T1",
        covers: "the same with the find widget open on its 1,000 matches of `fn`",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(scenarios::typing_with_find),
    },
    Scenario {
        name: "t1-carets",
        budget_id: "T1",
        covers: "the same at 1,000 carets (every `fn` selected), 64 KiB of room",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(scenarios::typing_at_carets),
    },
    Scenario {
        name: "t1-plugin",
        budget_id: "T1",
        covers: "one keystroke at a time in the field of a plugin's form",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(plugins::typing),
    },
    Scenario {
        name: "t2-explorer-1024",
        budget_id: "T2",
        covers: "the same as t2-explorer at 1,024 nodes",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(scenarios::explorer_scroll_1024),
    },
    Scenario {
        name: "t2-explorer-2048",
        budget_id: "T2",
        covers: "the same as t2-explorer at 2,048 nodes",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(scenarios::explorer_scroll_2048),
    },
    Scenario {
        name: "t2-explorer",
        budget_id: "T2",
        covers: "one page per wheel step in the Explorer at 4,096 nodes",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(scenarios::explorer_scroll),
    },
    Scenario {
        name: "t2-explorer-bar",
        budget_id: "T2",
        covers: "the same as t2-explorer, the pointer resting on the scroll bar, off the rows",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(scenarios::explorer_scroll_bar),
    },
    Scenario {
        name: "t2-explorer-folder",
        budget_id: "T2",
        covers: "a folder of 20,000 files listed (time to the frame that shows it), then scrolled",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(explorer::folder),
    },
    Scenario {
        name: "t2-search",
        budget_id: "T2",
        covers: "one page per wheel step in the project search at 1,000 results",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(scenarios::search_scroll),
    },
    Scenario {
        name: "t2-plugin",
        budget_id: "T2",
        covers: "one page per wheel step in the list of a plugin's form, 500 rows",
        budget: Budget::P95Us(4_000),
        samples: SAMPLED,
        drive: Drive::Run(plugins::scroll),
    },
    Scenario {
        name: "t3-drag",
        budget_id: "T3",
        covers: "a widget dragged in steps of 10 px in Edit, sample widgets in every region",
        budget: Budget::P95Us(8_000),
        samples: SAMPLED,
        drive: Drive::Run(scenarios::widget_drag),
    },
    Scenario {
        name: "t4-start",
        budget_id: "T4",
        covers: "start to first paint, 10 launches after one, empty profile",
        budget: Budget::P50Us(300_000),
        samples: LAUNCHES,
        drive: Drive::Run(scenarios::start),
    },
    Scenario {
        name: "t4-start-project",
        budget_id: "T4",
        covers: "start to first paint with a remembered 10,000-file project",
        budget: Budget::P50Us(300_000),
        samples: LAUNCHES,
        drive: Drive::NotExecutable(
            "at start the application reads only the remembered project's status and opens \
             nothing, so no Explorer fills after the first frame",
        ),
    },
    Scenario {
        name: "t5-memory-empty",
        budget_id: "T5",
        covers: "private bytes at rest, the empty Workbench",
        budget: BASELINE,
        samples: None,
        drive: Drive::Run(scenarios::memory_empty),
    },
    Scenario {
        name: "t5-memory-documents",
        budget_id: "T5",
        covers: "private bytes at rest, GeppIO Code with a project and two 1 MiB documents",
        budget: BASELINE,
        samples: None,
        drive: Drive::Run(scenarios::memory_documents),
    },
    Scenario {
        name: "t5-memory-explorer",
        budget_id: "T5",
        covers: "private bytes at rest with about 25,000 and 100,000 nodes, and an empty project",
        budget: BASELINE,
        samples: None,
        drive: Drive::Run(explorer::memory_held),
    },
    Scenario {
        name: "t6-terminal",
        budget_id: "T6",
        covers: "10 MB of scripted terminal output",
        budget: Budget::P95Us(8_000),
        samples: SAMPLED,
        drive: Drive::NotExecutable(
            "it needs the scripted terminal session (Issue #18) and its test hook, which do \
             not exist yet",
        ),
    },
    Scenario {
        name: "t7-rest",
        budget_id: "T7",
        covers: "frames drawn in 10 s at rest, the empty Workbench, reduced motion on",
        budget: Budget::Frames(0),
        samples: None,
        drive: Drive::Run(scenarios::rest),
    },
    Scenario {
        name: "t7-rest-motion",
        budget_id: "T7",
        covers: "frames drawn in 10 s at rest, the empty Workbench, reduced motion off",
        budget: Budget::Frames(0),
        samples: None,
        drive: Drive::Run(scenarios::rest_with_motion),
    },
    Scenario {
        name: "t7-rest-code",
        budget_id: "T7",
        covers: "frames drawn in 10 s at rest, GeppIO Code with a project, reduced motion off",
        budget: Budget::Frames(0),
        samples: None,
        drive: Drive::Run(scenarios::rest_in_code),
    },
    Scenario {
        name: "t-git-save",
        budget_id: UNBUDGETED,
        covers: "a save to the Git result that follows it, 1,000 files, 10 MiB of loose objects",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::git_save),
    },
    Scenario {
        name: "t-git-save-10000",
        budget_id: UNBUDGETED,
        covers: "the same at 10,000 files and 50 MiB of objects in one pack",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::git_save_large),
    },
    Scenario {
        name: "t-git-save-sha256",
        budget_id: UNBUDGETED,
        covers: "the same as t-git-save in a repository of the SHA-256 object format",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::git_save_sha256),
    },
    Scenario {
        name: "t-git-save-deep",
        budget_id: UNBUDGETED,
        covers: "the same at 900 files in 225 folders and 80 tags, the file five folders down",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::git_save_deep),
    },
    Scenario {
        name: "t-git-refresh",
        budget_id: UNBUDGETED,
        covers: "Refresh to the status of the whole project it brings, 1,000 files in 10 folders",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::git_refresh),
    },
    Scenario {
        name: "t-git-refresh-10000",
        budget_id: UNBUDGETED,
        covers: "the same at 10,000 files in 20 folders and 50 MiB of objects in one pack",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::git_refresh_large),
    },
    Scenario {
        name: "t-git-refresh-deep",
        budget_id: UNBUDGETED,
        covers: "the same at 900 files in 225 folders and 80 tags",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::git_refresh_deep),
    },
    Scenario {
        name: "t-git-refresh-folders",
        budget_id: UNBUDGETED,
        covers: "the same at 10,500 files in 1,500 folders",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::git_refresh_folders),
    },
    Scenario {
        name: "t-git-follow",
        budget_id: UNBUDGETED,
        covers: "a file changed outside to its letter, 1,000 files; a build in an ignored folder",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(follow::git),
    },
    Scenario {
        name: "t-git-follow-20000",
        budget_id: UNBUDGETED,
        covers: "the letter's time at 20,000 files in 40 folders",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(follow::git_large),
    },
    Scenario {
        name: "t-git-refresh-100000",
        budget_id: BY_NAME,
        covers: "the same at 100,000 files in 10,000 folders; it takes minutes, most to make them",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::git_refresh_huge),
    },
    Scenario {
        name: "t-git-save-100000",
        budget_id: BY_NAME,
        covers: "t-git-save in that project",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::git_save_huge),
    },
    Scenario {
        name: "t-open-file",
        budget_id: UNBUDGETED,
        covers: "a 64 KiB file opened from the Explorer to its first frame with the text",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::open_file),
    },
    Scenario {
        name: "t-open-file-1m",
        budget_id: UNBUDGETED,
        covers: "the same with a 1 MiB file",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(shown::open_file_large),
    },
    Scenario {
        name: "t-follow-file",
        budget_id: UNBUDGETED,
        covers: "the longest that a new text of an open 1 KiB file, written outside, holds the thread",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(follow::small),
    },
    Scenario {
        name: "t-follow-file-1m",
        budget_id: UNBUDGETED,
        covers: "the same with 1,040,000 bytes in 30,000 lines",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(follow::large),
    },
    Scenario {
        name: "t-plugin-answer",
        budget_id: UNBUDGETED,
        covers: "a press in a plugin's form to the first frame with what the plugin answered",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(plugins::answer),
    },
    Scenario {
        name: "t-plugin-back",
        budget_id: UNBUDGETED,
        covers: "GeppIO Code left for the Workbench to its first frame, two widgets of plugins in it",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(plugins::back),
    },
    Scenario {
        name: "t-explorer-create",
        budget_id: UNBUDGETED,
        covers: "a file created in a folder of 20,000 files to the frame that shows it",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(explorer::create),
    },
    Scenario {
        name: "t-explorer-follow",
        budget_id: UNBUDGETED,
        covers: "a file made outside in an unfolded folder of 100 files to the frame that shows it",
        budget: MEASURE,
        samples: FOLLOWED,
        drive: Drive::Run(follow::tree),
    },
    Scenario {
        name: "t-explorer-follow-20000",
        budget_id: UNBUDGETED,
        covers: "the same in a folder of 20,000 files",
        budget: MEASURE,
        samples: FOLLOWED,
        drive: Drive::Run(follow::tree_large),
    },
    Scenario {
        name: "t-explorer-ceiling",
        budget_id: BY_NAME,
        covers: "the Explorer at its ceiling of 300,000 items: listed, refreshed, scrolled",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(explorer::ceiling),
    },
    Scenario {
        name: "t-explorer-follow-297000",
        budget_id: BY_NAME,
        covers: "t-explorer-follow in a folder of 297,000 files",
        budget: MEASURE,
        samples: SHOWN,
        drive: Drive::Run(follow::tree_huge),
    },
];

/// Whether scenario `s` is named by `name` (lowercase): its name, or its budget.
fn names(s: &Scenario, name: &str) -> bool {
    s.name == name || s.budget_id.eq_ignore_ascii_case(name)
}

/// The scenarios named in `names` (a scenario's name, or a budget such as `t1` for all of
/// its scenarios, in any case), in run order; when `names` is empty, every scenario but those
/// of [`BY_NAME`].
pub fn select(chosen: &[String]) -> Result<Vec<&'static Scenario>, Failure> {
    if let Some(option) = chosen.iter().find(|name| name.starts_with('-')) {
        return Err(Failure::new(format!(
            "`perf` takes no option (`{option}`): it reports the budgets and never fails on \
             one"
        )));
    }
    let chosen: Vec<String> = chosen.iter().map(|name| name.to_lowercase()).collect();
    if let Some(unknown) = chosen
        .iter()
        .find(|name| !SCENARIOS.iter().any(|s| names(s, name)))
    {
        let known: Vec<&str> = SCENARIOS.iter().map(|s| s.name).collect();
        return Err(Failure::new(format!(
            "no scenario `{unknown}`; the scenarios are: {} (or a budget, t1 to t7, `none` for \
             those without one, or `{BY_NAME}` for those that take minutes)",
            known.join(", ")
        )));
    }
    Ok(SCENARIOS
        .iter()
        .filter(|s| match chosen.as_slice() {
            [] => s.budget_id != BY_NAME,
            chosen => chosen.iter().any(|name| names(s, name)),
        })
        .collect())
}

/// `list`-style lines: each scenario's name, budget and what it covers.
pub fn list() -> Vec<String> {
    SCENARIOS
        .iter()
        .map(|s| format!("{:<20} {}  {}", s.name, s.budget_id, s.covers))
        .collect()
}
