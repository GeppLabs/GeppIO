//! The file: read before each change, written only over what was read, and kept when this build
//! cannot read it.

use super::*;

/// The file as another copy of the application leaves it, with the folders `folders` alone.
fn by_another(tag: &str, folders: &[(&str, u64)]) -> Vec<u8> {
    let other = Run::new(tag);
    for (path, index) in folders {
        other.drives.put(path, *index);
        other.open(path);
    }
    other.bytes().unwrap()
}

#[test]
fn nothing_is_read_before_a_folder_is_opened_or_a_plugin_is_to_run() {
    let run = Run::new("projects-idle");
    run.rewrite(b"damaged");
    run.disk.forget_touched();
    let second = run.projects.window();
    second.closes();
    drop(second);
    assert_eq!((run.listed(), run.problems()), (None, vec![]));
    assert!(!run.projects.working());
    assert_eq!(run.disk.touched(), Vec::<String>::new());
}

#[test]
fn an_unreadable_index_is_kept_and_nothing_is_shared() {
    let list = by_another("projects-read", &[(APP, 11)]);
    let text = String::from_utf8(list.clone()).unwrap();
    let newer = text.replace(r#""version":2"#, r#""version":3"#);
    assert_ne!(newer, text);
    let mut large = list.clone();
    large.resize(limits::PROJECTS + 1, b' ');
    for kept in [b"damaged".to_vec(), newer.into_bytes(), large, vec![]] {
        let run = Run::new("projects-kept");
        run.drives.put(APP, 11);
        run.drives.put(SITE, 12);
        run.open(APP);
        run.rewrite(&kept);
        run.open(SITE);
        assert_eq!(run.listed(), None, "nothing to share");
        assert_eq!(run.problems(), [Problem::Unreadable]);
        run.open(APP);
        assert_eq!(run.problems(), [], "told once");
        assert_eq!(run.bytes().unwrap(), kept);
        // Another program repairs it: the folders that waited are there, and it is told again
        // should it happen again.
        run.rewrite(&list);
        run.open(APP);
        assert_eq!(run.listed().unwrap(), [APP, SITE]);
        assert_eq!(paths(&run.saved()), [APP, SITE]);
        run.rewrite(&kept);
        run.open(APP);
        assert_eq!(run.problems(), [Problem::Unreadable]);
    }
}

#[test]
fn a_file_through_a_link_or_with_another_name_is_not_read() {
    let list = by_another("projects-link", &[(SITE, 12)]);
    for hard in [false, true] {
        let run = Run::new("projects-links");
        let elsewhere = r"C:\Temp\elsewhere.json";
        run.disk.add_file(elsewhere, &list).unwrap();
        if hard {
            run.disk.add_hard_link(elsewhere, &run.file).unwrap();
        } else {
            run.disk.add_link(&run.file, elsewhere).unwrap();
        }
        run.drives.put(APP, 11);
        run.open(APP);
        assert_eq!(run.listed(), None, "{hard}");
        assert_eq!(run.problems(), [Problem::Unreadable], "{hard}");
        assert_eq!(run.disk.file(elsewhere).unwrap(), list, "{hard}");
    }
}

/// Another program, or another copy of the application, writes the file between the reading and
/// the writing: its change stays, and this one is made on top of it.
#[test]
fn a_change_by_another_program_is_never_overwritten() {
    let theirs = by_another("projects-theirs", &[(SITE, 12)]);
    let run = Run::new("projects-changed");
    run.drives.put(APP, 11);
    run.drives.put(SITE, 12);
    let third = r"C:\work\third";
    run.drives.put(third, 13);
    run.open(APP);
    run.disk.rewrite_after_read(run.reading(1), &theirs);
    run.open(third);
    assert_eq!(paths(&run.saved()), [SITE, third]);
    assert_eq!(run.listed().unwrap(), [SITE, third]);
    // It changes at every reading: nothing of this run is written, and nothing is lost.
    let saved = run.bytes().unwrap();
    let written = run.disk.count(DiskStep::Replace);
    for nth in 1..=READINGS {
        run.disk.rewrite_after_read(run.reading(nth), &theirs);
    }
    run.open(APP);
    assert_eq!(run.bytes().unwrap(), theirs);
    assert_ne!(saved, theirs);
    assert_eq!(run.disk.count(DiskStep::Replace), written);
    assert_eq!(run.problems(), [], "nothing the person has to know");
    assert_eq!(run.listed().unwrap(), [SITE, APP]);
    run.open(third);
    assert_eq!(paths(&run.saved()), [SITE, APP, third]);
}

/// Two running copies take turns, and each has what the other one added.
#[test]
fn two_running_copies_keep_each_others_projects() {
    let one = Run::new("projects-two");
    one.drives.put(APP, 11);
    one.drives.put(SITE, 12);
    let two = one.another();
    one.open(APP);
    two.open(SITE);
    assert_eq!(two.listed().unwrap(), [APP, SITE]);
    assert_eq!(one.listed().unwrap(), [APP]);
    one.now.set(two.now.get());
    one.open(APP);
    assert_eq!(one.listed().unwrap(), [APP, SITE]);
    assert_eq!(paths(&one.saved()), [APP, SITE]);
    let ids = |run: &Run| {
        let index = run.projects.readable().unwrap();
        index.projects()[0].id().clone()
    };
    assert_eq!(ids(&one), ids(&two));
}

/// A reading that fails for a moment is no damaged file.
#[test]
fn a_reading_that_fails_once_is_done_again() {
    let run = Run::new("projects-busy");
    run.drives.put(APP, 11);
    run.open(APP);
    run.disk.fail(DiskStep::Read, run.reading(1));
    run.open(APP);
    assert_eq!((run.listed().unwrap().len(), run.problems()), (1, vec![]));
    let last = run.reading(READINGS);
    for nth in 1..=READINGS {
        run.disk.fail(DiskStep::Read, run.reading(nth));
    }
    run.open(APP);
    assert_eq!(run.disk.count(DiskStep::Read), last);
    assert_eq!(run.listed(), None);
    assert_eq!(run.problems(), [Problem::Unreadable]);
}

/// The process ends at each step of the write: the next run finds the old list or the new one,
/// and its first opening leaves the file as it has to be.
#[test]
fn an_interrupted_write_leaves_the_old_list_or_the_new_one() {
    let steps = [
        DiskStep::Create,
        DiskStep::Write,
        DiskStep::Flush,
        DiskStep::Read,
        DiskStep::Replace,
    ];
    let mut ended = 0;
    for step in steps {
        for nth in 1..=4 {
            let run = Run::new("projects-killed");
            run.drives.put(APP, 11);
            run.drives.put(SITE, 12);
            run.open(APP);
            let old = run.bytes().unwrap();
            run.disk.kill(step, run.disk.count(step) + nth);
            run.open(SITE);
            if !run.disk.killed() {
                continue;
            }
            ended += 1;
            run.disk.revive();
            let left = run.bytes().unwrap();
            let new = Index::read(&left).unwrap();
            let whole = left == old || paths(&new) == [APP, SITE];
            assert!(whole, "{step:?} {nth}");
            let next = run.another();
            next.open(SITE);
            assert_eq!(paths(&next.saved()), [APP, SITE], "{step:?} {nth}");
        }
    }
    assert!(ended >= 5, "each step was interrupted: {ended}");
}

/// The file has the moment of the last opening, so each one writes it, but for one that is not
/// later than the last.
#[test]
fn an_opening_no_later_than_the_last_one_writes_nothing() {
    let run = Run::new("projects-same");
    run.drives.put(APP, 11);
    run.open(APP);
    let written = run.disk.count(DiskStep::Replace);
    run.now.set(NOW);
    run.open(APP);
    assert_eq!(run.disk.count(DiskStep::Replace), written);
    run.open(APP);
    assert_eq!(run.disk.count(DiskStep::Replace), written + 1);
}

/// Without a data folder the list lasts for the run. With one that nothing writes there is none.
#[test]
fn without_a_data_folder_or_a_writer_no_file_is_touched() {
    let run = Run::on(
        MemoryDisk::new(),
        Drives::default(),
        Projects::new(None, None),
    );
    run.drives.put(APP, 11);
    run.drives.put(SITE, 12);
    run.open(APP);
    run.open(SITE);
    assert_eq!(run.listed().unwrap(), [APP, SITE]);
    assert_eq!(run.problems(), []);

    let (disk, _) = memory_profile("projects-unwritten");
    let folder = r"C:\Temp\geppio-test-projects-unwritten";
    let temp = std::path::Path::new(r"C:\Temp");
    let app_data = Some(crate::testkit::MEMORY_APP_DATA);
    let place = geppio_fs::profile::locate::test(&disk, folder, temp, app_data).unwrap();
    let profile = Profile::new(disk.clone(), place).unwrap();
    let run = Run::on(disk, Drives::default(), Projects::new(Some(profile), None));
    run.drives.put(APP, 11);
    run.open(APP);
    assert_eq!((run.listed(), run.bytes()), (None, None));
    assert_eq!(run.problems(), []);
}
