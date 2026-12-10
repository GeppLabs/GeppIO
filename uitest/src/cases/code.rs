//! GeppIO Code cases over a small project folder the case creates: the Explorer and the
//! editor, and the project search.
use serde_json::Value;

use super::Case;
use crate::{Failure, launch::Launch, session::Session};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[
    Case {
        name: "code-explorer",
        description: "the Explorer lists the project; a file opens, is edited and saved",
        launches: &[PROJECT_LAUNCH, super::english(PROJECT_LAUNCH, &["opened"])],
        snapshots: &["empty", "tree", "opened", "dirty", "saved"],
        skip: None,
        run: explorer,
    },
    Case {
        name: "code-search",
        description: "a project search lists its results and a result opens its file",
        launches: &[PROJECT_LAUNCH],
        snapshots: &["results", "opened"],
        skip: None,
        run: search,
    },
];

/// The light theme at 100% with the plain fixture project.
pub const PROJECT_LAUNCH: Launch = Launch {
    project: super::fixtures::PROJECT,
    ..Launch::PLAIN
};

pub(crate) fn experience_code(s: &mut Session) -> Result<(), Failure> {
    s.click("app-geppio-code")?;
    s.wait_for("GeppIO Code", |st| st["experience"] == "geppio-code")?;
    Ok(())
}

/// Opens the fixture project through "Abrir pasta" (the test hook answers the folder
/// picker) and waits for its tree and for the first Git check of the folder to end: the
/// Explorer's Git line changes when it does, and what follows that line moves with it.
pub(super) fn open_project(s: &mut Session) -> Result<(), Failure> {
    s.click("explorer-pick")?;
    s.wait_for("the project tree", |st| {
        !st["project"].is_null()
            && st["explorer"]["busy"] == Value::Bool(false)
            && st["explorer"]["rows"]
                .as_array()
                .is_some_and(|r| r.len() >= 3)
    })?;
    s.wait_for("the first Git check of the folder", |st| {
        st["git"]["busy"] == Value::Bool(false)
            && (st["git"]["repo"] == Value::Bool(true) || !st["git"]["error"].is_null())
    })?;
    Ok(())
}

/// The automation id of the element on screen whose id starts with `prefix` and whose name is
/// `name`.
pub(crate) fn element_named(tree: &Value, prefix: &str, name: &str) -> Option<String> {
    tree["elements"]
        .as_array()?
        .iter()
        .find(|e| e["name"] == name && e["id"].as_str().is_some_and(|id| id.starts_with(prefix)))
        .and_then(|e| e["id"].as_str())
        .map(str::to_owned)
}

/// The Explorer lists the files, a file opens in the editor, typing marks it dirty and
/// saving writes the bytes.
pub fn explorer(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&[
        "experience",
        "codeActivity",
        "project",
        "explorer",
        "documents",
    ]);
    experience_code(s)?;
    s.snapshot("empty")?;
    open_project(s)?;
    s.snapshot("tree")?;
    let tree = s.tree()?;
    let notes = element_named(&tree, "explorer-tree-row-", "notes.txt")
        .ok_or_else(|| Failure::new("the Explorer shows no notes.txt"))?;
    s.click(&notes)?;
    s.wait_for("notes.txt in the editor", |st| {
        st["documents"]["active"] == "notes.txt"
    })?;
    s.snapshot("opened")?;
    // The editor takes the keys once it has the focus; the caret goes to the start.
    let tree = s.tree()?;
    let editor =
        super::first_id(&tree, "editor-").ok_or_else(|| Failure::new("no editor on screen"))?;
    s.click(&editor)?;
    s.press("ctrl-home")?;
    s.type_text("zeta ")?;
    s.wait_for("notes.txt dirty", |st| {
        st["documents"]["tabs"]
            .as_array()
            .is_some_and(|tabs| tabs.iter().any(|t| t[0] == "notes.txt" && t[1] == true))
    })?;
    s.snapshot("dirty")?;
    s.press("ctrl-s")?;
    s.wait_for("notes.txt saved", |st| {
        st["documents"]["tabs"]
            .as_array()
            .is_some_and(|tabs| tabs.iter().any(|t| t[0] == "notes.txt" && t[1] == false))
    })?;
    s.snapshot("saved")?;
    let path = s
        .project_file("notes.txt")
        .ok_or_else(|| Failure::new("the case has no project"))?;
    let bytes = std::fs::read(&path).map_err(|e| Failure::new(format!("notes.txt: {e}")))?;
    if bytes != b"zeta alpha\nbeta\ngamma\n" {
        return Err(Failure::new(format!(
            "notes.txt on disk is {:?}",
            String::from_utf8_lossy(&bytes)
        )));
    }
    Ok(())
}

/// A word searched in the project lists its results, and a result opens its file.
pub fn search(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&[
        "experience",
        "codeActivity",
        "project",
        "projectSearch",
        "documents",
    ]);
    experience_code(s)?;
    open_project(s)?;
    s.click("code-activity-search")?;
    s.wait_for("the Search activity", |st| st["codeActivity"] == "search")?;
    s.click("code-search-query")?;
    s.type_text("gamma")?;
    s.press("enter")?;
    s.wait_for("the search results", |st| {
        st["projectSearch"]["status"] == "complete"
            && st["projectSearch"]["results"].as_u64() == Some(2)
    })?;
    s.snapshot("results")?;
    s.click("code-search-result-0")?;
    s.wait_for("the result's file in the editor", |st| {
        st["documents"]["active"].is_string()
    })?;
    s.snapshot("opened")
}
