//! The project search's options and its replacement: an empty result, the filters, a
//! preview applied to one file (checked on disk) and a replacement of two files interrupted
//! while the first is held.
use serde_json::Value;

use super::Case;
use super::code::{experience_code, open_project};
use crate::{Failure, launch::Launch, session::Session};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[Case {
    name: "code-search-replace",
    description: "search options, an empty result, a replacement previewed and applied, one interrupted",
    launches: &[LAUNCH, super::english(LAUNCH, &["preview"])],
    snapshots: &["empty", "options", "preview", "applied", "interrupted"],
    skip: None,
    run: search_replace,
}];

/// The plain project; each replaced file holds its transaction for 1.5 s
/// (`GEPPIO_TEST_REPLACE_HOLD`), the window in which a replacement is interrupted before its
/// next file.
pub const LAUNCH: Launch = Launch {
    project: super::fixtures::PROJECT,
    hooks: &[("GEPPIO_TEST_REPLACE_HOLD", "1500")],
    ..Launch::PLAIN
};

fn search(state: &Value) -> &Value {
    &state["projectSearch"]
}

fn replace(state: &Value) -> &Value {
    &state["projectSearch"]["replace"]
}

fn file(s: &Session, relative: &str) -> Result<String, Failure> {
    let path = s
        .project_file(relative)
        .ok_or_else(|| Failure::new("the case has no project"))?;
    std::fs::read(&path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .map_err(|e| Failure::new(format!("{relative}: {e}")))
}

fn expect_file(s: &Session, relative: &str, expected: &str) -> Result<(), Failure> {
    let actual = file(s, relative)?;
    if actual == expected {
        Ok(())
    } else {
        Err(Failure::new(format!("{relative} on disk is {actual:?}")))
    }
}

/// Runs the search in the form and waits until it found `found` matches.
fn run_search(s: &mut Session, found: u64) -> Result<(), Failure> {
    s.click("code-search-start")?;
    s.wait_for(&format!("{found} matches"), |st| {
        search(st)["status"] == "complete" && search(st)["found"].as_u64() == Some(found)
    })?;
    Ok(())
}

/// Selects the first match, previews its replacement and waits for the preview.
fn preview_first(s: &mut Session, name: &str) -> Result<(), Failure> {
    s.click("code-search-include-0")?;
    s.click("code-search-replace-preview")?;
    s.wait_for(&format!("the preview of {name}"), |st| {
        replace(st)["preparing"] == false
            && replace(st)["previewFiles"]
                .as_array()
                .is_some_and(|f| f.len() == 1 && f[0] == name)
    })?;
    Ok(())
}

pub fn search_replace(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["projectSearch"]);
    experience_code(s)?;
    open_project(s)?;
    s.click("code-activity-search")?;
    s.wait_for("the Search activity", |st| st["codeActivity"] == "search")?;
    s.click("code-search-query")?;
    s.type_text("Gamma")?;
    s.click("code-search-match-case")?;
    run_search(s, 0)?;
    s.snapshot("empty")?;
    s.click("code-search-match-case")?;
    s.click("code-search-filters")?;
    run_search(s, 2)?;
    s.snapshot("options")?;
    s.click("code-search-filters")?;
    s.click("code-search-replace")?;
    s.click("code-search-replacement")?;
    s.type_text("delta")?;
    preview_first(s, "notes.txt")?;
    s.snapshot("preview")?;
    s.click("code-search-replace-confirm")?;
    s.wait_for("the replacement written", |st| {
        replace(st)["applying"] == false && replace(st)["outcomes"]["notes.txt"].is_string()
    })?;
    s.snapshot("applied")?;
    expect_file(s, "notes.txt", "alpha\nbeta\ndelta\n")?;
    expect_file(s, "src/main.txt", "first line\nsecond line with gamma\n")?;
    // A replacement over two files, interrupted while the first one is held: the first is
    // written, the second is not.
    s.click("code-search-query")?;
    s.press("ctrl-a")?;
    s.type_text("on")?;
    run_search(s, 2)?;
    s.click("code-search-replace-all")?;
    s.click("code-search-replace-preview")?;
    s.wait_for("the preview of two files", |st| {
        replace(st)["preparing"] == false
            && replace(st)["previewFiles"]
                .as_array()
                .is_some_and(|f| f.len() == 2)
    })?;
    s.click("code-search-replace-confirm")?;
    s.wait_for("the replacement holding its first file", |st| {
        replace(st)["applying"] == true
    })?;
    s.click("code-search-replace-cancel")?;
    s.wait_for("the replacement interrupted", |st| {
        replace(st)["applying"] == false
    })?;
    s.snapshot("interrupted")?;
    expect_file(
        s,
        "README.md",
        "# Fixture\n\nA small project for the applicatidelta cases.\n",
    )?;
    expect_file(s, "src/main.txt", "first line\nsecond line with gamma\n")
}
