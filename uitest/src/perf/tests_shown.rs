//! The scenarios timed from an input to the frame that shows its result: their place in the
//! catalog, and the projects they generate.
use super::fixtures::{
    self, DOCUMENT_LIMIT, GIT_LARGE, GIT_SMALL, GIT_SMALL_SHA256, OPEN_SMALL, OPEN_SMALL_LINES,
    noise,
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
            "t-open-file",
            "t-open-file-1m"
        ]
    );
    assert_eq!(names(&["t-open-file-1m"]), ["t-open-file-1m"]);
    for scenario in catalog::SCENARIOS.iter().filter(|s| s.budget_id == "none") {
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
    // About three quarters of the text once compressed: some 10 and 50 MiB of objects.
    let mib = |r: fixtures::Repository| (r.tracked() * r.bytes) as f64 * 0.77 / 1_048_576.0;
    assert!((9.0..11.0).contains(&mib(GIT_SMALL)), "{}", mib(GIT_SMALL));
    assert!((45.0..55.0).contains(&mib(GIT_LARGE)), "{}", mib(GIT_LARGE));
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
