//! The project search's and Quick Open's operating-system side: the read-only calls of
//! [`ScanFs`] over the Explorer's grant, the two scans and the two opens. Every function
//! blocks and runs off the UI thread; paths stay here and in the job, never in the UI.
//!
//! - **Inspect** is the Explorer's `inspectExplorerPath` ([`store::inspect`]): every
//!   ancestor up to the volume a plain directory, no link or junction, a single-link
//!   regular file for a file, the canonical spelling equal but for case. The walker compares
//!   each chain with the one it froze (a child's chain must continue its folder's).
//! - **Enumerate** reads the directory entries without following them: a symbolic link, a
//!   junction or any other reparse point is [`EntryKind::Other`] (skipped and counted).
//! - **Read** (`inspectSearchDocument`): the chain again, the size cap and the scan budget,
//!   a handle whose stamp equals the path's and whose identity is the one the chain froze,
//!   a read of exactly the inspected size in 64 KiB steps (each step charged to the scan),
//!   strict decoding ([`codec::decode`]: UTF-8, the BOM removed, no binary controls), then
//!   the handle's and the path's stamps, the size and the chain again. The witness keeps
//!   the stamp, the size and the SHA-256 of the bytes.
//! - **Open** a match or an inventoried file: the root revalidated through the grant, the
//!   file's chain compared with the one the scan froze, the document read through
//!   [`document_fs::open`] (its own guarded read), and, for a match, the read compared with
//!   the scan's witness (stamp, size and digest).
use std::io::Read as _;

use geppio_core::digest;
use geppio_core::document::{DocumentError, codec};
use geppio_core::explorer::store;
use geppio_core::explorer::{NodeId, RootGrant};
use geppio_core::host::Expect;
use geppio_core::search::inside_git;
use geppio_core::search::scan::{self, Entry, EntryKind, Halt, QuickJob, ReadControl, ScanFs};
use geppio_fs::ListedName;
use geppio_fs::limits::DOCUMENT as DOCUMENT_LIMIT;
use geppio_fs::path::native as paths;
use geppio_platform::Stamp;

use crate::document_fs::{self, Opened};
use crate::host_fs::{HostFs, frozen_identity, verbatim};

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

/// One read step (`64 * 1024`).
const STEP: usize = 64 * 1024;

/// The host file system for the traversal.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostScanFs;

/// The entry's own kind: links, junctions and other reparse points are never a directory
/// or a file here.
fn entry_kind(entry: &std::fs::DirEntry) -> EntryKind {
    let Ok(kind) = entry.file_type() else {
        return EntryKind::Other;
    };
    if kind.is_symlink() {
        return EntryKind::Other;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        match entry.metadata() {
            Ok(meta) if meta.file_attributes() & geppio_platform::REPARSE_POINT == 0 => {}
            _ => return EntryKind::Other,
        }
    }
    if kind.is_dir() {
        EntryKind::Directory
    } else if kind.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    }
}

impl ScanFs for HostScanFs {
    type Dir = std::fs::ReadDir;
    type Witness = Witness;

    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt> {
        store::inspect(path, expect, &mut HostFs)
            .map(|evidence| evidence.chain)
            .map_err(|_| Halt::Skip)
    }

    fn open_dir(&mut self, path: &str) -> Result<Self::Dir, Halt> {
        let path = verbatim(path).map_err(|_| Halt::Skip)?;
        std::fs::read_dir(path).map_err(|_| Halt::Skip)
    }

    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<Entry, Halt>> {
        let entry = dir.next()?;
        Some(
            entry
                .map(|entry| Entry {
                    name: ListedName::from_os(&entry.file_name()),
                    kind: entry_kind(&entry),
                })
                .map_err(|_| Halt::Skip),
        )
    }

    fn read(
        &mut self,
        path: &str,
        chain: &str,
        control: &mut dyn ReadControl,
    ) -> Result<(String, Witness), Halt> {
        read(path, chain, control)
    }
}

/// The chain of `path` as a file, or a skip.
pub(crate) fn file_chain(path: &str) -> Result<String, Halt> {
    HostScanFs.inspect(path, Expect::File)
}

/// `inspect(path, control)` of the documents for one search read.
fn read(path: &str, chain: &str, control: &mut dyn ReadControl) -> Result<(String, Witness), Halt> {
    if file_chain(path)? != chain {
        return Err(Halt::Skip);
    }
    let target = verbatim(path).map_err(|_| Halt::Skip)?;
    let before = geppio_platform::file_stamp(&target).ok_or(Halt::Skip)?;
    let meta = std::fs::symlink_metadata(&target).map_err(|_| Halt::Skip)?;
    if !meta.is_file()
        || meta.len() > DOCUMENT_LIMIT as u64
        || before.attributes & geppio_platform::NOT_LOCAL != 0
    {
        return Err(Halt::Skip);
    }
    let size = meta.len();
    control.check(size)?;
    let mut file = geppio_platform::open_read(&target, true).map_err(|_| Halt::Skip)?;
    let initial = geppio_platform::handle_stamp(&file).ok_or(Halt::Skip)?;
    if initial != before || initial.attributes & geppio_platform::NOT_LOCAL != 0 {
        return Err(Halt::Skip);
    }
    // `authorize`: the open handle is the object the walk inspected, and the path still
    // names it through the same chain.
    let frozen = frozen_identity(chain).ok_or(Halt::Skip)?;
    if !document_fs::same_file(initial.identity, frozen) || file_chain(path)? != chain {
        return Err(Halt::Skip);
    }
    control.check(0)?;
    let wanted = size as usize;
    let mut bytes = Vec::with_capacity(wanted);
    let mut buffer = vec![0u8; STEP.min(wanted.max(1))];
    while bytes.len() < wanted {
        control.check((wanted - bytes.len()) as u64)?;
        let step = STEP.min(wanted - bytes.len());
        let read = file.read(&mut buffer[..step]).map_err(|_| Halt::Skip)?;
        control.consume(read as u64)?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
    if bytes.len() != wanted {
        return Err(Halt::Skip);
    }
    let decoded = codec::decode(&bytes).map_err(|_| Halt::Skip)?;
    let after = geppio_platform::handle_stamp(&file).ok_or(Halt::Skip)?;
    let length = file.metadata().map_err(|_| Halt::Skip)?.len();
    drop(file);
    // The path's stamp brackets the last chain check.
    let first = geppio_platform::file_stamp(&target);
    let again = file_chain(path)?;
    let last = geppio_platform::file_stamp(&target);
    if after != initial
        || first != Some(after)
        || last != Some(after)
        || length != size
        || again != chain
    {
        return Err(Halt::Skip);
    }
    Ok((
        decoded.text,
        Witness {
            stamp: after,
            size,
            digest: digest::sha256(&bytes),
        },
    ))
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

/// Runs a content search to its end (on a background thread). A job revoked or canceled
/// before it starts touches nothing.
pub fn run_search(job: &SearchJob, grant: &RootGrant, root: NodeId) {
    if job.running().is_err() {
        return;
    }
    let folder = root_of(grant, root);
    scan::run(
        &mut HostScanFs,
        job,
        folder.as_ref().map(|(p, c)| (p.as_str(), c.as_str())),
    );
}

/// Runs a Quick Open inventory to its end (on a background thread). A job revoked before it
/// starts touches nothing.
pub fn run_inventory(job: &QuickJob, grant: &RootGrant, root: NodeId) {
    if job.running().is_err() {
        return;
    }
    let folder = root_of(grant, root);
    scan::run(
        &mut HostScanFs,
        job,
        folder.as_ref().map(|(p, c)| (p.as_str(), c.as_str())),
    );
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

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use geppio_core::explorer::DirectoryStore;
    use geppio_core::search::scan::{Job, SystemClock};
    use geppio_core::search::{Filters, SEARCH_LIMITS, Status};
    use std::path::PathBuf;
    use std::sync::Arc;

    /// Disposable folders under the canonical temp folder; links made inside are unlinked
    /// (never followed) before the folder is removed.
    struct Scratch {
        root: PathBuf,
        links: Vec<PathBuf>,
    }

    impl Scratch {
        /// A fresh folder; a setup failure fails the test.
        fn new(tag: &str) -> Self {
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
        fn path(&self, relative: &str) -> PathBuf {
            self.root.join(relative)
        }
        fn text(&self) -> String {
            self.root.to_str().expect("unicode temp path").to_owned()
        }
        fn write(&self, relative: &str, text: &str) {
            let path = self.path(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        /// `mklink /J` or `mklink /H`, recorded for removal.
        fn mklink(&mut self, flag: &str, link: &str, target: &str) -> bool {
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
    fn grant(scratch: &Scratch) -> (RootGrant, NodeId) {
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

    #[test]
    fn cancel_keeps_results_and_revocation_stops() {
        let scratch = Scratch::new("cancel");
        for i in 0..40 {
            scratch.write(&format!("f{i:02}.txt"), "valor\n");
        }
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
        // Cancel while running: whatever was found stays, and the job never resumes.
        let job = Arc::new(job);
        let worker = {
            let job = job.clone();
            let store = store.clone();
            std::thread::spawn(move || run_search(&job, &store, root))
        };
        while job.progress().visited == 0 && job.progress().status == Status::Running {
            std::thread::yield_now();
        }
        job.cancel();
        worker.join().unwrap();
        // What was found before the cancel was pushed when the scan ended.
        let page = job.batch(0);
        if page.status == Status::Canceled {
            assert!(page.found <= 40);
            assert_eq!(page.reason, Some(geppio_core::search::reason::CANCELED));
        } else {
            // The scan finished before the cancel arrived.
            assert_eq!((page.status, page.found), (Status::Complete, 40));
        }
        let kept = job.batch(0).found;
        assert_eq!(job.batch(0).found, kept);

        // A revoked job reads nothing.
        let job = Job::search(
            2,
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
