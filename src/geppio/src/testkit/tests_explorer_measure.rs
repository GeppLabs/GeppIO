//! Measurements of the Explorer's listing, run on demand and never in the checks: they write
//! tens of thousands of files and print numbers, which mean something only on a machine at
//! rest. Each removes what it made.
//!
//! ```sh
//! cargo test --locked -p geppio --bin geppio measure_ -- --ignored --nocapture --test-threads=1
//! ```
//!
//! - `measure_listing_per_entry`: the microseconds per entry of a folder of 20,000 files,
//!   split into enumeration, inspection and the rest (the folder's two revalidations and the
//!   commit): as the application lists it, through the folder's handle; and, for comparison,
//!   through the standard library with one open per entry (where a folder cannot list by its
//!   handle) and with two (the standard metadata, then the identity).
//! - `measure_node_bytes`: the private bytes per held node of the grant and of the session
//!   (its index; the listing is the grant's, shared), at depths 2, 6 and 12 below the volume
//!   root, over an in-memory volume; `measure_worst_node_bytes`: the same for names of 255
//!   characters 31 levels below the volume root; `measure_held_bytes_at_the_limits`: the
//!   bytes per node of names of three-byte characters and of a root 4,000 levels deep, and a
//!   larger folder of each listed whole, with the peak while it listed.
//! - `measure_a_huge_listing`: the private bytes while a folder of 200,000 files lists, at
//!   its peak, after a stop and after a ceiling set to 100,000 refused it; then for one of 99,000
//!   files listed whole through a session: the peak while it lists, what is held once it
//!   committed, and after a refresh that changed the listing while the window's copy of the
//!   session kept the old one.
//! - `measure_a_listing_s_end_on_the_interface_thread`: the time the window takes a listing
//!   of 20,000 files (the session and the tree's sync), then draws it.
//! - `measure_a_write_in_a_large_folder`: files created and renamed in a folder of 20,000
//!   files, then of 99,000, unchanged and changed by another program just before: the
//!   operation, the window taking its result, and the frame.
//! - `measure_the_grant_at_its_limits` (in `ceiling`): the grant full, by its count and by its
//!   bytes, listed and listed again, and refusing a folder by each, over an in-memory volume:
//!   the time, the peak and what stays; then the time a save waits for it to look for a file it
//!   does not hold.
//! - `measure_many_unfolded_folders` (in `following`): a thousand folders unfolded: what telling
//!   which ones to follow takes, a look at each while nothing changed in them, and comparing the
//!   changes of a program that writes in all of them.
use std::sync::Arc;
use std::time::{Duration, Instant};

use geppio_core::explorer::listing::{Stat, StatKind};
use geppio_core::explorer::session::{ExplorerBridge, ExplorerSession};
use geppio_core::explorer::{
    DirectoryStore, ExplorerError, ExplorerFs, ExplorerNode, FileId, Flow, Listed, NodeId,
};
use geppio_fs::ListedName;

use super::Profile;
use crate::host_fs::{HostFs, file_id, one_open_each, verbatim};

mod ceiling;
#[cfg(windows)]
mod following;

/// The process's private bytes now.
fn private_bytes() -> u64 {
    geppio_platform::process_memory().map_or(0, |memory| memory.private_bytes)
}

/// `count` empty files `f000000.txt`… in a new folder `name` of `profile`.
fn files(profile: &Profile, name: &str, count: usize) -> String {
    let folder = profile.0.join(name);
    std::fs::create_dir(&folder).expect("a measured folder");
    for i in 0..count {
        std::fs::File::create(folder.join(format!("f{i:06}.txt"))).expect("a measured file");
    }
    folder.to_str().expect("a Unicode path").to_owned()
}

/// An entry inspected with two opens per entry (the standard metadata, then the identity),
/// for comparison.
fn two_opens(path: &str) -> Result<Option<Stat>, ExplorerError> {
    let path = verbatim(path)?;
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ExplorerError::Unavailable),
    };
    let kind = match meta.file_type() {
        kind if kind.is_symlink() => StatKind::Link,
        kind if kind.is_dir() => StatKind::Directory,
        _ => StatKind::File,
    };
    let id = geppio_platform::file_identity(&path).ok_or(ExplorerError::Unavailable)?;
    Ok(Some(Stat {
        kind,
        links: u64::from(id.links),
        identity: file_id(id),
    }))
}

/// How a measured listing learns what its entries are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Way {
    /// As the application lists: by their names, through the folder's handle.
    #[default]
    ByHandle,
    /// Through the standard library, with one open per entry.
    OneOpen,
    /// The same with two.
    TwoOpens,
}

/// The host's calls, timed: enumeration (opening the folder, each name) and inspection (each
/// entry), in one of the ways to inspect; every page may stop the listing (`stop_at`) and
/// reads the private bytes (`peak`).
#[derive(Default)]
struct Timed {
    way: Way,
    enumeration: Duration,
    inspection: Duration,
    stop_at: Option<usize>,
    peak: u64,
}

impl ExplorerFs for Timed {
    type Dir = <HostFs as ExplorerFs>::Dir;
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        HostFs.lstat(path)
    }
    fn lstat_entry(
        &mut self,
        dir: &mut Self::Dir,
        path: &str,
    ) -> Result<Option<Stat>, ExplorerError> {
        let started = Instant::now();
        let stat = match self.way {
            Way::TwoOpens => two_opens(path),
            Way::ByHandle | Way::OneOpen => HostFs.lstat_entry(dir, path),
        };
        self.inspection += started.elapsed();
        stat
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        HostFs.realpath(path)
    }
    fn open_dir(&mut self, path: &str, expected: FileId) -> Result<Self::Dir, ExplorerError> {
        let started = Instant::now();
        let dir = match self.way {
            Way::ByHandle => HostFs.open_dir(path, expected),
            Way::OneOpen | Way::TwoOpens => one_open_each(|| HostFs.open_dir(path, expected)),
        };
        self.enumeration += started.elapsed();
        // Otherwise the numbers would be of another way than the one they stand for.
        let held = matches!(dir, Ok(crate::host_fs::HostDir::Held(_)));
        assert_eq!(held, self.way == Way::ByHandle);
        dir
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        let started = Instant::now();
        let entry = HostFs.next_entry(dir);
        self.enumeration += started.elapsed();
        entry
    }
    fn page(&mut self, listed: usize) -> Flow {
        self.peak = self.peak.max(private_bytes());
        match self.stop_at {
            Some(at) if listed >= at => Flow::Stop,
            _ => Flow::Continue,
        }
    }
}

fn micros(duration: Duration, entries: usize) -> f64 {
    duration.as_secs_f64() * 1e6 / entries as f64
}

#[test]
#[ignore = "a measurement: writes 20,000 files and prints numbers"]
fn measure_listing_per_entry() {
    const ENTRIES: usize = 20_000;
    let profile = Profile::create();
    let folder = files(&profile, "folder", ENTRIES);
    for run in 0..3 {
        for way in [Way::TwoOpens, Way::OneOpen, Way::ByHandle] {
            let mut store = DirectoryStore::new();
            let root = store.select(&folder, &mut HostFs).expect("the folder").id;
            let mut fs = Timed {
                way,
                ..Timed::default()
            };
            let started = Instant::now();
            let listed = store.list(root, root, &mut fs).expect("listed whole");
            let total = started.elapsed();
            assert_eq!(listed.len(), ENTRIES);
            let rest = total - fs.enumeration - fs.inspection;
            println!(
                "run {run}, {way:?}: {:.2} us per entry: enumeration {:.2}, inspection {:.2}, \
                 revalidation and commit {:.2}",
                micros(total, ENTRIES),
                micros(fs.enumeration, ENTRIES),
                micros(fs.inspection, ENTRIES),
                micros(rest, ENTRIES),
            );
        }
    }
}

/// An in-memory volume whose folder `folder` holds `entries` files with identities as long
/// as real ones and names of `name` characters at least, padded with `glyph`; every other path
/// is a folder.
struct Synthetic {
    folder: String,
    entries: usize,
    name: usize,
    glyph: char,
}

/// An identity whose text is as long as a real one's.
fn identity(index: u64) -> FileId {
    FileId {
        volume: 2_735_401_234,
        index: 1_125_899_906_842_624 + index,
        created: 133_456_789_012_345_678,
    }
}

impl ExplorerFs for Synthetic {
    type Dir = std::ops::Range<usize>;
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        let index = path.len() as u64;
        Ok(Stat {
            kind: StatKind::Directory,
            links: 1,
            identity: identity(index),
        })
    }
    fn lstat_entry(
        &mut self,
        _: &mut Self::Dir,
        path: &str,
    ) -> Result<Option<Stat>, ExplorerError> {
        let index = path
            .bytes()
            .fold(0_u64, |h, b| h.wrapping_mul(31) ^ u64::from(b));
        Ok(Some(Stat {
            kind: StatKind::File,
            links: 1,
            identity: identity(index % 1_000_000_000),
        }))
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        Ok(path.to_owned())
    }
    fn open_dir(&mut self, path: &str, _: FileId) -> Result<Self::Dir, ExplorerError> {
        Ok(if path == self.folder {
            0..self.entries
        } else {
            0..0
        })
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        let i = dir.next()?;
        let pad = self.name.saturating_sub(21);
        let pad: String = std::iter::repeat_n(self.glyph, pad).collect();
        Some(Ok(ListedName::Text(format!("source-file-{i:06}.rs{pad}"))))
    }
}

/// The session's bridge over a grant on the volume `fs`, whose root is `folder`.
struct Over<'a, F: ExplorerFs> {
    store: &'a mut DirectoryStore,
    fs: &'a mut F,
    folder: String,
}

impl<F: ExplorerFs> ExplorerBridge for Over<'_, F> {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        self.store.select(&self.folder, self.fs).map(Some)
    }
    fn list(&mut self, root: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        self.store.list(root, id, self.fs)
    }
    fn release(&mut self, root: NodeId) -> Result<(), ExplorerError> {
        self.store.release(root)
    }
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_node_bytes() {
    const ENTRIES: usize = 30_000;
    // Every grant and session stays held to the end, so each measurement takes memory the
    // process did not have before rather than memory an earlier one gave back.
    let mut kept = Vec::new();
    for run in 0..3 {
        for depth in [2_usize, 6, 12] {
            // The folder one level above the nodes: `C:\folder01\folder02…`.
            let folder = (1..depth).fold("C:".to_owned(), |path, level| {
                format!("{path}\\folder{level:02}")
            });
            let mut fs = Synthetic {
                folder: folder.clone(),
                entries: ENTRIES,
                name: 0,
                glyph: 'x',
            };
            let mut store = DirectoryStore::new();
            let before = private_bytes();
            let root = store.select(&folder, &mut fs).expect("the folder").id;
            store.list(root, root, &mut fs).expect("listed whole");
            let grant = private_bytes();
            let mut session = ExplorerSession::new();
            session.select(&mut Over {
                store: &mut store,
                fs: &mut fs,
                folder: folder.clone(),
            });
            let both = private_bytes();
            assert_eq!(store.retained(), ENTRIES + 1);
            let per = |bytes: u64| bytes as f64 / ENTRIES as f64;
            println!(
                "depth {depth}, run {run}: the grant {:.0} bytes per node, the session {:.0}, \
                 together {:.0}",
                per(grant.saturating_sub(before)),
                per(both.saturating_sub(grant)),
                per(both.saturating_sub(before)),
            );
            kept.push((store, session));
        }
    }
}

/// The private bytes of a grant and its session, per node, for `entries` files of `name`
/// characters in the folder `folder`; everything measured stays held in `kept`.
fn node_bytes(
    folder: &str,
    (entries, name): (usize, usize),
    kept: &mut Vec<(DirectoryStore, ExplorerSession)>,
) -> (f64, f64) {
    let mut fs = Synthetic {
        folder: folder.to_owned(),
        entries,
        name,
        glyph: 'x',
    };
    let mut store = DirectoryStore::new();
    let before = private_bytes();
    let root = store.select(folder, &mut fs).expect("the folder").id;
    store.list(root, root, &mut fs).expect("listed whole");
    let grant = private_bytes();
    let mut session = ExplorerSession::new();
    session.select(&mut Over {
        store: &mut store,
        fs: &mut fs,
        folder: folder.to_owned(),
    });
    let both = private_bytes();
    assert_eq!(store.retained(), entries + 1);
    kept.push((store, session));
    let per = |bytes: u64| bytes as f64 / entries as f64;
    (
        per(grant.saturating_sub(before)),
        per(both.saturating_sub(grant)),
    )
}

/// The worst case the limits allow a node: names of 255 characters, 31 levels below the volume
/// root (the deepest a listed folder's entry is), a folder of 3,000 of them at the bottom.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_worst_node_bytes() {
    let mut kept = Vec::new();
    let component = "n".repeat(255);
    let folder = (0..30).fold("C:".to_owned(), |path, _| format!("{path}\\{component}"));
    for run in 0..3 {
        let (grant, session) = node_bytes(&folder, (3_000, 255), &mut kept);
        println!(
            "worst case, run {run}: the grant {grant:.0} bytes per node, the session {session:.0}, \
             together {:.0}",
            grant + session
        );
    }
}

/// The bytes a node holds at the limits of names and paths: names of 255 characters of three
/// bytes each 31 levels below the volume root, and a root 4,000 one-letter levels below it.
/// For each, the private bytes per node of a folder, then a larger folder, with the peak while
/// it listed: the root's path and chain are held once, so both fit in the byte budget whatever
/// the root's depth.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_held_bytes_at_the_limits() {
    use geppio_core::explorer::limits::HELD_BYTES;
    // A character of three bytes in UTF-8 (U+4E2D).
    let three = char::from_u32(0x4e2d).unwrap_or('x');
    let wide: String = std::iter::repeat_n(three, 255).collect();
    let cases = [
        (
            "names of 255 three-byte characters, 31 levels deep",
            (0..30).fold("C:".to_owned(), |path, _| format!("{path}\\{wide}")),
            (2_000, 20_000),
            (255, three),
        ),
        (
            "a root 4,000 levels below the volume root",
            (0..4_000).fold("C:".to_owned(), |path, _| format!("{path}\\a")),
            (400, 3_000),
            (0, 'x'),
        ),
    ];
    let mut kept = Vec::new();
    for (what, folder, (small, large), (name, glyph)) in cases {
        let mut fs = Synthetic {
            folder: folder.clone(),
            entries: small,
            name,
            glyph,
        };
        let mut store = DirectoryStore::new();
        let before = private_bytes();
        let root = store.select(&folder, &mut fs).expect("the folder").id;
        store.list(root, root, &mut fs).expect("within the budget");
        let held = private_bytes().saturating_sub(before);
        let counted = store.held_bytes();
        kept.push(store);
        println!(
            "{what}: {small} nodes, {:.0} private bytes per node, {:.0} counted per node",
            held as f64 / small as f64,
            counted as f64 / small as f64
        );
        fs.entries = large;
        let mut store = DirectoryStore::new();
        let root = store.select(&folder, &mut fs).expect("the folder").id;
        let before = private_bytes();
        let mut peak = before;
        let mut sampled = Sampled {
            fs: &mut fs,
            peak: &mut peak,
        };
        let listed = store.list(root, root, &mut sampled);
        assert_eq!(listed.map(|nodes| nodes.len()), Ok(large));
        let mb = |bytes: u64| bytes as f64 / 1_048_576.0;
        println!(
            "{what}: {large} nodes held, {:.1} MiB counted of the budget of {:.0}; peak while \
             listing +{:.1} MB, after +{:.1} MB",
            mb(store.held_bytes() as u64),
            mb(HELD_BYTES as u64),
            mb(peak.saturating_sub(before)),
            mb(private_bytes().saturating_sub(before))
        );
    }
}

/// The in-memory volume, the private bytes read at every page.
struct Sampled<'a> {
    fs: &'a mut Synthetic,
    peak: &'a mut u64,
}

impl ExplorerFs for Sampled<'_> {
    type Dir = <Synthetic as ExplorerFs>::Dir;
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        self.fs.lstat(path)
    }
    fn lstat_entry(
        &mut self,
        dir: &mut Self::Dir,
        path: &str,
    ) -> Result<Option<Stat>, ExplorerError> {
        self.fs.lstat_entry(dir, path)
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        self.fs.realpath(path)
    }
    fn open_dir(&mut self, path: &str, expected: FileId) -> Result<Self::Dir, ExplorerError> {
        self.fs.open_dir(path, expected)
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        self.fs.next_entry(dir)
    }
    fn page(&mut self, _: usize) -> Flow {
        *self.peak = (*self.peak).max(private_bytes());
        Flow::Continue
    }
}

#[test]
#[ignore = "a measurement: writes 200,000 files and prints numbers"]
fn measure_a_huge_listing() {
    const ENTRIES: usize = 200_000;
    let profile = Profile::create();
    let started = Instant::now();
    let folder = files(&profile, "huge", ENTRIES);
    println!(
        "200,000 files written in {:.1} s",
        started.elapsed().as_secs_f64()
    );
    for (run, stop_at) in [(0, Some(99_840)), (0, None), (1, Some(99_840)), (1, None)] {
        let mut store = DirectoryStore::new().with_ceiling(100_000);
        let root = store.select(&folder, &mut HostFs).expect("the folder").id;
        let before = private_bytes();
        let mut fs = Timed {
            stop_at,
            ..Timed::default()
        };
        let started = Instant::now();
        let listed = store.list(root, root, &mut fs);
        let took = started.elapsed();
        let after = private_bytes();
        let expected = if stop_at.is_some() {
            ExplorerError::Canceled
        } else {
            ExplorerError::Limit
        };
        assert_eq!(listed.map(|nodes| nodes.len()), Err(expected));
        assert_eq!(store.retained(), 1, "nothing held");
        let mb = |bytes: u64| bytes as f64 / 1_048_576.0;
        println!(
            "run {run}, {}: before {:.1} MB, peak {:.1} MB (+{:.1}), after {:.1} MB (+{:.1}), \
             {:.2} s",
            if stop_at.is_some() {
                "stopped at 99,840"
            } else {
                "refused at the ceiling"
            },
            mb(before),
            mb(fs.peak),
            mb(fs.peak.saturating_sub(before)),
            mb(after),
            mb(after.saturating_sub(before)),
            took.as_secs_f64(),
        );
    }
    // A folder of 99,000 files listed whole, through a session whose copy the window keeps:
    // the peak while it lists, what is held once the listing committed (the listing both
    // share and what each keeps beside it), and once a refresh changed the listing while the
    // window's copy still holds the old one.
    let folder = files(&profile, "whole", 99_000);
    let mb = |bytes: u64| bytes as f64 / 1_048_576.0;
    let before = private_bytes();
    let mut store = DirectoryStore::new();
    let mut fs = Timed::default();
    let mut session = ExplorerSession::new();
    let started = Instant::now();
    session.select(&mut Over {
        store: &mut store,
        fs: &mut fs,
        folder: folder.clone(),
    });
    let took = started.elapsed();
    let committed = private_bytes();
    let peak = fs.peak;
    assert_eq!(store.retained(), 99_001);
    let window = session.clone();
    std::fs::File::create(std::path::Path::new(&folder).join("one-more.txt")).expect("a file");
    session.refresh(&mut Over {
        store: &mut store,
        fs: &mut fs,
        folder: folder.clone(),
    });
    let refreshed = private_bytes();
    drop((window, session, store));
    let after = private_bytes();
    println!(
        "99,000 files listed whole in {:.2} s: before {:.1} MB, peak while listing {:.1} MB \
         (+{:.1}), committed {:.1} MB (+{:.1}), refreshed with the window's copy {:.1} MB \
         (+{:.1}), all dropped {:.1} MB (+{:.1})",
        took.as_secs_f64(),
        mb(before),
        mb(peak),
        mb(peak.saturating_sub(before)),
        mb(committed),
        mb(committed.saturating_sub(before)),
        mb(refreshed),
        mb(refreshed.saturating_sub(before)),
        mb(after),
        mb(after.saturating_sub(before)),
    );
}

/// Files made and renamed from the Explorer in a large folder, their rows the first of the folder
/// and then the last, with the folder unchanged since its last listing and after another program
/// added a file: how long the operation runs in the background, how many times it lists the folder,
/// how long the interface's thread takes its result (the session and the tree), and how long the
/// window needs until it is at rest again, the frame included.
#[gpui::test]
#[ignore = "a measurement: writes 119,000 files and prints numbers"]
fn measure_a_write_in_a_large_folder(cx: &mut gpui::TestAppContext) {
    use std::sync::Mutex;

    use geppio_core::explorer::Mutation::{CreateFile, RenameFile};
    use geppio_core::workspace::OpenTabs;

    use super::tests_explorer::showing;
    use crate::explorer_fs::{Held, Op, Outcome, run};
    use crate::explorer_listing::Listing;
    use crate::workspace_fs::Memory;

    let profile = Profile::create();
    let protected = [profile.0.with_extension("profile")];
    let ms = |started: Instant| started.elapsed().as_secs_f64() * 1e3;
    for count in [20_000, 99_000] {
        let folder = files(&profile, &format!("of-{count}"), count);
        let step = |op: Op, session: ExplorerSession, held: Held| -> (Outcome, usize) {
            let listing = Listing::new(1, Arc::default());
            let open = OpenTabs::default();
            let outcome = run(op, session, held, &protected, &open, &listing);
            (outcome, listing.opened())
        };
        let held = Held {
            store: DirectoryStore::new(),
            memory: Arc::new(Mutex::new(Memory::new(None, None))),
        };
        let pick = Op::Select(Ok(folder.clone()));
        let (mut o, _) = step(pick, ExplorerSession::new(), held);
        let root = o.session.root().expect("the folder").id;
        let mut app = showing(cx, o.session.clone());
        for (outside, n) in [(false, 0), (false, 1), (false, 2), (true, 3), (true, 4)] {
            // The file made is renamed: from the first place to the last, then to the first.
            for (operation, name) in [
                (CreateFile, format!("a{n}.txt")),
                (RenameFile, format!("z{n}.txt")),
                (RenameFile, format!("b{n}.txt")),
            ] {
                if outside {
                    let path = std::path::Path::new(&folder).join(format!("{name}-other"));
                    std::fs::File::create(path).expect("another program's file");
                } else {
                    // The folder rests, and is listed so.
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    (o, _) = step(Op::Refresh, o.session, o.held);
                }
                let made = o.session.focus().filter(|_| operation == RenameFile);
                let op = Op::Mutate {
                    operation,
                    node: made.unwrap_or(root),
                    parent: made.map(|_| root),
                    name: name.clone(),
                    bound: Vec::new(),
                };
                let before = o.session.clone();
                app.update(|wb, _, _| wb.explorer.update(None, |s| s.replace_with(before)));
                let started = Instant::now();
                let (after, listed) = step(op, o.session, o.held);
                let wrote = ms(started);
                assert!(after.written.is_some(), "{name}: written");
                let times = if outside { 1..=2 } else { 0..=0 };
                assert!(times.contains(&listed), "{name}: {listed} listings");
                let next = after.session.clone();
                let started = Instant::now();
                let taken = app.update(|wb, _, cx| {
                    let started = Instant::now();
                    wb.explorer.update(None, |s| s.replace_with(next));
                    cx.notify();
                    ms(started)
                });
                println!(
                    "{count} files, {}, {name} {}: the operation {wrote:.2} ms ({listed} \
                     listings), the interface's thread takes it in {taken:.2} ms, at rest again \
                     after {:.2} ms",
                    if outside {
                        "changed just before"
                    } else {
                        "unchanged"
                    },
                    if operation == RenameFile {
                        "renamed"
                    } else {
                        "made"
                    },
                    ms(started)
                );
                o = after;
            }
        }
    }
}

/// The interface thread's part of a listing's end: the session taking a folder of 20,000
/// files and the tree following it (one sync, the tree asking about the folder's rows), then
/// the frame that shows it.
#[gpui::test]
#[ignore = "a measurement: prints numbers"]
fn measure_a_listing_s_end_on_the_interface_thread(cx: &mut gpui::TestAppContext) {
    use geppio_core::explorer::NodeKind;
    use std::collections::HashMap;

    use super::tests_explorer::{Memory, node, showing};
    for run in 0..3 {
        let root = node(1, "project".into(), NodeKind::Directory);
        let big = node(2, "big".into(), NodeKind::Directory);
        let file = |i: u64| node(100 + i, format!("f{i:05}.txt"), NodeKind::File);
        let listings = HashMap::from([
            (NodeId(1), vec![big]),
            (NodeId(2), (0..20_000).map(file).collect()),
        ]);
        let mut memory = Memory { root, listings };
        let mut session = ExplorerSession::new();
        session.select(&mut memory);
        // The listing as the operation hands it over, then the window taking it.
        let mut next = session.clone();
        next.toggle(NodeId(2), NodeKind::Directory, &mut memory);
        let mut app = showing(cx, session);
        let started = Instant::now();
        app.update(|wb, _, _| wb.explorer.update(None, |s| s.replace_with(next)));
        let taken = started.elapsed();
        let started = Instant::now();
        app.update(|_, window, _| window.refresh());
        let drawn = started.elapsed();
        println!(
            "run {run}: the session and the tree take 20,000 rows in {:.2} ms, the next frame \
             draws in {:.2} ms",
            taken.as_secs_f64() * 1e3,
            drawn.as_secs_f64() * 1e3
        );
    }
}
