//! One start after another over the same folder: a plugin that was uninstalled, or that is new,
//! has nothing of what one with its id left, one that only cannot run keeps what it has, and what
//! the host before left to be written is read as written.

use geppio_fs::ProfileFile;
use geppio_plugin_host::HostError;
use geppio_plugin_host::broker::{DataChoice, Saved};

use super::stored::{both, granted, on_disk, opened};
use super::*;

/// The grants and the advanced modes on the disk, counted.
fn left(folder: &Folder) -> (usize, usize) {
    let store = on_disk(folder);
    (store.grants().count(), store.advanced_modes().count())
}

/// Runs a host over `folder` with `installed`, of which those of `known` are not new, then
/// `during`, to its end; what it told of what its load left out, and what was [`left`] on the disk
/// as it told so.
fn ran(
    folder: &Folder,
    installed: Vec<Installed>,
    known: &[Installed],
    during: Vec<Message>,
) -> (Option<Saved>, (usize, usize)) {
    let plugins = Plugins::default();
    let start = Start {
        known: known.iter().map(|p| p.installation.clone()).collect(),
        ..folder.with(installed)
    };
    started(&plugins, start, |_| {});
    let told = until(&plugins, |report| report.started.is_some()).started;
    let then = left(folder);
    for message in during {
        let answer = asked(&plugins, message);
        let there = Answer::Saved(Saved::Written);
        let already = Answer::Saved(Saved::Unchanged);
        assert!(answer == there || answer == already, "{answer:?}");
    }
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    (told, then)
}

/// What the load left out was gone from the disk as the start told so: written by then, or found
/// written, when what the first install queued was there before the start looked.
fn is_gone((told, then): &(Option<Saved>, (usize, usize))) -> bool {
    matches!(told, Some(Saved::Written | Saved::Unchanged)) && *then == (0, 0)
}

/// The store was uninstalled, and the process ended before the file knew.
#[test]
fn what_an_interrupted_uninstall_left_is_not_there_when_the_plugin_comes_back() {
    let folder = Folder::new("interrupted");
    granted(&folder);
    assert_eq!(left(&folder), (1, 1));
    // The second start, where the person installs it again with the id it had; then a third.
    let [reader, store] = both().try_into().unwrap();
    let again = vec![Message::Install(Box::new(store))];
    let told = ran(&folder, vec![reader.clone()], &[reader], again);
    assert!(is_gone(&told), "{told:?}");
    ran(&folder, both(), &both(), Vec::new());
    assert_eq!(left(&folder), (0, 0));
}

/// No host ran, so the application starts one with the plugin it has just installed.
#[test]
fn a_new_plugin_of_a_start_has_nothing_of_one_with_its_id() {
    let folder = Folder::new("new");
    granted(&folder);
    let [reader, _] = both().try_into().unwrap();
    let told = ran(&folder, both(), &[reader], Vec::new());
    assert!(is_gone(&told), "{told:?}: it is known from here on");
    let told = ran(&folder, both(), &both(), Vec::new());
    assert_eq!(told, (Some(Saved::Unchanged), (0, 0)));
    assert_eq!(left(&folder), (0, 0));
}

/// The store's files cannot be read now, and nobody uninstalled it: until the person installs it
/// again, which is another one.
#[test]
fn a_plugin_that_cannot_run_keeps_what_it_was_granted() {
    let folder = Folder::new("absent");
    granted(&folder);
    let [reader, store] = both().try_into().unwrap();
    let plugins = Plugins::default();
    let start = Start {
        known: both().into_iter().map(|p| p.installation).collect(),
        ..folder.with(vec![reader.clone()])
    };
    started(&plugins, start, |_| {});
    let absent = asked(&plugins, Message::Show(id(2)));
    assert!(matches!(absent, Answer::Refused(_)), "it does not run");
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    assert_eq!(left(&folder), (1, 1));
    let again = vec![Message::Install(Box::new(store))];
    ran(&folder, vec![reader], &both(), again);
    assert_eq!(left(&folder), (0, 0));
}

/// The grants file cannot be read in the run where the person uninstalls the store and installs it
/// again, and it can in the next one: what it says of the store is from before.
#[test]
fn what_was_taken_away_while_the_file_was_not_read_never_counts_again() {
    let folder = Folder::new("blind");
    granted(&folder);
    let kept = folder.disk.file(&folder.grants_file()).unwrap();
    let break_it = b"{\"kind\":";
    folder
        .disk
        .write_file(&folder.grants_file(), break_it)
        .unwrap();
    let [reader, store] = both().try_into().unwrap();
    let plugins = Plugins::default();
    started(&plugins, folder.with(both()), |_| {});
    let without = Message::Uninstall(id(2), DataChoice::Keep);
    let gone = asked(&plugins, without);
    let unread = Answer::Saved(Saved::NotSaved(HostError::NotLoaded));
    assert_eq!(gone, unread);
    let back = asked(&plugins, Message::Install(Box::new(store.clone())));
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    folder
        .disk
        .write_file(&folder.grants_file(), &kept)
        .unwrap();
    assert_eq!(left(&folder), (1, 1));
    // The next start is given what the answers of this one left known.
    let mut known = vec![reader];
    if matches!(back, Answer::Saved(Saved::Written | Saved::Unchanged)) {
        known.push(store);
    }
    let told = ran(&folder, both(), &known, Vec::new());
    assert!(is_gone(&told), "{told:?}");
    assert_eq!(left(&folder), (0, 0));
}

/// The disk is late with what the load left out: the start does not say that it is gone.
#[test]
fn a_start_over_a_late_disk_does_not_say_that_what_it_left_out_is_gone() {
    let folder = Folder::new("late");
    granted(&folder);
    let [reader, _] = both().try_into().unwrap();
    let start = Start {
        known: vec![reader.installation],
        ..folder.with(both())
    };
    let plugins = Plugins::default();
    let (release, held) = channel::<()>();
    let writer = folder.writer.clone();
    // Held once the start has waited for what came before it, and before it opens the file.
    started(&plugins, start, move |_| {
        writer.submit(ProfileFile::Preferences, move |_| {
            let _ = held.recv();
            Ok(())
        });
    });
    let told = until(&plugins, |report| report.started.is_some()).started;
    assert!(matches!(told, Some(Saved::NotSaved(_))), "{told:?}");
    assert_eq!(left(&folder), (1, 1), "the writer is still held");
    release.send(()).unwrap();
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    assert_eq!(left(&folder), (0, 0), "it went as the host ended");
}

/// The disk is late with what the host before took away: no plugin runs over what it held until
/// then, and nothing of it is read.
#[test]
fn no_plugin_starts_while_what_the_host_before_left_is_not_written() {
    let folder = Folder::new("before");
    granted(&folder);
    let mut before = opened(&folder);
    let (release, held) = channel::<()>();
    folder.writer.submit(ProfileFile::Preferences, move |_| {
        let _ = held.recv();
        Ok(())
    });
    let mut control = before.host().control();
    assert_eq!(control.leave(), Saved::Unchanged);
    let off = control.set_advanced(id(2), false);
    assert_eq!(off, Ok(Saved::Queued));
    drop(before);
    let plugins = Plugins::default();
    started(&plugins, folder.with(both()), |_| {
        unreachable!("a runtime was made")
    });
    let late = until(&plugins, |report| report.over.is_some());
    assert_eq!(late.over, Some(Over::WritesLate));
    assert_eq!(late.started, None);
    assert_eq!(left(&folder), (1, 1), "the writer is still held");
    // The application may start it again, and the next one waits for the writer too.
    release.send(()).unwrap();
    assert_eq!(
        ran(&folder, both(), &both(), Vec::new()),
        (Some(Saved::Unchanged), (1, 0))
    );
    assert_eq!(left(&folder), (1, 0));
}
