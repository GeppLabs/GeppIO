//! The list of projects: which folder is which project and what its entry records. What gives a
//! folder of the list is in `folder.rs`, trust in `trust.rs`, what the person decides in
//! `decided.rs`, what leaves the list in `leaving.rs`, many registrations one after another in
//! `sequences.rs` and the file in `file.rs`.

mod decided;
mod file;
mod folder;
mod leaving;
mod sequences;
mod trust;

use geppio_fs::name::ListedName;
use geppio_fs::path::native as paths;

use super::*;
use crate::explorer::ExplorerError;
use crate::explorer::listing::{Stat, StatKind};
use crate::explorer::store::ExplorerFs;

const NOW: u64 = 1_766_275_200_000;

fn id(n: u64) -> ProjectId {
    ProjectId::parse(&format!("00000000-0000-4000-8000-{n:012}")).unwrap()
}

fn plugin(n: u64) -> PluginInstallation {
    PluginInstallation::new("local", "acme.notes", &format!("{n:032x}")).unwrap()
}

/// A disk in memory that has what is at `path` and the folders above it, with the identities
/// `chain`, and nothing else.
struct Disk<'a> {
    path: &'a str,
    chain: &'a str,
    /// What is at `path`.
    kind: StatKind,
}

impl ExplorerFs for Disk<'_> {
    type Dir = ();
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        let place = paths::ancestors(self.path).position(|(there, _)| there == path);
        let place = place.ok_or(ExplorerError::Unavailable)?;
        let identity = self.chain.split('/').nth(place).and_then(FileId::parse);
        Ok(Stat {
            kind: if place == 0 {
                self.kind
            } else {
                StatKind::Directory
            },
            links: 1,
            identity: identity.expect("an identity for each folder"),
        })
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        Ok(path.to_owned())
    }
    fn open_dir(&mut self, _: &str, _: FileId) -> Result<(), ExplorerError> {
        Err(ExplorerError::Unavailable)
    }
    fn next_entry(&mut self, (): &mut ()) -> Option<Result<ListedName, ExplorerError>> {
        None
    }
}

/// What an inspection of `path` finds where the folders have the identities `chain`.
fn inspected(path: &str, chain: &str) -> Result<Inspected, Unlisted> {
    let kind = StatKind::Directory;
    Inspected::inspect(path, &mut Disk { path, chain, kind })
}

fn seen(path: &str, chain: &str) -> Inspected {
    let seen = inspected(path, chain);
    let seen = seen.unwrap_or_else(|refused| panic!("{path} {chain}: {refused:?}"));
    assert_eq!((seen.folder().path(), seen.folder().chain()), (path, chain));
    seen
}

/// The chain of `path` when its folder's identity is `own`: on that volume the drive has the
/// index 5, the folder below it 6 and so on.
fn chain(path: &str, own: &str) -> String {
    let volume = own.split(':').next().unwrap();
    let above = paths::ancestors(path).count() - 1;
    let mut chain = own.to_owned();
    for level in (0..above).rev() {
        chain.push_str(&format!("/{volume}:{}:1000", level + 5));
    }
    chain
}

/// The folder at `path` whose index is `index`.
fn folder(path: &str, index: u64) -> Inspected {
    seen(path, &chain(path, &format!("7:{index}:{index}000")))
}

/// The person opens `folder` at `now_ms`, with no other project open; its id is `n` should it
/// be new.
fn open_at(index: &mut Index, folder: Inspected, n: u64, now_ms: u64) -> Registration {
    index
        .register(folder, Creator::GeppioCode, &[], id(n), now_ms)
        .unwrap()
}

fn open(index: &mut Index, folder: Inspected, n: u64) -> Registration {
    open_at(index, folder, n, NOW)
}

/// The person opens a folder that enters the list.
fn enter(index: &mut Index, folder: Inspected, n: u64) {
    assert!(open(index, folder, n).added);
}

/// The installation 1 asks for `folder`.
fn ask(index: &mut Index, folder: Inspected, n: u64) -> Result<Registration, IndexError> {
    index.register(folder, Creator::Plugin(plugin(1)), &[], id(n), NOW)
}

/// The path the folder had, when it is found at another.
fn path_before(done: &Registration) -> Option<&str> {
    done.previous.as_ref().map(Folder::path)
}

fn named(name: &str) -> Option<Name> {
    Some(Name::new(name).unwrap())
}

fn chosen(installations: &[u64]) -> Visibility {
    Visibility::Chosen(Chosen::new(installations.iter().copied().map(plugin).collect()).unwrap())
}

/// A folder opened in GeppIO Code, a plugin's project, and a drive the person named, trusts
/// and shared with two installations.
fn sample() -> Index {
    let mut index = Index::default();
    enter(&mut index, folder(r"C:\work\app", 11), 1);
    let asked = ask(&mut index, folder(r"C:\work\agents", 12), 2);
    let drive = open_at(&mut index, folder(r"D:\", 13), 3, NOW + 1);
    assert!(asked.is_ok_and(|asked| asked.added) && drive.added);
    let drive = &mut index.projects[2];
    drive.given_name = named("Photos");
    drive.trust = Trust::Trusted;
    drive.visibility = chosen(&[1, 2]);
    index
}

/// The ids of the list, in its order.
fn ids(index: &Index) -> Vec<ProjectId> {
    index.projects().iter().map(|p| p.id().clone()).collect()
}

#[test]
fn a_project_is_keyed_by_folder_identity() {
    let mut index = Index::default();
    enter(&mut index, folder(r"C:\work\app", 11), 1);
    let elsewhere = seen(r"C:\kept\old", "7:11:11000/7:9:1000/7:5:1000");
    let found = index.find(elsewhere.folder().identity()).map(Project::id);
    assert_eq!(found, Some(&id(1)), "whatever its path");
    let again = open(&mut index, elsewhere, 2);
    assert_eq!((again.id, again.added), (id(1), false));
    // At one path, another volume, another index or another creation time is another project.
    let path = r"C:\kept\old";
    for (n, own) in [(3, "8:11:11000"), (4, "7:12:11000"), (5, "7:11:11001")] {
        let other = seen(path, &chain(path, own));
        assert_eq!(index.find(other.folder().identity()), None, "{own}");
        let entered = open(&mut index, other, n);
        assert_eq!((entered.id, entered.added), (id(n), true), "{own}");
    }
}

#[test]
fn one_folder_is_never_two_projects() {
    let mut index = Index::default();
    let first = open(&mut index, folder(r"C:\work\app", 11), 1);
    assert!(first.added && first.changed);
    let before = index.clone();
    let again = open(&mut index, folder(r"C:\work\app", 11), 2);
    assert_eq!(again.id, id(1), "the id it entered with");
    assert!(!again.added && !again.changed && again.dropped.is_empty());
    let asked = ask(&mut index, folder(r"C:\work\app", 11), 3).unwrap();
    assert!(!asked.added && !asked.changed);
    assert!(index == before, "whoever registers it, nothing changes");
    // A file with one folder twice is refused, whatever the paths; with two folders it is read.
    let file = sample().serialize().unwrap();
    let with = |own: &str| Index::read(file.replacen("7:12:12000", own, 1).as_bytes());
    let twice = Err(IndexError::Invalid(Invalid::DuplicateFolder));
    assert_eq!(with("7:11:11000"), twice);
    assert!(with("7:14:11000").is_ok());
}

/// A listed folder that somebody else registers later, at another place, keeps who brought it
/// in and when.
#[test]
fn a_project_keeps_its_creator_and_when_it_entered() {
    let mut index = Index::default();
    enter(&mut index, folder(r"C:\work\app", 11), 1);
    let moved = seen(r"C:\kept\app", "7:11:11000/7:9:1000/7:5:1000");
    let by = Creator::Plugin(plugin(1));
    let asked = index.register(moved, by, &[], id(2), NOW + 5).unwrap();
    assert_eq!(path_before(&asked), Some(r"C:\work\app"));
    assert_eq!((asked.id, asked.added), (id(1), false));
    let project = &index.projects()[0];
    assert_eq!(project.folder().path(), r"C:\kept\app");
    assert_eq!(project.creator(), &Creator::GeppioCode);
    assert_eq!(project.visibility(), &Visibility::Core);
    assert_eq!(
        (project.created_ms(), project.opened_ms()),
        (NOW, Some(NOW))
    );
    // And the other way round.
    let asked = ask(&mut index, folder(r"C:\work\agents", 12), 3).unwrap();
    let opened = open_at(&mut index, folder(r"C:\work\agents", 12), 4, NOW + 9);
    assert!(asked.added && !opened.added && opened.id == asked.id);
    let project = &index.projects()[1];
    assert_eq!(project.creator(), &Creator::Plugin(plugin(1)));
    assert_eq!(project.visibility(), &Visibility::Creator);
    assert_eq!(project.created_ms(), NOW);
    assert_eq!(project.opened_ms(), Some(NOW + 9));
}

#[test]
fn only_the_person_moves_the_last_opening_and_only_forward() {
    let mut index = Index::default();
    let at = || folder(r"C:\work\app", 11);
    assert!(ask(&mut index, at(), 1).unwrap().added);
    assert_eq!(
        index.projects()[0].opened_ms(),
        None,
        "the person never did"
    );
    for (now, changed, opened) in [
        (NOW, true, NOW),
        (NOW, false, NOW),
        (NOW - 1, false, NOW),
        (NOW + 1, true, NOW + 1),
        (LATEST_MS + 1, true, LATEST_MS),
    ] {
        let done = open_at(&mut index, at(), 2, now);
        assert_eq!((done.changed, done.previous), (changed, None), "{now}");
        assert_eq!(index.projects()[0].opened_ms(), Some(opened), "{now}");
    }
    let by = Creator::Plugin(plugin(2));
    let mut index = sample();
    let asked = index.register(at(), by, &[], id(9), NOW + 9).unwrap();
    assert!(!asked.changed);
    assert_eq!(index.projects()[0].opened_ms(), Some(NOW));
}

#[test]
fn an_id_of_the_list_is_refused_and_a_folder_that_left_gets_another() {
    let mut index = sample();
    let before = index.clone();
    let new = folder(r"C:\new", 51);
    let taken = index.register(new, Creator::GeppioCode, &[], id(2), NOW);
    assert_eq!(taken, Err(IndexError::Invalid(Invalid::DuplicateId)));
    assert!(index == before, "a refusal changes nothing");
    let replaced = open(&mut index, folder(r"C:\work\app", 21), 4);
    assert_eq!(replaced.dropped, [id(1)]);
    let back = open(&mut index, folder(r"C:\work\first", 11), 5);
    assert_eq!((back.id, back.added), (id(5), true));
    for refused in [
        "",
        "00000000-0000-4000-8000-00000000000",
        "00000000-0000-4000-8000-00000000000A",
        "00000000-0000-4000-8000-00000000000g",
        "00000000-0000-3000-8000-000000000001",
        "00000000000040008000000000000001",
        r"C:\work\app",
    ] {
        assert_eq!(ProjectId::parse(refused), Err(Invalid::Id), "{refused:?}");
    }
}

#[test]
fn a_name_the_person_gave_stays_and_any_other_is_the_folders() {
    let mut index = Index::default();
    enter(&mut index, folder(r"C:\work\app", 11), 1);
    assert_eq!(index.projects()[0].name(), "app");
    let renamed = open(&mut index, folder(r"C:\work\web", 11), 2);
    assert_eq!(path_before(&renamed), Some(r"C:\work\app"));
    assert_eq!(index.projects()[0].name(), "web");
    index.projects[0].given_name = named("Mine");
    let renamed = open(&mut index, folder(r"C:\work\app", 11), 3);
    assert_eq!(path_before(&renamed), Some(r"C:\work\web"));
    assert_eq!(index.projects()[0].name(), "Mine");
    // A drive has no name of its own: its letter.
    enter(&mut index, folder(r"D:\", 13), 4);
    assert_eq!(index.projects()[1].name(), "D:");
}

#[test]
fn a_plugins_project_starts_restricted_and_seen_by_that_installation() {
    let mut index = Index::default();
    let by = Creator::Plugin(plugin(1));
    let app = folder(r"C:\work\app", 11);
    let added = index.register(app.clone(), by.clone(), &[], id(1), LATEST_MS + 1);
    assert!(added.is_ok_and(|registered| registered.added));
    let project = &index.projects()[0];
    assert_eq!(project.creator(), &by);
    assert_eq!(project.visibility(), &Visibility::Creator);
    assert_eq!(project.recorded_trust(), Trust::Restricted);
    assert!(!project.trusted_at(&app));
    assert_eq!(project.created_ms(), LATEST_MS, "never past what is read");
    let written = index.serialize().unwrap();
    assert!(Index::read(written.as_bytes()).is_ok_and(|read| read == index));
}

/// The list would write a file that nobody could read again.
#[test]
fn one_installation_id_is_never_two_plugins() {
    let other = PluginInstallation::new("local", "acme.other", &format!("{:032x}", 2)).unwrap();
    let mut index = sample();
    let before = index.clone();
    let register = |index: &mut Index, folder, by: &PluginInstallation| {
        index.register(folder, Creator::Plugin(by.clone()), &[], id(9), NOW)
    };
    // The installation 2 is one of those the drive is shared with.
    let refused = register(&mut index, folder(r"C:\new", 51), &other);
    let clash = IndexError::Invalid(Invalid::DuplicateInstallation);
    assert_eq!(refused, Err(clash));
    assert!(index == before);
    // A folder of the list does not take the installation that asks for it.
    assert!(register(&mut index, folder(r"C:\work\app", 11), &other).is_ok());
    assert!(register(&mut index, folder(r"C:\new", 51), &plugin(2)).is_ok());
    let written = index.serialize().unwrap();
    assert!(Index::read(written.as_bytes()).is_ok_and(|read| read == index));
}
