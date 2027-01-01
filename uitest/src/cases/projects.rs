//! "Projects" in the window: the list, a row's menu, and the question by which the person trusts a
//! folder and says who may see its project, with a plugin to choose.
use serde_json::Value;

use super::Case;
use super::code::{experience_code, open_project};
use crate::{
    Failure,
    launch::Launch,
    session::{CONDITION, Session},
};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[Case {
    name: "manage-projects",
    description: "the list of projects, empty and with one: its row's menu, the question of trust and \
                  of who sees it, and what is taken away",
    launches: &[
        Launch {
            tag: Some("light"),
            ..PLUGIN_LAUNCH
        },
        Launch {
            tag: Some("dark"),
            theme: "dark",
            only: &["question", "chosen", "shared"],
            ..PLUGIN_LAUNCH
        },
        super::english(PLUGIN_LAUNCH, &[]),
    ],
    snapshots: &["empty", "open", "question", "chosen", "shared"],
    skip: None,
    run: manage_projects,
}];

/// The fixture project, and the plugin `panel-form` to share it with.
const PLUGIN_LAUNCH: Launch = Launch {
    hooks: &[("GEPPIO_TEST_PLUGINS", "panel-form")],
    ..super::code::PROJECT_LAUNCH
};

const ROW: &str = "projects-list-row-0";

/// The states of the element `id` of a `tree` answer; `None` when it is not on screen.
fn states(tree: &Value, id: &str) -> Option<Vec<String>> {
    let mut elements = tree["elements"].as_array()?.iter();
    let states = elements.find(|element| element["id"] == id)?["states"].as_array();
    let states = states.into_iter().flatten().filter_map(Value::as_str);
    Some(states.map(str::to_owned).collect())
}

/// Waits, for at most [`CONDITION`], until `is` says yes of the elements on screen.
fn until(s: &mut Session, what: &str, is: impl Fn(&Value) -> bool) -> Result<(), Failure> {
    let deadline = std::time::Instant::now() + CONDITION;
    while !is(&s.tree()?) {
        if std::time::Instant::now() >= deadline {
            return Err(Failure::new(format!(
                "{what}: not within {} s",
                CONDITION.as_secs()
            )));
        }
        s.wait_idle()?;
    }
    Ok(())
}

fn shown(s: &mut Session, id: &str) -> Result<(), Failure> {
    until(s, id, |tree| states(tree, id).is_some())
}

fn gone(s: &mut Session, id: &str) -> Result<(), Failure> {
    until(s, &format!("`{id}` gone"), |tree| {
        states(tree, id).is_none()
    })
}

/// The question `id` was answered, and what came of that is done. A row's menu is of the project as it
/// was when it opened: it closes by itself when that changes.
fn answered(s: &mut Session, id: &str) -> Result<(), Failure> {
    gone(s, id)?;
    s.wait_idle()
}

/// "Manage projects…" of the project's menu.
fn managed(s: &mut Session) -> Result<(), Failure> {
    s.click("project-chip")?;
    s.click("project-manage")?;
    shown(s, "projects")
}

/// The answer `accept` of a question can be given.
fn answerable(s: &mut Session, accept: &str) -> Result<(), Failure> {
    let ready = |tree: &Value| {
        states(tree, accept).is_some_and(|states| !states.iter().any(|state| state == "disabled"))
    };
    until(s, &format!("`{accept}` available"), ready)
}

/// `item` of the row's menu.
fn chosen(s: &mut Session, item: &str) -> Result<(), Failure> {
    s.click(ROW)?;
    s.click(item)?;
    gone(s, "projects-menu")
}

pub fn manage_projects(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["experience"]);
    experience_code(s)?;
    managed(s)?;
    shown(s, "projects-none")?;
    s.snapshot("empty")?;
    s.press("escape")?;
    gone(s, "projects")?;

    open_project(s)?;
    managed(s)?;
    s.click(ROW)?;
    s.snapshot("open")?;
    s.press("escape")?;
    s.press("escape")?;
    gone(s, "projects")?;
    s.click("project-chip")?;
    s.click("project-close")?;
    s.wait_for("the project closed", |st| st["project"].is_null())?;
    managed(s)?;

    // What is behind the question takes no press, and Escape allows nothing.
    chosen(s, "projects-trust")?;
    shown(s, "asks-trust-1")?;
    s.click("project-chip")?;
    let tree = s.tree()?;
    if states(&tree, "project-manage").is_some() || states(&tree, "asks-trust-1").is_none() {
        return Err(Failure::new("a press went through the question"));
    }
    s.press("escape")?;
    answered(s, "asks-trust-1")?;

    chosen(s, "projects-trust")?;
    answerable(s, "asks-trust-2-accept")?;
    s.snapshot("question")?;
    s.click("asks-sees-chosen")?;
    s.click("asks-plugin-0")?;
    answerable(s, "asks-trust-2-accept")?;
    s.snapshot("chosen")?;
    s.click("asks-trust-2-accept")?;
    answered(s, "asks-trust-2")?;
    // The menu of a project that is trusted, and that a plugin sees.
    s.click(ROW)?;
    shown(s, "projects-stop-sharing")?;
    s.snapshot("shared")?;
    s.click("projects-stop-trusting")?;
    gone(s, "projects-menu")?;
    chosen(s, "projects-remove")?;
    shown(s, "projects-none")
}
