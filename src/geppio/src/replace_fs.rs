//! The filtered replacement's operating-system side: the disk check of a reviewed file
//! and its write. Every function blocks and runs off the UI thread; paths stay here and in the
//! search job, never in the UI.
//!
//! - **Review** (preview): the root revalidated through the grant, the file's chain compared
//!   with the one the scan froze, the file read through [`document_fs::read_frozen`] (local
//!   only, opened as itself, the handle the chain's leaf before a byte is read), the read
//!   compared with the scan's witness (stamp, size, SHA-256), then the new content computed
//!   from the selected spans and checked against 1 MiB with its mark. Nothing is written.
//! - **Apply**: the same root, chain, bound read and witness again, the new content encoded
//!   with the file's mark (line ends outside the spans are the saved bytes), then the
//!   document writer's frozen save ([`document_fs::save_frozen`]): the pinned folder, an
//!   exclusive sibling temporary, flush, the target compared again (bound to the frozen
//!   chain) with the caller's authority, the checked rename of the temporary's own handle and
//!   the read-back. A refusal before the rename leaves the file as it was; any doubt after it
//!   is uncertain.
use geppio_core::digest;
use geppio_core::document::codec::{self, Decoded, DocumentError};
use geppio_core::explorer::{NodeId, RootGrant};
use geppio_core::search::replace::{self, Exclusion, Span};

use crate::document_fs::{self, Evidence};
use crate::search_fs::{Target, Witness, file_chain, root_of};

/// `FILE_ATTRIBUTE_ENCRYPTED`: a replacement would write a new, unencrypted file (the
/// writer's temporary takes the folder's attributes), so such a file is left out.
const ENCRYPTED: u32 = 0x4000;

/// Why a reviewed file cannot enter the preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewFailure {
    /// The root no longer validates: the whole preview expires.
    Expired,
    /// The file is left out with its reason.
    Excluded(Exclusion),
}

/// The read is still exactly what the scan froze: stamp (identity, attributes, change
/// time), size and digest.
pub fn matches_witness(evidence: &Evidence, witness: &Witness) -> bool {
    evidence.stamp == witness.stamp
        && evidence.size == witness.size
        && digest::sha256(&evidence.bytes) == witness.digest
}

/// The scanned file read again: its chain, then the read bound to that chain, then the
/// witness. Any difference is stale.
fn read_scanned(
    path: &str,
    chain: &str,
    witness: &Witness,
    protected: &[std::path::PathBuf],
) -> Result<(Evidence, Decoded), DocumentError> {
    // The app profiles are ineligible (`permitted`), and so are encrypted files.
    if protected.is_empty()
        || crate::host_fs::inside_protected(path, protected)
        || witness.stamp.attributes & ENCRYPTED != 0
    {
        return Err(DocumentError::Unsupported);
    }
    if file_chain(path).map_err(|_| DocumentError::Stale)? != chain {
        return Err(DocumentError::Stale);
    }
    let (evidence, decoded) = document_fs::read_frozen(path, chain)?;
    if evidence.chain != chain || !matches_witness(&evidence, witness) {
        return Err(DocumentError::Stale);
    }
    Ok((evidence, decoded))
}

/// `preview`'s disk check of one file (see the module documentation). `protected` are the
/// app profiles' folders, which are ineligible.
pub fn review(
    grant: &RootGrant,
    root: NodeId,
    target: &Target,
    spans: &[Span],
    replacement: &str,
    protected: &[std::path::PathBuf],
) -> Result<(), ReviewFailure> {
    let (folder, _) = root_of(grant, root).ok_or(ReviewFailure::Expired)?;
    let (path, chain, witness) = &**target;
    let excluded = ReviewFailure::Excluded(Exclusion::Other);
    // The file lies below the root, as the open of a match requires.
    document_fs::names_below(&folder, path).ok_or(excluded)?;
    let (_, decoded) = read_scanned(path, chain, witness, protected).map_err(|_| excluded)?;
    let text = replace::replace_positions(&decoded.text, spans, replacement).ok_or(excluded)?;
    if !replace::output_fits(&text, decoded.bom) {
        return Err(ReviewFailure::Excluded(Exclusion::Oversized));
    }
    Ok(())
}

/// What a confirmed file leaves: its new evidence and exact text, its mark, and whether the
/// bytes changed (equal bytes write nothing).
#[derive(Clone, Debug)]
pub struct Applied {
    pub evidence: Evidence,
    pub text: String,
    pub bom: bool,
    pub wrote: bool,
}

/// Whether a file's write changed the disk, or may have.
pub fn wrote(result: &Result<Applied, ApplyFailure>) -> bool {
    match result {
        Ok(applied) => applied.wrote,
        Err(ApplyFailure::Uncertain) => true,
        Err(ApplyFailure::Refused) => false,
    }
}

/// How a file's write failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyFailure {
    /// Nothing was replaced: the root, the file, its bytes or the caller changed, or the
    /// system refused before the rename.
    Refused,
    /// The rename may have happened but its result could not be confirmed.
    Uncertain,
}

/// `applyFile` for one reviewed file (see the module documentation). `current` is the
/// caller's authority (the preview, the search and the window): checked before the read,
/// with each comparison of the target and after the rename.
#[allow(clippy::too_many_arguments)]
pub fn apply(
    grant: &RootGrant,
    root: NodeId,
    target: &Target,
    spans: &[Span],
    replacement: &str,
    protected: &[std::path::PathBuf],
    current: &dyn Fn() -> bool,
) -> Result<Applied, ApplyFailure> {
    if !current() {
        return Err(ApplyFailure::Refused);
    }
    let (folder, _) = root_of(grant, root).ok_or(ApplyFailure::Refused)?;
    let (path, chain, witness) = &**target;
    document_fs::names_below(&folder, path).ok_or(ApplyFailure::Refused)?;
    let (evidence, decoded) =
        read_scanned(path, chain, witness, protected).map_err(|_| ApplyFailure::Refused)?;
    if !current() {
        return Err(ApplyFailure::Refused);
    }
    let text = replace::replace_positions(&decoded.text, spans, replacement)
        .ok_or(ApplyFailure::Refused)?;
    let bytes = codec::encode(&text, decoded.bom).map_err(|_| ApplyFailure::Refused)?;
    match document_fs::save_frozen(&evidence, &bytes, current) {
        Ok(saved) => Ok(Applied {
            wrote: saved != evidence,
            evidence: saved,
            text,
            bom: decoded.bom,
        }),
        Err(DocumentError::Unconfirmed) => Err(ApplyFailure::Uncertain),
        Err(_) => Err(ApplyFailure::Refused),
    }
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use crate::host_fs::{HostFs, verbatim};
    use geppio_core::explorer::DirectoryStore;
    use geppio_core::search::SEARCH_LIMITS;
    use geppio_core::search::replace::{Group, group};
    use geppio_core::search::scan::{Job, SystemClock};
    use geppio_core::search::{Filters, Status};
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    /// A disposable folder under the canonical temp folder; junctions made inside are
    /// unlinked (never followed) before the folder is removed.
    struct Scratch {
        root: PathBuf,
        links: Vec<PathBuf>,
    }

    impl Scratch {
        fn new(tag: &str) -> Self {
            let temp = std::fs::canonicalize(std::env::temp_dir()).expect("temp folder");
            let unique = format!(
                "geppio-replace-{tag}-{}-{}",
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
        fn write(&self, relative: &str, bytes: &[u8]) {
            let path = self.path(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        fn read(&self, relative: &str) -> Vec<u8> {
            std::fs::read(self.path(relative)).unwrap()
        }
        fn names(&self, relative: &str) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.path(relative))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
        /// `mklink /J link target`, recorded for removal.
        fn junction(&mut self, link: &str, target: &std::path::Path) {
            let link = self.path(link);
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&link)
                .arg(target)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            assert!(made, "mklink /J must succeed in the temp folder");
            self.links.push(link);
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

    fn select(scratch: &Scratch) -> (DirectoryStore, NodeId) {
        let mut store = DirectoryStore::new();
        let node = store
            .select(scratch.root.to_str().unwrap(), &mut HostFs)
            .expect("the temp folder is grantable");
        (store, node.id)
    }

    /// The root-only copy of the grant, as the Explorer hands it to the replacement.
    fn grant(scratch: &Scratch) -> (RootGrant, NodeId) {
        let (store, root) = select(scratch);
        (store.root_grant(), root)
    }

    fn search(store: &RootGrant, root: NodeId, query: &str) -> crate::search_fs::SearchJob {
        let job = Job::search(
            1,
            query,
            false,
            Filters::default(),
            SEARCH_LIMITS,
            Box::new(SystemClock::start()),
        )
        .unwrap();
        crate::search_fs::run_search(&job, store, root);
        job
    }

    /// Every match of the job, grouped per file in name order.
    fn plan(job: &crate::search_fs::SearchJob) -> Vec<Group<Witness>> {
        let state = job.lock();
        let all: BTreeSet<u64> = state.1.hits.iter().map(|h| h.found.id).collect();
        group(&state.1.hits, &all).unwrap()
    }

    fn by_file<'a>(groups: &'a [Group<Witness>], file: &str) -> &'a Group<Witness> {
        groups.iter().find(|g| g.file == file).unwrap()
    }

    const LIVE: &dyn Fn() -> bool = &|| true;

    /// Protected folders that hold none of the scratch files.
    fn none() -> Vec<PathBuf> {
        vec![PathBuf::from(r"C:\geppio-protected-none")]
    }

    /// A hard link added to a reviewed file after the preview: refused, and the other name
    /// is never written through. A read-only file: refused before any temporary exists.
    #[test]
    #[allow(clippy::permissions_set_readonly_false)]
    fn hard_links_and_read_only_targets_are_refused() {
        let scratch = Scratch::new("links-ro");
        scratch.write("a.txt", b"valor a");
        scratch.write("ro.txt", b"valor ro");
        let ro = scratch.path("ro.txt");
        let mut permissions = std::fs::metadata(&ro).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&ro, permissions.clone()).unwrap();
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor");
        let groups = plan(&job);
        for g in &groups {
            review(&store, root, &g.target, &g.spans, "x", &none()).expect("eligible");
        }
        let linked = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/H"])
            .arg(scratch.path("b.txt"))
            .arg(scratch.path("a.txt"))
            .stdout(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        assert!(linked, "mklink /H must succeed in the temp folder");
        let a = by_file(&groups, "a.txt");
        assert_eq!(
            apply(&store, root, &a.target, &a.spans, "x", &none(), LIVE).err(),
            Some(ApplyFailure::Refused)
        );
        assert_eq!(scratch.read("a.txt"), b"valor a");
        assert_eq!(scratch.read("b.txt"), b"valor a");
        let r = by_file(&groups, "ro.txt");
        assert_eq!(
            apply(&store, root, &r.target, &r.spans, "x", &none(), LIVE).err(),
            Some(ApplyFailure::Refused)
        );
        assert_eq!(scratch.read("ro.txt"), b"valor ro");
        assert_eq!(
            scratch.names(""),
            ["a.txt", "b.txt", "ro.txt"],
            "no temporary"
        );
        permissions.set_readonly(false);
        std::fs::set_permissions(&ro, permissions).unwrap();
    }

    #[test]
    fn protected_and_encrypted_files_are_left_out() {
        let scratch = Scratch::new("protected");
        scratch.write(r"perfil\a.txt", b"valor");
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor");
        let groups = plan(&job);
        let g = by_file(&groups, "perfil/a.txt");
        // The folder is an app profile: excluded, and refused if it were applied.
        let profile = vec![scratch.path("perfil")];
        assert_eq!(
            review(&store, root, &g.target, &g.spans, "x", &profile),
            Err(ReviewFailure::Excluded(Exclusion::Other))
        );
        assert_eq!(
            apply(&store, root, &g.target, &g.spans, "x", &profile, LIVE).err(),
            Some(ApplyFailure::Refused)
        );
        // No protected list at all refuses everything.
        assert_eq!(
            review(&store, root, &g.target, &g.spans, "x", &[]),
            Err(ReviewFailure::Excluded(Exclusion::Other))
        );
        assert_eq!(scratch.read(r"perfil\a.txt"), b"valor");
        // An encrypted file (as its witness shows it) is left out.
        let mut encrypted = (*g.target).clone();
        encrypted.2.stamp.attributes |= ENCRYPTED;
        let encrypted = std::sync::Arc::new(encrypted);
        assert_eq!(
            review(&store, root, &encrypted, &g.spans, "x", &none()),
            Err(ReviewFailure::Excluded(Exclusion::Other))
        );
    }

    #[test]
    fn a_reviewed_file_is_rewritten_keeping_its_mark_and_line_ends() {
        let scratch = Scratch::new("bytes");
        scratch.write("crlf.txt", b"valor\r\nValor e VALOR\r\n");
        scratch.write("bom.ts", b"\xef\xbb\xbfconst valor = 1\nvalor\n");
        scratch.write("mixed.md", "😀 valor\rvalor\nfim valor".as_bytes());
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor");
        assert_eq!(job.progress().status, Status::Complete);
        let groups = plan(&job);
        for g in &groups {
            review(&store, root, &g.target, &g.spans, "quantia", &none()).expect("eligible");
        }
        // No write on scan or preview.
        assert_eq!(scratch.read("crlf.txt"), b"valor\r\nValor e VALOR\r\n");
        for g in &groups {
            let applied = apply(&store, root, &g.target, &g.spans, "quantia", &none(), LIVE)
                .expect("confirmed");
            assert!(applied.wrote);
        }
        assert_eq!(
            scratch.read("crlf.txt"),
            b"quantia\r\nquantia e quantia\r\n"
        );
        assert_eq!(
            scratch.read("bom.ts"),
            b"\xef\xbb\xbfconst quantia = 1\nquantia\n"
        );
        assert_eq!(
            scratch.read("mixed.md"),
            "😀 quantia\rquantia\nfim quantia".as_bytes()
        );
        // No temporary is left beside them.
        assert_eq!(scratch.names(""), ["bom.ts", "crlf.txt", "mixed.md"]);
        // The applied evidence is the new file, and its text keeps the mark separately.
        let g = by_file(&groups, "bom.ts");
        let again = apply(&store, root, &g.target, &g.spans, "quantia", &none(), LIVE);
        assert_eq!(
            again.err(),
            Some(ApplyFailure::Refused),
            "the scan is stale now"
        );
    }

    #[test]
    fn a_file_changed_or_swapped_for_a_junction_after_the_preview_is_refused() {
        let mut scratch = Scratch::new("swap");
        let outside = Scratch::new("swap-outside");
        outside.write("a.txt", b"SEGREDO valor");
        scratch.write(r"sub\a.txt", b"valor");
        scratch.write("b.txt", b"valor b");
        scratch.write("c.txt", b"valor c");
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor");
        let groups = plan(&job);
        for g in &groups {
            review(&store, root, &g.target, &g.spans, "x", &none()).expect("eligible");
        }
        // `sub` becomes a junction to a folder outside the grant holding the same name.
        std::fs::rename(scratch.path("sub"), scratch.path("sub-old")).unwrap();
        scratch.junction("sub", &outside.root);
        let sub = by_file(&groups, "sub/a.txt");
        assert_eq!(
            review(&store, root, &sub.target, &sub.spans, "x", &none()),
            Err(ReviewFailure::Excluded(Exclusion::Other))
        );
        assert_eq!(
            apply(&store, root, &sub.target, &sub.spans, "x", &none(), LIVE).err(),
            Some(ApplyFailure::Refused)
        );
        assert_eq!(outside.read("a.txt"), b"SEGREDO valor", "never written");
        // Past the chain checks, the frozen write's comparison refuses the outside file
        // before reading it: its handle is not the chain's leaf.
        let path = sub.target.0.clone();
        assert_eq!(
            document_fs::authorize(
                &verbatim(&path).unwrap(),
                &sub.target.1,
                document_fs::Binding::Local
            )
            .err(),
            Some(DocumentError::Stale)
        );
        // A file whose content changed (same name, same size).
        scratch.write("b.txt", b"VALOR b");
        let b = by_file(&groups, "b.txt");
        assert_eq!(
            apply(&store, root, &b.target, &b.spans, "x", &none(), LIVE).err(),
            Some(ApplyFailure::Refused)
        );
        assert_eq!(scratch.read("b.txt"), b"VALOR b");
        // A file replaced by another object with identical bytes.
        std::fs::remove_file(scratch.path("c.txt")).unwrap();
        scratch.write("c.txt", b"valor c");
        let c = by_file(&groups, "c.txt");
        assert_eq!(
            review(&store, root, &c.target, &c.spans, "x", &none()),
            Err(ReviewFailure::Excluded(Exclusion::Other))
        );
        assert_eq!(
            apply(&store, root, &c.target, &c.spans, "x", &none(), LIVE).err(),
            Some(ApplyFailure::Refused)
        );
        assert_eq!(scratch.read("c.txt"), b"valor c");
    }

    #[test]
    fn oversized_outputs_and_lost_roots() {
        let scratch = Scratch::new("limits");
        // 1 MiB minus a little: replacing "v" by a longer text crosses the cap.
        let mut big = vec![b'a'; geppio_core::document::DOCUMENT_LIMIT - 10];
        big.extend_from_slice(b"\nvalor");
        scratch.write("big.txt", &big);
        scratch.write("small.txt", b"valor");
        let (mut whole, root) = select(&scratch);
        let mut store = whole.root_grant();
        let job = search(&store, root, "valor");
        let groups = plan(&job);
        let g = by_file(&groups, "big.txt");
        assert_eq!(
            review(&store, root, &g.target, &g.spans, &"x".repeat(100), &none()),
            Err(ReviewFailure::Excluded(Exclusion::Oversized))
        );
        review(&store, root, &g.target, &g.spans, "x", &none()).expect("fits");
        // The grant goes: the preview expires and nothing is written.
        let small = by_file(&groups, "small.txt");
        whole.revoke();
        store = whole.root_grant();
        assert_eq!(
            review(&store, root, &small.target, &small.spans, "x", &none()),
            Err(ReviewFailure::Expired)
        );
        assert_eq!(
            apply(
                &store,
                root,
                &small.target,
                &small.spans,
                "x",
                &none(),
                LIVE
            )
            .err(),
            Some(ApplyFailure::Refused)
        );
        assert_eq!(scratch.read("small.txt"), b"valor");
    }

    #[test]
    fn a_caller_that_went_refuses_and_a_fault_after_the_rename_is_uncertain() {
        let scratch = Scratch::new("authority");
        scratch.write("a.txt", b"valor a");
        scratch.write("b.txt", b"valor b");
        let (store, root) = grant(&scratch);
        let job = search(&store, root, "valor");
        let groups = plan(&job);
        // The preview, search or window went: nothing is replaced and nothing is left.
        let a = by_file(&groups, "a.txt");
        assert_eq!(
            apply(&store, root, &a.target, &a.spans, "x", &none(), &|| false).err(),
            Some(ApplyFailure::Refused)
        );
        assert_eq!(scratch.read("a.txt"), b"valor a");
        // The authority goes during the write (its first checks pass): stale, temporary
        // deleted through its handle.
        let calls = std::cell::Cell::new(0);
        let going = || {
            calls.set(calls.get() + 1);
            calls.get() <= 3
        };
        assert_eq!(
            apply(&store, root, &a.target, &a.spans, "x", &none(), &going).err(),
            Some(ApplyFailure::Refused)
        );
        assert_eq!(scratch.read("a.txt"), b"valor a");
        assert_eq!(scratch.names(""), ["a.txt", "b.txt"]);
        // The read-back after the rename fails: uncertain, and the new bytes are on disk.
        let b = by_file(&groups, "b.txt");
        document_fs::FAIL_AFTER_RENAME.with(|fault| fault.set(true));
        assert_eq!(
            apply(&store, root, &b.target, &b.spans, "x", &none(), LIVE).err(),
            Some(ApplyFailure::Uncertain)
        );
        assert_eq!(scratch.read("b.txt"), b"x b");
        assert_eq!(scratch.names(""), ["a.txt", "b.txt"]);
        // A fresh review of that file reads the disk again: it changed since the scan.
        assert_eq!(
            review(&store, root, &b.target, &b.spans, "x", &none()),
            Err(ReviewFailure::Excluded(Exclusion::Other))
        );
        // The witness compares stamp, size and digest.
        let path = verbatim(&b.target.0).unwrap();
        assert!(geppio_platform::file_stamp(&path).unwrap() != b.target.2.stamp);
    }
}
