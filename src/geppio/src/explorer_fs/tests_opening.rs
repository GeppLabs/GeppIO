//! A project that opens with its files while another program changes them.
use std::collections::BTreeSet;
use std::sync::Mutex;

use geppio_core::workspace::{OpenTab, Selection};

use super::tests::{Scratch, listing};
use super::*;

/// Runs `op` on what `from` left.
fn after(from: Outcome, op: Op, protected: &[PathBuf], listing: &Listing) -> Outcome {
    let none = OpenTabs::default();
    run(op, from.session, from.held, protected, &none, listing)
}

/// `src` is replaced while the files of the project are being found: as the folder of the second
/// file is listed, `src` goes away and another folder takes its name, with files of the same names
/// and bytes. The first file was read in the folder that went and the third is looked for after
/// it, in the listing that `src` already had: neither opens, both stay remembered, and the second
/// opens as it would have.
#[test]
fn a_folder_replaced_while_a_project_opens_gives_none_of_its_files() {
    let project = Scratch::new("opening-replaced").expect("scratch folder");
    let profile = Scratch::new("opening-replaced-profile").expect("scratch folder");
    let protected = [profile.root.clone()];
    let files = [r"src\a.txt", r"docs\b.txt", r"src\c.txt"];
    project.dir("src");
    project.dir("docs");
    for file in files {
        project.file(file);
    }
    let tab = |relative: &str| {
        let path = project.text(relative);
        let (evidence, _) = crate::document_fs::read(&path).expect("readable");
        Some(OpenTab {
            path,
            hash: evidence.fingerprint,
            dirty: false,
            language: None,
            selection: Selection::default(),
        })
    };
    let open = OpenTabs {
        tabs: files.map(tab).into(),
        active: Some(0),
        arrangement: None,
    };
    let memory: SharedMemory = Arc::new(Mutex::new(Memory::new(
        Some(crate::testkit::real_profile(&profile.root)),
        None,
    )));
    let held = || Held {
        store: DirectoryStore::new(),
        memory: memory.clone(),
    };
    let new = ExplorerSession::new;
    let select = Op::Select(Ok(project.text("")));
    drop(run(select, new(), held(), &protected, &open, &listing(1)));

    // The next launch. The project's folder is listed first, then `src`, then `docs`.
    let root = project.root.clone();
    let opening = listing(2).when_opened(3, move || {
        std::fs::rename(root.join("src"), root.join("before")).expect("the folder goes away");
        std::fs::create_dir(root.join("src")).expect("another takes its name");
        for name in ["a.txt", "c.txt"] {
            std::fs::copy(root.join("before").join(name), root.join("src").join(name))
                .expect("a file of the same name and bytes");
        }
    });
    let none = OpenTabs::default();
    let check = run(
        Op::RestoreCheck,
        new(),
        held(),
        &protected,
        &none,
        &listing(3),
    );
    let consent = check.offer.clone().expect("the consent").project;
    let mut reads = after(check, Op::RestoreCommit(consent), &protected, &opening);
    let restoring = reads.restoring.take().expect("the reads");
    let found: Vec<usize> = restoring.files.iter().map(|file| file.index).collect();
    assert_eq!(found, [0, 1], "the third is looked for in the new folder");
    assert_eq!(restoring.missing, BTreeSet::from([2]));
    assert_eq!(opening.opened(), 3, "each folder is listed once");

    // What was read is read again before it opens: the first file is not where it was.
    let finish = Op::RestoreFinish(Box::new(restoring));
    let done = after(reads, finish, &protected, &listing(4));
    let restored = done.restored.as_ref().expect("the project opens");
    let opened: Vec<&[String]> = (restored.files.iter())
        .map(|(file, _)| file.names.as_slice())
        .collect();
    assert_eq!(opened, [["docs", "b.txt"]]);
    let missing = lock(&memory).missing.clone().expect("they stay remembered");
    assert_eq!(missing.indices, BTreeSet::from([0, 2]));
}
