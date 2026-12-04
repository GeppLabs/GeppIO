//! The application cases. Each is a function over a [`Session`], short and deterministic:
//! it reaches a state by element id, waits on state or idleness, and records snapshots.
//! Every case runs in the interface language [`crate::session::LANGUAGE`].
mod code;
mod workbench;

use crate::{
    Failure,
    session::{Launch, Session},
};

/// A case: its name (the baseline folder), the launches it runs under and its steps.
pub struct Case {
    pub name: &'static str,
    pub launches: &'static [Launch],
    pub run: fn(&mut Session) -> Result<(), Failure>,
}

/// Every case, in run order.
pub fn all() -> Vec<Case> {
    vec![
        Case {
            name: "workbench-rest",
            launches: workbench::REST_LAUNCHES,
            run: workbench::rest,
        },
        Case {
            name: "edit-mode",
            launches: &[Launch::PLAIN],
            run: workbench::edit_mode,
        },
        Case {
            name: "sidebar-and-bottom",
            launches: &[Launch::PLAIN],
            run: workbench::sidebar_and_bottom,
        },
        Case {
            name: "settings",
            launches: &[Launch::PLAIN],
            run: workbench::settings,
        },
        Case {
            name: "app-switcher",
            launches: &[Launch::PLAIN],
            run: workbench::app_switcher,
        },
        Case {
            name: "plugins-panel",
            launches: &[Launch::PLAIN],
            run: workbench::plugins_panel,
        },
        Case {
            name: "code-explorer",
            launches: &[code::PROJECT_LAUNCH],
            run: code::explorer,
        },
        Case {
            name: "code-search",
            launches: &[code::PROJECT_LAUNCH],
            run: code::search,
        },
    ]
}

/// The first automation id on screen that starts with `prefix`, in paint order.
fn first_id(tree: &serde_json::Value, prefix: &str) -> Option<String> {
    tree["elements"]
        .as_array()?
        .iter()
        .filter_map(|e| e["id"].as_str())
        .find(|id| id.starts_with(prefix))
        .map(str::to_owned)
}

/// The cases named in `names`, in run order; every case when `names` is empty.
pub fn select(names: &[String]) -> Result<Vec<Case>, Failure> {
    let all = all();
    if let Some(unknown) = names
        .iter()
        .find(|name| !all.iter().any(|case| case.name == name.as_str()))
    {
        let known: Vec<&str> = all.iter().map(|case| case.name).collect();
        return Err(Failure::new(format!(
            "no case `{unknown}`; the cases are: {}",
            known.join(", ")
        )));
    }
    Ok(all
        .into_iter()
        .filter(|case| names.is_empty() || names.iter().any(|name| name == case.name))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_names_are_unique_and_selectable() {
        let names: Vec<&str> = all().iter().map(|c| c.name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len());
        assert_eq!(select(&[]).unwrap().len(), names.len());
        let one = select(&["settings".to_owned()]).unwrap();
        assert_eq!(one.len(), 1);
        assert!(select(&["nope".to_owned()]).is_err());
    }

    #[test]
    fn tagged_launches_have_distinct_tags() {
        for case in all() {
            let tags: Vec<_> = case.launches.iter().map(|l| l.tag).collect();
            if tags.len() > 1 {
                assert!(tags.iter().all(Option::is_some), "{}", case.name);
                let mut unique = tags.clone();
                unique.sort_unstable();
                unique.dedup();
                assert_eq!(unique.len(), tags.len(), "{}", case.name);
            }
        }
    }
}
