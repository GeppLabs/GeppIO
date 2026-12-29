use super::super::grant::*;
use super::*;

const SEARCH: &str = "src/geppio/src/search_view.rs";

fn refused(path: &str, line: usize, call: &str) -> String {
    format!(
        "{path}: line {line}: `{call}`: only the Explorer (`src/geppio/src/explorer_view.rs`) \
         takes the grant on the open folder and brings it back; another part asks the project for \
         a copy with `grant` (docs/architecture/security.md)"
    )
}

#[test]
fn only_the_explorer_takes_the_grant_and_brings_it_back() {
    let calls = ["lend", "give_back", "give_up", "store_mut"];
    let source = calls
        .map(|call| format!("wb.project.{call}(own);\n"))
        .concat();
    for path in [
        SEARCH,
        "src/geppio/src/explorer_view_parts.rs",
        "src/geppio/src/testkit/tests_git.rs",
        "src/geppio-app-core/src/signal.rs",
    ] {
        let lines = (1..).zip(calls);
        let expected: Vec<String> = lines
            .map(|(line, call)| refused(path, line, call))
            .collect();
        assert_eq!(messages(&check_grant(path, &source)), expected);
    }
    for path in [
        "src/geppio/src/explorer_view.rs",
        "src/geppio/src/explorer_view/grant.rs",
        "src/geppio-app-core/src/project.rs",
        "src/geppio-app-core/src/project/tests.rs",
        // It has no window's project, and what it gives up are requests.
        "src/geppio-plugin-host/src/broker/mod.rs",
    ] {
        assert!(check_grant(path, &source).is_empty(), "{path}");
    }
}

#[test]
fn a_call_by_its_path_is_refused_and_a_comment_is_not() {
    let source = "// the Explorer has to lend it\nlet take = Project::lend;\n";
    let found = messages(&check_grant(SEARCH, source));
    assert_eq!(found, [refused(SEARCH, 2, "lend")]);
    for source in [
        "let copy = self.project.grant();\n",
        "let text = \"give_back\";\n",
        "if self.project.is_lent() {}\n",
    ] {
        assert!(check_grant(SEARCH, source).is_empty(), "{source}");
    }
}

/// `check policy` holds it over the sources it reads.
#[test]
fn check_policy_finds_another_part_that_takes_the_grant() {
    let source = "let store = self.project.lend();".to_owned();
    let inputs = Inputs {
        metadata: &Metadata::default(),
        root_manifest: None,
        member_manifests: &[],
        engine_manifests: &[],
        lockfiles: &[],
        entries: &[],
        library_entries: &[],
        rust_sources: &[(SEARCH.to_owned(), source)],
        test_manifests: &[],
    };
    let found = messages(&check(&inputs));
    assert!(found.contains(&refused(SEARCH, 1, "lend")));
}
