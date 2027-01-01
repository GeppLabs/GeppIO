//! The application cases. Each is a function over a [`Session`], short and deterministic:
//! it reaches a state by element id, waits on state or idleness, and records snapshots. A
//! case declares its snapshots, so the runner knows every baseline file it writes.
mod code;
mod documents;
mod fixtures;
mod git;
mod layout;
mod menus;
pub(crate) mod plugins;
mod projects;
mod search_replace;
mod tools;
mod workbench;

pub(crate) use code::{element_named, experience_code, write_name};
pub(crate) use fixtures::{FILES, SHA1, SHA256, git, git_missing, init};

use std::time::Instant;

use crate::{
    Failure,
    launch::{Language, Launch},
    session::{CONDITION, Session},
};

/// `launch` in English, recording only `only` (all of the case's snapshots when empty).
const fn english(launch: Launch, only: &'static [&'static str]) -> Launch {
    Launch {
        language: Language::En,
        only,
        ..launch
    }
}

/// A case: its name (the baseline folder), what it covers, the launches it runs under, the
/// snapshots it records and its steps. Each case module lists its cases in `CASES`.
#[derive(Clone, Copy)]
pub struct Case {
    pub name: &'static str,
    /// One line for `list`.
    pub description: &'static str,
    pub launches: &'static [Launch],
    /// Every snapshot name the steps record, in order; each launch records them all, or
    /// those in its `only`.
    pub snapshots: &'static [&'static str],
    /// Why the case cannot run on this machine (a tool it needs is missing), checked before
    /// it starts; `None` runs it.
    pub skip: Option<fn() -> Option<String>>,
    pub run: fn(&mut Session) -> Result<(), Failure>,
}

impl Case {
    /// The baseline files the case writes, relative to the baselines folder.
    pub fn baseline_files(&self) -> Vec<String> {
        self.launches
            .iter()
            .flat_map(|launch| launch.baseline_files(self.name, self.snapshots))
            .collect()
    }
}

/// Every case, in run order.
pub fn all() -> Vec<Case> {
    [
        workbench::CASES,
        code::CASES,
        menus::CASES,
        layout::CASES,
        plugins::CASES,
        projects::CASES,
        documents::CASES,
        search_replace::CASES,
        git::CASES,
        tools::CASES,
    ]
    .concat()
}

/// `list`: each case's name and description, one line each.
pub fn list() -> Vec<String> {
    let all = all();
    let width = all.iter().map(|c| c.name.len()).max().unwrap_or(0);
    all.iter()
        .map(|case| {
            let english = case.launches.iter().any(|l| l.language == Language::En);
            let suffix = if english { " (also in English)" } else { "" };
            format!("{:width$}  {}{suffix}", case.name, case.description)
        })
        .collect()
}

/// The first automation id on screen that starts with `prefix`, in the order of the `tree` answer.
fn first_id(tree: &serde_json::Value, prefix: &str) -> Option<String> {
    tree["elements"]
        .as_array()?
        .iter()
        .filter_map(|e| e["id"].as_str())
        .find(|id| id.starts_with(prefix))
        .map(str::to_owned)
}

/// The first id on screen that starts with `prefix`, waited for as a click waits for its
/// target: the elements are those of the last frame drawn, which can be one frame behind the
/// state a step has just waited for, so the tree is read again after each idle wait, for at
/// most [`CONDITION`]; then a failure naming the prefix and the ids on screen.
pub(crate) fn id_with(s: &mut Session, prefix: &str) -> Result<String, Failure> {
    let deadline = Instant::now() + CONDITION;
    loop {
        let tree = s.tree()?;
        if let Some(id) = first_id(&tree, prefix) {
            return Ok(id);
        }
        if Instant::now() >= deadline {
            let ids: Vec<&str> = tree["elements"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| e["id"].as_str())
                .collect();
            return Err(Failure::new(format!(
                "no element whose id starts with `{prefix}` within {} s; ids on screen: {}",
                CONDITION.as_secs(),
                ids.join(", ")
            )));
        }
        s.wait_idle()?;
    }
}

/// A chosen case and, when it was named by its English folder (`edit-mode@en`), the one
/// language whose launches run.
pub struct Selected {
    pub case: Case,
    pub language: Option<Language>,
}

impl Selected {
    /// The launches that run.
    pub fn launches(&self) -> impl Iterator<Item = &Launch> {
        self.case.launches.iter().filter(|launch| {
            self.language
                .is_none_or(|language| launch.language == language)
        })
    }
}

/// The cases named in `names` (a case's name, or its English folder `<case>@en` for its
/// English launches only), in run order; every case when `names` is empty.
pub fn select(names: &[String]) -> Result<Vec<Selected>, Failure> {
    let english = Language::En.folder_suffix();
    let chosen: Vec<(&str, Option<Language>)> = names
        .iter()
        .map(|name| match name.strip_suffix(english) {
            Some(case) => (case, Some(Language::En)),
            None => (name.as_str(), None),
        })
        .collect();
    let all = all();
    let known = |(name, language): &(&str, Option<Language>)| {
        all.iter().any(|case| {
            case.name == *name
                && language.is_none_or(|l| case.launches.iter().any(|launch| launch.language == l))
        })
    };
    if let Some(unknown) = names.iter().zip(&chosen).find(|(_, c)| !known(c)) {
        let cases: Vec<&str> = all.iter().map(|case| case.name).collect();
        return Err(Failure::new(format!(
            "no case `{}`; the cases are: {}",
            unknown.0,
            cases.join(", ")
        )));
    }
    Ok(all
        .into_iter()
        .filter_map(|case| {
            if chosen.is_empty() {
                return Some(Selected {
                    case,
                    language: None,
                });
            }
            let named: Vec<Option<Language>> = chosen
                .iter()
                .filter(|(name, _)| *name == case.name)
                .map(|(_, language)| *language)
                .collect();
            let language = if named.contains(&None) {
                None
            } else {
                *named.first()?
            };
            Some(Selected { case, language })
        })
        .collect())
}

#[cfg(test)]
mod tests;
