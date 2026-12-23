//! A status asked about some files alone ([`super::scoped`]) on real repositories: that it says
//! what a whole status says of them, what it starts, what it leaves closed, and when the
//! files' own answer is not enough.
#![cfg(windows)]

use std::sync::Arc;

use geppio_core::git::config::RefStorage;

use super::tests::{Fixture, rows, status_of};
use super::tests_in_place::{
    change, edit_at, edited, entries, given_index, junction, metadata, plain_with, redirect,
    restore, sorted,
};
use super::tests_tracked::{beside_unknown, nested, submodule};
use super::*;

const SHA1: ObjectFormat = ObjectFormat::Sha1;
/// The least a `.gitignore` or `.gitattributes` can say: nothing.
const NO_RULE: &str = "# nada\n";

/// The answer about `files` alone, from what the last whole status left in `store`.
pub(super) fn ask(store: &mut GitStore, root: &Root, files: &[&str]) -> Reply {
    let request = Request::Paths(files.iter().map(|f| (*f).to_owned()).collect());
    run(store, request, root, &AtomicBool::new(false))
        .unwrap_or_else(|e| panic!("{files:?}: {e:?}"))
}

/// [`ask`], where the files' own answer is enough.
pub(super) fn asked(store: &mut GitStore, root: &Root, files: &[&str]) -> GitStatus {
    match ask(store, root, files) {
        Reply::Status(status) => status.status().clone(),
        other => panic!("{files:?}: {other:?}"),
    }
}

/// How many programs the last operation started: each operation counts from zero.
pub(super) fn programs(store: &mut GitStore) -> u32 {
    store.take_timing().programs
}

/// All that a status says, but for the tokens: each run of Git gives new ones.
pub(super) fn said(mut status: GitStatus) -> GitStatus {
    for change in &mut status.changes {
        change.id = 0;
    }
    status
}

/// What a status from the start says.
pub(super) fn whole(root: &Root) -> GitStatus {
    said(status_of(&mut GitStore::new(), root))
}

/// The rows plain Git gives of `files`, or of everything without one, with the options of this
/// boundary's status but as `--porcelain=v1` prints them, and whether it opened a repository of
/// an unknown version. The index stays as it was.
pub(super) fn plain_status(fixture: &Fixture, files: &[&str]) -> (Vec<String>, bool) {
    let mut args = vec!["--no-optional-locks", "-c", "core.quotePath=false"];
    let shorter = |arg: &&str| !matches!(*arg, "--porcelain=v2" | "--branch" | "-z");
    args.extend(STATUS.into_iter().filter(shorter));
    args.push("--porcelain=v1");
    if !files.is_empty() {
        args.push("--");
        args.extend(files);
    }
    let output = plain_with(fixture, &args, &[]);
    assert!(output.status.success(), "{output:?}");
    let shown = String::from_utf8(output.stdout).unwrap();
    let opened = String::from_utf8_lossy(&output.stderr).contains("version");
    (sorted(&shown.lines().collect::<Vec<_>>()), opened)
}

pub(super) fn has(status: &GitStatus, row: &str) -> bool {
    rows(status).contains(&row.to_owned())
}

/// Git's `args` on the fixture; what it prints, without the line's end.
fn git(fixture: &Fixture, args: &[&str]) -> String {
    let printed = String::from_utf8(fixture.git(args, b"")).unwrap();
    printed.trim_end().to_owned()
}

/// What changed, the files asked about, and the change.
type Case<'a> = (&'a str, &'a [&'a str], &'a dyn Fn());

/// After each kind of change to a file, the rows, their order and their actions are the ones
/// of a whole status made then, in both object formats and both reference stores. Each answer
/// is put into the one before it, so none leaves anything wrong behind either.
#[test]
fn a_scoped_status_equals_the_full_one() {
    for format in ObjectFormat::ALL {
        for storage in [RefStorage::Files, RefStorage::Reftable] {
            let tag = format!("scoped-{}-{}", format.value(), storage.value());
            let Some(fixture) = Fixture::new(&tag) else {
                return;
            };
            fixture.repo_teste_with(format, storage);
            std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
            std::fs::write(metadata(&fixture, "info/exclude"), "*.log\nsaida/\n").unwrap();
            let root = fixture.root();
            let write = |name: &str, text: &str| fixture.write(name, text);
            let path = |name: &str| join(&fixture.repo, name);
            let remove = |name: &str| std::fs::remove_file(path(name)).unwrap();
            let rename = |from: &str, to: &str| std::fs::rename(path(from), path(to)).unwrap();
            let cases: &[Case<'_>] = &[
                ("a file changed", &["package.json"], &|| {
                    write("package.json", "{}\n");
                }),
                ("the same back to its text", &["package.json"], &|| {
                    write("package.json", "{ \"name\": \"repo-teste\" }\n");
                }),
                ("a file deleted", &["src/util.ts"], &|| {
                    remove("src/util.ts");
                }),
                ("the same made again", &["src/util.ts"], &|| {
                    write("src/util.ts", "export const x = 1\n");
                }),
                ("a staged file changed again", &["LEIA-ME.md"], &|| {
                    write("LEIA-ME.md", "# Outro\n");
                }),
                ("a new file", &["src/novo.ts"], &|| {
                    write("src/novo.ts", "novo\n");
                }),
                (
                    "the same renamed",
                    &["src/novo.ts", "src/outro.ts"],
                    &|| {
                        rename("src/novo.ts", "src/outro.ts");
                    },
                ),
                ("one in new folders", &["nova/pasta/b.txt"], &|| {
                    write("nova/pasta/b.txt", "b\n");
                }),
                ("a new file deleted", &["docs/notas.txt"], &|| {
                    remove("docs/notas.txt");
                }),
                ("ignored files", &["src/a.log", "saida/b.txt"], &|| {
                    write("src/a.log", "a\n");
                    write("saida/b.txt", "b\n");
                }),
                (
                    "a file of the commit renamed",
                    &["docs/guia.md", "docs/guia-novo.md"],
                    &|| rename("docs/guia.md", "docs/guia-novo.md"),
                ),
                ("nothing", &["package.json"], &|| {}),
            ];
            let mut store = GitStore::new();
            status_of(&mut store, &root);
            for &(case, files, edit) in cases {
                edit();
                let shown = asked(&mut store, &root, files);
                // Nothing is authorized but the actions these rows allow.
                let rows = shown.changes.iter().filter(|c| c.stage || c.unstage);
                let mut allowed: Vec<u64> = rows.map(|c| c.id).collect();
                let authority = store.authority.as_ref().unwrap();
                let mut held: Vec<u64> = authority.files.keys().copied().collect();
                allowed.sort_unstable();
                held.sort_unstable();
                assert_eq!(held, allowed, "{tag}: {case}");
                assert_eq!(said(shown), whole(&root), "{tag}: {case}");
            }
            let last = rows(&asked(&mut store, &root, &["src/main.ts"]));
            let expected = [
                "MM LEIA-ME.md",
                " M src/main.ts",
                " D docs/guia.md",
                "?? docs/guia-novo.md",
                "?? nova/pasta/b.txt",
                "?? src/outro.ts",
            ];
            assert_eq!(last, sorted(&expected), "{tag}");
            // A file taken out of the index and kept on the disk has two rows.
            fixture.git(&["rm", "--quiet", "--cached", "--", "src/util.ts"], b"");
            status_of(&mut store, &root);
            write("src/util.ts", "outro\n");
            let shown = asked(&mut store, &root, &["src/util.ts"]);
            assert!(has(&shown, "D  src/util.ts") && has(&shown, "?? src/util.ts"));
            assert_eq!(said(shown), whole(&root), "{tag}: two rows");
        }
    }
}

/// Before the first commit too, with an index and without one.
#[test]
fn a_repository_without_a_commit_answers_one_path() {
    let Some(fixture) = Fixture::new("scoped-unborn") else {
        return;
    };
    fixture.init(SHA1, RefStorage::Files);
    let root = fixture.root();
    fixture.write("a.txt", "a\n");
    for staged in [false, true] {
        if staged {
            fixture.git(&["add", "--", "a.txt"], b"");
        }
        let mut store = GitStore::new();
        status_of(&mut store, &root);
        fixture.write("a.txt", &format!("outro {staged}\n"));
        let shown = asked(&mut store, &root, &["a.txt"]);
        assert!(has(&shown, if staged { "AM a.txt" } else { "?? a.txt" }));
        assert_eq!(said(shown), whole(&root), "staged: {staged}");
    }
}

/// One program for a save, where the first status of the same project starts six, and one file
/// made in the private folder that takes any time: the index. With the references in
/// `reftable`, Git confirms once the configuration that names none, and a whole status does not
/// undo that.
#[test]
fn a_scoped_status_starts_one_program() {
    for (storage, first) in [(RefStorage::Files, 1), (RefStorage::Reftable, 2)] {
        let Some(fixture) = Fixture::new(&format!("scoped-cost-{}", storage.value())) else {
            return;
        };
        fixture.repo_teste_with(SHA1, storage);
        let root = fixture.root();
        let index = given_index(&fixture);
        let mut store = GitStore::new();
        status_of(&mut store, &root);
        for (time, expected) in [first, 1].into_iter().enumerate() {
            fixture.write("package.json", &format!("{time}\n"));
            assert!(has(
                &asked(&mut store, &root, &["package.json"]),
                " M package.json"
            ));
            let spent = store.take_timing();
            assert_eq!(spent.programs, expected, "{storage:?}, save {time}");
            assert_eq!((spent.files, spent.bytes), (1, index), "{storage:?}");
        }
        status_of(&mut store, &root);
        assert_eq!(
            programs(&mut store),
            1,
            "nothing but the files is asked again"
        );
        let mut other = GitStore::new();
        status_of(&mut other, &root);
        assert_eq!(programs(&mut other), 6, "the control");
        asked(&mut store, &root, &["package.json"]);
        assert_eq!(programs(&mut store), 1, "{storage:?}");
    }
}

/// Without what a whole status leaves, for another folder, for a name Git is not asked about
/// and for more files than one question takes, the files' answer is not enough and nothing
/// starts.
#[test]
fn without_a_base_the_files_are_not_enough() {
    let Some(fixture) = Fixture::new("scoped-base") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    let refused = |store: &mut GitStore, root: &Root, files: &[&str]| {
        assert_eq!(ask(store, root, files), Reply::Everything, "{files:?}");
        assert_eq!(programs(store), 0, "{files:?}");
    };
    refused(&mut store, &root, &["package.json"]);
    status_of(&mut store, &root);
    let other = Root {
        id: NodeId(2),
        ..root.clone()
    };
    refused(&mut store, &other, &["package.json"]);
    let many: Vec<String> = (0..65).map(|n| format!("n{n}.txt")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    for files in [&[".git/config"][..], &["../fora.txt"], &["src"], &many[..]] {
        refused(&mut store, &root, files);
    }
    // The control, and the end of it: a revoked store has nothing left.
    asked(&mut store, &root, &["package.json"]);
    drop(store.revoke());
    refused(&mut store, &root, &["package.json"]);
}

/// Asked about one file, Git goes into a nested repository on the way to it, into one that
/// stands in its place, and through a junction. The place is seen before Git starts, and seen
/// again after it when the repository appears meanwhile. The same file is answered once its
/// folders are plain.
#[test]
fn a_scoped_status_opens_no_nested_repository() {
    let Some(fixture) = Fixture::new("scoped-nested") else {
        return;
    };
    let far = beside_unknown(&fixture);
    let root = fixture.root();
    let beyond = paths::join(&fixture.base, "beyond");
    let mut store = GitStore::new();
    for (place, file, plain_after) in [
        ("novo", "novo/inner.txt", true),
        ("novo/dentro", "novo/dentro/inner.txt", true),
        ("a.txt", "a.txt", false),
        ("b.txt", "b.txt", false),
        ("elo", "elo/inner.txt", false),
    ] {
        status_of(&mut store, &root);
        let at = join(&fixture.repo, place);
        let holder = if place == "elo" { &beyond } else { &at };
        if place == "a.txt" {
            std::fs::remove_file(&at).unwrap();
        }
        nested(holder, &far);
        if place == "elo" {
            junction(&at, &beyond);
        }
        let answer = ask(&mut store, &root, &[file]);
        assert_eq!((answer, programs(&mut store)), (Reply::Everything, 0));
        let (followed, _) = plain_status(&fixture, &[file]);
        std::fs::remove_file(paths::join(holder, ".git")).unwrap();
        let (open, _) = plain_status(&fixture, &[file]);
        assert_ne!(followed, open, "the control: Git followed it at {place}");
        let answer = ask(&mut store, &root, &[file]);
        if plain_after {
            let Reply::Status(status) = answer else {
                panic!("{place}: {answer:?}");
            };
            let status = status.status();
            assert!(has(status, &format!("?? {file}")), "{status:?}");
        } else {
            assert_eq!(
                answer,
                Reply::Everything,
                "{place}: no plain file on the way"
            );
        }
        if place == "elo" {
            std::fs::remove_dir(&at).unwrap();
        } else {
            std::fs::remove_dir_all(&at).unwrap();
        }
        if place == "a.txt" {
            fixture.write("a.txt", "dois\n");
        }
    }
    // One that appears right before Git starts: its answer is not taken.
    fixture.write("novo/x.txt", "x\n");
    status_of(&mut store, &root);
    let place = join(&fixture.repo, "novo");
    edit_at("status", true, move || nested(&place, &far));
    let answer = ask(&mut store, &root, &["novo/x.txt"]);
    assert!(edited());
    assert_eq!((answer, programs(&mut store)), (Reply::Everything, 1));
}

/// A nested repository beside the file, its folder named like the file's beginning or longer,
/// and a submodule beside it, are not on the way: Git leaves them closed, and the file is
/// answered where a whole status refuses the project. Of a file inside the submodule Git shows
/// nothing, so nothing starts.
#[test]
fn siblings_and_submodules_stay_closed() {
    let Some(fixture) = Fixture::new("scoped-siblings") else {
        return;
    };
    let far = beside_unknown(&fixture);
    submodule(&fixture, "modulo");
    nested(&join(&fixture.repo, "modulo"), &far);
    let root = fixture.root();
    let mut store = GitStore::new();
    let first = status_of(&mut store, &root);
    assert!(plain_status(&fixture, &[]).1, "the control: Git opens it");
    for file in ["modulo.txt", "mod", "a.txt"] {
        fixture.write(file, "texto\n");
        assert!(!plain_status(&fixture, &[file]).1, "{file}");
        let known = file == "a.txt";
        let row = format!("{} {file}", if known { " M" } else { "??" });
        assert!(has(&asked(&mut store, &root, &[file]), &row), "{row}");
        if !known {
            std::fs::remove_file(join(&fixture.repo, file)).unwrap();
            asked(&mut store, &root, &[file]);
        }
    }
    fixture.write("modulo/inner.txt", "outro\n");
    let inside = asked(&mut store, &root, &["modulo/inner.txt"]);
    assert_eq!((said(inside), programs(&mut store)), (said(first), 0));
    for (folder, file) in [
        ("foo", "foo.txt"),
        ("foo.txt.d", "foo.txt"),
        ("pasta/ma", "pasta/main.txt"),
    ] {
        let place = join(&fixture.repo, folder);
        nested(&place, &far);
        fixture.write(file, "texto\n");
        let row = format!("?? {file}");
        assert!(has(&asked(&mut store, &root, &[file]), &row), "{folder}");
        let (shown, _) = plain_status(&fixture, &[]);
        assert!(
            shown.contains(&format!("?? {folder}/")),
            "the control: {shown:?}"
        );
        let refused = run(
            &mut GitStore::new(),
            Request::Status,
            &root,
            &AtomicBool::new(false),
        );
        assert_eq!(refused.map_err(|e| e.kind), Err(GitError::Unsupported));
        std::fs::remove_dir_all(&place).unwrap();
        std::fs::remove_file(join(&fixture.repo, file)).unwrap();
        asked(&mut store, &root, &[file]);
    }
}

/// What a whole status read of the metadata steers Git: a commit, a branch, one put on another
/// commit, a tag, another branch, a staged file, a setting, packed references, one gone from
/// them, the rules in `info` and each file this boundary refuses ask for everything, with no
/// program started. The same save before each change is answered.
#[test]
fn what_steers_git_changed_asks_for_everything() {
    for storage in [RefStorage::Files, RefStorage::Reftable] {
        let Some(fixture) = Fixture::new(&format!("scoped-steers-{}", storage.value())) else {
            return;
        };
        fixture.repo_teste_with(SHA1, storage);
        std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
        let root = fixture.root();
        let mut store = GitStore::new();
        let mut changed = |case: &str, edit: &dyn Fn()| {
            status_of(&mut store, &root);
            fixture.write("package.json", &format!("{case}\n"));
            asked(&mut store, &root, &["package.json"]);
            edit();
            let answer = ask(&mut store, &root, &["package.json"]);
            let ended = (answer, programs(&mut store));
            assert_eq!(ended, (Reply::Everything, 0), "{storage:?}: {case}");
        };
        let commands: [(&str, &[&str]); 9] = [
            (
                "a commit",
                &["commit", "--quiet", "--allow-empty", "--message=Vazio"],
            ),
            ("a branch", &["branch", "outra"]),
            // The size of its file stays.
            (
                "a branch moved",
                &["update-ref", "refs/heads/outra", "HEAD~1"],
            ),
            ("a tag", &["tag", "v1"]),
            (
                "another branch",
                &["symbolic-ref", "HEAD", "refs/heads/outra"],
            ),
            ("a staged file", &["add", "--", "src/main.ts"]),
            ("a setting", &["config", "core.ignorecase", "false"]),
            ("packed references", &["pack-refs", "--all"]),
            ("a packed tag gone", &["tag", "--delete", "v1"]),
        ];
        for (case, args) in commands {
            // Packing tables that Git already joined into one changes nothing.
            if case != "packed references" || storage == RefStorage::Files {
                changed(case, &|| {
                    fixture.git(args, b"");
                });
            }
        }
        // Made, then written again in its place.
        for rules in ["info/exclude", "info/attributes"] {
            let path = metadata(&fixture, rules);
            for text in ["# um\n", "# dois\n"] {
                changed(rules, &|| std::fs::write(&path, text).unwrap());
            }
        }
        for refused in ["commondir", "gitdir", "shallow", "info/grafts"] {
            let path = metadata(&fixture, refused);
            changed(refused, &|| std::fs::write(&path, "").unwrap());
            std::fs::remove_file(&path).unwrap();
        }
    }
}

/// A saved rule file changes other files' rows, which the answer about it alone does not say;
/// so does one changed by another program on the way to the saved file. One that is not on
/// the way is left for the next whole status.
#[test]
fn a_saved_rule_file_asks_for_everything() {
    let Some(fixture) = Fixture::new("scoped-rules") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    fixture.write(".gitignore", "notas.txt\n");
    assert_eq!(ask(&mut store, &root, &[".gitignore"]), Reply::Everything);
    let (alone, _) = plain_status(&fixture, &[".gitignore"]);
    assert_eq!(alone, ["?? .gitignore"], "the control");
    assert!(!has(&whole(&root), "?? docs/notas.txt"), "the control");
    std::fs::remove_file(join(&fixture.repo, ".gitignore")).unwrap();
    fixture.write("docs/dentro/a.txt", "a\n");
    for (rules, file) in [
        // Saved: at the root, in any letter case, in a folder, in a folder no status saw.
        (".gitignore", ".gitignore"),
        (".GITIGNORE", ".GITIGNORE"),
        ("docs/.gitattributes", "docs/.gitattributes"),
        ("nova/.gitignore", "nova/.gitignore"),
        // Changed by another program, and a file below it saved.
        ("src/.gitignore", "src/util.ts"),
        (".gitattributes", "src/util.ts"),
        ("docs/.gitignore", "docs/dentro/a.txt"),
    ] {
        status_of(&mut store, &root);
        fixture.write(rules, NO_RULE);
        let ended = (ask(&mut store, &root, &[file]), programs(&mut store));
        assert_eq!(ended, (Reply::Everything, 0), "{rules}, {file}");
        if rules.starts_with("src/") {
            // Not on the way: the control.
            asked(&mut store, &root, &["package.json"]);
        }
        // From the base that knows the file, only its content counts.
        status_of(&mut store, &root);
        fixture.write(rules, NO_RULE);
        asked(&mut store, &root, &[file]);
        std::fs::remove_file(join(&fixture.repo, rules)).unwrap();
        assert_eq!(ask(&mut store, &root, &[file]), Reply::Everything, "gone");
    }
}

/// A folder made after the last whole status may bring rules of its own: that status shows
/// none of its files, so its rules can change no row, and Git reads them for the one saved.
#[test]
fn a_file_of_a_new_folder_with_rules_is_answered_alone() {
    let Some(fixture) = Fixture::new("scoped-new-rules") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    fixture.write("nova/.gitignore", "lixo.txt\n");
    fixture.write("nova/a.txt", "a\n");
    fixture.write("nova/lixo.txt", "lixo\n");
    let files = ["nova/a.txt", "nova/lixo.txt"];
    let status = asked(&mut store, &root, &files);
    assert_eq!(programs(&mut store), 1);
    let (alone, _) = plain_status(&fixture, &files);
    assert_eq!(alone, ["?? nova/a.txt"], "the control");
    assert!(has(&status, "?? nova/a.txt"));
    assert!(!has(&status, "?? nova/lixo.txt"));
}

/// The file is asked about by the disk's own spelling of it: with the application's, Git
/// answers nothing about a file it knows. Where the index spells the file or a folder on the
/// way otherwise than the disk, no spelling is right and everything is asked.
#[test]
fn another_spelling_is_answered_in_the_disk_s_or_asks_for_everything() {
    let Some(fixture) = Fixture::new("scoped-spelling") else {
        return;
    };
    fixture.repo_teste();
    let [upper, lower] = ['\u{c9}', '\u{e9}'].map(|first| format!("{first}cole.txt"));
    let (upper, lower) = (upper.as_str(), lower.as_str());
    fixture.write(upper, "um\n");
    fixture.git(&["add", "--", upper], b"");
    fixture.git(&["commit", "--quiet", "--message=Escola"], b"");
    let root = fixture.root();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    for (saved, spelled) in [("SRC/Util.ts", "src/util.ts"), (lower, upper)] {
        fixture.write(saved, "outro\n");
        let shown = asked(&mut store, &root, &[saved]);
        assert_eq!(programs(&mut store), 1);
        assert!(has(&shown, &format!(" M {spelled}")), "{shown:?}");
        assert_eq!(said(shown), whole(&root), "{saved}");
        let (control, _) = plain_status(&fixture, &[saved]);
        assert!(control.is_empty(), "the control: {control:?}");
    }
    for (from, to, file) in [
        ("package.json", "Package.json", "Package.json"),
        ("docs", "Docs", "Docs/novo.txt"),
    ] {
        let path = |name: &str| join(&fixture.repo, name);
        std::fs::rename(path(from), path(to)).unwrap();
        fixture.write(file, "outro\n");
        let ended = (ask(&mut store, &root, &[file]), programs(&mut store));
        assert_eq!(ended, (Reply::Everything, 0), "{file}");
        std::fs::rename(path(to), path(from)).unwrap();
    }
}

/// Git shows a rename, and a file added without its content, by comparing files: asked about
/// one of them it says something else. A file beside a staged rename is answered; beside a
/// file added without its content none is, since any change can make a rename of it.
#[test]
fn rows_that_compare_files_ask_for_everything() {
    let Some(fixture) = Fixture::new("scoped-compared") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    let refused = |store: &mut GitStore, file: &str| {
        let ended = (ask(store, &root, &[file]), programs(store));
        assert_eq!(ended, (Reply::Everything, 0), "{file}");
    };
    fixture.git(&["mv", "package.json", "pacote.json"], b"");
    status_of(&mut store, &root);
    fixture.write("src/util.ts", "outro\n");
    let shown = asked(&mut store, &root, &["src/util.ts"]);
    assert_eq!(said(shown), whole(&root), "beside a rename");
    fixture.write("pacote.json", "{ \"name\": \"repo-teste\" }\n\n");
    refused(&mut store, "pacote.json");
    refused(&mut store, "package.json");
    let (alone, _) = plain_status(&fixture, &["pacote.json"]);
    assert_eq!(alone, ["AM pacote.json"], "the control");
    let (shown, _) = plain_status(&fixture, &[]);
    let renamed = "RM package.json -> pacote.json".to_owned();
    assert!(shown.contains(&renamed), "the control: {shown:?}");
    // The text of another file, then that file deleted.
    let guide = std::fs::read(join(&fixture.repo, "docs/guia.md")).unwrap();
    std::fs::write(join(&fixture.repo, "guia.md"), guide).unwrap();
    fixture.git(&["add", "--intent-to-add", "--", "guia.md"], b"");
    status_of(&mut store, &root);
    std::fs::remove_file(join(&fixture.repo, "docs/guia.md")).unwrap();
    refused(&mut store, "docs/guia.md");
    refused(&mut store, "src/util.ts");
    let (alone, _) = plain_status(&fixture, &["docs/guia.md"]);
    assert_eq!(alone, [" D docs/guia.md"], "the control");
    let (shown, _) = plain_status(&fixture, &[]);
    let renamed = " R docs/guia.md -> guia.md".to_owned();
    assert!(shown.contains(&renamed), "the control: {shown:?}");
}

/// In a sparse checkout, its index sparse too or not, a file inside the chosen folders, a new
/// one in a folder left out and one left out that is made again are answered as a whole status
/// answers them.
#[test]
fn a_sparse_checkout_answers_one_path() {
    for sparse in [false, true] {
        let Some(fixture) = Fixture::new(&format!("scoped-sparse-{sparse}")) else {
            return;
        };
        fixture.repo_teste();
        fixture.git(&["commit", "--quiet", "--all", "--message=Tudo"], b"");
        std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
        let patterns = "/*\n!/*/\n/docs/\n";
        std::fs::write(metadata(&fixture, "info/sparse-checkout"), patterns).unwrap();
        let config = metadata(&fixture, "config");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str("[core]\n\tsparseCheckout = true\n\tsparseCheckoutCone = true\n");
        text.push_str(&format!("[index]\n\tsparse = {sparse}\n"));
        std::fs::write(&config, text).unwrap();
        let output = plain_with(&fixture, &["read-tree", "-mu", "HEAD"], &[]);
        assert!(output.status.success(), "{output:?}");
        let output = plain_with(&fixture, &["ls-files", "--sparse"], &[]);
        let listed = String::from_utf8(output.stdout).unwrap();
        assert_eq!(listed.lines().any(|l| l == "src/"), sparse, "the control");
        assert!(!exists(&join(&fixture.repo, "src")).unwrap(), "left out");
        let root = fixture.root();
        let mut store = GitStore::new();
        status_of(&mut store, &root);
        for (file, row) in [
            ("docs/guia.md", Some(" M docs/guia.md")),
            ("src/novo.ts", Some("?? src/novo.ts")),
            ("src/util.ts", None),
        ] {
            fixture.write(file, "outro\n");
            let shown = asked(&mut store, &root, &[file]);
            assert!(row.is_none_or(|row| has(&shown, row)), "{shown:?}");
            assert_eq!(said(shown), whole(&root), "{file}, sparse: {sparse}");
        }
    }
}

/// A name that Git reads as a pattern or as an option is only a name: the row is of that file
/// alone.
#[test]
fn names_git_could_read_as_patterns_or_options() {
    let Some(fixture) = Fixture::new("scoped-names") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    let before = rows(&asked(&mut store, &root, &["src/main.ts"]));
    fixture.write("b.txt", "b\n");
    for name in [
        "[b].txt", "{b}.txt", "!b.txt", "#b.txt", "$b.txt", "-b", "--output", "--", "b .txt",
    ] {
        fixture.write(name, "texto\n");
        let mut expected = before.clone();
        expected.push(format!("?? {name}"));
        expected.sort();
        assert_eq!(rows(&asked(&mut store, &root, &[name])), expected);
        std::fs::remove_file(join(&fixture.repo, name)).unwrap();
        assert_eq!(rows(&asked(&mut store, &root, &[name])), before, "{name}");
    }
    let (matched, _) = plain_status(&fixture, &["[b].txt"]);
    assert_eq!(matched, ["?? b.txt"], "the control");
}

/// What a write starts from is the content the last whole status witnessed, whatever a status
/// about some files said since: a branch put on another commit with its size and time put
/// back goes unnoticed by those, and Stage refuses. It refuses a file changed after its row
/// too, also when another file was asked about since. Left alone, it stages.
#[test]
fn stage_after_a_scoped_status_still_checks_the_content_witness() {
    let Some(fixture) = Fixture::new("scoped-stage") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let cancel = AtomicBool::new(false);
    let branch = metadata(&fixture, "refs/heads/main");
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    fixture.write("src/main.ts", "um\n");
    let stage = |store: &GitStore, status: &GitStatus| {
        let row = change(status, "src/main.ts");
        assert!(row.stage && !row.unstage, "{row:?}");
        run(&mut store.clone(), Request::Stage(row.id), &root, &cancel)
    };
    let shown = asked(&mut store, &root, &["src/main.ts"]);
    let time = std::fs::metadata(&branch).unwrap().modified().unwrap();
    let kept = std::fs::read(&branch).unwrap();
    let before = git(&fixture, &["rev-parse", "HEAD~1"]);
    std::fs::write(&branch, format!("{before}\n")).unwrap();
    set_modified(&branch, time).unwrap();
    let again = asked(&mut store, &root, &["src/main.ts"]);
    assert_eq!((&again, programs(&mut store)), (&shown, 1), "unnoticed");
    assert_eq!(stage(&store, &again), Err(GitFailure::stale()));
    std::fs::write(&branch, kept).unwrap();
    status_of(&mut store, &root);
    fixture.write("src/main.ts", "dois\n");
    let shown = asked(&mut store, &root, &["src/main.ts"]);
    fixture.write("src/main.ts", "tres\n");
    assert_eq!(stage(&store, &shown), Err(GitFailure::stale()));
    assert_eq!(std::fs::read(metadata(&fixture, "index")).unwrap(), index);
    // Another file's row stays with the content it was shown with: only the ones asked about
    // are read.
    fixture.write("docs/notas.txt", "outras\n");
    let shown = asked(&mut store, &root, &["src/main.ts"]);
    let other = Request::Stage(change(&shown, "docs/notas.txt").id);
    let staged = run(&mut store.clone(), other, &root, &cancel);
    assert_eq!(staged, Err(GitFailure::stale()));
    assert_eq!(stage(&store, &shown), Ok(Reply::Mutated));
    let staged = git(&fixture, &["show", ":src/main.ts"]);
    assert_eq!(staged, "tres");
}

/// The object folder is checked whole again once its times changed: a two-digit folder that
/// became a junction between two saves refuses the second. While they hold, only the folder
/// itself is listed: what is put inside a two-digit folder waits for the next whole status,
/// which refuses it.
#[test]
fn a_changed_object_folder_is_checked_again() {
    let Some(fixture) = Fixture::new("scoped-objects") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    let found = entries(&metadata(&fixture, "objects"));
    let two = |path: &&String| paths::basename(path).len() == 2;
    let fan_out = found.keys().find(two).cloned().unwrap();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    asked(&mut store, &root, &["package.json"]);
    redirect(&fan_out, &elsewhere);
    let ended = (
        ask(&mut store, &root, &["package.json"]),
        programs(&mut store),
    );
    assert_eq!(ended, (Reply::Everything, 0));
    restore(&fan_out, &elsewhere);
    asked(&mut store, &root, &["package.json"]);
    std::fs::create_dir(&elsewhere).unwrap();
    let inside = paths::join(&fan_out, &"0".repeat(38));
    junction(&inside, &elsewhere);
    asked(&mut store, &root, &["package.json"]);
    let refused = run(
        &mut store.clone(),
        Request::Status,
        &root,
        &AtomicBool::new(false),
    );
    assert_eq!(refused.map_err(|e| e.kind), Err(GitError::Unsupported));
    std::fs::remove_dir(&inside).unwrap();
}

/// Another program writing beside the saved file while Git runs disturbs its answer no more
/// than it is part of it. A whole status finds the project changing.
#[test]
fn a_write_beside_the_path_does_not_disturb_it() {
    let Some(fixture) = Fixture::new("scoped-beside") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    fixture.write("package.json", "{}\n");
    let beside = |name: &str| {
        let path = join(&fixture.repo, name);
        move || std::fs::write(path, "outro\n").unwrap()
    };
    edit_at("status", true, beside("outro.txt"));
    let shown = asked(&mut store, &root, &["package.json"]);
    assert!(edited());
    assert!(has(&shown, " M package.json") && !has(&shown, "?? outro.txt"));
    edit_at("status", true, beside("mais.txt"));
    let whole = run(
        &mut GitStore::new(),
        Request::Status,
        &root,
        &AtomicBool::new(false),
    );
    assert!(edited());
    assert_eq!(whole, Err(GitFailure::stale()), "the control");
}

/// A whole status stopped halfway, or that finds the project changing or runs out of time, leaves
/// the last one as it was, so the save that stopped it is answered; Stage from what is left still
/// refuses a file that changed, and takes one that did not. One that fails leaves nothing.
#[test]
fn an_interrupted_status_keeps_the_last_snapshot() {
    let Some(fixture) = Fixture::new("scoped-kept") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    let shown = status_of(&mut store, &root);
    let cancel = Arc::new(AtomicBool::new(false));
    for case in ["stopped", "changing"] {
        let (stop, path) = (cancel.clone(), join(&fixture.repo, "outro.txt"));
        cancel.store(false, Ordering::SeqCst);
        edit_at("status", true, move || match case {
            "stopped" => stop.store(true, Ordering::SeqCst),
            _ => std::fs::write(path, "outro\n").unwrap(),
        });
        let ended = run(&mut store, Request::Status, &root, &cancel);
        assert!(edited());
        assert_eq!(ended, Err(GitFailure::stale()), "{case}");
        fixture.write("src/main.ts", case);
        let row = Request::Stage(change(&shown, "src/main.ts").id);
        let staged = run(&mut store.clone(), row, &root, &AtomicBool::new(false));
        assert_eq!(staged, Err(GitFailure::stale()), "{case}");
        let kept = asked(&mut store, &root, &["src/main.ts"]);
        assert_eq!((&kept, programs(&mut store)), (&shown, 1), "{case}");
    }
    let (going, none) = (
        AtomicBool::new(false),
        Limits {
            timeout: Duration::ZERO,
            ..Limits::default()
        },
    );
    let late = run_with(&mut store, Request::Status, &root, &going, none);
    assert_eq!(late.map_err(|e| e.kind), Err(GitError::Timeout));
    let kept = asked(&mut store, &root, &["src/main.ts"]);
    assert_eq!((&kept, programs(&mut store)), (&shown, 1), "late");
    let row = Request::Stage(change(&shown, "src/main.ts").id);
    let staged = run(&mut store.clone(), row, &root, &going);
    assert_eq!(staged, Ok(Reply::Mutated));
    let shallow = metadata(&fixture, "shallow");
    std::fs::write(&shallow, "").unwrap();
    let failed = run(&mut store, Request::Status, &root, &AtomicBool::new(false));
    assert_eq!(failed.map_err(|e| e.kind), Err(GitError::Unsupported));
    assert!(store.status.is_none() && store.authority.is_none() && store.base.is_none());
    std::fs::remove_file(&shallow).unwrap();
    assert_eq!(ask(&mut store, &root, &["src/main.ts"]), Reply::Everything);
}

/// The private folder is there while Git runs and gone afterwards: after an answer, after one
/// that is not enough and after a stop, which is the failure a save can end with.
#[test]
fn the_private_folder_goes_after_a_scoped_status() {
    let Some(fixture) = Fixture::new("scoped-private") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    for case in ["answered", "not enough", "stopped"] {
        let cancel = Arc::new(AtomicBool::new(false));
        let (stop, rules) = (cancel.clone(), join(&fixture.repo, "src/.gitignore"));
        LAST_TEMPORARY.with(|t| *t.borrow_mut() = None);
        edit_at("status", true, move || {
            let private = LAST_TEMPORARY.with(|t| t.borrow().clone()).unwrap();
            let index = join(&private, "repository/index");
            assert!(exists(&index).unwrap(), "there while Git runs");
            match case {
                "not enough" => std::fs::write(rules, NO_RULE).unwrap(),
                "stopped" => stop.store(true, Ordering::SeqCst),
                _ => {}
            }
        });
        let request = Request::Paths(vec!["src/main.ts".to_owned()]);
        let ended = run(&mut store, request, &root, &cancel);
        assert!(edited(), "{case}");
        match case {
            "answered" => assert!(matches!(ended, Ok(Reply::Status(_))), "{ended:?}"),
            "not enough" => assert_eq!(ended, Ok(Reply::Everything)),
            _ => assert_eq!(ended, Err(GitFailure::stale())),
        }
        let private = LAST_TEMPORARY.with(|t| t.borrow().clone()).unwrap();
        assert!(!exists(&private).unwrap(), "{case}");
        if case == "not enough" {
            std::fs::remove_file(join(&fixture.repo, "src/.gitignore")).unwrap();
        }
    }
}
