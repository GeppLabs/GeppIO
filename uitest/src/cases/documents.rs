//! GeppIO Code cases over the documents: tabs and editor groups, an open file that another
//! program writes, the choice when its tab changed too, Quick Open and the recovery of an
//! unsaved draft after the application is reopened.
use std::path::PathBuf;

use serde_json::Value;

use super::Case;
use super::code::{element_named, experience_code, open_project};
use crate::{Failure, launch::Launch, session::Session};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[
    Case {
        name: "code-documents",
        description: "tabs, two editor groups, a pinned and a moved tab, find and replace, a changed tab",
        launches: &[
            super::code::PROJECT_LAUNCH,
            super::english(
                super::code::PROJECT_LAUNCH,
                &["organize-menu", "find-replace"],
            ),
        ],
        snapshots: &[
            "two-tabs",
            "split",
            "organize-menu",
            "pinned",
            "moved",
            "find",
            "find-replace",
            "changed",
        ],
        skip: None,
        run: documents,
    },
    Case {
        name: "code-documents-on-disk",
        description: "another program changes, restores and deletes an open file",
        launches: &[
            super::code::PROJECT_LAUNCH,
            super::english(super::code::PROJECT_LAUNCH, &["conflict", "missing"]),
        ],
        snapshots: &["reloaded", "conflict", "missing"],
        skip: None,
        run: on_disk,
    },
    Case {
        name: "code-documents-conflict",
        description: "a changed tab whose file changed: the bar, and each of its answers",
        launches: &[
            Launch {
                tag: Some("light"),
                ..super::code::PROJECT_LAUNCH
            },
            super::english(super::code::PROJECT_LAUNCH, &["asked", "narrow"]),
            Launch {
                tag: Some("dark"),
                theme: "dark",
                only: &["asked", "narrow"],
                ..super::code::PROJECT_LAUNCH
            },
        ],
        snapshots: &["asked", "kept", "narrow", "taken"],
        skip: None,
        run: conflict,
    },
    Case {
        name: "code-quick-open",
        description: "Quick Open lists a query's files, Enter opens one, Escape closes it",
        launches: &[
            super::code::PROJECT_LAUNCH,
            super::english(super::code::PROJECT_LAUNCH, &["results"]),
        ],
        snapshots: &["open", "results", "opened", "closed"],
        skip: None,
        run: quick_open,
    },
    Case {
        name: "code-recovery",
        description: "an unsaved draft offered again after the application reopens, and restored",
        launches: &[
            Launch::PLAIN,
            super::english(Launch::PLAIN, &["notice", "copies"]),
        ],
        snapshots: &["draft-written", "notice", "copies", "restored"],
        skip: None,
        run: recovery,
    },
];

fn groups(state: &Value) -> &Value {
    &state["documents"]["groups"]
}

fn dirty(state: &Value, name: &str) -> bool {
    state["documents"]["tabs"]
        .as_array()
        .is_some_and(|tabs| tabs.iter().any(|t| t[0] == name && t[1] == true))
}

/// Opens the Explorer's file `name` and waits until it is the active document.
fn open_file(s: &mut Session, name: &str) -> Result<(), Failure> {
    let tree = s.tree()?;
    let node = element_named(&tree, "explorer-tree-row-", name)
        .ok_or_else(|| Failure::new(format!("the Explorer shows no {name}")))?;
    s.click(&node)?;
    s.wait_for(&format!("{name} in the editor"), |st| {
        st["documents"]["active"] == name
    })?;
    Ok(())
}

/// Two files in tabs, split into two groups, the "Organizar abas" menu, a pinned tab, a tab
/// moved to the other group (the copy of a document open in both groups is read-only in the
/// group that is not active: `documents.groups.readOnly`), the editor's find and replace
/// rows, and a changed tab.
pub fn documents(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["documents"]);
    experience_code(s)?;
    open_project(s)?;
    open_file(s, "notes.txt")?;
    open_file(s, "README.md")?;
    s.snapshot("two-tabs")?;
    s.click("code-editor-split")?;
    s.wait_for("two groups", |st| groups(st)["split"] == true)?;
    s.snapshot("split")?;
    s.click("document-tab-1")?;
    s.wait_for("notes.txt selected on the left", |st| {
        groups(st)["selected"][0] == "notes.txt"
    })?;
    s.click("code-editor-tabs")?;
    s.wait_idle()?;
    s.snapshot("organize-menu")?;
    s.click("organize-pin")?;
    s.wait_for("notes.txt pinned", |st| {
        groups(st)["pinned"]
            .as_array()
            .is_some_and(|p| p.iter().any(|n| n == "notes.txt"))
    })?;
    s.snapshot("pinned")?;
    s.click("code-editor-move-other")?;
    s.wait_for("notes.txt in the right group", |st| {
        groups(st)["sides"][1]
            .as_array()
            .is_some_and(|side| side.iter().any(|n| n == "notes.txt"))
    })?;
    s.snapshot("moved")?;
    s.click("editor-right-1")?;
    s.press("ctrl-f")?;
    s.wait_for("the find widget", |st| st["documents"]["find"] == "open")?;
    s.snapshot("find")?;
    s.press("escape")?;
    s.press("ctrl-h")?;
    s.wait_idle()?;
    s.snapshot("find-replace")?;
    s.press("escape")?;
    s.wait_for("the find widget closed", |st| {
        st["documents"]["find"] == "closed"
    })?;
    s.press("ctrl-end")?;
    s.type_text("zeta")?;
    s.wait_for("notes.txt changed", |st| dirty(st, "notes.txt"))?;
    s.snapshot("changed")?;
    // Closing a changed tab asks in a system message box, which a case never opens; the
    // change is saved instead, so the application quits with nothing to ask.
    s.press("ctrl-s")?;
    s.wait_for("notes.txt saved", |st| {
        !dirty(st, "notes.txt") && st["documents"]["busy"] == false
    })?;
    Ok(())
}

/// The project's `notes.txt` on the disk.
fn notes(s: &Session) -> Result<PathBuf, Failure> {
    s.project_file("notes.txt")
        .ok_or_else(|| Failure::new("the case has no project"))
}

/// Another program writes `text` in `notes.txt`.
fn outside(s: &Session, text: &str) -> Result<(), Failure> {
    std::fs::write(notes(s)?, text).map_err(|e| Failure::new(format!("notes.txt: {e}")))
}

/// The length of the active document's draft.
fn length(state: &Value) -> Option<u64> {
    state["documents"]["textLength"].as_u64()
}

/// How many documents say something of their file.
fn errors(state: &Value) -> Option<usize> {
    state["documents"]["errors"].as_array().map(Vec::len)
}

/// Another program writes the open `notes.txt`: a tab without changes takes the text, one with
/// a change keeps it and says so until the file is as before, and a deleted file keeps its tab
/// while its row leaves the tree. Nothing in the window is touched for it.
fn on_disk(s: &mut Session) -> Result<(), Failure> {
    const LONGER: &str = "alpha\nbeta\ngamma\ndelta\n";

    s.keep_state(&["documents"]);
    experience_code(s)?;
    open_project(s)?;
    open_file(s, "notes.txt")?;
    outside(s, LONGER)?;
    s.wait_for("the new text", |st| length(st) == Some(23))?;
    s.snapshot("reloaded")?;

    s.click("editor-left-1")?;
    s.press("ctrl-end")?;
    s.type_text("zeta")?;
    s.wait_for("notes.txt changed", |st| dirty(st, "notes.txt"))?;
    outside(s, "one\n")?;
    let state = s.wait_for("the file's change", |st| errors(st) == Some(1))?;
    if length(&state) != Some(27) || !dirty(&state, "notes.txt") {
        return Err(Failure::new("the tab lost its change"));
    }
    s.snapshot("conflict")?;

    // The file is as the tab knows it again: the change can be saved, and the application quits
    // with nothing to ask.
    outside(s, LONGER)?;
    s.wait_for("no conflict", |st| errors(st) == Some(0))?;
    s.press("ctrl-s")?;
    s.wait_for("notes.txt saved", |st| {
        !dirty(st, "notes.txt") && st["documents"]["busy"] == false
    })?;
    std::fs::remove_file(notes(s)?).map_err(|e| Failure::new(format!("notes.txt: {e}")))?;
    let state = s.wait_for("the missing file", |st| errors(st) == Some(1))?;
    if length(&state) != Some(27) {
        return Err(Failure::new("the tab lost its text"));
    }
    s.snapshot("missing")
}

/// Another program writes the open `notes.txt` while its tab has a change, twice: the person
/// keeps their text and saves it over the other one, then takes the disk's, both by keyboard: a
/// bar that has just come takes no click, and a case does not wait by the clock. With two groups,
/// the left one as narrow as it can be, both have the bar.
fn conflict(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["documents"]);
    experience_code(s)?;
    open_project(s)?;
    open_file(s, "notes.txt")?;
    s.click("editor-left-1")?;
    s.press("ctrl-end")?;
    s.type_text("zeta")?;
    s.wait_for("notes.txt changed", |st| dirty(st, "notes.txt"))?;
    outside(s, "another text\n")?;
    s.wait_for("the file's change", |st| errors(st) == Some(1))?;
    s.snapshot("asked")?;

    // The tab, its close button, the first answer, the second one.
    s.click("document-tab-1")?;
    s.press("tab tab tab space")?;
    let state = s.wait_for("the text kept", |st| errors(st) == Some(0))?;
    if length(&state) != Some(21) || !dirty(&state, "notes.txt") {
        return Err(Failure::new("the tab lost its change"));
    }
    s.snapshot("kept")?;
    s.press("ctrl-s")?;
    s.wait_for("notes.txt saved", |st| {
        !dirty(st, "notes.txt") && st["documents"]["busy"] == false
    })?;
    let saved = std::fs::read_to_string(notes(s)?).ok();
    if !saved.is_some_and(|text| text.len() == 21 && text.contains("zeta")) {
        return Err(Failure::new("the save did not replace the other text"));
    }

    s.type_text("eta")?;
    s.wait_for("notes.txt changed again", |st| dirty(st, "notes.txt"))?;
    outside(s, "the second one\n")?;
    s.wait_for("the file's second change", |st| errors(st) == Some(1))?;
    s.click("code-editor-split")?;
    s.wait_for("two groups", |st| groups(st)["split"] == true)?;
    s.click("code-editor-divider")?;
    s.press("home")?;
    s.wait_idle()?;
    s.snapshot("narrow")?;
    // The left group's tab, its close button, the first answer.
    s.click("document-tab-1")?;
    s.press("tab tab space")?;
    s.wait_for("the disk's text", |st| {
        length(st) == Some(15) && !dirty(st, "notes.txt") && errors(st) == Some(0)
    })?;
    s.snapshot("taken")
}

/// Quick Open lists the files matching a query, Enter opens the first, Escape closes it.
pub fn quick_open(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["quickOpen", "documents/active"]);
    experience_code(s)?;
    open_project(s)?;
    s.click("code-quick-open")?;
    s.wait_for("Quick Open", |st| st["quickOpen"]["visible"] == true)?;
    s.snapshot("open")?;
    s.type_text("main")?;
    s.wait_for("one file found", |st| {
        st["quickOpen"]["inventory"] == true && st["quickOpen"]["count"] == 1
    })?;
    s.snapshot("results")?;
    s.press("enter")?;
    s.wait_for("main.txt in the editor", |st| {
        st["documents"]["active"] == "main.txt" && st["quickOpen"]["visible"] == false
    })?;
    s.snapshot("opened")?;
    s.click("code-quick-open")?;
    s.wait_for("Quick Open again", |st| st["quickOpen"]["visible"] == true)?;
    s.press("escape")?;
    s.wait_for("Quick Open closed", |st| {
        st["quickOpen"]["visible"] == false
    })?;
    s.snapshot("closed")
}

/// A new document's draft copy is written; after the application closes and opens again on
/// the same profile, the Workbench's notice offers it, the recovery control of GeppIO Code
/// lists it and it is restored.
pub fn recovery(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["experience", "recovery", "documents/tabs"]);
    experience_code(s)?;
    s.click("code-editor-new")?;
    s.wait_for("an untitled document", |st| {
        st["documents"]["tabs"]
            .as_array()
            .is_some_and(|t| t.len() == 1)
    })?;
    s.click("editor-left-1")?;
    s.type_text("draft text")?;
    s.wait_for("the draft copy written", |st| {
        st["recovery"]["phase"] == "confirmed"
    })?;
    s.snapshot("draft-written")?;
    s.restart()?;
    // The Workbench shows the notice beside the app switcher; it opens GeppIO Code.
    s.wait_for("the copy offered", |st| {
        st["recovery"]["choices"]
            .as_array()
            .is_some_and(|c| !c.is_empty())
    })?;
    s.snapshot("notice")?;
    s.click("draft-recovery-notice")?;
    s.wait_for("GeppIO Code", |st| st["experience"] == "geppio-code")?;
    s.click("code-editor-recovery")?;
    s.wait_idle()?;
    s.snapshot("copies")?;
    s.click("draft-recovery-restore-0")?;
    s.wait_for("the draft restored", |st| {
        st["documents"]["tabs"]
            .as_array()
            .is_some_and(|t| !t.is_empty())
    })?;
    s.snapshot("restored")
}
