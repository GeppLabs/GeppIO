//! The session follows the disk: the folders that are followed, what a look changes in it, and
//! the whole model run as the application runs it, with its pace ([`Follow`]), through orders
//! that look random.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use geppio_core::explorer::follow::{APART, Follow, Millis, PROVE};
use geppio_core::explorer::session::{ExplorerBridge, ExplorerSession};
use geppio_core::explorer::shown;
use geppio_core::explorer::store::DirectoryStore;
use geppio_core::explorer::{
    Adopted, ExplorerError, ExplorerNode, Found, Listed, Mutation, Names, NodeId, NodeKind,
    Receipt, Relisted, SameAs, WriteRefusal, write as writing,
};

use super::fake::{FakeKind, units};
use super::held::{Frozen, PROJECT, Watched};
use super::in_place::{alone, next, write};

const ROOT: &str = r"C:\p";

/// The grant of a session, over the volume.
struct Host(Watched);

impl ExplorerBridge for Host {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        Ok(self.0.store.snapshot().cloned())
    }
    fn list(&mut self, _: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        let path = self.0.table[&id].path.clone();
        self.0.try_list(&path)
    }
    fn release(&mut self, _: NodeId) -> Result<(), ExplorerError> {
        Ok(())
    }
    fn mutate(&mut self, operation: Mutation, _: NodeId, node: NodeId, name: &str) -> Receipt {
        let path = self.0.table[&node].path.clone();
        let folder = if operation.renames() {
            path.rsplit_once('\\').expect("its folder").0
        } else {
            &path
        };
        // The system never replaces what has the name, also when the grant does not know of it.
        if self.0.is_there(&format!(r"{folder}\{name}")) {
            return Receipt::collision(None);
        }
        let held = |watched: &Watched| watched.store.listing(watched.root, watched.id(folder));
        let before = held(&self.0);
        let receipt = match write(&mut self.0, (operation, &path, name), alone) {
            Ok(made) => Receipt::registered(operation, made),
            Err(WriteRefusal::Exists) => Receipt::collision(None),
            Err(WriteRefusal::Explorer(_)) => Receipt::refused(writing::REFUSED),
        };
        receipt.after_checks(before.as_ref(), held(&self.0))
    }
}

/// The project open in a session, on a volume that keeps times, with `folders` unfolded.
fn open(folders: &[&str]) -> (Host, ExplorerSession) {
    let mut host = Host(Watched::new(&PROJECT));
    host.0.fs.keep_times();
    let mut session = ExplorerSession::new();
    session.select(&mut host);
    for path in folders {
        session.toggle(host.0.id(path), NodeKind::Directory, &mut host);
    }
    (host, session)
}

/// A look at the folder at `path`, taken at once by the grant and the session.
fn look(host: &mut Host, session: &mut ExplorerSession, path: &str) -> Relisted {
    let watched = &mut host.0;
    let folder = watched.id(path);
    watched.fs.rest();
    let look = watched.store.look(watched.root, folder).expect("a folder");
    let on_disk = watched.on_disk(folder, path);
    let found = look.answer(&Names::default(), &mut watched.fs);
    let Adopted::Listed(relisted) = watched.store.adopt(found) else {
        panic!("another listing");
    };
    watched.holds(folder, &relisted.listing, &on_disk);
    session.relisted(&relisted);
    relisted
}

/// The paths of the folders that are followed, below the root.
fn followed(session: &ExplorerSession) -> Vec<String> {
    let mut paths: Vec<String> = session.followed().into_values().collect();
    paths.sort();
    paths
}

/// Each unfolded folder that is a row, empty or not, and no other one.
#[test]
fn the_folders_whose_entries_show_are_followed() {
    let (mut host, mut session) = open(&[]);
    assert_eq!(followed(&ExplorerSession::new()), [""; 0], "no project");
    assert_eq!(followed(&session), [""]);
    let (a, inner) = (host.0.id(r"C:\p\a"), {
        session.toggle(host.0.id(r"C:\p\a"), NodeKind::Directory, &mut host);
        host.0.id(r"C:\p\a\inner")
    });
    session.toggle(inner, NodeKind::Directory, &mut host);
    assert_eq!(followed(&session), ["", "a", r"a\inner"]);
    assert_eq!(session.followed()[&inner], r"a\inner");
    // Folded, it hides what is unfolded below it.
    session.toggle(a, NodeKind::Directory, &mut host);
    assert_eq!(followed(&session), [""]);
    session.toggle(a, NodeKind::Directory, &mut host);
    assert_eq!(followed(&session), ["", "a", r"a\inner"]);
    session.toggle(host.0.root, NodeKind::Directory, &mut host);
    assert_eq!(
        followed(&session),
        [""; 0],
        "the root's rows are hidden too"
    );
    // An empty folder and a refused one have no row and may get one.
    let (mut host, mut session) = open(&[]);
    host.0.change("dir", r"C:\p\empty");
    host.0.change("unreadable", r"C:\p\b");
    session.refresh(&mut host);
    for path in [r"C:\p\empty", r"C:\p\b"] {
        session.toggle(host.0.id(path), NodeKind::Directory, &mut host);
    }
    assert!(session.error_of(host.0.id(r"C:\p\b")).is_some());
    assert_eq!(followed(&session), ["", "b", "empty"]);
}

/// An unfolded folder that goes takes what is unfolded below it and the open file along, and costs
/// the session its folders: none of the files in them is looked at.
#[test]
fn what_goes_with_a_folder_costs_its_folders() {
    let indexed = |files: usize| {
        let (mut host, _) = open(&[]);
        let (a, inner) = (r"C:\p\a", r"C:\p\a\inner");
        for n in 0..files {
            let path = units(&format!(r"{inner}\f{n:04}"));
            host.0.fs.create(path, FakeKind::File, 1);
        }
        let mut session = ExplorerSession::new();
        session.select(&mut host);
        for path in [a, inner] {
            session.toggle(host.0.id(path), NodeKind::Directory, &mut host);
        }
        let deep = host.0.id(r"C:\p\a\inner\deep.txt");
        session.open(deep, NodeKind::File, |_, _| Ok(()));
        assert_eq!(session.active(), Some(deep));
        host.0.change("remove", a);
        session.take_work();
        look(&mut host, &mut session, ROOT);
        assert_eq!(session.active(), None);
        assert_eq!(followed(&session), [""]);
        session.take_work().indexed
    };
    // The two entries that stay in the project's folder, and the two folders that went.
    assert_eq!(indexed(0), 2 + 2);
    assert_eq!(indexed(1_000), indexed(0));
}

/// Another program took the file away, so the checks of its rename list the folder again and
/// refuse. The session shows what they found, which is what the grant holds.
#[test]
fn a_refused_write_gives_what_its_checks_found() {
    let (a, file) = (r"C:\p\a", r"C:\p\a\one.txt");
    let (mut host, mut session) = open(&[a]);
    let (folder, gone) = (host.0.id(a), host.0.id(file));
    host.0.change("remove", file);
    host.0.fs.rest();
    let rename = Mutation::RenameFile;
    session.mutate(rename, gone, Some(folder), "two.txt", &mut host);
    assert!(session.node(gone).is_none());
    let held = host.0.store.listing(host.0.root, folder).expect("held");
    let shown = session.listing(folder).expect("shown");
    assert!(Arc::ptr_eq(&held, &shown), "one listing for the two");
}

/// The open file's mark goes on with a file that took its name, and with nothing else.
#[test]
fn the_open_file_s_mark_goes_on_with_its_name() {
    let marked = |change: &dyn Fn(&mut Watched)| {
        let (mut host, mut session) = open(&[r"C:\p\a"]);
        let one = host.0.id(r"C:\p\a\one.txt");
        session.open(one, NodeKind::File, |_, _| Ok(()));
        change(&mut host.0);
        let revision = session.revision();
        let relisted = look(&mut host, &mut session, r"C:\p\a");
        assert_eq!(session.revision(), revision + 1, "its rows changed");
        let active = session.active()?;
        assert!(relisted.listing.position(active).is_some());
        Some((session.node(active)?.name.to_string(), active == one))
    };
    let file = r"C:\p\a\one.txt";
    let same = |name: &str, same| Some((name.to_owned(), same));
    let other = marked(&|w| w.change("file", r"C:\p\a\x.txt"));
    assert_eq!(other, same("one.txt", true), "it stayed");
    let replaced = marked(&|w| w.change("replace", file));
    assert_eq!(replaced, same("one.txt", false));
    assert_eq!(marked(&|w| w.change("remove", file)), None);
    assert_eq!(marked(&|w| w.fs.rename(file, "two.txt")), None);
}

/// A folder that was renamed or replaced is another one: it shows folded, and nothing is known of
/// what it held. Its neighbours stay as they are.
#[test]
fn a_folder_that_is_another_one_shows_folded() {
    for replaced in [false, true] {
        let (mut host, mut session) = open(&[r"C:\p\a", r"C:\p\a\inner", r"C:\p\b"]);
        let (a, inner) = (host.0.id(r"C:\p\a"), host.0.id(r"C:\p\a\inner"));
        let deep = host.0.id(r"C:\p\a\inner\deep.txt");
        session.open(deep, NodeKind::File, |_, _| Ok(()));
        if replaced {
            host.0.change("replace", r"C:\p\a");
        } else {
            host.0.fs.rename(r"C:\p\a", "c");
        }
        let relisted = look(&mut host, &mut session, ROOT);
        let how = if replaced { SameAs::Name } else { SameAs::Row };
        let (now, same) = relisted.now(a).expect("what stands there now");
        assert_eq!(same, how);
        assert_eq!(followed(&session), ["", "b"]);
        assert!(!session.is_expanded(now) && session.children(now).is_none());
        for gone in [a, inner, deep] {
            assert_eq!(session.node(gone), None);
        }
        assert_eq!(session.active(), None);
        assert_eq!(session.indexed(), host.0.table.len() - 1);
    }
}

/// A refusal shows above the rows, once, and ends with the look that could read the folder,
/// whether it found the rows the same or not. What the person was told stays.
#[test]
fn a_refusal_shows_until_the_folder_can_be_read() {
    let (mut host, mut session) = open(&[r"C:\p\a"]);
    let a = host.0.id(r"C:\p\a");
    session.set_error(Some(ExplorerError::Canceled.text()));
    let rows = session.children(a).map(<[_]>::len);
    let version = (session.revision(), session.disk_version());
    assert!(session.refused(a, ExplorerError::Unavailable), "new");
    assert!(
        !session.refused(a, ExplorerError::Unavailable),
        "said already"
    );
    assert!(session.refused(a, ExplorerError::Limit), "another one");
    assert_eq!(session.error_of(a), Some(ExplorerError::Limit));
    assert_eq!(session.children(a).map(<[_]>::len), rows);
    assert!(session.readable(a));
    assert!(!session.readable(a), "it was not refused");
    assert_eq!(session.error_of(a), None);
    assert_eq!((session.revision(), session.disk_version()), version);
    assert!(session.refused(a, ExplorerError::Unavailable));
    host.0.change("file", r"C:\p\a\x.txt");
    look(&mut host, &mut session, r"C:\p\a");
    assert_eq!(session.error_of(a), None);
    assert_eq!(session.disk_version(), version.1);
    assert!(session.error().is_some(), "about something else");
}

/// An answer on its way, with what its folder held when it was read.
struct Answer {
    id: NodeId,
    found: Found,
    on_disk: BTreeMap<String, Frozen>,
}

/// The application over the model: what it hears, when it looks and what it takes.
struct App {
    host: Host,
    session: ExplorerSession,
    follow: Follow,
    now: Millis,
    /// The looks of one go, and when their answers are there.
    looking: Option<(Millis, Vec<Answer>)>,
    /// How often the tree changed, and when it last did.
    changes: usize,
    changed: Option<Millis>,
}

impl App {
    /// What the grant holds of `kind`: each with its path.
    fn held(&self, kind: NodeKind) -> Vec<(NodeId, String)> {
        let nodes = self.host.0.table.iter();
        let nodes = nodes.filter(|(_, node)| node.kind == kind);
        nodes.map(|(id, node)| (*id, node.path.clone())).collect()
    }

    /// Every folder that is held shows its entries.
    fn unfold_all(&mut self) {
        let folded = |app: &Self| {
            let folders = app.held(NodeKind::Directory).into_iter();
            let mut folded = folders.filter(|(id, _)| !app.session.is_expanded(*id));
            folded.next()
        };
        while let Some((id, _)) = folded(self) {
            (self.session).toggle(id, NodeKind::Directory, &mut self.host);
        }
        self.show();
    }

    /// The session changed: the folders that show are followed.
    fn show(&mut self) {
        (self.follow).show(&self.session.followed(), Some(self.now));
    }

    /// The watch says that `name` came or went in the folder at `path`: heard of a folder that
    /// shows, and of no other.
    fn hears(&mut self, path: &str, name: &str, there: bool) {
        let below = path.strip_prefix(ROOT).expect("in the project");
        let below = below.trim_start_matches('\\');
        let followed = self.session.followed();
        let mut names = Names::default();
        names.hear(name, there);
        if let Some((id, _)) = followed.iter().find(|(_, own)| *own == below) {
            self.follow.hear(*id, names, self.now);
        }
    }

    /// Takes the answers that are there, and looks at what is due. The looks and the changes of
    /// the tree take as long as `seed` says.
    fn run(&mut self, seed: &mut u64) {
        if self.looking.as_ref().is_some_and(|(at, _)| *at <= self.now) {
            let (_, answers) = self.looking.take().expect("answers");
            self.take(answers, seed);
        }
        if self.looking.is_none() && self.follow.due().is_some_and(|due| due <= self.now) {
            let watched = &mut self.host.0;
            let (store, root) = (&watched.store, watched.root);
            let begun = self.follow.begin(self.now).into_iter();
            let asked = begun.map(|(id, names)| (store.look(root, id).expect("a folder"), names));
            let mut looks: Vec<_> = asked.collect();
            // The small folders first: one below another may come before it.
            looks.sort_by_key(|(look, _)| look.entries());
            let mut answers = Vec::new();
            for (look, names) in looks {
                let id = look.folder();
                let path = watched.table[&id].path.clone();
                // The folder may be gone, and what is there another one.
                let on_disk = watched.is_there(&path).then(|| watched.on_disk(id, &path));
                let found = look.answer(&names, &mut watched.fs);
                answers.push(Answer {
                    id,
                    found,
                    on_disk: on_disk.unwrap_or_default(),
                });
            }
            let took = next(seed, 60) as Millis;
            self.looking = Some((self.now + took, answers));
        }
    }

    fn take(&mut self, answers: Vec<Answer>, seed: &mut u64) {
        let before = self.session.clone();
        let mut listed = Vec::new();
        for Answer { id, found, on_disk } in answers {
            let watched = &mut self.host.0;
            let old = watched.table.clone();
            let took = next(seed, 8) as Millis;
            match watched.store.adopt(found) {
                Adopted::Same(_) => {
                    self.follow.looked(id, took, None, self.now);
                    self.session.readable(id);
                }
                Adopted::Again(_) => self.follow.again(id, self.now),
                Adopted::Listed(relisted) => {
                    watched.holds(id, &relisted.listing, &on_disk);
                    points(&old, id, &relisted, &on_disk);
                    self.follow.looked(id, took, None, self.now);
                    self.session.relisted(&relisted);
                    listed.push(relisted);
                }
                Adopted::Refused(refused) => {
                    let refusal = refused.refusal;
                    if self.follow.looked(id, took, Some(refusal), self.now) {
                        self.session.refused(id, refusal.error);
                    }
                }
            }
        }
        if !listed.is_empty() {
            // The rows change as the look said, which spares comparing the listings again.
            let changes = shown::changes(&before, &self.session, &HashMap::new());
            // A folder may have gone with one that was taken after it.
            listed.retain(|one| self.session.listing(one.folder).is_some());
            let known = listed.iter().map(|one| (one.folder, one.rows)).collect();
            let knowing = shown::changes(&before, &self.session, &known);
            assert_eq!(knowing, changes);
            for relisted in listed {
                let id = relisted.folder;
                let whole = |s: &ExplorerSession| shown::below(s, id).0.is_none();
                let found = changes.relisted.iter().find(|(own, _)| *own == id);
                if let Some((_, rows)) = found
                    && (whole(&before) && whole(&self.session))
                {
                    assert_eq!(*rows, relisted.rows);
                }
            }
            self.changes += 1;
            let since = self.changed.map_or(APART, |changed| self.now - changed);
            assert!(since >= APART, "the tree changed {since} ms before");
            self.changed = Some(self.now);
            self.follow.changed(next(seed, 5) as Millis, self.now);
        }
        self.show();
    }

    /// Nothing more happens until nothing is due, which is no longer than the longest wait there
    /// is.
    fn settle(&mut self, seed: &mut u64) {
        let end = self.now + 4 * PROVE;
        while self.follow.is_busy() {
            assert!(self.now < end, "it never rests: {:?}", self.follow);
            self.now += 10;
            self.run(seed);
        }
    }

    /// The session, the grant and the test's own table hold the same.
    fn agree(&self) {
        let watched = &self.host.0;
        assert_eq!(watched.store.counts_agree(), Ok(()));
        assert_eq!(watched.store.retained(), watched.table.len());
        let listed: usize = self.session.listings().map(|(_, nodes)| nodes.len()).sum();
        assert_eq!(self.session.indexed(), listed);
        for (id, nodes) in self.session.listings() {
            let held = watched.store.listing(watched.root, id).expect("held");
            assert!(std::ptr::eq(nodes, &**held), "one listing for the two");
        }
    }
}

/// What a look says of each entry that went from folder `folder`, against the test's own table of
/// what was there and what is.
fn points(
    old: &BTreeMap<NodeId, Frozen>,
    folder: NodeId,
    relisted: &Relisted,
    on_disk: &BTreeMap<String, Frozen>,
) {
    let own = |node: &Frozen| node.chain.split('/').next().map(str::to_owned);
    for (id, node) in old.iter().filter(|(_, node)| node.parent == Some(folder)) {
        let stays = relisted.listing.position(*id).is_some();
        let named = on_disk.get(&node.name);
        let expected = if stays {
            None
        } else if let Some(named) = named {
            let alike = named.kind == node.kind;
            Some((
                named.name.clone(),
                if alike { SameAs::Name } else { SameAs::Row },
            ))
        } else {
            let renamed = on_disk.values().find(|there| own(there) == own(node));
            renamed.map(|there| (there.name.clone(), SameAs::Row))
        };
        let found = relisted.now(*id).map(|(id, same)| {
            let at = relisted.listing.position(id).expect("listed");
            (relisted.listing[at].name.to_string(), same)
        });
        assert_eq!(found, expected, "{node:?}");
    }
}

/// Another program's changes, some in the very moment of an own write, the application's writes,
/// folds and refreshes, and time that passes, in a fixed order that looks random. Only what the
/// watch says of the folders that show is heard. At any time the grant, the session and the
/// test's own table hold the same, and an id is one object's for good. Once nothing more is
/// heard, each folder that shows holds what a fresh listing finds, and nothing is due.
#[test]
fn any_order_of_changes_ends_as_a_fresh_listing_would() {
    let (host, session) = open(&[r"C:\p\a"]);
    let mut app = App {
        host,
        session,
        follow: Follow::default(),
        now: 0,
        looking: None,
        changes: 0,
        changed: None,
    };
    app.show();
    let mut seed = 88;
    let (mut same_moment, mut folds, mut writes, mut quiet) = (0, 0, 0, 0);
    // The folder that the application wrote in last, while its time is still that write's.
    let mut wrote: Option<String> = None;
    for _ in 0..700 {
        let folders = app.held(NodeKind::Directory);
        let mut at = next(&mut seed, folders.len());
        if let Some(wrote) = &wrote
            && next(&mut seed, 2) == 0
        {
            let own = folders.iter().position(|(_, path)| path == wrote);
            at = own.unwrap_or(at);
        }
        let (id, folder) = folders[at].clone();
        let there = |app: &App, path: &str| app.host.0.is_there(path);
        let shows = app.session.followed().contains_key(&id);
        // What is at the folder's path by now may be another one, or a file.
        let entry = app.host.0.fs.entries.get(&units(&folder));
        let is_folder = entry.is_some_and(|entry| entry.kind == FakeKind::Directory);
        match next(&mut seed, 14) {
            0..=6 if is_folder => {
                let moment = shows && wrote.as_ref() == Some(&folder);
                same_moment += usize::from(moment);
                let frozen = |app: &mut App, frozen| {
                    app.host.0.fs.times.as_mut().expect("times").frozen = frozen;
                };
                frozen(&mut app, moment);
                let file = next(&mut seed, 3) > 0;
                let name = |n| {
                    if file {
                        format!("n{n}.txt")
                    } else {
                        format!("d{n}")
                    }
                };
                let name = name(next(&mut seed, if file { 9 } else { 4 }));
                let path = format!(r"{folder}\{name}");
                let made = if file { "file" } else { "dir" };
                match (there(&app, &path), next(&mut seed, 4)) {
                    (false, _) => {
                        app.host.0.change(made, &path);
                        app.hears(&folder, &name, true);
                    }
                    (true, 0) => {
                        app.host.0.change("remove", &path);
                        app.hears(&folder, &name, false);
                    }
                    (true, 1) => {
                        app.host.0.change("replace", &path);
                        app.hears(&folder, &name, false);
                        app.hears(&folder, &name, true);
                    }
                    (true, _) => {
                        let other = format!("r{}", next(&mut seed, 5));
                        if !there(&app, &format!(r"{folder}\{other}")) {
                            app.host.0.fs.rename(&path, &other);
                            app.hears(&folder, &name, false);
                            app.hears(&folder, &other, true);
                        }
                    }
                }
                frozen(&mut app, false);
                if moment {
                    // The time does not tell this change, so its name must be heard to the end.
                    app.settle(&mut seed);
                }
            }
            7 | 8 => {
                app.session.toggle(id, NodeKind::Directory, &mut app.host);
                app.show();
                folds += 1;
            }
            9 => {
                app.session.refresh(&mut app.host);
                app.show();
                wrote = None;
            }
            10 | 11 => {
                let files = app.held(NodeKind::File);
                let (operation, node, name) = match files.get(next(&mut seed, files.len() * 2)) {
                    Some((file, _)) => (Mutation::RenameFile, *file, next(&mut seed, 9)),
                    None => (Mutation::CreateFile, id, next(&mut seed, 9)),
                };
                let name = format!("n{name}.txt");
                let (parent, old) = {
                    let node = &app.host.0.table[&node];
                    (node.parent, node.name.clone())
                };
                let version = app.session.disk_version();
                app.session
                    .mutate(operation, node, parent, &name, &mut app.host);
                app.show();
                wrote = None;
                if app.session.disk_version() != version {
                    writes += 1;
                    let at = if operation.renames() {
                        parent
                    } else {
                        Some(node)
                    };
                    let at = at.expect("the folder that has it");
                    let path = app.host.0.table[&at].path.clone();
                    if operation.renames() {
                        app.hears(&path, &old, false);
                    }
                    app.hears(&path, &name, true);
                    wrote = Some(path);
                }
            }
            12 => {
                app.settle(&mut seed);
                quiet += 1;
            }
            _ => {}
        }
        app.host.0.fs.rest();
        app.now += next(&mut seed, 120) as Millis;
        app.run(&mut seed);
        app.agree();
    }
    let did = [same_moment, folds, writes, quiet, app.changes];
    assert!(did.iter().all(|times| *times > 10), "{did:?}");
    app.unfold_all();
    app.settle(&mut seed);
    app.agree();
    let followed = app.session.followed();
    assert!(followed.len() > 3, "{followed:?}");
    for (id, below) in followed {
        let watched = &mut app.host.0;
        let path = watched.table[&id].path.clone();
        let mut other = DirectoryStore::new();
        let root = other.select(&path, &mut watched.fs).expect("a folder").id;
        let anew = other.list(root, root, &mut watched.fs).expect("listed");
        let shown = app.session.children(id).expect("listed");
        let names = |nodes: &[ExplorerNode]| -> Vec<(String, NodeKind)> {
            let each = nodes.iter().map(|node| (node.name.to_string(), node.kind));
            each.collect()
        };
        assert_eq!(names(shown), names(&anew), "{below}");
        assert_eq!(app.session.error_of(id), None, "{below}");
        // Each is the very object that is there.
        let on_disk = watched.on_disk(id, &path);
        for node in shown {
            assert_eq!(watched.table[&node.id], on_disk[node.name.as_str()]);
        }
    }
}

/// What a link leads to is not the project's, and is neither followed nor looked at.
#[test]
fn a_link_is_never_followed() {
    let (mut host, mut session) = open(&[]);
    host.0.fs.create(units(r"C:\p\link"), FakeKind::Link, 1);
    let relisted = look(&mut host, &mut session, ROOT);
    let link = relisted.listing.iter().find(|node| node.name == "link");
    let link = link.expect("listed").id;
    session.toggle(link, NodeKind::Blocked, &mut host);
    assert!(host.0.store.look(host.0.root, link).is_none());
    assert_eq!(followed(&session), [""]);
}
