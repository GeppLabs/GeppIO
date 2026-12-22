use super::*;

const COMMIT: &str = "b677ac17f01bc52330757a5b32422a7744b2d9263bf5abcf3a56e36698a7dc67";
const OTHER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_PIN: &str = "fedcba9876543210fedcba9876543210fedcba98";

fn record(commit: &str) -> String {
    format!("# The GeppUI commit.\n# Another comment.\n{commit}\n")
}

fn framework(name: &str, rev: &str) -> String {
    format!("{name} = {{ git = \"{UI_FRAMEWORK_REPOSITORY}\", rev = \"{rev}\" }}\n")
}

/// This workspace's root manifest: the framework at `PIN` and the libraries from `folders`.
fn root_manifest(folders: [&str; 3]) -> String {
    format!(
        "[workspace]\nmembers = []\n\n[workspace.dependencies]\n{}{}\
         geppui-board = {{ path = \"{}\" }}\ngeppui = {{ path = \"{}\" }}\n\
         geppui-board-view = {{ path = \"{}\" }}\n",
        framework("gpui", PIN),
        framework("gpui_platform", PIN),
        folders[0],
        folders[1],
        folders[2],
    )
}

fn clean_root() -> String {
    root_manifest(LIBRARIES.map(|(_, folder)| folder))
}

/// GeppUI's root manifest: its repository and the framework's first crate at `rev`.
fn geppui_manifest(repository: &str, dependencies: &str) -> String {
    format!(
        "[workspace]\nmembers = [\"src/geppui\"]\n\n[workspace.package]\nversion = \"0.1.0\"\n\
         repository = \"{repository}\"\n\n[workspace.dependencies]\n{dependencies}\
         regex = \"=1.0.0\"\n"
    )
}

fn clean_geppui() -> String {
    geppui_manifest(REPOSITORY, &framework("gpui", PIN))
}

fn lines(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| (*line).to_owned()).collect()
}

fn repository(head: &str, changes: &[&str]) -> Folder {
    Folder::Repository {
        head: Some(head.to_owned()),
        changes: lines(changes),
        marked: Vec::new(),
    }
}

struct Case {
    record: Option<String>,
    folder: Folder,
    root: Option<String>,
    geppui: Option<String>,
    entries: Vec<Entry>,
    links: Vec<String>,
}

impl Case {
    fn clean() -> Self {
        Self {
            record: Some(record(COMMIT)),
            folder: repository(COMMIT, &[]),
            root: Some(clean_root()),
            geppui: Some(clean_geppui()),
            entries: vec![
                Entry::new("../GeppUI/src/geppui", Kind::Directory),
                Entry::new("../GeppUI/src/geppui/src/lib.rs", Kind::File),
            ],
            links: Vec::new(),
        }
    }

    fn run(&self) -> Vec<String> {
        check(&Inputs {
            record: self.record.as_deref(),
            folder: &self.folder,
            root_manifest: self.root.as_deref(),
            geppui_manifest: self.geppui.as_deref(),
            entries: &self.entries,
            links: &self.links,
        })
        .iter()
        .map(Violation::to_string)
        .collect()
    }
}

#[test]
fn geppui_at_the_recorded_commit_passes() {
    assert_eq!(Case::clean().run(), Vec::<String>::new());
    // The second framework crate may be there too, at the same commit.
    let both = Case {
        geppui: Some(geppui_manifest(
            REPOSITORY,
            &format!(
                "{}{}",
                framework("gpui", PIN),
                framework("gpui_platform", PIN)
            ),
        )),
        ..Case::clean()
    };
    assert_eq!(both.run(), Vec::<String>::new());
}

#[test]
fn a_missing_folder_says_where_to_clone_geppui() {
    let case = Case {
        folder: Folder::Missing,
        geppui: None,
        entries: Vec::new(),
        ..Case::clean()
    };
    assert_eq!(
        case.run(),
        vec![
            "../GeppUI: not found: clone GeppUI (https://github.com/GeppLabs/GeppUI) beside \
             this repository, as ../GeppUI, and check out the commit xtask/geppui-commit.txt \
             records"
        ]
    );
}

#[test]
fn a_link_or_a_folder_that_is_not_a_repository_fails() {
    let link = Case {
        folder: Folder::Link,
        ..Case::clean()
    };
    let found = link.run();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with("../GeppUI: a symbolic link: GeppUI is a folder of its own; clone"),
        "{found:#?}"
    );
    let plain = Case {
        folder: Folder::NotRepository("fatal: not a git repository".to_owned()),
        ..Case::clean()
    };
    let found = plain.run();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with(
            "../GeppUI: not a Git repository of its own (fatal: not a git repository): clone \
             GeppUI (https://github.com/GeppLabs/GeppUI)"
        ),
        "{found:#?}"
    );
}

#[test]
fn another_commit_fails_and_names_both() {
    let case = Case {
        folder: repository(OTHER, &[]),
        ..Case::clean()
    };
    assert_eq!(
        case.run(),
        vec![format!(
            "../GeppUI: HEAD is {OTHER}, but xtask/geppui-commit.txt records {COMMIT}: check \
             out the recorded commit in ../GeppUI, or record there the GeppUI commit this \
             delivery uses, once it is delivered in GeppUI"
        )]
    );
    let unborn = Case {
        folder: Folder::Repository {
            head: None,
            changes: Vec::new(),
            marked: Vec::new(),
        },
        ..Case::clean()
    };
    assert_eq!(
        unborn.run(),
        vec![
            "../GeppUI: no commit is checked out: check out the commit \
             xtask/geppui-commit.txt records"
        ]
    );
}

#[test]
fn uncommitted_changes_fail() {
    let one = Case {
        folder: repository(COMMIT, &[" M src/geppui/src/lib.rs"]),
        ..Case::clean()
    };
    assert_eq!(
        one.run(),
        vec![
            "../GeppUI: 1 uncommitted change(s) (M src/geppui/src/lib.rs): a build reads only \
             a recorded commit; deliver the change in GeppUI first and record its commit in \
             xtask/geppui-commit.txt"
        ]
    );
    let many = Case {
        folder: repository(COMMIT, &[" M a.rs", "?? b.rs", "D  c.rs", " M d.rs"]),
        ..Case::clean()
    };
    let found = many.run();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with("../GeppUI: 4 uncommitted change(s) (M a.rs; ?? b.rs; D  c.rs; ...)"),
        "{found:#?}"
    );
}

#[test]
fn a_different_framework_commit_fails() {
    let case = Case {
        geppui: Some(geppui_manifest(REPOSITORY, &framework("gpui", OTHER_PIN))),
        ..Case::clean()
    };
    assert_eq!(
        case.run(),
        vec![format!(
            "../GeppUI/Cargo.toml: line 9: `gpui` is at `rev` {OTHER_PIN}, this workspace pins \
             {PIN}: GeppUI and GeppIO move to a UI framework release together"
        )]
    );
    let platform = Case {
        geppui: Some(geppui_manifest(
            REPOSITORY,
            &format!(
                "{}{}",
                framework("gpui", PIN),
                framework("gpui_platform", OTHER_PIN)
            ),
        )),
        ..Case::clean()
    };
    let found = platform.run();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("line 10: `gpui_platform` is at `rev`"),
        "{found:#?}"
    );
}

#[test]
fn the_framework_must_come_from_its_repository_in_geppui() {
    let missing = Case {
        geppui: Some(geppui_manifest(REPOSITORY, "")),
        ..Case::clean()
    };
    assert_eq!(
        missing.run(),
        vec![format!(
            "../GeppUI/Cargo.toml: `gpui` must come from {UI_FRAMEWORK_REPOSITORY} at this \
             workspace's `rev` {PIN}"
        )]
    );
    let fork = Case {
        geppui: Some(geppui_manifest(
            REPOSITORY,
            &format!("gpui = {{ git = \"https://example.org/fork\", rev = \"{PIN}\" }}\n"),
        )),
        ..Case::clean()
    };
    let found = fork.run();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("line 9: `gpui` must come from"),
        "{found:#?}"
    );
    // Without a pin of its own in this workspace (`check policy` says why), nothing is compared.
    let unpinned = Case {
        root: Some(clean_root().replace(&framework("gpui_platform", PIN), "")),
        geppui: Some(geppui_manifest(REPOSITORY, &framework("gpui", OTHER_PIN))),
        ..Case::clean()
    };
    assert_eq!(unpinned.run(), Vec::<String>::new());
}

#[test]
fn geppui_must_be_geppui_repository() {
    let other = Case {
        geppui: Some(geppui_manifest(
            "https://github.com/GeppLabs/GeppIO",
            &framework("gpui", PIN),
        )),
        ..Case::clean()
    };
    assert_eq!(
        other.run(),
        vec![
            "../GeppUI/Cargo.toml: `[workspace.package] repository` is \
             `https://github.com/GeppLabs/GeppIO`, not https://github.com/GeppLabs/GeppUI: \
             ../GeppUI must be GeppUI's repository"
        ]
    );
    let none = Case {
        geppui: Some(clean_geppui().replace("repository = ", "homepage = ")),
        ..Case::clean()
    };
    let found = none.run();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("repository` is missing, not"),
        "{found:#?}"
    );
    let without = Case {
        geppui: None,
        ..Case::clean()
    };
    assert_eq!(
        without.run(),
        vec![
            "../GeppUI/Cargo.toml: file not found: ../GeppUI must hold GeppUI's workspace \
             (https://github.com/GeppLabs/GeppUI)"
        ]
    );
}

#[test]
fn the_record_holds_one_commit_of_geppui() {
    let missing = Case {
        record: None,
        ..Case::clean()
    };
    let found = missing.run();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with("xtask/geppui-commit.txt: file not found: it records"),
        "{found:#?}"
    );
    for (text, message) in [
        ("# only a comment\n\n".to_owned(), "no commit: write"),
        (record(&COMMIT.to_uppercase()), "line 3: `B677AC17"),
        (record(&COMMIT[..40]), "line 3: `b677ac17"),
        (record(&format!("{COMMIT}0")), "line 3: `b677ac17"),
        (record(&COMMIT.replace('b', "g")), "line 3: `g677ac17"),
        (
            format!("{}{OTHER}\n", record(COMMIT)),
            "line 4: a second value line",
        ),
    ] {
        let case = Case {
            record: Some(text.clone()),
            ..Case::clean()
        };
        let found = case.run();
        assert_eq!(found.len(), 1, "{text:?}: {found:#?}");
        assert!(
            found[0].starts_with(&format!("xtask/geppui-commit.txt: {message}")),
            "{text:?}: {found:#?}"
        );
    }
    assert_eq!(parse_record(&record(COMMIT)), Ok(COMMIT.to_owned()));
}

#[test]
fn the_root_manifest_takes_each_library_from_geppui() {
    let case = Case {
        root: Some(root_manifest([
            "src/geppui-board",
            "../GeppUI/src/geppui",
            "../Other/src/geppui-board-view",
        ])),
        ..Case::clean()
    };
    assert_eq!(
        case.run(),
        vec![
            "Cargo.toml: `[workspace.dependencies]` must take `geppui-board` from GeppUI \
             beside this repository: `geppui-board = { path = \"../GeppUI/src/geppui-board\" }`",
            "Cargo.toml: `[workspace.dependencies]` must take `geppui-board-view` from GeppUI \
             beside this repository: `geppui-board-view = { path = \
             \"../GeppUI/src/geppui-board-view\" }`",
        ]
    );
}

#[test]
fn a_symbolic_link_among_the_libraries_fails() {
    let mut case = Case::clean();
    case.entries
        .push(Entry::new("../GeppUI/src/geppui/src/elsewhere", Kind::Link));
    assert_eq!(
        case.run(),
        vec![
            "../GeppUI/src/geppui/src/elsewhere: symbolic links are not allowed here: the \
             build would read outside GeppUI"
        ]
    );
}

/// `../GeppUI/src` and each library's folder are read without following a link; a folder
/// that is one is reported once, however it was found.
#[test]
fn a_linked_source_or_library_folder_fails() {
    let mut case = Case::clean();
    case.links = lines(&["../GeppUI/src", "../GeppUI/src/geppui"]);
    case.entries[0] = Entry::new("../GeppUI/src/geppui", Kind::Link);
    assert_eq!(
        case.run(),
        vec![
            "../GeppUI/src: symbolic links are not allowed here: the build would read outside \
             GeppUI",
            "../GeppUI/src/geppui: symbolic links are not allowed here: the build would read \
             outside GeppUI",
        ]
    );
}

/// A file Git is told not to compare could hold a change that `git status` does not show.
#[test]
fn files_marked_assume_unchanged_or_skip_worktree_fail() {
    let case = Case {
        folder: Folder::Repository {
            head: Some(COMMIT.to_owned()),
            changes: Vec::new(),
            marked: lines(&["src/geppui/src/lib.rs", "Cargo.toml", "a.rs", "b.rs"]),
        },
        ..Case::clean()
    };
    assert_eq!(
        case.run(),
        vec![
            "../GeppUI: 4 file(s) marked so that Git does not compare them with the commit \
             (assume-unchanged or skip-worktree: src/geppui/src/lib.rs; Cargo.toml; a.rs; ...): \
             a change there would not show; clear the marks in ../GeppUI (`git update-index \
             --no-assume-unchanged --no-skip-worktree <file>`)"
        ]
    );
}

/// A feature turned on in GeppUI's `[workspace.dependencies]` reaches every library, so a
/// test-only one would reach this workspace's shipped build.
#[test]
fn geppui_turns_on_no_test_only_feature_for_its_libraries() {
    let case = Case {
        geppui: Some(geppui_manifest(
            REPOSITORY,
            &format!(
                "gpui = {{ git = \"{UI_FRAMEWORK_REPOSITORY}\", rev = \"{PIN}\", features = \
                 [\"test-support\"] }}\ngeppui = {{ path = \"src/geppui\", features = \
                 [\"automation\"] }}\n"
            ),
        )),
        ..Case::clean()
    };
    let found = case.run();
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        found[0].starts_with(
            "../GeppUI/Cargo.toml: line 9: `gpui` turns on `test-support` for every crate that \
             takes it from the workspace, shipped builds included"
        ),
        "{found:#?}"
    );
    assert!(
        found[1].starts_with("../GeppUI/Cargo.toml: line 10: `geppui` turns on `automation`"),
        "{found:#?}"
    );
}

/// A key this reader passes over could turn on what the rules above look for.
#[test]
fn a_manifest_of_geppui_these_checks_cannot_read_fails() {
    let case = Case {
        geppui: Some(format!("{}\n\"quoted\" = 1\n", clean_geppui())),
        ..Case::clean()
    };
    let found = case.run();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("../GeppUI/Cargo.toml: line "),
        "{found:?}"
    );
    assert!(found[0].contains("with plain keys"), "{found:?}");
}

#[test]
fn only_geppui_sources_are_the_libraries() {
    assert!(is_library("../GeppUI/src/geppui/src/lib.rs"));
    assert!(is_library("../GeppUI/src/geppui-board/Cargo.toml"));
    assert!(!is_library("../GeppUI/Cargo.toml"));
    assert!(!is_library("src/geppui/src/lib.rs"));
    assert!(!is_library("../GeppUIX/src/geppui/src/lib.rs"));
}
