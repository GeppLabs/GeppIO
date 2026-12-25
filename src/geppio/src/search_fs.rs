//! The project search's and Quick Open's operating-system side: the read-only calls of
//! [`ScanFs`] and [`ReadFs`] over the Explorer's grant, the two scans and the two opens. Every
//! function blocks and runs off the UI thread; paths stay here and in the job, never in the UI.
//!
//! - **Inspect** is the Explorer's `inspectExplorerPath` ([`store::inspect`]): every
//!   ancestor up to the volume a plain directory, no link or junction, a single-link
//!   regular file for a file, the canonical spelling equal but for case. The walk inspects the
//!   folders, before and after each listing and on the way of a long one, and a reader the folder
//!   it reads in; the files are inspected by their opening.
//! - **Enumerate** lists the very folder that was inspected, as the Explorer does
//!   ([`HostFs`]): opened as itself and checked on its handle, so another folder at its path,
//!   or a link in its place, is refused before its first name. The names come first, `.git`
//!   included, with no question about any: a symbolic link, a junction or any other reparse
//!   point is [`EntryKind::Other`] (skipped and counted), by what the folder keeps of it, which
//!   can be late. Such a kind only chooses whether an entry is asked about.
//! - **Status** is what the entry is, its links and its identity, as the Explorer's listing asks
//!   them: by its name inside the open folder, without opening it, or, where a folder cannot
//!   answer, by one open of the entry as itself. It decides whether the walk goes to the entry,
//!   and its identity continues the folder's chain.
//! - **Read**: the file is opened as itself by its name in the open folder, with no path to
//!   resolve ([`geppio_platform::FolderListing::open_read`]). Before a byte of it is read, the
//!   open file says that it is the one that was listed, with one name, kept in this computer and
//!   no larger than a search reads; and it says the same once it was read whole ([`whole`]).
//!   Where a folder does not list through its handle, the file is opened by its path, which is
//!   inspected and asked about before and after ([`by_path`]). The decoding is strict
//!   ([`codec::decode`]: UTF-8, the BOM removed, no binary controls). The witness, only of a file
//!   with a match, keeps the stamp, the size and the SHA-256 of the bytes.
//! - **Open** a match or an inventoried file: the root revalidated through the grant, the
//!   file's chain compared with the one the scan froze, the document read through
//!   [`document_fs::open`] (its own guarded read), and, for a match, the read compared with
//!   the scan's witness (stamp, size and digest).
use std::fs::File;
use std::io::Read as _;

use geppio_core::digest;
use geppio_core::document::{DocumentError, codec};
use geppio_core::explorer::listing::Stat;
use geppio_core::explorer::store;
use geppio_core::explorer::{ExplorerFs as _, FileId, NodeId, RootGrant};
use geppio_core::host::Expect;
use geppio_core::search::inside_git;
use geppio_core::search::scan::{self, Entry, EntryKind, Halt, Listed, QuickJob, ReadFs, ScanFs};
use geppio_fs::path::native as paths;
use geppio_platform::Stamp;

use crate::document_fs::{self, Opened};
use crate::host_fs::{HostDir, HostFs, file_id, verbatim};

/// What a search read froze about a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Witness {
    pub stamp: Stamp,
    pub size: u64,
    pub digest: [u8; 32],
}

/// A content search job of this host.
pub type SearchJob = scan::SearchJob<Witness>;

/// A match's file: its path, frozen chain and witness.
pub type Target = scan::FileTarget<Witness>;

/// The host file system for the traversal and for each of its readers.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostScanFs;

/// What an entry looks like in its folder, by the attributes the folder keeps of it: links,
/// junctions and other reparse points are never a directory or a file here.
fn listed_kind(attributes: u32) -> EntryKind {
    if attributes & geppio_platform::REPARSE_POINT != 0 {
        EntryKind::Other
    } else if attributes & geppio_platform::DIRECTORY != 0 {
        EntryKind::Directory
    } else {
        EntryKind::File
    }
}

impl ScanFs for HostScanFs {
    type Dir = HostDir;

    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt> {
        store::inspect(path, expect, &mut HostFs)
            .map(|evidence| evidence.chain)
            .map_err(|_| Halt::Skip)
    }

    fn open_dir(&mut self, path: &str, chain: &str) -> Result<Self::Dir, Halt> {
        let expected = FileId::first_of(chain).ok_or(Halt::Skip)?;
        HostFs.open_dir(path, expected).map_err(|_| Halt::Skip)
    }

    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<Entry, Halt>> {
        let name = HostFs.next_entry(dir)?.map_err(|_| Halt::Skip);
        let kind = listed_kind(dir.listed_attributes());
        Some(name.map(|name| Entry { name, kind }))
    }

    fn lstat_entry(&mut self, dir: &mut Self::Dir, path: &str) -> Result<Option<Stat>, Halt> {
        HostFs.lstat_entry(dir, path).map_err(|_| Halt::Skip)
    }
}

impl ReadFs for HostScanFs {
    type Witness = Witness;

    fn read(
        &mut self,
        dir: &mut HostDir,
        file: &Listed<'_>,
        most: u64,
        look: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<Witness>, Halt> {
        let (bytes, status) = match dir {
            HostDir::Held(folder) => {
                let open = folder.open_read(file.name).ok_or(Halt::Skip)?;
                whole(open, file.identity, most)?
            }
            HostDir::Named(..) => by_path(file, most)?,
        };
        let decoded = codec::decode(&bytes).map_err(|_| Halt::Skip)?;
        Ok(look(&decoded.text).then(|| Witness {
            stamp: status.stamp,
            size: status.size,
            digest: digest::sha256(&bytes),
        }))
    }
}

/// The chain of `path` as a file, or a skip.
pub(crate) fn file_chain(path: &str) -> Result<String, Halt> {
    HostScanFs.inspect(path, Expect::File)
}

/// Goes on where `ok`, and skips the file otherwise.
fn only(ok: bool) -> Result<(), Halt> {
    ok.then_some(()).ok_or(Halt::Skip)
}

/// Whether what `status` describes may be read: the file `listed`, with that one name, kept here
/// and of no more than `most` bytes.
fn readable(status: &geppio_platform::Status, listed: FileId, most: u64) -> bool {
    const ELSEWHERE: u32 = geppio_platform::NOT_LOCAL | geppio_platform::DIRECTORY;
    let stamp = status.stamp;
    file_id(stamp.identity) == listed
        && stamp.identity.links == 1
        && stamp.attributes & ELSEWHERE == 0
        && status.size <= most
}

/// What the open `file` holds, once it says that it is the one `listed`; and its status, which is
/// the same after the read.
fn whole(
    mut file: File,
    listed: FileId,
    most: u64,
) -> Result<(Vec<u8>, geppio_platform::Status), Halt> {
    let status = geppio_platform::handle_status(&file).ok_or(Halt::Skip)?;
    only(readable(&status, listed, most))?;
    let size = usize::try_from(status.size).map_err(|_| Halt::Skip)?;
    let mut bytes = vec![0; size];
    file.read_exact(&mut bytes).map_err(|_| Halt::Skip)?;
    #[cfg(all(test, windows))]
    tests_reads::meanwhile(tests_reads::Moment::Read);
    only(geppio_platform::handle_status(&file) == Some(status))?;
    Ok((bytes, status))
}

/// [`whole`] for a file that is opened by its path, which leads to it, through the same folders,
/// before the open, before the read and at the end. What the path says of it is the same all
/// along, and the last inspection comes between two of those questions. The folders above it are
/// inspected first, from the drive down, so that no question goes through a link; then the object
/// itself is asked, so that one that is kept elsewhere is refused before its path is resolved.
fn by_path(file: &Listed<'_>, most: u64) -> Result<(Vec<u8>, geppio_platform::Status), Halt> {
    let (path, chain) = (file.path(), file.chain());
    let target = verbatim(&path).map_err(|_| Halt::Skip)?;
    let leads = || file_chain(&path).is_ok_and(|now| now == chain);
    let there = || geppio_platform::file_status(&target).ok().flatten();
    let folder = HostScanFs.inspect(file.folder.path, Expect::Directory)?;
    only(folder == file.folder.chain)?;
    let before = there().ok_or(Halt::Skip)?;
    only(readable(&before, file.identity, most))?;
    #[cfg(all(test, windows))]
    tests_reads::meanwhile(tests_reads::Moment::Asked);
    only(leads())?;
    let open = geppio_platform::open_read(&target, true).map_err(|_| Halt::Skip)?;
    only(leads())?;
    let (bytes, status) = whole(open, file.identity, most)?;
    let same = || there() == Some(before);
    only(status == before && same() && leads() && same())?;
    Ok((bytes, status))
}

/// The revalidated root folder and its frozen chain (`directories.folder(job.root)`) through
/// the root-only copy of the grant; a root at or beneath `.git` is refused (`scope`), for
/// both jobs and both opens.
pub(crate) fn root_of(grant: &RootGrant, root: NodeId) -> Option<(String, String)> {
    let folder = grant.folder(root, &mut HostFs).ok()?;
    if inside_git(&folder) {
        return None;
    }
    let (_, chain) = grant.descriptor()?;
    Some((folder, chain.to_owned()))
}

/// Runs a content search to its end (on a background thread, with its readers on threads of their
/// own). A job revoked or canceled before it starts touches nothing.
pub fn run_search(job: &SearchJob, grant: &RootGrant, root: NodeId) {
    if job.running().is_err() {
        return;
    }
    let folder = root_of(grant, root);
    let folder = folder.as_ref().map(|(p, c)| (p.as_str(), c.as_str()));
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    job.run(&mut HostScanFs, vec![HostScanFs; readers(threads)], folder);
}

/// How many files a search reads at a time where the processor does `threads` things at once: as
/// many as half of them, four at most, and the walk goes on beside them. The rest stays for the
/// window and for other programs.
fn readers(threads: usize) -> usize {
    (threads / 2).clamp(1, 4)
}

/// Runs a Quick Open inventory to its end (on a background thread). A job revoked before it
/// starts touches nothing.
pub fn run_inventory(job: &QuickJob, grant: &RootGrant, root: NodeId) {
    if job.running().is_err() {
        return;
    }
    let folder = root_of(grant, root);
    let folder = folder.as_ref().map(|(p, c)| (p.as_str(), c.as_str()));
    job.run(&mut HostScanFs, folder);
}

/// Why an open was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenFailure {
    /// The root no longer validates: the job's results are revoked.
    Expired,
    /// The file changed since the scan, or is no longer the inspected one.
    Stale,
    /// The document read refused (Quick Open reports its message).
    Document(DocumentError),
}

/// A file read for the editor and its names below the root.
pub type Found = (Opened, Vec<String>);

/// `SearchStore.open`: the root, the file's chain, the read bound to the scan's frozen chain
/// (its handle is the scanned object before a byte is read) and the witness.
pub fn open_match(grant: &RootGrant, root: NodeId, target: &Target) -> Result<Found, OpenFailure> {
    let (folder, _) = root_of(grant, root).ok_or(OpenFailure::Expired)?;
    let (path, chain, witness) = &**target;
    if file_chain(path).map_err(|_| OpenFailure::Stale)? != *chain {
        return Err(OpenFailure::Stale);
    }
    let opened = document_fs::open_frozen(path, chain).map_err(|_| OpenFailure::Stale)?;
    let evidence = &opened.evidence;
    let same = evidence.chain == *chain
        && evidence.stamp == witness.stamp
        && evidence.size == witness.size
        && digest::sha256(&evidence.bytes) == witness.digest;
    if !same {
        return Err(OpenFailure::Stale);
    }
    let names = document_fs::names_below(&folder, path).ok_or(OpenFailure::Stale)?;
    root_of(grant, root).ok_or(OpenFailure::Expired)?;
    Ok((opened, names))
}

/// `QuickOpenStore.open`: the root, the path the inventory named, and the read bound to the
/// inventoried chain (its handle is the inventoried object before a byte is read).
pub fn open_inventoried(
    grant: &RootGrant,
    root: NodeId,
    file: &str,
    chain: &str,
) -> Result<Found, OpenFailure> {
    let (folder, _) = root_of(grant, root).ok_or(OpenFailure::Expired)?;
    let mut path = folder.clone();
    for name in file.split('/') {
        path = paths::join(&path, name);
    }
    if file_chain(&path).map_err(|_| OpenFailure::Stale)? != chain {
        return Err(OpenFailure::Stale);
    }
    let opened = document_fs::open_granted(&path, chain).map_err(OpenFailure::Document)?;
    let names = document_fs::names_below(&folder, &path).ok_or(OpenFailure::Stale)?;
    root_of(grant, root).ok_or(OpenFailure::Expired)?;
    Ok((opened, names))
}

#[cfg(all(test, windows))]
mod tests_ignored;
#[cfg(all(test, windows))]
mod tests_reads;
#[cfg(test)]
#[cfg(windows)]
mod tests_walk;

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use geppio_core::explorer::DirectoryStore;
    use geppio_core::search::scan::{Job, SystemClock};
    use geppio_core::search::{Filters, SEARCH_LIMITS, Status};
    use std::path::PathBuf;

    use crate::host_fs::one_open_each;
    use crate::testkit::in_place::in_place;

    /// Disposable folders under the canonical temp folder; links made inside are unlinked
    /// (never followed) before the folder is removed.
    pub(super) struct Scratch {
        pub(super) root: PathBuf,
        links: Vec<PathBuf>,
    }

    impl Scratch {
        /// A fresh folder; a setup failure fails the test.
        pub(super) fn new(tag: &str) -> Self {
            let temp = std::fs::canonicalize(std::env::temp_dir()).expect("temp folder");
            let unique = format!(
                "geppio-search-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos()
            );
            let root =
                PathBuf::from(crate::host_fs::plain_path(&temp).expect("drive temp")).join(unique);
            std::fs::create_dir(&root).expect("scratch folder");
            Self {
                root,
                links: Vec::new(),
            }
        }
        pub(super) fn path(&self, relative: &str) -> PathBuf {
            self.root.join(relative)
        }
        pub(super) fn text(&self) -> String {
            self.root.to_str().expect("unicode temp path").to_owned()
        }
        pub(super) fn write(&self, relative: &str, text: &str) {
            let path = self.path(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        /// `mklink /J` or `mklink /H`, recorded for removal.
        pub(super) fn mklink(&mut self, flag: &str, link: &str, target: &str) -> bool {
            let (link, target) = (self.path(link), self.path(target));
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", flag])
                .arg(&link)
                .arg(&target)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if made && flag == "/J" {
                self.links.push(link);
            }
            made
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            for link in self.links.drain(..) {
                let _ = std::process::Command::new("cmd")
                    .args(["/c", "rmdir"])
                    .arg(&link)
                    .status();
                if std::fs::symlink_metadata(&link).is_ok() {
                    return;
                }
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// The root as the Explorer grants it; a temp folder that cannot be granted fails the
    /// test.
    fn select(scratch: &Scratch) -> (DirectoryStore, NodeId) {
        let mut store = DirectoryStore::new();
        let node = store
            .select(&scratch.text(), &mut HostFs)
            .expect("the temp folder is grantable");
        (store, node.id)
    }

    /// The root-only copy of that grant, as the Explorer hands it to search and Quick Open.
    pub(super) fn grant(scratch: &Scratch) -> (RootGrant, NodeId) {
        let (store, root) = select(scratch);
        (store.root_grant(), root)
    }

    /// Removes a folder when the test ends, passed or failed.
    struct Removed(PathBuf);

    impl Drop for Removed {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// `mklink /J link target` with absolute paths; the junction is unlinked by `scratch`.
    fn junction(scratch: &mut Scratch, link: &str, target: &std::path::Path) {
        let link = scratch.path(link);
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        assert!(made, "mklink /J must succeed in the temp folder");
        scratch.links.push(link);
    }

    /// A witness of the file at `path` as a scan would freeze it.
    fn witness_of(path: &str) -> Witness {
        let bytes = std::fs::read(path).unwrap();
        Witness {
            stamp: geppio_platform::file_stamp(&verbatim(path).unwrap()).unwrap(),
            size: bytes.len() as u64,
            digest: digest::sha256(&bytes),
        }
    }

    fn search(store: &RootGrant, root: NodeId, query: &str, case: bool) -> SearchJob {
        let job = Job::search(
            1,
            query,
            case,
            Filters::default(),
            SEARCH_LIMITS,
            Box::new(SystemClock::start()),
        )
        .unwrap();
        run_search(&job, store, root);
        job
    }

    fn files(job: &SearchJob) -> Vec<String> {
        let mut files: Vec<String> = job.batch(0).items.iter().map(|m| m.file.clone()).collect();
        files.dedup();
        files
    }

    #[test]
    fn exclusions_and_case() {
        let scratch = Scratch::new("exclusions");
        scratch.write("LEIA-ME.md", "O valor inicial.\n");
        scratch.write(r"src\main.ts", "return Valor\r\n  valor\n");
        scratch.write(r"node_modules\x\index.js", "valor");
        scratch.write(r"Dist\main.js", "valor");
        scratch.write(r".git\config", "valor");
        scratch.write(".env", "valor");
        scratch.write("bom.txt", "\u{feff}valor");
        scratch.write("bin.dat", "valor\0");
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor", false);
        let page = job.batch(0);
        let mut found = files(&job);
        found.sort();
        assert_eq!(found, [".env", "LEIA-ME.md", "bom.txt", "src/main.ts"]);
        assert_eq!(page.found, 5);
        // The binary file is skipped and counted.
        assert_eq!((page.skipped, page.status), (1, Status::Partial));
        let bom = page.items.iter().find(|m| m.file == "bom.txt").unwrap();
        assert_eq!((bom.line, bom.column), (1, 1));
        let main: Vec<_> = page
            .items
            .iter()
            .filter(|m| m.file == "src/main.ts")
            .collect();
        assert_eq!((main[0].line, main[0].column), (1, 8));
        assert_eq!((main[1].line, main[1].column), (2, 3));
        assert_eq!(search(&store, root, "valor", true).batch(0).found, 4);
    }

    #[test]
    fn junctions_and_hard_links_are_skipped_and_never_followed() {
        let mut scratch = Scratch::new("links");
        let outside = Scratch::new("outside");
        outside.write("segredo.txt", "valor");
        scratch.write("real.txt", "valor");
        scratch.write(r"pasta\interno.txt", "valor");
        junction(&mut scratch, "atalho", &outside.root);
        assert!(
            scratch.mklink("/H", "duplo.txt", "real.txt"),
            "mklink /H must succeed in the temp folder"
        );
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor", false);
        let page = job.batch(0);
        let mut found = files(&job);
        found.sort();
        // Neither the junction's target nor the doubly linked files are read.
        assert_eq!(found, ["pasta/interno.txt"]);
        assert!(page.items.iter().all(|m| !m.file.contains("segredo")));
        // The junction and both links of the hard-linked file are counted.
        assert_eq!(page.skipped, 3);
        assert_eq!(page.status, Status::Partial);
    }

    /// A folder that another program made a junction in its place, and keeps open: the folder it
    /// is in goes on calling it a folder. No job goes through it.
    #[test]
    fn a_folder_made_a_junction_in_its_place_is_never_searched() {
        let outside = Scratch::new("in-place-outside");
        outside.write("segredo.txt", "valor");
        // One project for each job: once something opened the folder and closed it, the folder it
        // is in is late no more.
        for quick in [false, true] {
            let scratch = Scratch::new(if quick { "in-place-quick" } else { "in-place" });
            scratch.write("a.txt", "valor");
            let inside = scratch.path("vazia");
            std::fs::create_dir(&inside).unwrap();
            let (store, root) = grant(&scratch);
            let held = in_place(inside.to_str().unwrap(), &outside.text());
            let mut listed = std::fs::read_dir(&scratch.root).unwrap();
            let late = listed.find_map(|entry| entry.ok().filter(|e| e.file_name() == "vazia"));
            let late = late.unwrap().file_type().unwrap();
            assert!(late.is_dir(), "the control: the listing is late");
            let (found, skipped) = if quick {
                let inventory = Job::quick(1, SEARCH_LIMITS, Box::new(SystemClock::start()));
                run_inventory(&inventory, &store, root);
                let page = inventory.quick_page("txt");
                let files = page.items.iter().map(|(_, file)| file.clone()).collect();
                (files, page.skipped)
            } else {
                let job = search(&store, root, "valor", false);
                (files(&job), job.batch(0).skipped)
            };
            assert_eq!((found, skipped), (vec!["a.txt".to_owned()], 1));
            let led = std::fs::read_dir(&inside).unwrap().count();
            assert_eq!(led, 1, "the control: it leads outside");
            drop(held);
            std::fs::remove_dir(&inside).unwrap();
        }
    }

    /// Whether the folder whose chain is `chain` lists at `path`, through its handle and
    /// through the standard library.
    fn lists(path: &str, chain: &str) -> [bool; 2] {
        let open = || match HostScanFs.open_dir(path, chain) {
            Ok(_) => true,
            Err(halt) => {
                assert_eq!(halt, Halt::Skip);
                false
            }
        };
        [open(), one_open_each(open)]
    }

    #[test]
    fn a_folder_that_is_not_the_one_inspected_is_not_listed() {
        let scratch = Scratch::new("inspected");
        let outside = Scratch::new("inspected-outside");
        outside.write("segredo.txt", "valor");
        let path = scratch.path("pasta");
        let text = path.to_str().unwrap();
        // The same folder, a junction by then.
        std::fs::create_dir(&path).unwrap();
        let chain = HostScanFs.inspect(text, Expect::Directory).unwrap();
        assert_eq!(lists(text, &chain), [true, true], "the control");
        let held = in_place(text, &outside.text());
        let led = std::fs::read_dir(&path).unwrap().count();
        assert_eq!(led, 1, "the control: it leads outside");
        assert_eq!(lists(text, &chain), [false, false], "a junction");
        drop(held);
        std::fs::remove_dir(&path).unwrap();
        // Another folder at its path.
        std::fs::create_dir(&path).unwrap();
        let chain = HostScanFs.inspect(text, Expect::Directory).unwrap();
        std::fs::rename(&path, scratch.path("movida")).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(lists(text, &chain), [false, false], "another folder");
        assert_eq!(lists(text, ""), [false, false], "no chain");
    }

    /// The names and the kinds are the ones the folder keeps, the same in both ways, and no entry
    /// is asked about: the walk has not looked at its name yet.
    #[test]
    fn an_entry_s_kind_comes_with_its_name() {
        let mut scratch = Scratch::new("kinds");
        scratch.write("a.txt", "valor");
        scratch.write(".git/HEAD", "ref");
        scratch.write("src/b.txt", "valor");
        assert!(scratch.mklink("/H", "duplo.txt", "a.txt"));
        assert!(scratch.mklink("/J", "node_modules", "src"));
        let root = scratch.text();
        let chain = HostScanFs.inspect(&root, Expect::Directory).unwrap();
        let kinds = || {
            let mut dir = HostScanFs.open_dir(&root, &chain).unwrap();
            let mut kinds = Vec::new();
            while let Some(entry) = HostScanFs.next_entry(&mut dir) {
                let entry = entry.unwrap();
                kinds.push((entry.name.as_str().unwrap().to_owned(), entry.kind));
            }
            if let HostDir::Held(listing) = &dir {
                assert_eq!(listing.opened(), 0, "no entry is opened");
            }
            (kinds, matches!(dir, HostDir::Held(_)))
        };
        let expected = [
            (".git", EntryKind::Directory),
            ("a.txt", EntryKind::File),
            ("duplo.txt", EntryKind::File),
            ("node_modules", EntryKind::Other),
            ("src", EntryKind::Directory),
        ]
        .map(|(name, kind)| (name.to_owned(), kind));
        assert_eq!(kinds(), (expected.to_vec(), true));
        assert_eq!(one_open_each(kinds), (expected.to_vec(), false));
    }

    #[test]
    fn a_revoked_search_reads_nothing() {
        let scratch = Scratch::new("revoked");
        scratch.write("a.txt", "valor");
        let (store, root) = grant(&scratch);
        let job = Job::search(
            1,
            "valor",
            false,
            Filters::default(),
            SEARCH_LIMITS,
            Box::new(SystemClock::start()),
        )
        .unwrap();
        job.revoke();
        run_search(&job, &store, root);
        assert_eq!(
            (job.batch(0).found, job.batch(0).status),
            (0, Status::Running)
        );
    }

    #[test]
    fn a_search_reads_half_as_many_files_at_a_time_as_the_processor_does_things() {
        let chosen = [1, 2, 3, 4, 8, 64].map(readers);
        assert_eq!(chosen, [1, 1, 1, 2, 4, 4]);
    }

    #[test]
    fn root_revocation_and_replacement() {
        let scratch = Scratch::new("root");
        scratch.write("a.txt", "valor");
        let (mut whole, root) = select(&scratch);
        let store = whole.root_grant();
        let job = search(&store, root, "valor", false);
        let (_, target) = job.target(job.batch(0).items[0].id).unwrap();
        // The grant goes: the scan fails and the match no longer opens.
        let mut gone = whole.clone();
        gone.revoke();
        let revoked = gone.root_grant();
        let failed = search(&revoked, root, "valor", false);
        assert_eq!(failed.progress().status, Status::Failed);
        assert_eq!(
            open_match(&revoked, root, &target).err(),
            Some(OpenFailure::Expired)
        );
        // The root folder replaced by another one with the same name.
        let moved = scratch.root.with_extension("old");
        let _moved = Removed(moved.clone());
        std::fs::rename(&scratch.root, &moved).unwrap();
        std::fs::create_dir(&scratch.root).unwrap();
        std::fs::write(scratch.path("a.txt"), "valor").unwrap();
        assert_eq!(
            open_match(&store, root, &target).err(),
            Some(OpenFailure::Expired)
        );
        assert_eq!(
            search(&store, root, "valor", false).progress().status,
            Status::Failed
        );
        whole.revoke();
    }

    #[test]
    fn a_match_whose_file_changed_on_disk_is_stale() {
        let scratch = Scratch::new("stale");
        scratch.write(r"src\main.ts", "import { valor }\n");
        scratch.write("outro.txt", "valor");
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor", false);
        let items = job.batch(0).items;
        let main = items.iter().find(|m| m.file == "src/main.ts").unwrap();
        let other = items.iter().find(|m| m.file == "outro.txt").unwrap();
        let (_, target) = job.target(main.id).unwrap();
        let (opened, names) = open_match(&store, root, &target).unwrap();
        assert_eq!(names, ["src", "main.ts"]);
        assert_eq!(opened.decoded.text, "import { valor }\n");
        // Changed content.
        scratch.write(r"src\main.ts", "import { VALOR }\n");
        assert_eq!(
            open_match(&store, root, &target).err(),
            Some(OpenFailure::Stale)
        );
        // A replaced file (same name, new object).
        let (_, target) = job.target(other.id).unwrap();
        std::fs::remove_file(scratch.path("outro.txt")).unwrap();
        scratch.write("outro.txt", "valor");
        assert_eq!(
            open_match(&store, root, &target).err(),
            Some(OpenFailure::Stale)
        );
    }

    #[test]
    fn a_root_inside_git_is_refused_by_both_jobs() {
        let scratch = Scratch::new("gitroot");
        scratch.write(".git/hooks/valor.txt", "valor");
        let mut whole = DirectoryStore::new();
        let node = whole
            .select(scratch.path(".git").to_str().unwrap(), &mut HostFs)
            .expect("a .git folder is a grantable Explorer root");
        let store = whole.root_grant();
        let job = search(&store, node.id, "valor", false);
        assert_eq!(
            (job.progress().status, job.batch(0).found),
            (Status::Failed, 0)
        );
        let inventory = Job::quick(1, SEARCH_LIMITS, Box::new(SystemClock::start()));
        run_inventory(&inventory, &store, node.id);
        assert_eq!(inventory.progress().status, Status::Failed);
        assert_eq!(inventory.quick_page("valor").total, 0);
        // Both opens refuse the root too, even for a file the caller names exactly.
        let path = scratch.path(r".git\hooks\valor.txt");
        let path = path.to_str().unwrap();
        let chain = file_chain(path).expect("the file inspects");
        let target: Target =
            std::sync::Arc::new((path.to_owned(), chain.clone(), witness_of(path)));
        assert_eq!(
            open_match(&store, node.id, &target).err(),
            Some(OpenFailure::Expired)
        );
        assert_eq!(
            open_inventoried(&store, node.id, "hooks/valor.txt", &chain).err(),
            Some(OpenFailure::Expired)
        );
    }

    #[test]
    fn an_ancestor_junction_swapped_in_after_the_scan_is_refused_before_reading() {
        let mut scratch = Scratch::new("swap");
        let outside = Scratch::new("swap-outside");
        // The sentinel sits outside the grant, at the path the swap would lead to.
        outside.write("a.txt", "SEGREDO valor");
        scratch.write(r"sub\a.txt", "valor");
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor", false);
        let (_, target) = job.target(job.batch(0).items[0].id).unwrap();
        let inventory = Job::quick(1, SEARCH_LIMITS, Box::new(SystemClock::start()));
        run_inventory(&inventory, &store, root);
        let page = inventory.quick_page("a.txt");
        let listed = inventory.quick_target(page.items[0].0).unwrap();
        // The node the Explorer would open, frozen before the swap.
        let (path, chain) = (target.0.clone(), target.1.clone());
        // `sub` becomes a junction to the outside folder.
        std::fs::rename(scratch.path("sub"), scratch.path("sub-old")).unwrap();
        junction(&mut scratch, "sub", &outside.root);
        assert_eq!(std::fs::read(&path).unwrap(), b"SEGREDO valor");
        assert_eq!(
            open_match(&store, root, &target).err(),
            Some(OpenFailure::Stale)
        );
        assert!(open_inventoried(&store, root, &listed.file, &listed.chain).is_err());
        assert!(document_fs::read_frozen(&path, &chain).is_err());
        // Past the chain checks (a swap between the inspection and the open), the handle the
        // read would use is the outside file: it is refused before a byte is read, since
        // `authorize` returns no handle to read from.
        let refused = document_fs::authorize(
            &verbatim(&path).unwrap(),
            &chain,
            document_fs::Binding::Local,
        );
        assert_eq!(refused.err(), Some(DocumentError::Stale));
        // Undone, the same file opens again.
        let _ = std::process::Command::new("cmd")
            .args(["/c", "rmdir"])
            .arg(scratch.path("sub"))
            .status();
        scratch.links.clear();
        std::fs::rename(scratch.path("sub-old"), scratch.path("sub")).unwrap();
        let (opened, _) = open_match(&store, root, &target).expect("the original opens");
        assert_eq!(opened.decoded.text, "valor");
        assert!(
            document_fs::authorize(
                &verbatim(&path).unwrap(),
                &chain,
                document_fs::Binding::Local
            )
            .is_ok()
        );
    }

    #[test]
    fn offline_files_are_skipped_by_search_and_open_when_listed() {
        let scratch = Scratch::new("offline");
        scratch.write("a.txt", "valor");
        scratch.write("b.txt", "valor");
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor", false);
        let a = job
            .batch(0)
            .items
            .iter()
            .find(|m| m.file == "a.txt")
            .unwrap()
            .id;
        let (_, target) = job.target(a).unwrap();
        // `attrib +O`: FILE_ATTRIBUTE_OFFLINE, as a recalled or archived file shows.
        let set = std::process::Command::new("cmd")
            .args(["/c", "attrib", "+O"])
            .arg(scratch.path("a.txt"))
            .status()
            .is_ok_and(|s| s.success());
        assert!(set, "attrib +O must succeed in the temp folder");
        let path = target.0.clone();
        assert_ne!(
            geppio_platform::file_stamp(&verbatim(&path).unwrap())
                .unwrap()
                .attributes
                & 0x1000,
            0
        );
        let page = search(&store, root, "valor", false).batch(0);
        assert_eq!((page.found, page.skipped), (1, 1));
        assert_eq!(page.items[0].file, "b.txt");
        assert!(open_match(&store, root, &target).is_err());
        assert_eq!(
            document_fs::read_frozen(&path, &target.1).err(),
            Some(DocumentError::Unsupported)
        );
        // A document read that no grant froze (the system picker's) is unchanged for it, and
        // an explicit open of a listed file (the Explorer, Quick Open) opens it.
        assert!(document_fs::read(&path).is_ok());
        assert!(document_fs::read_granted(&path, &target.1).is_ok());
    }

    /// The search and Quick Open skip a file that nobody may open, count it and go on.
    #[test]
    fn a_file_that_nobody_may_open_is_skipped_and_counted() {
        let scratch = Scratch::new("denied");
        for name in ["a.txt", "b.txt", "c.txt"] {
            scratch.write(name, "valor");
        }
        let _denied = crate::testkit::Denied::new(&scratch.path("b.txt"));
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor", false);
        assert_eq!(files(&job), ["a.txt", "c.txt"]);
        assert_eq!(job.batch(0).skipped, 1);
        let job = Job::quick(1, SEARCH_LIMITS, Box::new(SystemClock::start()));
        run_inventory(&job, &store, root);
        let page = job.quick_page("txt");
        let names: Vec<&str> = page.items.iter().map(|(_, f)| f.as_str()).collect();
        assert_eq!((names, page.skipped), (vec!["a.txt", "c.txt"], 1));
    }

    #[test]
    fn the_inventory_names_files_and_opens_them_by_identity() {
        let scratch = Scratch::new("inventory");
        scratch.write(r"src\main.ts", "x");
        scratch.write(r"src\util\manual.txt", "y");
        scratch.write(r"node_modules\m.js", "z");
        let (store, root) = grant(&scratch);
        let job = Job::quick(1, SEARCH_LIMITS, Box::new(SystemClock::start()));
        run_inventory(&job, &store, root);
        let page = job.quick_page("ma");
        let names: Vec<&str> = page.items.iter().map(|(_, f)| f.as_str()).collect();
        assert_eq!(names, ["src/main.ts", "src/util/manual.txt"]);
        let target = job.quick_target(page.items[0].0).unwrap();
        let (opened, _) = open_inventoried(&store, root, &target.file, &target.chain).unwrap();
        assert_eq!(opened.decoded.text, "x");
        std::fs::remove_file(scratch.path(r"src\main.ts")).unwrap();
        scratch.write(r"src\main.ts", "x");
        assert_eq!(
            open_inventoried(&store, root, &target.file, &target.chain).err(),
            Some(OpenFailure::Stale)
        );
    }
}
