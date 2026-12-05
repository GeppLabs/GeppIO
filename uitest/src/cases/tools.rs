//! GeppIO Code cases over the terminal session, the project reports and the floating
//! windows.
use serde_json::Value;

use super::Case;
use super::code::{experience_code, open_project};
use crate::{Failure, launch::Launch, session::Session};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[
    Case {
        name: "code-terminal",
        description: "the terminal in the fixture project: no session, running, ended",
        launches: &[
            super::code::PROJECT_LAUNCH,
            super::english(super::code::PROJECT_LAUNCH, &["none", "running"]),
        ],
        snapshots: &["none", "running", "closed"],
        skip: None,
        run: terminal,
    },
    Case {
        name: "project-reports",
        description: "the project reports in their floating window: a report, the list, another report",
        launches: &[REPORTS_LAUNCH, super::english(REPORTS_LAUNCH, &["window"])],
        snapshots: &["window", "report-list", "second-report"],
        skip: None,
        run: project_reports,
    },
    Case {
        name: "floating-windows",
        description: "the Git, Search and Reports windows together: raised, moved by keyboard, closed",
        launches: &[REPORTS_LAUNCH, super::english(REPORTS_LAUNCH, &["stack"])],
        snapshots: &["stack", "raised", "moved", "closed-one"],
        skip: None,
        run: floating_windows,
    },
];

/// The project with its reports (`.geppio/tools.json`).
pub const REPORTS_LAUNCH: Launch = Launch {
    project: super::fixtures::PROJECT_WITH_REPORTS,
    ..Launch::PLAIN
};

fn phase(state: &Value) -> &Value {
    &state["terminal"]["phase"]
}

/// The terminal of the Bottom card in the fixture project: no session, running, and ended
/// with "Encerrar". Only the toolbar, the status and the phase are recorded, never the
/// shell's output.
pub fn terminal(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["terminal/phase"]);
    experience_code(s)?;
    open_project(s)?;
    s.snapshot("none")?;
    s.click("terminal-start")?;
    s.wait_for("the shell running", |st| phase(st) == "running")?;
    s.snapshot("running")?;
    s.click("terminal-close")?;
    s.wait_for("the session ended", |st| phase(st) == "closed")?;
    s.snapshot("closed")
}

/// The report fields that never change from run to run (the last read time does).
const REPORT_FIELDS: &[&str] = &[
    "tools/reports",
    "tools/selected",
    "tools/status",
    "tools/blocks",
    "tools/window",
];

/// "Relatórios do projeto" as a floating window: the first report, the list of reports and
/// the second one.
pub fn project_reports(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(REPORT_FIELDS);
    experience_code(s)?;
    open_project(s)?;
    s.click("code-tools-window")?;
    s.wait_for("the reports read", |st| {
        st["tools"]["window"] == true && st["tools"]["status"] == "ready"
    })?;
    s.snapshot("window")?;
    s.click("tools-report")?;
    s.wait_idle()?;
    s.snapshot("report-list")?;
    s.click("tools-report-option-sizes")?;
    s.wait_for("the second report", |st| st["tools"]["selected"] == "sizes")?;
    s.snapshot("second-report")
}

fn kinds(state: &Value) -> Vec<String> {
    state["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| w["kind"].as_str().map(str::to_owned))
        .collect()
}

/// Opens one floating window from GeppIO Code: the activity `activity` (if any) shows its
/// button `button`.
fn open_window(
    s: &mut Session,
    activity: Option<&str>,
    button: &str,
    count: usize,
) -> Result<(), Failure> {
    if let Some(activity) = activity {
        s.click(activity)?;
        s.wait_idle()?;
    }
    s.click(button)?;
    s.wait_for(&format!("{count} windows"), |st| kinds(st).len() == count)?;
    Ok(())
}

/// The Git, Search and Reports windows open together; a click raises the one below, its
/// move button moves it by keyboard, and Escape closes it.
pub fn floating_windows(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["windows"]);
    experience_code(s)?;
    open_project(s)?;
    open_window(s, Some("code-activity-git"), "code-git-window", 1)?;
    open_window(s, Some("code-activity-search"), "code-search-window", 2)?;
    open_window(s, None, "code-tools-window", 3)?;
    s.snapshot("stack")?;
    s.click("git-window-grip")?;
    s.wait_for("the Git window on top", |st| {
        kinds(st).last().is_some_and(|k| k == "git")
    })?;
    s.snapshot("raised")?;
    let before = s.state()?["windows"].clone();
    s.click("git-window-move")?;
    s.press("shift-left shift-left shift-down")?;
    s.press("enter")?;
    s.wait_for("the Git window moved", |st| st["windows"] != before)?;
    s.snapshot("moved")?;
    s.press("escape")?;
    s.wait_for("the Git window closed", |st| {
        !kinds(st).iter().any(|k| k == "git")
    })?;
    s.snapshot("closed-one")
}
