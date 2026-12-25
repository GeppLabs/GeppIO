//! GeppIO Code over a Git repository the runner builds with the system `git`
//! ([`super::fixtures::prepare_repository`]): the Explorer's decorations, the Git activity,
//! a comparison, staging and unstaging, the history and the Git window; what the runner then does
//! in it as another program; and over the same repository with Git 3.0's defaults (the SHA-256
//! object format and `reftable` references), whose reads and index actions are the same.
use std::{path::PathBuf, time::Duration};

use serde_json::Value;

use super::Case;
use super::code::{element_named, experience_code, open_project};
use crate::{Failure, launch::Launch, session::Session};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[
    Case {
        name: "code-git",
        description: "a Git repository: decorations, changes, a comparison, staging, history, the Git window, another program's changes",
        launches: &[LAUNCH, super::english(LAUNCH, &["activity"])],
        snapshots: &[
            "explorer",
            "activity",
            "comparison",
            "staged",
            "unstaged",
            "history",
            "window",
            "outside",
        ],
        skip: Some(super::fixtures::git_missing),
        run: git_flow,
    },
    Case {
        name: "code-git-sha256",
        description: "a Git repository of SHA-256 objects and reftable references: decorations, changes, a comparison, staging, history, another program's changes",
        launches: &[SHA256_LAUNCH],
        snapshots: &[
            "explorer",
            "activity",
            "comparison",
            "staged",
            "unstaged",
            "history",
        ],
        skip: Some(super::fixtures::git_missing),
        run: sha256_flow,
    },
];

/// The repository fixture, light theme at 100%.
pub const LAUNCH: Launch = Launch {
    project: super::fixtures::REPOSITORY,
    prepare: Some(super::fixtures::prepare_repository),
    ..Launch::PLAIN
};

/// The same repository with Git 3.0's defaults: SHA-256 objects, `reftable` references.
pub const SHA256_LAUNCH: Launch = Launch {
    prepare: Some(super::fixtures::prepare_repository_sha256),
    ..LAUNCH
};

fn git(state: &Value) -> &Value {
    &state["git"]
}

fn idle_git(state: &Value) -> bool {
    git(state)["busy"] == false
}

/// The number of the change row `prefix` shows for `name` (`git-code-file-working-3`).
fn change(s: &mut Session, prefix: &str, name: &str) -> Result<String, Failure> {
    let tree = s.tree()?;
    let id = element_named(&tree, prefix, name)
        .ok_or_else(|| Failure::new(format!("no change row of {name} under `{prefix}`")))?;
    Ok(id[prefix.len()..].to_owned())
}

/// The repository opened, its Explorer and its Git activity, and the comparison of
/// `notes.txt`, closed again; returns the number of its change row.
fn open_and_compare(s: &mut Session) -> Result<String, Failure> {
    s.keep_state(&["codeActivity", "git", "explorer/git"]);
    experience_code(s)?;
    open_project(s)?;
    s.wait_for("the repository's status", |st| {
        idle_git(st) && git(st)["branch"] == "main"
    })?;
    s.snapshot("explorer")?;
    s.click("code-activity-git")?;
    s.wait_for("the Git activity", |st| {
        st["codeActivity"] == "git" && idle_git(st)
    })?;
    s.snapshot("activity")?;
    let notes = change(s, "git-code-file-working-", "notes.txt")?;
    s.click(&format!("git-code-file-working-{notes}"))?;
    s.wait_for("the comparison of notes.txt", |st| {
        git(st)["comparison"] == "notes.txt" && idle_git(st)
    })?;
    s.snapshot("comparison")?;
    s.press("escape")?;
    s.wait_for("the comparison closed", |st| {
        git(st)["comparison"].is_null()
    })?;
    Ok(notes)
}

fn history(s: &mut Session) -> Result<(), Failure> {
    s.click("git-code-history")?;
    s.wait_for("the history", |st| {
        idle_git(st) && git(st)["history"].as_array().is_some_and(|h| !h.is_empty())
    })?;
    s.snapshot("history")
}

/// `notes.txt` (change row `notes`) staged, then unstaged again.
fn stage_and_unstage(s: &mut Session, notes: &str) -> Result<(), Failure> {
    s.click(&format!("git-code-action-working-{notes}"))?;
    s.wait_for("notes.txt staged", |st| {
        idle_git(st) && git(st)["staged"] == 2 && git(st)["unstaged"] == 0
    })?;
    s.snapshot("staged")?;
    let notes = change(s, "git-code-file-index-", "notes.txt")?;
    s.click(&format!("git-code-action-index-{notes}"))?;
    s.wait_for("notes.txt unstaged", |st| {
        idle_git(st) && git(st)["staged"] == 1 && git(st)["unstaged"] == 1
    })?;
    s.snapshot("unstaged")
}

pub fn git_flow(s: &mut Session) -> Result<(), Failure> {
    let notes = open_and_compare(s)?;
    stage_and_unstage(s, &notes)?;
    history(s)?;
    s.click("code-git-window")?;
    s.wait_for("the Git window", |st| {
        idle_git(st) && git(st)["window"].is_object()
    })?;
    s.snapshot("window")?;
    s.click("git-window-close")?;
    edited_outside(s)?;
    s.snapshot("outside")?;
    committed_outside(s)
}

/// [`git_flow`] in the repository with Git 3.0's defaults, without the Git window: its
/// Explorer, its activity, a comparison, staging and unstaging, the history, and what another
/// program does.
pub fn sha256_flow(s: &mut Session) -> Result<(), Failure> {
    let notes = open_and_compare(s)?;
    stage_and_unstage(s, &notes)?;
    history(s)?;
    edited_outside(s)?;
    committed_outside(s)
}

/// The longest that a change by another program takes to show: a status follows it by itself, after
/// ten times what the last one took.
const FOLLOWS: Duration = Duration::from_secs(60);

fn repository(s: &Session) -> Result<PathBuf, Failure> {
    let folder = s.project_folder().map(PathBuf::from);
    folder.ok_or_else(|| Failure::new("the case has no project folder"))
}

/// `README.md` written by the runner: the Explorer gets its letter, and nothing here asks for it.
fn edited_outside(s: &mut Session) -> Result<(), Failure> {
    s.click("code-activity-explorer")?;
    let file = repository(s)?.join("README.md");
    std::fs::write(&file, "# Fixture\n\nChanged by another program.\n")
        .map_err(|e| Failure::new(format!("README.md: {e}")))?;
    s.wait_within(FOLLOWS, "the letter of README.md", |st| {
        let changes = git(st)["changes"].as_array();
        changes.is_some_and(|all| all.iter().any(|one| one == " M README.md"))
    })
    .map(drop)
}

/// All that changed committed by the runner, which then makes another branch: the letters go, and
/// the branch has its name.
fn committed_outside(s: &mut Session) -> Result<(), Failure> {
    let folder = repository(s)?;
    let run = |args: &[&str]| super::fixtures::git(&folder, args);
    run(&["add", "--all"])?;
    run(&["commit", "--quiet", "--message", "Change the files"])?;
    s.wait_within(FOLLOWS, "no letter after the commit", |st| {
        git(st)["changes"].as_array().is_some_and(Vec::is_empty)
    })?;
    run(&["switch", "--quiet", "--create", "outside"])?;
    s.wait_within(FOLLOWS, "the other branch's name", |st| {
        git(st)["branch"] == "outside"
    })
    .map(drop)
}
