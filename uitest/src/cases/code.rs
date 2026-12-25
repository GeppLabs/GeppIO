//! GeppIO Code cases over a small project folder the case creates: the Explorer and the
//! editor, and the project search.
use serde_json::{Value, json};

use super::Case;
use crate::{Failure, launch::Launch, session::Session};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[
    Case {
        name: "code-explorer",
        description: "the Explorer lists the project; a file opens, is edited, saved and opens again",
        launches: &[PROJECT_LAUNCH, super::english(PROJECT_LAUNCH, &["opened"])],
        snapshots: &["empty", "tree", "opened", "dirty", "saved"],
        skip: None,
        run: explorer,
    },
    Case {
        name: "code-explorer-files",
        description: "a file or folder created, renamed or found on disk takes its place in the tree",
        launches: &[PROJECT_LAUNCH],
        snapshots: &["created", "renamed", "found", "followed", "refreshed"],
        skip: None,
        run: explorer_files,
    },
    Case {
        name: "code-explorer-refused",
        description: "a folder that cannot be listed says why, and lists when it can",
        launches: &[PROJECT_LAUNCH, super::english(PROJECT_LAUNCH, &["refused"])],
        snapshots: &["refused", "listed"],
        skip: None,
        run: explorer_refused,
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
    // The Explorer's message about Git is measured in the frame that first shows it, and has its
    // button in place in the one after: a frame more than a window at rest is asked for.
    s.wait_idle()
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
    // The save put a new file in the place of the listed one: its row still opens it.
    let tree = s.tree()?;
    let close = super::first_id(&tree, "document-tab-close-")
        .ok_or_else(|| Failure::new("the tab has no close button"))?;
    s.click(&close)?;
    s.wait_for("no document", |st| st["documents"]["active"].is_null())?;
    s.click(&notes)?;
    s.wait_for("the saved notes.txt open again from its row", |st| {
        st["documents"]["tabs"] == json!([["notes.txt", false, "project"]])
    })?;
    Ok(())
}

/// The names of the Explorer's rows below the root's, in order.
fn row_names(state: &Value) -> Vec<&str> {
    let rows = state["explorer"]["rows"].as_array();
    rows.into_iter()
        .flatten()
        .skip(1)
        .filter_map(|row| row[0].as_str())
        .collect()
}

/// Waits until the rows below the root's are `names` and the Explorer and Git are done; the
/// id of `main.txt`'s row then.
fn main_row_among(s: &mut Session, names: &[&str]) -> Result<String, Failure> {
    s.wait_for(&format!("the rows {}", names.join(", ")), |st| {
        st["explorer"]["busy"] == false && st["git"]["busy"] == false && row_names(st) == names
    })?;
    s.wait_idle()?;
    let tree = s.tree()?;
    element_named(&tree, "explorer-tree-row-", "main.txt")
        .ok_or_else(|| Failure::new("the Explorer shows no main.txt"))
}

/// The id of the button that lists again a folder that cannot be listed.
fn retry(s: &mut Session) -> Result<String, Failure> {
    super::first_id(&s.tree()?, "explorer-retry-")
        .ok_or_else(|| Failure::new("every folder is listed"))
}

/// A folder where another program made a name that Windows itself does not open: the folder's
/// line in the tree says that it cannot be listed, and a screen reader is told each time it is
/// asked for. Once that name is gone the folder lists by itself, and nothing more is said.
pub fn explorer_refused(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["experience", "project", "explorer"]);
    experience_code(s)?;
    open_project(s)?;
    let name = s
        .project_file("src/bad.")
        .ok_or_else(|| Failure::new("the case has no project"))?;
    // Only a path that the system takes as it is written keeps the dot at the end.
    let name = std::path::PathBuf::from(format!(r"\\?\{}", name.display()));
    std::fs::write(&name, "").map_err(|e| Failure::new(format!("bad.: {e}")))?;
    let folder = element_named(&s.tree()?, "explorer-tree-row-", "src")
        .ok_or_else(|| Failure::new("the Explorer shows no src"))?;
    s.click(&folder)?;
    let ended = |st: &Value| st["explorer"]["busy"] == false;
    s.wait_for("the end of the listing", ended)?;
    s.wait_idle()?;
    s.snapshot("refused")?;
    let again = retry(s)?;
    s.click(&again)?;
    s.wait_for("the end of the second listing", ended)?;
    s.wait_idle()?;
    retry(s)?;
    std::fs::remove_file(&name).map_err(|e| Failure::new(format!("bad.: {e}")))?;
    main_row_among(s, &["src", "main.txt", "notes.txt", "README.md"])?;
    s.snapshot("listed")
}

/// Opens the name form with the button `action` and writes `name` in it.
pub(crate) fn write_name(s: &mut Session, action: &str, name: &str) -> Result<(), Failure> {
    s.click(action)?;
    s.wait_for("the name form", |st| !st["explorerForm"].is_null())?;
    s.press("ctrl-a")?;
    s.type_text(name)?;
    s.wait_for("the name in the form", |st| {
        st["explorerForm"]["name"] == name
    })?;
    Ok(())
}

/// Opens the name form with the button `action`, writes `name` in it and submits it.
fn submit_name(s: &mut Session, action: &str, name: &str) -> Result<(), Failure> {
    write_name(s, action, name)?;
    s.click("explorer-name-submit")?;
    s.wait_for("the name form gone", |st| st["explorerForm"].is_null())?;
    Ok(())
}

/// A file created in a folder, then renamed; then two that another program writes there and one
/// that it removes, which the tree follows by itself: a refresh finds nothing else. Each takes
/// its sorted place, the created file's tab follows its new name, and the row of the file that
/// did not change stays the same one.
pub fn explorer_files(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["experience", "project", "explorer", "documents"]);
    experience_code(s)?;
    open_project(s)?;
    let tree = s.tree()?;
    let folder = element_named(&tree, "explorer-tree-row-", "src")
        .ok_or_else(|| Failure::new("the Explorer shows no src"))?;
    s.click(&folder)?;
    let main = main_row_among(s, &["src", "main.txt", "notes.txt", "README.md"])?;

    submit_name(s, "explorer-new-file", "alpha.txt")?;
    let created = ["src", "alpha.txt", "main.txt", "notes.txt", "README.md"];
    let mut rows = vec![main_row_among(s, &created)?];
    s.wait_for("alpha.txt in the editor", |st| {
        st["documents"]["active"] == "alpha.txt"
    })?;
    s.snapshot("created")?;
    let on_disk = |s: &Session, name: &str| {
        s.project_file(name)
            .ok_or_else(|| Failure::new("the case has no project"))
    };
    let (old, new) = (on_disk(s, "src/alpha.txt")?, on_disk(s, "src/zeta.txt")?);
    if !old.is_file() {
        return Err(Failure::new("alpha.txt is not on disk"));
    }

    submit_name(s, "explorer-rename", "zeta.txt")?;
    let renamed = ["src", "main.txt", "zeta.txt", "notes.txt", "README.md"];
    rows.push(main_row_among(s, &renamed)?);
    s.wait_for("the tab under its new name", |st| {
        st["documents"]["active"] == "zeta.txt"
    })?;
    s.snapshot("renamed")?;

    if old.exists() || !new.is_file() {
        return Err(Failure::new("alpha.txt is not zeta.txt on disk"));
    }
    // The cursor is on the renamed file: folding and unfolding `src` brings it back there.
    s.click(&folder)?;
    s.wait_for("src folded", |st| {
        row_names(st) == ["src", "notes.txt", "README.md"]
    })?;
    s.click(&folder)?;
    rows.push(main_row_among(s, &renamed)?);
    let outside = |s: &Session, name: &str| {
        let path = on_disk(s, &format!("src/{name}"))?;
        std::fs::write(path, "").map_err(|e| Failure::new(format!("{name}: {e}")))
    };
    outside(s, "between.txt")?;
    let mut found = vec![
        "src",
        "between.txt",
        "main.txt",
        "zeta.txt",
        "notes.txt",
        "README.md",
    ];
    rows.push(main_row_among(s, &found)?);
    submit_name(s, "explorer-new-folder", "inner")?;
    found.insert(1, "inner");
    rows.push(main_row_among(s, &found)?);
    if !on_disk(s, "src/inner")?.is_dir() {
        return Err(Failure::new("inner is not a folder on disk"));
    }
    s.snapshot("found")?;

    outside(s, "later.txt")?;
    found.insert(3, "later.txt");
    rows.push(main_row_among(s, &found)?);
    std::fs::remove_file(on_disk(s, "src/between.txt")?)
        .map_err(|e| Failure::new(format!("between.txt: {e}")))?;
    found.remove(2);
    rows.push(main_row_among(s, &found)?);
    s.snapshot("followed")?;

    s.click("explorer-refresh")?;
    rows.push(main_row_among(s, &found)?);
    s.snapshot("refreshed")?;
    if rows.iter().any(|row| *row != main) {
        return Err(Failure::new(format!(
            "main.txt's row {main} became another: {}",
            rows.join(", ")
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
