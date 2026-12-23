//! The scenarios timed from an input to the frame that shows its result: their place in the
//! catalog, and the projects they generate.
use super::fixtures::{
    self, DOCUMENT_LIMIT, GIT_DEEP, GIT_FOLDERS, GIT_HUGE, GIT_LARGE, GIT_SMALL, GIT_SMALL_SHA256,
    OPEN_SMALL, OPEN_SMALL_LINES, noise,
};
use super::{Budget, catalog, shown};

#[test]
fn the_scenarios_without_a_budget_are_chosen_together_or_by_name() {
    let names = |chosen: &[&str]| -> Vec<&str> {
        let chosen: Vec<String> = chosen.iter().map(|n| (*n).to_owned()).collect();
        catalog::select(&chosen)
            .expect("known scenarios")
            .iter()
            .map(|s| s.name)
            .collect()
    };
    assert_eq!(
        names(&["none"]),
        [
            "t-git-save",
            "t-git-save-10000",
            "t-git-save-sha256",
            "t-git-save-deep",
            "t-git-refresh",
            "t-git-refresh-10000",
            "t-git-refresh-deep",
            "t-git-refresh-folders",
            "t-open-file",
            "t-open-file-1m",
            "t-explorer-create"
        ]
    );
    assert_eq!(names(&["t-open-file-1m"]), ["t-open-file-1m"]);
    // Those that take minutes run only when they, or their group, are named.
    let slow = ["t-git-refresh-100000", "t-git-save-100000"];
    assert_eq!(names(&["by-name"]), slow);
    assert_eq!(names(&["t-git-save-100000"]), ["t-git-save-100000"]);
    assert!(!names(&[]).iter().any(|name| slow.contains(name)));
    let unbudgeted = |s: &&super::Scenario| ["none", catalog::BY_NAME].contains(&s.budget_id);
    for scenario in catalog::SCENARIOS.iter().filter(unbudgeted) {
        assert!(
            matches!(scenario.budget, Budget::Unset(_)),
            "{}",
            scenario.name
        );
        assert_eq!(
            scenario.samples,
            Some((shown::ASIDE, shown::MEASURED)),
            "{}",
            scenario.name
        );
    }
}

#[test]
fn generated_text_is_fixed_and_hard_to_compress() {
    let text = noise(7, 13_600);
    assert_eq!(text.len(), 13_600);
    assert_eq!(text, noise(7, 13_600), "the same bytes every time");
    assert_ne!(text, noise(8, 13_600));
    // Lines of 76 characters from 64 letters, digits and signs.
    for line in text.split(|b| *b == b'\n') {
        assert!(line.len() <= 76);
        assert!(
            line.iter()
                .all(|b| b.is_ascii_alphanumeric() || b"+/".contains(b))
        );
    }
    let mut seen = [false; 256];
    for b in &text {
        seen[*b as usize] = true;
    }
    assert_eq!(
        seen.iter().filter(|s| **s).count(),
        64 + 1,
        "64 signs and the line break"
    );
}

#[test]
fn the_repositories_are_sized_as_the_scenarios_say() {
    assert_eq!((GIT_SMALL.tracked(), GIT_SMALL.entries()), (1_001, 11));
    assert_eq!((GIT_LARGE.tracked(), GIT_LARGE.entries()), (10_001, 21));
    // The SHA-256 repository is the small one in another object format, so its numbers sit
    // beside `t-git-save`'s.
    assert_eq!(
        fixtures::Repository {
            format: GIT_SMALL.format,
            ..GIT_SMALL_SHA256
        },
        GIT_SMALL
    );
    assert_ne!(GIT_SMALL_SHA256.format, GIT_SMALL.format);
    assert_eq!((GIT_DEEP.tracked(), GIT_DEEP.entries()), (901, 3));
    let sizes = |r: fixtures::Repository| (r.tracked(), r.entries());
    assert_eq!(sizes(GIT_FOLDERS), (10_501, 5));
    assert_eq!(sizes(GIT_HUGE), (100_001, 10));
    // About three quarters of the text once compressed: some 10 and 50 MiB of objects.
    let mib = |r: fixtures::Repository| (r.tracked() * r.bytes) as f64 * 0.77 / 1_048_576.0;
    assert!((9.0..11.0).contains(&mib(GIT_SMALL)), "{}", mib(GIT_SMALL));
    assert!((45.0..55.0).contains(&mib(GIT_LARGE)), "{}", mib(GIT_LARGE));
}

/// A save's status is timed only as one Git program's answer about the saved file; what an
/// application from before the state named the scope says is timed as it is.
#[test]
fn only_the_saved_file_s_own_status_is_timed() {
    let last = |scope, programs| serde_json::json!({ "scope": scope, "programs": programs });
    assert!(shown::about_the_file(&last("paths", 1)).is_ok());
    assert!(shown::about_the_file(&serde_json::json!({ "programs": 8 })).is_ok());
    for (scope, programs) in [("full", 1), ("full", 8), ("paths", 2), ("paths", 0)] {
        let refused = shown::about_the_file(&last(scope, programs));
        assert!(refused.is_err(), "{scope} {programs}");
    }
}

/// The nested folders of the deep repository: each has its own way from the root, five
/// folders at most, and the saved file is in one of the deepest.
#[test]
fn the_deep_repository_nests_its_folders() {
    let ways: Vec<String> = (0..GIT_DEEP.folders)
        .map(|index| GIT_DEEP.way(index).join("/"))
        .collect();
    assert_eq!(ways[0], "d0");
    assert_eq!(ways[3], "d0/d3");
    assert_eq!(ways[224], "d1/d6/d23/d73/d224");
    let distinct: std::collections::HashSet<&String> = ways.iter().collect();
    assert_eq!(distinct.len(), GIT_DEEP.folders);
    for (index, way) in ways.iter().enumerate() {
        // Its parent is one of the folders too.
        let parent = way.rsplit_once('/').map(|(parent, _)| parent.to_owned());
        assert!(parent.is_none_or(|p| ways[..index].contains(&p)), "{way}");
    }
    let deepest = ways.iter().map(|way| way.split('/').count()).max();
    assert_eq!(deepest, Some(5));
    assert_eq!(GIT_DEEP.saved(), "d0/d3/d12/d39/d120/notes.txt");
    assert_eq!(GIT_SMALL.saved(), "notes.txt");
}

#[test]
fn the_opened_documents_fit_their_sizes() {
    let small = fixtures::rust_document(OPEN_SMALL_LINES, OPEN_SMALL).expect("64 KiB");
    assert_eq!(
        (small.len(), small.lines().count()),
        (OPEN_SMALL, OPEN_SMALL_LINES)
    );
    assert!(fixtures::rust_document(fixtures::DOCUMENT_LINES, DOCUMENT_LIMIT).is_some());
}
