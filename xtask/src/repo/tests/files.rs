use super::super::files::*;
use super::{file_entries, messages};
use crate::tree::{Entry, Kind};

#[test]
fn all_required_files_present_pass_and_a_missing_one_fails() {
    let all = file_entries(REQUIRED_FILES);
    assert!(check_required(&all).is_empty());

    let mut without_license = all.clone();
    without_license.retain(|entry| entry.path != "LICENSE");
    without_license.push(Entry::new("LICENSE", Kind::Directory));
    assert_eq!(
        messages(&check_required(&without_license)),
        vec!["LICENSE: required file not found"]
    );
}

#[test]
fn only_the_pinned_licence_text_passes() {
    let found = messages(&check_license(b"Apache License\r\n"));
    assert_eq!(found.len(), 1);
    assert!(found[0].contains(LICENSE_SHA256));
    let empty = messages(&check_license(b""));
    assert_eq!(
        empty,
        vec![format!(
            "LICENSE: SHA-256 is \
             e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855; the Apache \
             License 2.0 text has {LICENSE_SHA256}"
        )]
    );
}

#[test]
fn the_git_authority_paragraph_is_required() {
    assert!(
        check_git_authority(&format!(
            "x\npush to {GIT_AUTHORITY}. The same covers {GEPPUI_AUTHORITY}.\n"
        ))
        .is_empty()
    );
    assert_eq!(
        messages(&check_git_authority("Commit to main and push to origin.")),
        vec![
            format!("AGENTS.md: the Git authority paragraph must say \"{GIT_AUTHORITY}\""),
            format!("AGENTS.md: the Git authority paragraph must say \"{GEPPUI_AUTHORITY}\""),
        ]
    );
    assert_eq!(
        messages(&check_git_authority(&format!("push to {GIT_AUTHORITY}."))),
        vec![format!(
            "AGENTS.md: the Git authority paragraph must say \"{GEPPUI_AUTHORITY}\""
        )]
    );
}

#[test]
fn symbolic_links_fail_only_in_the_source_and_document_folders() {
    let entries = vec![
        Entry::new("src/geppio/assets", Kind::Link),
        Entry::new("scripts/env.sh", Kind::Link),
        Entry::new("xtask/src/link.rs", Kind::Link),
        Entry::new("examples/a", Kind::Link),
        Entry::new("docs/b.md", Kind::Link),
        Entry::new("toolchains", Kind::Link),
        Entry::new("src/geppio/real.rs", Kind::File),
    ];
    let found = messages(&check_links_absent(&entries));
    assert_eq!(found.len(), 5, "{found:#?}");
    assert!(
        found
            .iter()
            .all(|message| message.ends_with("symbolic links are not allowed here"))
    );
}

#[test]
fn machine_paths_fail_in_every_separator_form() {
    let text = "ok %APPDATA%\\GeppLabs\\GeppIO\nC:\\Dev\\GeppIO\nd:\\users\\me\n\
                \"E:\\\\Users\\\\me\"\nfile:///F:/Dev/x\nok https://dev.example\nok X:\\Devices\\\n\
                ok ab:\\Dev\\\n";
    let found = messages(&check_machine_paths("docs/a.md", text));
    let lines: Vec<&str> = found
        .iter()
        .map(|message| message.split(':').nth(1).unwrap_or_default())
        .collect();
    assert_eq!(lines, vec![" line 2", " line 3", " line 4", " line 5"]);
}

#[test]
fn machine_paths_are_read_only_in_tracked_text_kinds() {
    let reads = |path: &str| reads_machine_paths(&Entry::new(path, Kind::File));
    for path in [
        "README.md",
        ".github/workflows/checks.yml",
        "a.yaml",
        "Cargo.toml",
        ".claude/settings.json",
        "scripts/env.ps1",
        "scripts/env.sh",
        "examples/x/tests/cases/a.json",
        "src/geppio-core/tests/fixtures/a.json",
    ] {
        assert!(reads(path), "{path}");
    }
    for path in [
        "src/geppio/src/a.rs",
        "LICENSE",
        "xtask/size-allowances.txt",
        "src/geppio-core/tests/cases/a.json",
        "src/geppio-core/tests/golden/a/b.json",
    ] {
        assert!(!reads(path), "{path}");
    }
    assert!(!reads_machine_paths(&Entry::new("docs/x.md", Kind::Link)));
}

#[test]
fn the_account_name_fails_as_a_whole_word_in_any_case() {
    let text = "let home = \"/home/Maria.Silva/notes\";\nok\n";
    let found = check_user_name("src/a.rs", text, "maria.silva");
    assert_eq!(found.len(), 1);
    assert!(check_user_name("src/a.rs", "let mariasilvana = 1;", "mariasilva").is_empty());
    assert!(check_user_name("docs/a.md", "the user opens a file", "user").is_empty());
    assert!(check_user_name("docs/a.md", "abc", "abc").is_empty());
}
