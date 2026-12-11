use std::collections::BTreeMap;
use std::path::Path;

use super::*;
use crate::paths::Paths;

#[test]
fn extra_hooks_are_test_hooks_the_runner_does_not_set_itself() {
    let fixed = [
        "GEPPIO_TEST_PROFILE",
        "GEPPIO_TEST_AUTOMATION",
        "GEPPIO_TEST_SIZE",
        "GEPPIO_TEST_REDUCED_MOTION",
        "GEPPIO_TEST_THEME",
        "GEPPIO_TEST_ZOOM",
        "GEPPIO_TEST_LANGUAGE",
        "GEPPIO_TEST_PROJECT",
    ];
    for case in all() {
        for launch in case.launches {
            for (key, _) in launch.hooks {
                assert!(key.starts_with("GEPPIO_TEST_"), "{}: {key}", case.name);
                assert!(!fixed.contains(key), "{}: {key}", case.name);
            }
        }
    }
}

#[test]
fn every_case_launches_with_reduced_motion() {
    for case in all() {
        for launch in case.launches {
            assert!(launch.reduced_motion, "{}", case.name);
        }
    }
}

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
    assert_eq!(one[0].launches().count(), one[0].case.launches.len());
    assert!(select(&["nope".to_owned()]).is_err());
    // `<case>@en` runs the case's English launches only; a case without one is refused.
    let english = select(&["edit-mode@en".to_owned()]).unwrap();
    assert_eq!(english.len(), 1);
    assert!(english[0].launches().all(|l| l.language == Language::En));
    assert_eq!(english[0].launches().count(), 1);
    let both = select(&["edit-mode@en".to_owned(), "edit-mode".to_owned()]).unwrap();
    assert_eq!(both[0].launches().count(), 2);
    assert!(select(&["settings@en".to_owned()]).is_err());
}

#[test]
fn every_case_has_a_one_line_description_and_snapshots() {
    for case in all() {
        assert!(!case.description.is_empty(), "{}", case.name);
        assert!(!case.description.contains('\n'), "{}", case.name);
        let mut names = case.snapshots.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), case.snapshots.len(), "{}", case.name);
        for launch in case.launches {
            for only in launch.only {
                assert!(case.snapshots.contains(only), "{}: {only}", case.name);
            }
        }
    }
    assert_eq!(list().len(), all().len());
}

#[test]
fn launches_of_one_language_have_distinct_tags() {
    for case in all() {
        for language in [crate::launch::Language::PtBr, crate::launch::Language::En] {
            let tags: Vec<_> = case
                .launches
                .iter()
                .filter(|l| l.language == language)
                .map(|l| l.tag)
                .collect();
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

/// The `.json` files under `folder`, relative and `/`-separated, and anything else found
/// there (another kind of file, a nested folder).
fn files_on_disk(folder: &Path) -> (Vec<String>, Vec<String>) {
    let (mut files, mut other) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type().unwrap().is_dir() {
            other.push(name);
            continue;
        }
        for inner in std::fs::read_dir(entry.path()).unwrap().map(Result::unwrap) {
            let file = inner.file_name().to_string_lossy().into_owned();
            let relative = format!("{name}/{file}");
            if inner.file_type().unwrap().is_file() && file.ends_with(".json") {
                files.push(relative);
            } else {
                other.push(relative);
            }
        }
    }
    (files, other)
}

#[test]
fn every_baseline_file_belongs_to_exactly_one_case() {
    let mut owners: BTreeMap<String, &str> = BTreeMap::new();
    for case in all() {
        for file in case.baseline_files() {
            if let Some(other) = owners.insert(file.clone(), case.name) {
                panic!("{file} is written by both {other} and {}", case.name);
            }
        }
    }
    let baselines = Paths::new(&Paths::repository(), None).baselines;
    let (files, other) = files_on_disk(&baselines);
    assert!(
        other.is_empty(),
        "not baseline files: {other:?} in {}",
        baselines.display()
    );
    let stale: Vec<&String> = files.iter().filter(|f| !owners.contains_key(*f)).collect();
    assert!(
        stale.is_empty(),
        "baselines no case writes (remove them): {stale:?}"
    );
}

#[test]
fn the_fixtures_git_keeps_none_of_the_runner_s_git_variables() {
    use std::ffi::{OsStr, OsString};
    let folder = Path::new("C:/Temp/geppio-test-ui-project");
    let inherited = [
        "GIT_DIR",
        "git_index_file",
        "GIT_CONFIG_PARAMETERS",
        "GIT_DEFAULT_HASH",
        "GIT_DEFAULT_REF_FORMAT",
        "PATH",
        "GIT_AUTHOR_NAME",
    ]
    .map(OsString::from);
    let command = fixtures::git_command(folder, &["add", "--all"], inherited.clone());
    let envs: BTreeMap<String, Option<String>> = command
        .get_envs()
        .map(|(name, value)| {
            let value = value.map(|v| v.to_string_lossy().into_owned());
            (name.to_string_lossy().to_ascii_uppercase(), value)
        })
        .collect();
    // The runner's own Git variables are removed (the default object and reference formats
    // among them); any other variable is left as it is.
    for removed in [
        "GIT_DIR",
        "GIT_INDEX_FILE",
        "GIT_CONFIG_PARAMETERS",
        "GIT_DEFAULT_HASH",
        "GIT_DEFAULT_REF_FORMAT",
    ] {
        assert_eq!(envs.get(removed), Some(&None), "{removed}: {envs:?}");
    }
    assert!(!envs.contains_key("PATH"), "{envs:?}");
    // The fixed values, and the search for a repository stopped at the folder's parent.
    let set = |name: &str| envs.get(name).cloned().flatten();
    assert_eq!(set("GIT_AUTHOR_NAME").as_deref(), Some("Fixture Author"));
    assert_eq!(set("GIT_CONFIG_NOSYSTEM").as_deref(), Some("1"));
    assert!(set("GIT_CONFIG_GLOBAL").is_some());
    assert_eq!(
        set("GIT_CEILING_DIRECTORIES").map(std::path::PathBuf::from),
        Some(folder.parent().unwrap().to_path_buf())
    );
    // The repository is named explicitly, before the command.
    let args: Vec<&OsStr> = command.get_args().collect();
    let at = |arg: &str| args.iter().position(|a| *a == OsStr::new(arg));
    let git_dir = format!("--git-dir={}", folder.join(".git").display());
    let work_tree = format!("--work-tree={}", folder.display());
    assert!(
        at(&git_dir) < at("add") && at(&work_tree) < at("add"),
        "{args:?}"
    );
    assert!(
        at(&git_dir).is_some() && at(&work_tree).is_some(),
        "{args:?}"
    );
    assert_eq!(command.get_current_dir(), Some(folder));
    // `init` creates the repository in the folder, without naming it.
    let init = fixtures::git_command(folder, &["init", "--quiet"], inherited);
    let args: Vec<&OsStr> = init.get_args().collect();
    assert!(
        args.iter()
            .all(|a| !a.to_string_lossy().starts_with("--git-dir")),
        "{args:?}"
    );
    assert!(
        init.get_envs()
            .any(|(name, value)| name == "GIT_DIR" && value.is_none())
    );
}
