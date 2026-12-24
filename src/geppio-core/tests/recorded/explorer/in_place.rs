//! Writes in place. The grant keeps, with a folder's listing, the change time the folder had
//! when that listing was taken as all that it held. While the folder still has that time, a
//! write lists nothing, and what it made or renamed takes the place a listing would give it. A
//! time that is unknown, that moved, or that a write did not move means that the folder is
//! listed: before the write, or after it.

use std::sync::Arc;

use geppio_core::explorer::session::{ExplorerBridge, ExplorerSession};
use geppio_core::explorer::store::{DirectoryStore, Registered, Written};
use geppio_core::explorer::{
    ExplorerError, ExplorerNode, Listed, Mutation, MutationTarget, NodeId, NodeKind, Receipt,
    WriteRefusal, write,
};
use geppio_i18n::Text;

use super::fake::{FakeFs, FakeKind, units};
use super::held::{Frozen, PROJECT, Watched};
use super::writes::own_chain;

const STALE: ExplorerError = ExplorerError::Stale;
pub const FOLDER: &str = r"C:\p\a";
const FILE: &str = r"C:\p\a\one.txt";

/// A write asked of the node at a path, with the new name.
pub type Asked<'a> = (Mutation, &'a str, &'a str);

/// A creation in [`FOLDER`].
const CREATION: Asked<'static> = (Mutation::CreateFile, FOLDER, "new.txt");

/// When something else happens during a write.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum During {
    /// After the folder was listed, if it was, and before the last checks.
    Checks,
    /// After the folder's time was read right after the write, and before the write is confirmed.
    Confirmation,
}

/// The project on a volume that keeps its folders' change times, `C:\p` and [`FOLDER`] listed.
pub fn project() -> Watched {
    let mut watched = Watched::new(&PROJECT);
    watched.fs.keep_times();
    watched.list(r"C:\p");
    watched.list(FOLDER);
    watched
}

fn target(watched: &Watched, (operation, path, name): Asked<'_>) -> MutationTarget {
    let (root, id) = (watched.root, watched.id(path));
    let target = watched.store.mutation_target(root, id, operation, name);
    target.expect("a target")
}

/// Whether the grant knows that it holds what the folder at `path` holds.
fn current(watched: &mut Watched, path: &str) -> bool {
    let target = target(watched, (Mutation::CreateFile, path, "asked.txt"));
    watched.store.current(&target, &mut watched.fs)
}

/// One write as a host makes it, `meanwhile` told of its two moments: what the grant holds for
/// it, which the test's own table then holds too. Refused when its folder cannot be listed.
pub fn write(
    watched: &mut Watched,
    asked: Asked<'_>,
    mut meanwhile: impl FnMut(&mut FakeFs, During),
) -> Result<Option<Registered>, WriteRefusal> {
    let target = target(watched, asked);
    if !watched.store.current(&target, &mut watched.fs) {
        watched.try_list(&target.parent)?;
    }
    let (store, fs) = (&mut watched.store, &mut watched.fs);
    meanwhile(fs, During::Checks);
    let authorized = store.authorize(&target, fs)?;
    match &target.source {
        Some(source) => fs.rename(&source.path, &target.name),
        None => {
            let folder = target.operation == Mutation::CreateDirectory;
            let kind = if folder {
                FakeKind::Directory
            } else {
                FakeKind::File
            };
            fs.create(units(&target.destination), kind, 1);
        }
    }
    let written = authorized.written(&target, fs);
    meanwhile(fs, During::Confirmation);
    let chain = own_chain(fs, &target);
    let made = store.register(&target, &chain, written, fs);
    if let Some(made) = &made {
        let frozen = Frozen {
            name: target.name.clone(),
            path: target.destination.clone(),
            chain,
            kind: target.operation.made_kind(),
            parent: Some(target.parent_id),
        };
        watched.table.insert(made.id, frozen);
    }
    Ok(made)
}

/// Nothing else happens during the write.
pub fn alone(_: &mut FakeFs, _: During) {}

fn names(listing: &Listed) -> Vec<&str> {
    listing.iter().map(|node| node.name.as_str()).collect()
}

/// The time is read before the first entry: an entry replaced while the folder listed, however
/// long before the listing ends, leaves it unproven.
#[test]
fn a_listing_knows_its_folder_s_time_only_when_nothing_moved_it() {
    let mut watched = project();
    assert!(current(&mut watched, FOLDER));
    watched.fs.pages.clear();
    watched.fs.replace_at = Some((1, FILE));
    let folder = watched.id(FOLDER);
    let listed = watched.store.list(watched.root, folder, &mut watched.fs);
    listed.expect("listed, with the file as it was");
    assert!(!current(&mut watched, FOLDER));
}

/// Two changes in one step of the clock leave one time, so a time that is still recent when a
/// listing starts proves nothing about what comes after it.
#[test]
fn a_folder_changed_a_moment_before_its_listing_is_not_known() {
    let mut watched = project();
    watched.change("file", r"C:\p\a\other.txt");
    assert!(!current(&mut watched, FOLDER), "it changed");
    watched.list(FOLDER);
    assert!(!current(&mut watched, FOLDER), "a moment ago");
    watched.fs.rest();
    watched.list(FOLDER);
    assert!(current(&mut watched, FOLDER));
}

/// A listing that finds nothing changed is known as of its own time, though the one held stays.
#[test]
fn an_unchanged_listing_becomes_known_again() {
    let mut watched = project();
    let held = watched.list(FOLDER);
    watched.change("file", r"C:\p\a\other.txt");
    watched.change("remove", r"C:\p\a\other.txt");
    watched.fs.rest();
    assert!(!current(&mut watched, FOLDER));
    assert!(Arc::ptr_eq(&held, &watched.list(FOLDER)));
    assert!(current(&mut watched, FOLDER));
}

/// The application replaced a file: the grant follows the file, and the folder, whose time that
/// write moved, is listed before the next one.
#[test]
fn a_folder_with_a_saved_file_is_listed_before_the_next_write() {
    let mut watched = project();
    let id = watched.id(FILE);
    let before = watched.table[&id].chain.clone();
    let (_, above) = before.split_once('/').expect("its folder's chain");
    watched.change("replace", FILE);
    let after = format!("{}/{above}", watched.identity(FILE));
    assert!(watched.store.file_replaced(FILE, &before, &after));
    watched.table.get_mut(&id).expect("held").chain = after;
    assert!(!current(&mut watched, FOLDER));
    watched.fs.rest();
    let opened = watched.fs.opened;
    let made = write(&mut watched, CREATION, alone).expect("authorized");
    assert!(made.expect("held").proven);
    assert_eq!(watched.fs.opened, opened + 1);
}

/// One write after the other, with no listing between them: each new file and folder is where a
/// listing would put it, so the listing made at the end is the one held.
#[test]
fn what_a_write_makes_takes_the_place_a_listing_gives_it() {
    use Mutation::{CreateDirectory, CreateFile};
    let mut watched = project();
    let opened = watched.fs.opened;
    let mut last = None;
    let mut shown = Vec::new();
    for (operation, name) in [
        (CreateFile, "m.txt"),
        (CreateFile, "0.txt"),
        (CreateFile, "zz.txt"),
        (CreateDirectory, "Zoo"),
        (CreateDirectory, "0"),
        (CreateDirectory, "k"),
        (CreateFile, "N.txt"),
    ] {
        let made = write(&mut watched, (operation, FOLDER, name), alone);
        let made = made.expect("authorized").expect("held");
        assert!(made.proven, "{name}");
        let listing = made.listing;
        let at = listing.position(made.id).expect("listed");
        assert_eq!(
            (&*listing[at].name, listing[at].kind),
            (name, operation.made_kind())
        );
        shown = names(&listing).into_iter().map(str::to_owned).collect();
        watched.check();
        last = Some(listing);
    }
    assert_eq!(watched.fs.opened, opened, "nothing was listed");
    assert_eq!(
        shown,
        [
            "0", "inner", "k", "Zoo", "0.txt", "m.txt", "N.txt", "one.txt", "zz.txt"
        ]
    );
    let held = last.expect("a listing");
    assert!(Arc::ptr_eq(&held, &watched.list(FOLDER)));
}

/// A renamed file is the same node under its new name, in its new place, and opens there. The
/// second new name gives it another file's creation time, which its chain then has. A write
/// resolved before the rename, for the same file, finds another path and chain, and is refused.
#[test]
fn a_renamed_file_moves_and_keeps_its_id() {
    let mut watched = project();
    let id = watched.id(FILE);
    write(&mut watched, CREATION, alone).expect("another file");
    let (opened, mut last) = (watched.fs.opened, None);
    for (old, new, creation) in [("one.txt", "0.txt", None), ("0.txt", "zz.txt", Some(5))] {
        let (from, to) = (format!(r"{FOLDER}\{old}"), format!(r"{FOLDER}\{new}"));
        let before = target(&watched, (Mutation::RenameFile, &from, "other.txt"));
        let renaming = (Mutation::RenameFile, from.as_str(), new);
        let made = write(&mut watched, renaming, |fs, during| {
            if let (During::Confirmation, Some(creation)) = (during, creation) {
                let entry = fs.entries.get_mut(&units(&to));
                entry.expect("the renamed file").created = creation;
            }
        });
        let made = made.expect("authorized").expect("held");
        assert_eq!(made.id, id, "{new}");
        watched.check();
        assert_eq!(watched.file(&to).as_deref(), Ok(&*to));
        let refused = watched.store.authorize(&before, &mut watched.fs);
        assert_eq!(refused, Err(STALE.into()), "resolved before the rename");
        assert!(made.proven, "{new}");
        last = Some(made.listing);
    }
    assert_eq!(watched.fs.opened, opened, "nothing was listed");
    let held = last.expect("a listing");
    assert_eq!(names(&held), ["inner", "new.txt", "zz.txt"]);
    assert!(Arc::ptr_eq(&held, &watched.list(FOLDER)));
}

/// Another program changes the folder during the write: what the write made is held and handed
/// over all the same, but as a listing that is not proven, and the next one shows both under the
/// ids they have.
#[test]
fn a_change_during_the_write_leaves_the_listing_unproven() {
    for (moment, asked) in [
        (During::Checks, CREATION),
        (During::Confirmation, CREATION),
        (During::Confirmation, (Mutation::RenameFile, FILE, "zz.txt")),
    ] {
        let mut watched = project();
        let made = write(&mut watched, asked, |fs, during| {
            if during == moment {
                fs.create(units(r"C:\p\a\other.txt"), FakeKind::File, 1);
            }
        });
        let made = made.expect("authorized").expect("held");
        assert!(!made.proven);
        assert!(made.listing.position(made.id).is_some(), "what was made");
        watched.check();
        assert!(!current(&mut watched, FOLDER));
        let listed = watched.list(FOLDER);
        assert!(listed.position(made.id).is_some(), "it keeps its id");
        assert!(listed.iter().any(|node| node.name == "other.txt"));
    }
}

/// A file system whose folders keep one time whatever is written in them tells nothing: every
/// write is followed by a listing.
#[test]
fn a_time_that_a_write_does_not_move_proves_nothing_after_it() {
    let mut watched = project();
    watched.fs.times.as_mut().expect("times").frozen = true;
    for asked in [CREATION, (Mutation::RenameFile, FILE, "zz.txt")] {
        let made = write(&mut watched, asked, alone).expect("authorized");
        assert!(!made.expect("held").proven);
        assert!(!current(&mut watched, FOLDER));
        watched.list(FOLDER);
    }
}

/// Another folder in the place of the one the write was authorized in is noticed by the check
/// after the write, and nothing found there joins the grant.
#[test]
fn a_folder_replaced_during_the_write_registers_nothing() {
    let mut watched = project();
    let target = target(&watched, CREATION);
    let (store, fs) = (&mut watched.store, &mut watched.fs);
    let authorized = store.authorize(&target, fs).expect("authorized");
    // The other folder is there when the file is made, so it has a time of its own.
    fs.renumber(FOLDER);
    fs.create(units(&target.destination), FakeKind::File, 1);
    let written = authorized.written(&target, fs);
    assert_eq!(written, Written::default(), "another folder's time");
    assert_eq!(store.verify_parent(&target, fs), Err(STALE));
    let chains = [r"C:\p\a\new.txt", FOLDER, r"C:\p", r"C:\"].map(|path| {
        let entry = &fs.entries[&units(path)];
        entry.identity().to_string()
    });
    let found = store.register(&target, &chains.join("/"), written, fs);
    assert_eq!(found, None);
    watched.check();
}

/// The checks before a write compare its name with a listing: a folder never listed has none.
#[test]
fn a_write_in_a_folder_never_listed_is_refused() {
    let mut watched = project();
    let target = target(&watched, (Mutation::CreateFile, r"C:\p\b", "new.txt"));
    assert!(!watched.store.current(&target, &mut watched.fs));
    let refused = watched.store.authorize(&target, &mut watched.fs);
    assert_eq!(refused, Err(STALE.into()));
    let made = watched.store.register(
        &target,
        "7:90:90000/7:7:7000/7:2:2000/7:1:1000",
        Written::default(),
        &mut watched.fs,
    );
    assert_eq!(made, None);
    watched.check();
}

/// A folder is asked for its time only below folders that were verified. When one above it became
/// a link, even one that leads to that very folder, nothing is known of it.
#[test]
fn a_folder_below_a_link_is_not_asked_for_its_time() {
    let mut watched = project();
    watched.fs.rest();
    watched.list(FOLDER);
    assert!(current(&mut watched, FOLDER), "the control");
    let above = watched.fs.entries.get_mut(&units(r"C:\p"));
    above.expect("a folder").kind = FakeKind::Link;
    assert!(!current(&mut watched, FOLDER));
}

/// A name another program took is refused before anything is written: the folder's time is
/// another one, so it is listed first. A name that program freed can be used.
#[test]
fn names_taken_and_freed_outside_are_seen_before_the_write() {
    let mut watched = project();
    watched.change("file", r"C:\p\a\NEW.txt");
    let refused = write(&mut watched, CREATION, alone);
    assert_eq!(refused, Err(WriteRefusal::Exists));
    assert!(!watched.fs.entries.contains_key(&units(r"C:\p\a\new.txt")));
    watched.change("remove", r"C:\p\a\NEW.txt");
    watched.change("remove", FILE);
    let made = write(&mut watched, (CREATION.0, FOLDER, "one.txt"), alone);
    assert!(made.expect("authorized").is_some());
    watched.check();
}

/// The next number of a fixed sequence, below `below`.
pub fn next(seed: &mut u64, below: usize) -> usize {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    usize::try_from((*seed >> 33) % below as u64).expect("a small number")
}

/// Writes of the application's own mixed with another program's changes and with time passing,
/// in a fixed order that looks random. After each step a folder known to be current is listed
/// by a copy of the grant, which must find what is held: the same nodes, with no other id. A
/// grant that never held anything lists the same names, in the same order.
#[test]
fn any_sequence_of_writes_ends_as_a_listing_would() {
    let mut watched = project();
    let mut seed = 74;
    let (mut proven, mut outside) = (0, 0);
    for step in 0..400 {
        let of = |watched: &Watched, kind: NodeKind| -> Vec<String> {
            let nodes = watched.table.values().filter(|node| node.kind == kind);
            nodes.map(|node| node.path.clone()).collect()
        };
        let folders = of(&watched, NodeKind::Directory);
        let folder = folders[next(&mut seed, folders.len())].clone();
        let name = format!("n{}.txt", next(&mut seed, 12));
        let path = format!(r"{folder}\{name}");
        match next(&mut seed, 8) {
            0 => {
                // Another program makes or removes a file.
                let there = watched.fs.entries.contains_key(&units(&path));
                watched.change(if there { "remove" } else { "file" }, &path);
                outside += 1;
            }
            1 => watched.fs.rest(),
            2 => {
                let made = format!("d{}", next(&mut seed, 6));
                let asked = (Mutation::CreateDirectory, folder.as_str(), made.as_str());
                assert!(!matches!(write(&mut watched, asked, alone), Ok(None)));
            }
            3 | 4 => {
                let files = of(&watched, NodeKind::File);
                let file = files[next(&mut seed, files.len())].clone();
                // A file that another program removed is refused as changed.
                let asked = (Mutation::RenameFile, file.as_str(), name.as_str());
                assert!(!matches!(write(&mut watched, asked, alone), Ok(None)));
            }
            _ => {
                let asked = (Mutation::CreateFile, folder.as_str(), name.as_str());
                assert!(!matches!(write(&mut watched, asked, alone), Ok(None)));
            }
        }
        assert_eq!(watched.store.counts_agree(), Ok(()), "step {step}");
        let listed = folders[next(&mut seed, folders.len())].clone();
        if !current(&mut watched, &listed) {
            continue;
        }
        proven += 1;
        let id = watched.id(&listed);
        let mut copy = watched.store.clone();
        let found = copy.list(watched.root, id, &mut watched.fs);
        let found: Vec<NodeId> = found.expect("listed").iter().map(|n| n.id).collect();
        let nodes = watched.table.iter().filter(|(_, n)| n.parent == Some(id));
        let held: Vec<NodeId> = nodes.map(|(id, _)| *id).collect();
        assert_eq!(found.len(), held.len(), "step {step}: {listed}");
        assert!(found.iter().all(|id| held.contains(id)), "step {step}");
        let mut other = DirectoryStore::new();
        let root = other.select(&listed, &mut watched.fs).expect("a root").id;
        let anew = other.list(root, root, &mut watched.fs).expect("listed");
        let held = watched.store.listing(watched.root, id).expect("listed");
        assert_eq!(names(&held), names(&anew), "step {step}: {listed}");
    }
    assert!(
        proven > 100 && outside > 20,
        "{proven} proven, {outside} outside"
    );
    watched.check();
}

/// A session's bridge over the grant, whose writes are made as [`write`] makes them.
struct Host {
    watched: Watched,
    /// How many listings the session asked for.
    listings: usize,
    /// The refusal of every listing the session asks for.
    refuses: Option<ExplorerError>,
    /// Another program adds a file to [`FOLDER`] during the next write.
    crowded: bool,
}

impl ExplorerBridge for Host {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        Ok(Some(ExplorerNode {
            id: self.watched.root,
            name: "p".into(),
            kind: NodeKind::Directory,
        }))
    }
    fn list(&mut self, _: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        self.listings += 1;
        if let Some(refusal) = self.refuses {
            return Err(refusal);
        }
        let path = self.watched.table[&id].path.clone();
        Ok(self.watched.list(&path))
    }
    fn release(&mut self, _: NodeId) -> Result<(), ExplorerError> {
        Ok(())
    }
    fn mutate(&mut self, operation: Mutation, root: NodeId, node: NodeId, name: &str) -> Receipt {
        let path = self.watched.table[&node].path.clone();
        let folder = self.watched.id(FOLDER);
        let crowded = std::mem::take(&mut self.crowded);
        let made = write(&mut self.watched, (operation, &path, name), |fs, during| {
            if crowded && during == During::Confirmation {
                fs.create(units(r"C:\p\a\other.txt"), FakeKind::File, 1);
            }
        });
        match made {
            Ok(made) => Receipt::registered(operation, made),
            Err(WriteRefusal::Exists) => {
                Receipt::collision(self.watched.store.listing(root, folder))
            }
            Err(refusal) => panic!("{refusal:?}"),
        }
    }
}

/// The project open in a session, with [`FOLDER`] unfolded.
fn session() -> (Host, ExplorerSession) {
    let mut host = Host {
        watched: project(),
        listings: 0,
        refuses: None,
        crowded: false,
    };
    let mut session = ExplorerSession::new();
    session.select(&mut host);
    session.toggle(host.watched.id(FOLDER), NodeKind::Directory, &mut host);
    host.listings = 0;
    (host, session)
}

/// The names the session shows in [`FOLDER`].
fn shown(host: &Host, session: &ExplorerSession) -> Vec<String> {
    let nodes = session.children(host.watched.id(FOLDER)).expect("listed");
    nodes
        .iter()
        .map(|node| node.name.as_str().to_owned())
        .collect()
}

/// A proven listing in a write's receipt is the one the session shows, and it asks for no
/// other: the new file is the one to open, and a new folder takes the focus.
#[test]
fn a_write_that_brings_a_proven_listing_is_followed_by_none() {
    let (mut host, mut session) = session();
    let (root, folder) = (Some(host.watched.root), host.watched.id(FOLDER));
    let created = session.mutate(Mutation::CreateFile, folder, root, "zz.txt", &mut host);
    assert_eq!(created, Some(host.watched.id(r"C:\p\a\zz.txt")));
    assert_eq!(session.focus(), created);
    session.mutate(Mutation::CreateDirectory, folder, root, "k", &mut host);
    assert_eq!(session.focus(), Some(host.watched.id(r"C:\p\a\k")));
    assert_eq!(shown(&host, &session), ["inner", "k", "one.txt", "zz.txt"]);
    assert_eq!((host.listings, session.disk_version()), (0, 2));
    let store = &host.watched.store;
    let taken = session
        .listing(folder)
        .zip(store.listing(host.watched.root, folder));
    assert!(taken.is_some_and(|(shown, held)| Arc::ptr_eq(&shown, &held)));
    assert_eq!(store.listing(folder, folder), None, "of the root alone");
}

/// Otherwise the session lists the folder once and shows what another program made too.
#[test]
fn a_write_that_brings_an_unproven_listing_is_followed_by_one() {
    let (mut host, mut session) = session();
    let (root, folder) = (Some(host.watched.root), host.watched.id(FOLDER));
    host.crowded = true;
    let created = session.mutate(Mutation::CreateFile, folder, root, "new.txt", &mut host);
    assert_eq!(created, Some(host.watched.id(r"C:\p\a\new.txt")));
    let names = ["inner", "new.txt", "one.txt", "other.txt"];
    assert_eq!(shown(&host, &session), names);
    assert_eq!((host.listings, session.disk_version()), (1, 1));
}

/// The listing after a write is refused or stopped: the session still shows what the grant holds,
/// so no row stands for a file under a name that it no longer has.
#[test]
fn what_a_write_changed_shows_though_the_listing_after_it_ends_early() {
    for refusal in [ExplorerError::Canceled, ExplorerError::Unavailable] {
        let (mut host, mut session) = session();
        let (folder, file) = (host.watched.id(FOLDER), host.watched.id(FILE));
        (host.crowded, host.refuses) = (true, Some(refusal));
        session.mutate(
            Mutation::RenameFile,
            file,
            Some(folder),
            "zz.txt",
            &mut host,
        );
        assert_eq!(session.path(file).as_deref(), Some("a/zz.txt"));
        assert_eq!(shown(&host, &session), ["inner", "zz.txt"]);
        let root = Some(host.watched.root);
        let created = session.mutate(Mutation::CreateFile, folder, root, "new.txt", &mut host);
        assert_eq!(created, None, "nothing opens before the folder is listed");
        // The listing before this write found the other program's file.
        let names = ["inner", "new.txt", "other.txt", "zz.txt"];
        assert_eq!(shown(&host, &session), names);
        let notice = session.mutation_notice().map(Text::msg);
        assert_eq!(notice, Some(write::TREE_NOT_UPDATED));
        assert_eq!(host.listings, 2, "one after each write");
    }
}

/// A name another program took is refused, and the file that has it shows. Nothing else moves:
/// not the focus, not the open file, and not the version by which others expire what they hold,
/// since nothing was written.
#[test]
fn a_refused_name_shows_what_has_it_and_changes_nothing_else() {
    let (mut host, mut session) = session();
    let (root, folder) = (Some(host.watched.root), host.watched.id(FOLDER));
    let file = host.watched.id(FILE);
    session.open(file, NodeKind::File, |_, _| Ok(()));
    session.set_focus(Some(file));
    let revision = session.revision();
    host.watched.change("file", r"C:\p\a\NEW.txt");
    let created = session.mutate(Mutation::CreateFile, folder, root, "new.txt", &mut host);
    assert_eq!(created, None);
    let notice = session.mutation_notice().map(Text::msg);
    assert_eq!(notice, Some(write::COLLISION));
    assert_eq!(shown(&host, &session), ["inner", "NEW.txt", "one.txt"]);
    assert_eq!((host.listings, session.disk_version()), (0, 0));
    assert_eq!(
        (session.focus(), session.active()),
        (Some(file), Some(file))
    );
    assert_eq!(session.revision(), revision + 1);
}

/// The open file, renamed, is still the open file: its row changes its name and its place, and
/// keeps its mark and the focus.
#[test]
fn the_open_file_stays_marked_when_it_is_renamed() {
    let (mut host, mut session) = session();
    let (folder, file) = (host.watched.id(FOLDER), host.watched.id(FILE));
    session.open(file, NodeKind::File, |_, _| Ok(()));
    for (crowded, name) in [(false, "zz.txt"), (true, "0.txt")] {
        host.crowded = crowded;
        session.mutate(Mutation::RenameFile, file, Some(folder), name, &mut host);
        let path = format!("a/{name}");
        assert_eq!(session.path(file).as_deref(), Some(&*path));
        assert_eq!(
            (session.focus(), session.active()),
            (Some(file), Some(file))
        );
    }
    assert_eq!(
        host.listings, 1,
        "the second one, with another file beside it"
    );
}
