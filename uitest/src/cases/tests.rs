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
