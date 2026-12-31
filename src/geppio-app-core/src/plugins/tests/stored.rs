//! What a start reads and what the next save writes: the grants of every plugin that was
//! installed, or nothing over a file that cannot be read.

use std::collections::BTreeMap;

use geppio_fs::disk::memory::Step;
use geppio_plugin_api::{EndpointKey, EndpointKind, EndpointVersion, Name};
use geppio_plugin_host::broker::{Give, Saved};
use geppio_plugin_host::grants_file::FileProblem;
use geppio_plugin_host::{
    FileState, GrantStore, GrantsFile, HostError, Lifetime, OwnFile, StoreError,
};

use super::super::cycle::Cycle;
use super::super::testing::ByHand;
use super::cycle;
use super::*;

/// The reader and the store it consumes.
pub(super) fn both() -> Vec<Installed> {
    vec![plugin(READER, 1, false), plugin(STORE, 2, false)]
}

/// A host over `folder` with both, driven by the test.
pub(super) fn opened(folder: &Folder) -> Cycle<MemoryRuntime, MemoryDisk> {
    cycle::opened(folder.with(both()))
}

/// The person lets the reader use the store, and turns the store's advanced mode on.
pub(super) fn granted(folder: &Folder) {
    let mut cycle = opened(folder);
    let edge = Give::Edge {
        provider: id(2),
        key: EndpointKey {
            kind: EndpointKind::Service,
            name: Name::parse_endpoint("store.get").unwrap(),
            version: EndpointVersion::new(1).unwrap(),
        },
        lifetime: Lifetime::UntilRevoked,
    };
    let mut control = cycle.host().control();
    assert_eq!(control.give(id(1), edge), Ok(Saved::Queued));
    assert_eq!(control.set_advanced(id(2), true), Ok(Saved::Queued));
    drop(cycle);
    folder.settle();
}

/// The grants on the disk, for both plugins.
pub(super) fn on_disk(folder: &Folder) -> GrantStore {
    let all: Vec<_> = both().into_iter().map(|p| p.installation).collect();
    let file = GrantsFile::new(folder.profile.clone(), None);
    file.load(&all, &Policy::open(), now().wall).unwrap()
}

#[test]
fn grants_are_loaded_only_with_the_installed_list() {
    let folder = Folder::new("all");
    granted(&folder);
    // A new start, and a save of something else: what the load left out would now be gone.
    let mut cycle = opened(&folder);
    let saved = cycle.host().control().set_advanced(id(1), true);
    assert_eq!(saved, Ok(Saved::Queued));
    drop(cycle);
    folder.settle();
    let store = on_disk(&folder);
    assert_eq!(store.grants().count(), 1, "the edge is still there");
    for plugin in both() {
        assert!(store.advanced(&plugin.installation));
    }
}

/// What the application lets nobody have now is out of the file with the start, and does not wait
/// there for a start that allows it.
#[test]
fn what_the_policy_forbids_is_gone_with_the_start() {
    let folder = Folder::new("closed");
    granted(&folder);
    let plugins = Plugins::default();
    let start = Start {
        policy: Policy::closed(),
        ..folder.with(both())
    };
    started(&plugins, start, |_| {});
    let told = until(&plugins, |report| report.started.is_some()).started;
    // Unchanged: what the first install queued was there before the start looked.
    let gone = matches!(told, Some(Saved::Written | Saved::Unchanged));
    assert!(gone, "{told:?}");
    let store = on_disk(&folder);
    let kept = (store.grants().count(), store.advanced_modes().count());
    assert_eq!(kept, (0, 0), "as the start told so");
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
}

#[test]
fn an_unreadable_grants_file_is_kept_and_reported() {
    let folder = Folder::new("unreadable");
    let broken = b"{\"kind\":";
    folder.disk.add_file(&folder.grants_file(), broken).unwrap();
    let plugins = Plugins::default();
    started(&plugins, folder.with(both()), |_| {});
    let report = until(&plugins, |report| !report.grant_problems.is_empty());
    let problem = &report.grant_problems[0];
    assert!(matches!(problem.problem, FileProblem::Unreadable(_)));
    assert_eq!((report.grant_problems.len(), problem.times), (1, 1));
    let unread = BTreeMap::from([(OwnFile::Grants, FileState::Unread)]);
    assert_eq!(report.files, unread);
    // The plugins run all the same, without a grant, and the file stays as it was.
    let shown = asked(&plugins, Message::Show(id(1)));
    assert!(matches!(shown, Answer::Shown(_)));
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    let kept = folder.disk.file(&folder.grants_file()).unwrap();
    assert_eq!(kept, broken);
    let file = GrantsFile::new(folder.profile.clone(), None);
    let read = file.load(&[], &Policy::open(), now().wall);
    assert!(matches!(read, Err(HostError::Format(_))), "{read:?}");
}

/// What the person took away and the disk refused twice is told, and taken back once the disk has
/// it. Until then the next start would read it again.
#[test]
fn a_permission_taken_away_stands_unsaved_until_the_disk_has_it() {
    let folder = Folder::new("taken-away");
    granted(&folder);
    let (plugins, clock) = (Plugins::default(), ManualClock::new(now()));
    let runtime = MemoryRuntime::with_clock(clock.clone());
    let host = ByHand::start(&plugins, folder.with(both()), runtime, clock.boxed());
    let mut host = host.unwrap();
    host.settle();
    folder.settle();
    assert!(plugins.take().files.is_empty(), "all is well");
    folder.disk.revive();
    for nth in 1..=2 {
        folder.disk.fail(Step::Write, nth);
    }
    let advanced = |folder: &Folder| on_disk(folder).advanced(&both()[1].installation);
    let saved = host.host().control().set_advanced(id(2), false);
    assert!(matches!(saved, Ok(Saved::NotSaved(_))), "{saved:?}");
    let mut stood = Vec::new();
    for _ in 0..8 {
        host.settle();
        folder.settle();
        host.settle();
        let moved = plugins.take().files.remove(&OwnFile::Grants);
        stood.extend(moved.map(|state| (state, advanced(&folder))));
        clock.pass(1_000, 0);
    }
    let expected = [(FileState::Unsaved, true), (FileState::Well, false)];
    assert_eq!(stood, expected);
}

/// The data of a plugin that this build cannot read: its problem once, and how it stands.
#[test]
fn unreadable_data_stands_unread_and_is_kept() {
    let folder = Folder::new("unread-data");
    let reader = plugin(READER, 1, true);
    let name = geppio_plugin_host::data_file::file_name(&reader.installation).unwrap();
    let data = format!(r"{}\plugin-data", folder.path);
    let file = format!(r"{data}\{}", name.as_str());
    folder.disk.add_folders(&data).unwrap();
    folder.disk.add_file(&file, b"{\"kind\":").unwrap();
    let plugins = Plugins::default();
    started(&plugins, folder.with(vec![reader]), |_| {});
    let report = until(&plugins, |report| !report.files.is_empty());
    let unread = BTreeMap::from([(OwnFile::Data(id(1)), FileState::Unread)]);
    assert_eq!(report.files, unread);
    let [problem] = &report.data_problems[..] else {
        panic!("one problem: {report:?}");
    };
    assert!(matches!(problem.error, StoreError::Unreadable(_)));
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    assert_eq!(folder.disk.file(&file).unwrap(), b"{\"kind\":");
}
