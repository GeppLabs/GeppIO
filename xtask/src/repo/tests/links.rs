use std::collections::BTreeSet;

use super::super::links::*;
use super::messages;
use crate::tree::{Entry, Kind};

const TREE: [&str; 5] = [
    "README.md",
    "docs",
    "docs/README.md",
    "docs/architecture",
    "docs/architecture/crates.md",
];

fn check_text(path: &str, text: &str) -> Vec<String> {
    let existing: BTreeSet<&str> = TREE.into_iter().collect();
    messages(&check(path, text, &existing))
}

#[test]
fn relative_links_to_files_and_folders_pass() {
    let text = "See [crates](architecture/crates.md#rules), [the folder](architecture/) and \
                [home](../README.md \"title\").\n![cover](<architecture/crates.md>)\n\
                [root](/docs/README.md) [self](#top) [web](https://example.org/x.md) \
                [mail](MAILTO:a@example.org) [up](..)\n";
    assert_eq!(check_text("docs/README.md", text), Vec::<String>::new());
}

#[test]
fn broken_and_escaping_links_fail() {
    let text = "[gone](gone.md)\n\n[case](Architecture/crates.md) and [far](../../outside.md)\n\
                [space](architecture/my%20notes.md)\n";
    assert_eq!(
        check_text("docs/README.md", text),
        vec![
            "docs/README.md: line 1: link `gone.md` does not resolve to a file or directory",
            "docs/README.md: line 3: link `Architecture/crates.md` does not resolve to a file \
             or directory",
            "docs/README.md: line 3: link `../../outside.md` leaves the repository",
            "docs/README.md: line 4: link `architecture/my%20notes.md` does not resolve to a \
             file or directory",
        ]
    );
}

#[test]
fn links_in_code_are_not_links() {
    let text = "```markdown\n[gone](gone.md)\n```\n~~~~\n[gone](gone.md)\n```\n~~~~\n\
                Write `[text](gone.md)` or ``[a](`gone.md`)``.\n    ```\n    [gone](gone.md)\n    \
                ```\n[real](gone.md)\n";
    assert_eq!(
        check_text("README.md", text),
        vec!["README.md: line 12: link `gone.md` does not resolve to a file or directory"]
    );
}

#[test]
fn targets_resolve_against_the_linking_file() {
    assert_eq!(
        resolve("docs/a/b.md", "../c.md").as_deref(),
        Some("docs/c.md")
    );
    assert_eq!(
        resolve("README.md", "./docs/./x").as_deref(),
        Some("docs/x")
    );
    assert_eq!(resolve("docs/b.md", "/LICENSE").as_deref(), Some("LICENSE"));
    assert_eq!(resolve("docs/b.md", "..").as_deref(), Some(""));
    assert_eq!(resolve("README.md", "../x"), None);
}

#[test]
fn markdown_is_read_at_the_root_and_in_the_guidance_folders() {
    let reads = |path: &str| reads_links(&Entry::new(path, Kind::File));
    for path in [
        "README.md",
        "docs/a/b.md",
        ".github/pull_request_template.md",
        ".claude/skills/x/SKILL.md",
        "xtask/README.md",
    ] {
        assert!(reads(path), "{path}");
    }
    for path in ["src/geppui/README.md", "examples/a/README.md", "docs/a.txt"] {
        assert!(!reads(path), "{path}");
    }
}
