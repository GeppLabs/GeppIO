//! The branch, the commit and the rows that one status tells ([`Run::whole`]), against what
//! plain Git says of each in runs of its own, and a `HEAD` that a status alone would show as
//! something else.
#![cfg(windows)]

use geppio_core::git::config::RefStorage;

use super::tests::{Fixture, status_of};
use super::tests_in_place::{edit_at, edited, metadata, plain, plain_with};
use super::tests_scoped::{programs, said};
use super::*;

const REFUSED: R<()> = Err(GitFailure::with(GitError::Unsupported, GitReason::Metadata));

/// The columns, the name and the original's name of a row.
type Row = (String, String, Option<String>);

/// The rows of plain Git, in its order, with the options of this boundary's status.
fn ordered(fixture: &Fixture) -> Vec<Row> {
    let args = [
        "--no-optional-locks",
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--ignore-submodules=all",
    ];
    let printed = plain(fixture, &args);
    let mut records = printed.split_terminator('\0');
    let mut rows = Vec::new();
    while let Some(record) = records.next() {
        let (columns, name) = record.split_at(3);
        let previous = columns.starts_with('R').then(|| records.next().unwrap());
        rows.push((
            columns.trim_end_matches(' ').to_owned(),
            name.to_owned(),
            previous.map(str::to_owned),
        ));
    }
    rows
}

/// What a query of plain Git prints, none where it finds nothing.
fn printed(fixture: &Fixture, args: &[&str]) -> Option<String> {
    let output = plain_with(fixture, args, &[]);
    let text = String::from_utf8(output.stdout).unwrap();
    output.status.success().then(|| text.trim_end().to_owned())
}

/// What a status of a store that knows other commits says, the same as one from the start: its
/// branch, whether it is detached, and its rows in order, each as three programs of plain Git
/// say it.
fn as_three_programs_say(fixture: &Fixture, store: &mut GitStore, case: &str) {
    let root = fixture.root();
    let status = said(status_of(store, &root));
    let first = said(status_of(&mut GitStore::new(), &root));
    assert_eq!(status, first, "{case}");
    assert_eq!(said(status_of(store, &root)), first, "{case}, again");
    let branch = printed(fixture, &["symbolic-ref", "-q", "HEAD"]);
    let commit = printed(fixture, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]);
    let expected = match (&branch, &commit) {
        (Some(branch), _) => branch["refs/heads/".len()..].to_owned(),
        (None, commit) => commit.as_ref().unwrap()[..12].to_owned(),
    };
    assert_eq!(
        (status.branch, status.detached),
        (expected, branch.is_none())
    );
    let kept = store.known.commit.as_ref().map(|(_, commit)| commit);
    assert_eq!(kept, commit.as_ref(), "{case}");
    let rows = status.changes.into_iter().map(|c| {
        let columns = format!("{}{}", c.index, c.working);
        (columns.trim_end().to_owned(), c.name, c.previous)
    });
    assert_eq!(rows.collect::<Vec<_>>(), ordered(fixture), "{case}");
}

/// In both object formats and both reference stores: a branch without a commit, one with
/// changes of each kind, a rename, conflicts between other changes, a branch of a longer name
/// and a detached `HEAD` are told by one program as three do.
#[test]
fn the_joined_answer_equals_the_three_programs() {
    for format in ObjectFormat::ALL {
        for storage in [RefStorage::Files, RefStorage::Reftable] {
            let tag = format!("answer-{}-{}", format.value(), storage.value());
            let Some(fixture) = Fixture::new(&tag) else {
                return;
            };
            let mut store = GitStore::new();
            let mut check = |case: &str| {
                as_three_programs_say(&fixture, &mut store, &format!("{tag}, {case}"));
            };
            fixture.init(format, storage);
            check("nothing yet");
            fixture.write("LEIA-ME.md", "um\n");
            fixture.git(&["add", "--all"], b"");
            check("no commit yet");
            fixture.repo_teste_with(format, storage);
            check("changes");
            fixture.git(&["mv", "src/util.ts", "a-outro.ts"], b"");
            fixture.git(&["rm", "--quiet", "docs/guia.md"], b"");
            let blob = plain(&fixture, &["rev-parse", ":package.json"]);
            let mut entries = String::new();
            for (name, stages) in [("docs/b.txt", [1, 2]), ("package.json", [2, 3])] {
                let none = "0".repeat(blob.trim().len());
                entries.push_str(&format!("0 {none}\t{name}\n"));
                for stage in stages {
                    entries.push_str(&format!("100644 {} {stage}\t{name}\n", blob.trim()));
                }
            }
            fixture.git(&["update-index", "--index-info"], entries.as_bytes());
            let columns: Vec<String> = ordered(&fixture).into_iter().map(|r| r.0).collect();
            for kind in ["R", "D", "UD", "AA", " M", "??"] {
                assert!(columns.iter().any(|c| c == kind), "{kind}: {columns:?}");
            }
            check("conflicts");
            let other = format!("fun{}{}o/nova", '\u{e7}', '\u{e3}');
            fixture.git(&["branch", &other], b"");
            let head = format!("refs/heads/{other}");
            fixture.git(&["symbolic-ref", "HEAD", &head], b"");
            check("another branch");
            fixture.git(&["update-ref", "--no-deref", "HEAD", "HEAD~1"], b"");
            check("detached");
        }
    }
}

/// A branch may be named like the words Git writes where there is none: it is shown as the
/// branch it is, asked about each time.
#[test]
fn a_branch_named_like_no_branch_is_one() {
    let Some(fixture) = Fixture::new("answer-names") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    for name in ["(detached)", "(unknown)", "(initial)"] {
        let reference = format!("refs/heads/{name}");
        fixture.git(&["update-ref", &reference, "HEAD"], b"");
        fixture.git(&["symbolic-ref", "HEAD", &reference], b"");
        programs(&mut store);
        for _ in 0..2 {
            let status = status_of(&mut store, &root);
            assert_eq!((status.branch.as_str(), status.detached), (name, false));
            assert_eq!(programs(&mut store), 3);
        }
    }
}

/// A branch that leads to a commit through a tag is shown. One that leads to a folder of files
/// or to one file, to nothing, or that cannot be read, and a `HEAD` that names something other
/// than a branch, refuse, whatever the store knew: a status alone shows most of them.
#[test]
fn what_is_no_commit_is_not_shown_as_one() {
    let Some(fixture) = Fixture::new("answer-objects") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let oid = |name: &str| plain(&fixture, &["rev-parse", name]);
    fixture.git(&["tag", "--annotate", "--message=Um", "v1"], b"");
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    let (reference, head) = (
        metadata(&fixture, "refs/heads/main"),
        metadata(&fixture, "HEAD"),
    );
    let ask = |store: &mut GitStore| {
        let result = run(store, Request::Status, &root, &AtomicBool::new(false));
        result.map(|_| ())
    };
    let alone = || {
        let args = ["status", "--porcelain=v2", "--branch"];
        plain_with(&fixture, &args, &[]).status.success()
    };
    let commit = std::fs::read(&reference).unwrap();
    std::fs::write(&reference, oid("refs/tags/v1")).unwrap();
    as_three_programs_say(&fixture, &mut store, "a tag");
    for (case, text, shown) in [
        ("a folder", oid("v1^{tree}"), true),
        ("a file", oid("v1:package.json"), false),
        ("nothing", format!("{}\n", "ab".repeat(20)), false),
        ("no name", "lixo\n".to_owned(), true),
    ] {
        std::fs::write(&reference, text).unwrap();
        assert_eq!(alone(), shown, "the control: {case}");
        for mut store in [GitStore::new(), store.clone()] {
            assert_eq!(ask(&mut store), REFUSED, "{case}");
        }
    }
    std::fs::write(&reference, commit).unwrap();
    std::fs::create_dir_all(metadata(&fixture, "refs/outros")).unwrap();
    std::fs::write(metadata(&fixture, "refs/outros/x"), oid("v1^{commit}")).unwrap();
    for outside in ["refs/outros/x", "refs/tags/v1", "refs/outros/nada"] {
        std::fs::write(&head, format!("ref: {outside}\n")).unwrap();
        assert!(alone(), "the control: {outside}");
        for mut store in [GitStore::new(), store.clone()] {
            assert_eq!(ask(&mut store), REFUSED, "{outside}");
        }
    }
    std::fs::write(&head, "ref: refs/heads/main\n").unwrap();
    assert_eq!(ask(&mut store), Ok(()));
}

/// Where a status and the reading of `HEAD` after it do not agree on the branch, or on whether
/// there is a commit, nothing is shown.
#[test]
fn a_status_that_disagrees_with_the_reading_of_head_refuses() {
    let Some(fixture) = Fixture::new("answer-disagree") else {
        return;
    };
    fixture.repo_teste();
    let (root, reference) = (fixture.root(), metadata(&fixture, "refs/heads/main"));
    let ask = |none: Vec<&'static str>| {
        QUERY_NONE.with(|q| *q.borrow_mut() = none);
        let result = run(
            &mut GitStore::new(),
            Request::Status,
            &root,
            &AtomicBool::new(false),
        );
        QUERY_NONE.with(|q| q.borrow_mut().clear());
        result.map(|_| ())
    };
    assert_eq!(ask(vec![]), Ok(()), "the control");
    assert_eq!(ask(vec!["symbolic-ref"]), REFUSED, "no branch");
    let unborn = vec!["rev-parse", "show-ref", "for-each-ref"];
    assert_eq!(ask(unborn), REFUSED, "no commit");
    // The branch gets its commit once the status is over.
    let commit = std::fs::read(&reference).unwrap();
    std::fs::remove_file(&reference).unwrap();
    assert_eq!(ask(vec![]), Ok(()), "the control: no commit yet");
    edit_at("symbolic-ref", false, move || {
        let private = LAST_TEMPORARY.with(|t| t.borrow().clone()).unwrap();
        let reference = join(&private, "repository/refs/heads/main");
        std::fs::create_dir_all(paths::parent(&reference).unwrap()).unwrap();
        std::fs::write(reference, commit).unwrap();
    });
    assert_eq!(ask(vec![]), REFUSED, "a commit");
    assert!(edited());
}
