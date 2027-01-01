//! A trust that ends: what the file is told, what outlives it, and a drive that was copied.

use geppio_core::workspace::WorkspaceRecord;

use super::*;

const MOVED: &str = r"C:\other\app";
const THIRD: &str = r"C:\work\third";

/// The folder [`APP`] is in the list, trusted, and another one is in no list.
fn trusted(tag: &str) -> Run {
    let run = Run::new(tag);
    run.drives.put(APP, 11);
    run.drives.put(THIRD, 13);
    run.open(APP);
    run.trust_all();
    run
}

/// Whether the project is trusted in the file, and in this run.
fn trust(run: &Run) -> (bool, bool) {
    let list = run.projects.readable().unwrap();
    (trusts(&run.saved(), 0), trusts(&list, 0))
}

/// What the run answers about the folder at `path` as it is now.
fn answer(run: &Run, path: &str) -> Option<Trust> {
    let now = Inspected::inspect(path, &mut run.drives.clone()).unwrap();
    run.projects.trust(&now)
}

/// Whatever is written or read after it, the trust does not come back in this run.
#[test]
fn a_restriction_that_was_not_saved_outlives_a_new_reading() {
    let run = trusted("projects-restricted");
    run.drives.rename(APP, MOVED);
    run.fail_writes(READINGS);
    run.open(MOVED);
    assert_eq!(trust(&run), (true, false));
    // The folder is back where the file trusts it, another folder is opened, and no write
    // succeeds.
    run.drives.rename(MOVED, APP);
    for path in [THIRD, APP] {
        run.fail_writes(READINGS);
        run.open(path);
        assert_eq!(trust(&run), (true, false), "{path}");
        assert_eq!(answer(&run, APP), Some(Trust::Restricted));
    }
    let saved = run.bytes().unwrap();
    run.rewrite(b"damaged");
    run.open(THIRD);
    assert_eq!((run.listed(), answer(&run, APP)), (None, None));
    // The file goes, is written without the project, and comes back as it was.
    run.disk.remove_entry(&run.file).unwrap();
    run.open(THIRD);
    assert_eq!(paths(&run.saved()), [APP, THIRD], "what waited");
    run.disk.remove_entry(&run.file).unwrap();
    run.open(THIRD);
    assert_eq!(paths(&run.saved()), [THIRD]);
    for _ in 0..2 {
        run.rewrite(&saved);
        assert!(trusts(&run.saved(), 0));
        run.open(THIRD);
        assert_eq!(trust(&run), (false, false));
    }
}

/// The write that ends the trust is not confirmed, or finds another file, which cannot be read.
/// Then the file is as it was, and the folder where it was.
#[test]
fn a_trust_that_ended_in_a_write_that_failed_does_not_come_back() {
    for damaged in [false, true] {
        let run = trusted("projects-unconfirmed");
        let saved = run.bytes().unwrap();
        run.drives.rename(APP, MOVED);
        if damaged {
            run.disk.rewrite_after_read(run.reading(1), b"damaged");
            run.open(MOVED);
            assert_eq!(run.listed(), None);
        } else {
            // The reading that follows the replacement of the file.
            run.disk.fail(DiskStep::Read, run.reading(1) + 1);
            run.open(MOVED);
            assert_eq!(paths(&run.saved()), [MOVED]);
        }
        run.rewrite(&saved);
        run.drives.rename(MOVED, APP);
        run.open(APP);
        assert_eq!(trust(&run), (false, false), "{damaged}");
    }
}

/// What waited ends a trust, and then the old path of another project is looked at. The list
/// cannot be read after that, and in the end everything is where it was.
#[test]
fn a_trust_that_ended_before_a_look_does_not_come_back() {
    let (kept, renamed) = (r"C:\other\kept", r"C:\other\renamed");
    let run = trusted("projects-ended-first");
    run.drives.put(kept, 14);
    run.open(kept);
    run.trust_all();
    let saved = run.bytes().unwrap();
    let above = run.drives.at(r"C:\work").unwrap().identity.index;
    run.drives.put(r"C:\work", 99);
    run.rewrite(b"damaged");
    run.open(APP);
    run.rewrite(&saved);
    run.drives.rename(kept, renamed);
    let registering = run.opens(renamed, true);
    let (disk, file) = (run.disk.clone(), run.file.clone());
    let status = move |_: &str| {
        disk.write_file(&file, b"damaged").unwrap();
        Ok(None)
    };
    registering.run(&mut run.drives.clone(), status, BOUND);
    assert_eq!(run.listed(), None);
    run.rewrite(&saved);
    run.drives.put(r"C:\work", above);
    run.open(APP);
    assert_eq!(trust(&run), (false, false));
    assert!(trusts(&run.saved(), 1), "the other one is as it was");
}

/// Whoever asks before the list is read again hears it too.
#[test]
fn a_trust_that_ended_is_no_answer_from_then_on() {
    let run = trusted("projects-ended-now");
    run.open(APP);
    assert_eq!(answer(&run, APP), Some(Trust::Trusted));
    let project = run.saved().projects()[0].id().clone();
    lock(&run.projects.list).copied(project);
    assert_eq!(answer(&run, APP), Some(Trust::Restricted));
}

#[test]
fn the_person_is_told_when_a_restriction_is_not_saved() {
    let run = trusted("projects-told");
    run.drives.rename(APP, MOVED);
    run.fail_writes(READINGS);
    run.open(MOVED);
    assert_eq!(run.problems(), [Problem::RestrictionNotSaved]);
    run.fail_writes(READINGS);
    run.open(MOVED);
    assert_eq!(run.problems(), [], "told once");
    run.open(MOVED);
    assert_eq!(trust(&run), (false, false));
    // Solved, it is told again should it happen again.
    run.trust_all();
    run.fail_writes(READINGS);
    run.open(THIRD);
    assert_eq!(run.problems(), [Problem::RestrictionNotSaved]);
    // One that is saved at once is no news.
    let run = trusted("projects-untold");
    run.drives.rename(APP, MOVED);
    run.open(MOVED);
    assert_eq!((trust(&run), run.problems()), ((false, false), vec![]));
}

/// The entry keeps its path and its moment.
#[test]
fn with_remember_off_a_trust_that_ended_is_still_written() {
    let run = trusted("projects-off-ended");
    let before = String::from_utf8(run.bytes().unwrap()).unwrap();
    run.drives.rename(APP, MOVED);
    // Also when the first write of it fails.
    run.fail_writes(READINGS);
    run.open_unremembered(MOVED);
    assert_eq!(trust(&run), (true, false));
    assert_eq!(run.problems(), [Problem::RestrictionNotSaved]);
    run.open_unremembered(MOVED);
    let after = String::from_utf8(run.bytes().unwrap()).unwrap();
    assert_eq!(trusting(&after), before);
    assert_eq!(trust(&run), (false, false));
    assert_eq!(run.listed().unwrap(), [MOVED]);
}

/// The folder is inside others when an opening that waited is made again: the end of its trust
/// goes to the file, also when the opening itself does not.
#[test]
fn a_trust_that_an_opening_ended_as_it_waited_is_written() {
    for remember in [true, false] {
        let run = trusted("projects-waited-ended");
        let saved = run.bytes().unwrap();
        // Another folder takes the place of the one above, and the list cannot be read.
        run.drives.put(r"C:\work", 99);
        run.rewrite(b"damaged");
        run.register(&run.opens(APP, remember));
        run.rewrite(&saved);
        run.open(THIRD);
        assert_eq!(trust(&run), (false, false), "{remember}");
        assert_eq!(paths(&run.saved()), [APP, THIRD]);
    }
}

/// What `status` says of the path that a trusted project had and of the folders above it, when
/// the folder is found at another path in the same folders: whether the trust stays, and what
/// was asked.
fn looked<S>(tag: &str, status: S) -> (bool, Vec<String>)
where
    S: Fn(&str) -> Result<Option<Stat>, ExplorerError> + Clone + Send + 'static,
{
    let run = trusted(tag);
    run.drives.rename(APP, SITE);
    let saved = run.bytes();
    let registering = run.opens(SITE, true);
    let (disk, file) = (run.disk.clone(), run.file.clone());
    let (asked, asks) = mpsc::channel();
    let status = move |path: &str| {
        // The look comes before anything is saved.
        asked.send((path.to_owned(), disk.file(&file))).unwrap();
        status(path)
    };
    registering.run(&mut run.drives.clone(), status, BOUND);
    let (asked, files): (Vec<_>, Vec<_>) = asks.try_iter().unzip();
    assert!(files.iter().all(|file| *file == saved));
    assert_eq!(paths(&run.saved()), [SITE]);
    let (saved, own) = trust(&run);
    assert_eq!(saved, own);
    assert_eq!(run.problems(), []);
    (saved, asked)
}

fn of_index(index: u64) -> Option<Stat> {
    let drives = Drives::default();
    drives.put(APP, index);
    drives.at(APP)
}

/// Every path that a look goes through, from the drive down.
const WAY: [&str; 3] = [r"C:\", r"C:\work", APP];

fn at_the_end(index: Option<u64>) -> impl Fn(&str) -> Result<Option<Stat>, ExplorerError> + Clone {
    move |path: &str| match (path, index) {
        (APP, None) => Ok(None),
        (APP, Some(index)) => Ok(of_index(index)),
        _ => Ok(of_index(1)),
    }
}

#[test]
fn a_copy_of_a_trusted_project_is_not_trusted_after_it_is_registered() {
    let way = WAY.map(str::to_owned).to_vec();
    for (tag, there, stays) in [
        ("projects-copy", Some(11), false),
        ("projects-renamed", Some(12), true),
        ("projects-gone", None, true),
    ] {
        assert_eq!(
            looked(tag, at_the_end(there)),
            (stays, way.clone()),
            "{tag}"
        );
    }
}

/// What a link leads to can be the folder, or on another machine: it is not asked, and the trust
/// ends.
#[test]
fn a_link_on_the_way_ends_the_trust_and_is_not_followed() {
    for (at, link) in WAY.into_iter().enumerate() {
        let status = move |path: &str| {
            assert!(path.len() <= link.len(), "{path} is behind the link");
            Ok(of_index(if path == link { LINK } else { 1 }))
        };
        let way: Vec<String> = WAY[..=at].iter().map(|path| (*path).to_owned()).collect();
        assert_eq!(looked("projects-linked", status), (false, way), "{link}");
    }
}

/// The folder above is gone: nothing below it is asked.
#[test]
fn nothing_is_asked_below_a_folder_that_is_gone() {
    let status = |path: &str| Ok(of_index(1).filter(|_| path == r"C:\"));
    let way: Vec<String> = WAY[..2].iter().map(|path| (*path).to_owned()).collect();
    assert_eq!(looked("projects-above", status), (true, way));
}

/// The drive of the old path is there and fails.
#[test]
fn a_drive_that_fails_ends_the_trust() {
    for (at, fails) in WAY.into_iter().enumerate() {
        let status = move |path: &str| match path == fails {
            true => Err(ExplorerError::Unavailable),
            false => Ok(of_index(1)),
        };
        let (stays, asked) = looked("projects-fails", status);
        assert_eq!((stays, asked.len()), (false, at + 1), "{fails}");
    }
}

/// The drive of the old path is there and never answers. While it is asked, no other old path is:
/// that folder is not registered, its entry stays as it is, and whoever asks about the folder
/// that is open hears that nothing is decided. The next opening looks.
#[test]
fn while_a_drive_gives_no_answer_no_other_old_path_is_looked_at() {
    let run = trusted("projects-silent");
    run.open(THIRD);
    run.trust_all();
    let (hold, held) = mpsc::channel::<()>();
    let held = Arc::new(Mutex::new(held));
    let (asked, asks) = mpsc::channel();
    let silent = move |path: &str| {
        asked.send(path.to_owned()).unwrap();
        let _ = held.lock().unwrap().recv();
        Ok(None)
    };
    run.drives.rename(APP, SITE);
    let registering = run.opens(SITE, true);
    registering.run(&mut run.drives.clone(), silent, Duration::from_millis(20));
    assert_eq!(asks.recv().unwrap(), r"C:\");
    assert_eq!(paths(&run.saved()), [SITE, THIRD]);
    assert_eq!(trust(&run), (false, false));

    let web = r"C:\work\web";
    run.drives.rename(THIRD, web);
    let saved = run.bytes();
    assert!(!run.register(&run.opens(web, true)), "not to the end");
    assert_eq!(run.bytes(), saved);
    assert_eq!(run.listed().unwrap(), [SITE, THIRD]);
    assert!(trusts(&run.saved(), 1));
    assert_eq!(answer(&run, web), None);

    // The drive answers at last.
    drop(hold);
    let ended = (0..3000).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        !run.projects.looking.load(Ordering::Acquire)
    });
    assert!(ended, "the look ends with the answer");
    run.open(web);
    assert_eq!(paths(&run.saved()), [SITE, web]);
    assert_eq!(answer(&run, web), Some(Trust::Trusted));
}

/// The answer counts for the path that was asked alone: another program changes the list
/// meanwhile, and the project is at a third path there.
#[test]
fn a_look_counts_for_the_path_it_was_at() {
    let (kept, old) = (r"C:\work\kept", r"C:\work\old");
    for more in [false, true] {
        let run = trusted("projects-third");
        run.open(APP);
        let text = String::from_utf8(run.bytes().unwrap()).unwrap();
        let at = |path: &str| {
            let [app, path] = [APP, path].map(|path| path.replace('\\', r"\\"));
            text.replace(&app, &path).into_bytes()
        };
        let (at_kept, at_old) = (at(kept), at(old));
        run.drives.rename(APP, SITE);
        let (disk, file, left) = (run.disk.clone(), run.file.clone(), at_old.clone());
        let (asked, asks) = mpsc::channel();
        let status = move |path: &str| {
            if path == APP || path == kept {
                asked.send(path.to_owned()).unwrap();
            }
            if path == APP {
                disk.write_file(&file, &at_kept).unwrap();
                Ok(None)
            } else if path == kept && more {
                disk.write_file(&file, &at_old).unwrap();
                Ok(None)
            } else {
                // The second path has the same folder: its drive was copied.
                Ok(of_index(if path == kept { 11 } else { 1 }))
            }
        };
        let registering = run.opens(SITE, true);
        let read = registering.run(&mut run.drives.clone(), status, BOUND);
        assert_eq!(read, !more);
        assert_eq!(asks.try_iter().collect::<Vec<_>>(), [APP, kept], "{more}");
        if more {
            // Yet another path: no more is asked, and nothing is registered.
            assert_eq!(run.bytes().unwrap(), left);
            assert_eq!(run.listed().unwrap(), [APP]);
            assert_eq!(answer(&run, SITE), None);
            run.open(SITE);
            assert_eq!(answer(&run, SITE), Some(Trust::Trusted));
        } else {
            assert_eq!(trust(&run), (false, false));
        }
        assert_eq!(paths(&run.saved()), [SITE]);
    }
}

/// The same folder is at the path that the project had, and then the file cannot be read, or has
/// the project at another path, where nothing is: the copy that was found is not forgotten.
#[test]
fn a_copy_that_was_found_ends_the_trust_whatever_is_read_next() {
    let kept = r"C:\work\kept";
    for damaged in [false, true] {
        let run = trusted("projects-found");
        let text = String::from_utf8(run.bytes().unwrap()).unwrap();
        let [app, other] = [APP, kept].map(|path| path.replace('\\', r"\\"));
        let next = if damaged {
            b"damaged".to_vec()
        } else {
            text.replace(&app, &other).into_bytes()
        };
        run.drives.rename(APP, SITE);
        let (disk, file) = (run.disk.clone(), run.file.clone());
        let status = move |path: &str| {
            if path == APP {
                disk.write_file(&file, &next).unwrap();
            }
            Ok(of_index(if path == APP { 11 } else { 1 }).filter(|_| path != kept))
        };
        let registering = run.opens(SITE, true);
        let read = registering.run(&mut run.drives.clone(), status, BOUND);
        assert!(read, "a file that nobody can read was read too");
        if damaged {
            assert_eq!(run.listed(), None);
            // The file is back, and the drive with the original is away.
            run.rewrite(text.as_bytes());
            run.open(SITE);
        }
        assert_eq!(paths(&run.saved()), [SITE]);
        assert_eq!(trust(&run), (false, false), "{damaged}");
    }
}

/// The reading that follows a look is one more: a file that could not be read before it takes
/// nothing away from the look.
#[test]
fn a_look_gets_the_reading_that_follows_it() {
    let run = trusted("projects-fourth");
    run.drives.rename(APP, SITE);
    for nth in 1..READINGS {
        run.disk.fail(DiskStep::Read, run.reading(nth));
    }
    run.open(SITE);
    assert_eq!(paths(&run.saved()), [SITE]);
    assert_eq!(trust(&run), (true, true));
}

/// The same stick under another letter: the system says of the old one that nothing is there.
#[cfg(windows)]
#[test]
fn a_letter_that_is_no_more_ends_no_trust() {
    let free = (b'A'..=b'Z').map(char::from).find(|letter| {
        let drive = format!(r"{letter}:\");
        host_fs::status(&drive) == Ok(None)
    });
    let free = free.expect("a letter without a drive");
    let look = move |path: &str| host_fs::status(&path.replace(r"C:\", &format!(r"{free}:\")));
    let way = vec![WAY[0].to_owned()];
    assert_eq!(looked("projects-letter", look), (true, way));
}

/// With "Remember project and saved tabs" off, only the end of the trust goes to the file.
#[test]
fn a_copy_that_is_not_remembered_ends_the_trust_all_the_same() {
    for (found, stays) in [(11, false), (12, true)] {
        let run = trusted("projects-copy-off");
        let before = String::from_utf8(run.bytes().unwrap()).unwrap();
        run.drives.rename(APP, SITE);
        let registering = run.opens(SITE, false);
        registering.run(&mut run.drives.clone(), at_the_end(Some(found)), BOUND);
        assert_eq!(trust(&run), (stays, stays), "{found}");
        assert_eq!(run.listed().unwrap(), [SITE]);
        let after = String::from_utf8(run.bytes().unwrap()).unwrap();
        assert_eq!(trusting(&after), before);
    }
}

/// The same when the preference is turned off, or what is remembered is forgotten, while the old
/// path is asked.
#[test]
fn a_preference_turned_off_during_a_look_keeps_the_path_out_of_the_file() {
    for (found, stays) in [(11, false), (12, true)] {
        let run = trusted("projects-off-meanwhile");
        let before = String::from_utf8(run.bytes().unwrap()).unwrap();
        run.drives.rename(APP, SITE);
        let registering = run.opens(SITE, true);
        let profile = run.projects.profile.as_ref().unwrap();
        let session = profile.file_path(ProfileFile::WorkspaceSession).unwrap();
        let (disk, there) = (run.disk.clone(), at_the_end(Some(found)));
        let status = move |path: &str| {
            if path == APP {
                let off = WorkspaceRecord::empty(false).serialize();
                disk.add_file(session.as_str(), off.as_bytes()).unwrap();
            }
            there(path)
        };
        registering.run(&mut run.drives.clone(), status, BOUND);
        assert_eq!(trust(&run), (stays, stays), "{found}");
        assert_eq!(run.listed().unwrap(), [SITE], "for this run");
        let after = String::from_utf8(run.bytes().unwrap()).unwrap();
        assert_eq!(trusting(&after), before);
    }
}

/// An opening that waited moves no trusted project: nobody looked at the path that the file has
/// for it by then.
#[test]
fn what_waited_leaves_a_trusted_project_where_the_file_has_it() {
    let run = trusted("projects-waited");
    run.drives.rename(APP, SITE);
    run.fail_writes(READINGS);
    run.open(SITE);
    assert_eq!(trust(&run), (true, true));
    assert_eq!(run.listed().unwrap(), [SITE]);
    run.open(THIRD);
    assert_eq!(paths(&run.saved()), [APP, THIRD]);
    assert_eq!(trust(&run), (true, true));
    assert_eq!(answer(&run, SITE), None, "it has to be looked at again");
    run.open(SITE);
    assert_eq!(paths(&run.saved()), [SITE, THIRD]);
    assert_eq!(answer(&run, SITE), Some(Trust::Trusted));
}

/// The answer is about the folder as it is now, and only a list that was read gives one.
#[test]
fn trust_is_not_decided_without_a_list_or_an_entry() {
    let run = trusted("projects-answers");
    let next = run.another();
    assert_eq!(answer(&next, APP), None, "nothing was read");
    next.open(APP);
    assert_eq!(answer(&next, APP), Some(Trust::Trusted));
    assert_eq!(answer(&next, r"C:\work"), None, "not in the list");
    next.open(THIRD);
    assert_eq!(answer(&next, THIRD), Some(Trust::Restricted));
    // Another folder above it, and nobody registered it since.
    next.drives.put(r"C:\work", 99);
    assert_eq!(answer(&next, APP), Some(Trust::Restricted));
}
