//! The documents' operating-system side: reading a file into a document, the safe save over it, Save As to a new or
//! an existing file and the reload. Every function blocks and runs off the UI thread; paths
//! stay here and in the host's evidence map, never in the document registry or the UI.
//!
//! - **Read**: the path's identity chain ([`store::inspect`]: drive path, no link or
//!   junction ancestor, a single-link regular file, canonical spelling), then the size cap,
//!   then a handle whose stamp must equal the path's and whose identity must be the chain's
//!   leaf before a byte is read, one read sized from that
//!   handle, strict decoding ([`codec::decode`]), the handle's stamp again, and the path's
//!   stamp before and after the final chain check. The evidence keeps the chain, the stamp
//!   (identity, attributes, change time), the size, the exact bytes and their SHA-256. A read bound to a
//!   grant's frozen chain ([`read_frozen`]: the Explorer, project search and Quick Open) also
//!   requires that chain, refuses a file that is not local (a reparse point, offline or
//!   recall-on-access content) and opens the object at the path as itself.
//! - **Save** (`replaceBytes`): the target must still match its evidence byte for byte; equal
//!   bytes write nothing; a read-only target refuses; the folder is pinned as the identity
//!   the chain froze; the new bytes go to an exclusive temporary `.geppio-<random>.tmp`
//!   created under the pin ([`geppio_platform::create_in`]), are flushed and verified, the
//!   target is checked again, then the temporary replaces it by a rename of its own handle
//!   ([`geppio_platform::PinnedFile::rename_replace`]) and the result is read back as the
//!   object that handle still is. The original is never truncated; a failure before the rename
//!   keeps it and deletes only this operation's temporary, through its handle; a doubtful
//!   outcome after it is `unconfirmed`.
//! - **Save As**: a destination outside the app profiles with a valid basename and no `.git`
//!   component in a plain folder; a new file is created exclusively under the pinned folder,
//!   written, flushed and verified (a refusal before the flush deletes it through its
//!   handle); an existing supported text file (after the native confirmation) is replaced
//!   like a save.
use std::io::{Read as _, Write as _};

use geppio_core::document::codec::{self, Decoded, DocumentError};
use geppio_core::document::session;
use geppio_core::explorer::ExplorerError;
use geppio_core::explorer::store;
use geppio_core::host::Expect;
use geppio_fs::limits::DOCUMENT as DOCUMENT_LIMIT;
use geppio_fs::name as names;
use geppio_fs::path::native as paths;
use geppio_platform::{CreateOutcome, RenameOutcome, Stamp};

use crate::host_fs::{HostFs, file_id, frozen_identity, identity_text, verbatim};

/// `FILE_ATTRIBUTE_READONLY`.
const READ_ONLY: u32 = 0x1;

/// What the host froze when it read a document's file. Two
/// evidences are equal when the path, chain, stamp, size and bytes are; the fingerprint is
/// derived from the bytes and never decides (a missing fingerprint is not a conflict).
#[derive(Clone, Debug, Eq)]
pub struct Evidence {
    /// The drive path (`C:\x\a.txt`).
    pub path: String,
    /// The identity chain: the file, then every ancestor up to the volume.
    pub chain: String,
    pub stamp: Stamp,
    pub size: u64,
    pub bytes: Vec<u8>,
    /// The SHA-256 of `bytes` ([`fingerprint`]), the fingerprint a remembered project keeps;
    /// `None` for 4 GiB or more.
    pub fingerprint: Option<String>,
}

/// The fingerprint a remembered project keeps for `bytes`: their SHA-256 as lowercase hex.
/// An input of 4 GiB or more has none and is then not remembered (a document never comes
/// near it).
pub fn fingerprint(bytes: &[u8]) -> Option<String> {
    u32::try_from(bytes.len())
        .is_ok()
        .then(|| geppio_core::digest::sha256_hex(bytes))
}

impl PartialEq for Evidence {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.chain == other.chain
            && self.stamp == other.stamp
            && self.size == other.size
            && self.bytes == other.bytes
    }
}

impl Evidence {
    /// The ancestors' part of the chain, which leaves the leaf out.
    pub fn parent_chain(&self) -> &str {
        parent_chain(&self.chain)
    }
}

fn parent_chain(chain: &str) -> &str {
    chain.split_once('/').map_or("", |(_, rest)| rest)
}

/// A file read into a document: its evidence, decoded text and tab name and label.
#[derive(Clone, Debug)]
pub struct Opened {
    pub evidence: Evidence,
    pub decoded: Decoded,
    pub name: String,
    pub label: String,
}

/// Explorer refusals as document refusals: a refused path is unsupported; anything else
/// (missing, unreadable) is unavailable.
fn explorer(error: ExplorerError) -> DocumentError {
    match error {
        ExplorerError::Unsupported => DocumentError::Unsupported,
        _ => DocumentError::Unavailable,
    }
}

fn plain(path: &str) -> Result<String, DocumentError> {
    verbatim(path).map_err(explorer)
}

/// The tab name and label of a path (`basename`, `parent/name`).
pub fn name_and_label(path: &str) -> (String, String) {
    let name = paths::basename(path);
    let parent = paths::parent(path).map(paths::basename).unwrap_or("");
    (
        session::document_name(name).to_owned(),
        session::document_label(parent, name),
    )
}

/// The names from `root` to `path` (case-insensitive containment), or `None` outside it.
pub fn names_below(root: &str, path: &str) -> Option<Vec<String>> {
    let root = root.trim_end_matches('\\');
    // Compared on the same byte span (never sliced off a character boundary).
    let head = path.get(..root.len())?;
    if head.to_lowercase() != root.to_lowercase() {
        return None;
    }
    let rest = path.get(root.len()..)?.strip_prefix('\\')?;
    let names: Vec<String> = rest.split('\\').map(str::to_owned).collect();
    (!names.is_empty() && names.iter().all(|n| !n.is_empty())).then_some(names)
}

/// Reads the file at `path` (see the module documentation).
pub fn read(path: &str) -> Result<(Evidence, Decoded), DocumentError> {
    let chain = store::inspect(path, Expect::File, &mut HostFs)
        .map_err(explorer)?
        .chain;
    checked_read(path, &chain, Binding::Inspected)
}

/// How a read is bound to its chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Binding {
    /// The chain this read inspected itself: another leaf object is a conflict.
    Inspected,
    /// A grant's frozen chain, for an explicit open of a listed file (the Explorer, Quick
    /// Open): another leaf object is stale; content that is not local (a cloud placeholder,
    /// for example) opens normally.
    Granted,
    /// A grant's frozen chain for a scanned search result: the object is also opened as
    /// itself and must be local, as the scan that matched it was.
    Local,
}

/// Reads the file at `path` through a grant's frozen `chain` for a scanned result
/// ([`Binding::Local`]): the path must still carry the chain, the file must be local and is
/// opened as itself, and the handle must be the chain's leaf before anything is read.
pub fn read_frozen(path: &str, chain: &str) -> Result<(Evidence, Decoded), DocumentError> {
    read_bound(path, chain, Binding::Local)
}

/// [`read_frozen`] for an explicit open of a listed file ([`Binding::Granted`]).
pub fn read_granted(path: &str, chain: &str) -> Result<(Evidence, Decoded), DocumentError> {
    read_bound(path, chain, Binding::Granted)
}

fn read_bound(
    path: &str,
    chain: &str,
    binding: Binding,
) -> Result<(Evidence, Decoded), DocumentError> {
    // A scanned result that is no longer local is refused from its stamp (the object at the
    // path opened as itself) before the chain's inspection resolves its canonical spelling. Each
    // caller inspected the whole path a moment before, or holds the file's folder: no folder
    // above it was a link then.
    if binding == Binding::Local
        && geppio_platform::file_stamp(&plain(path)?)
            .is_some_and(|stamp| stamp.attributes & geppio_platform::NOT_LOCAL != 0)
    {
        return Err(DocumentError::Unsupported);
    }
    let observed = store::inspect(path, Expect::File, &mut HostFs)
        .map_err(explorer)?
        .chain;
    if observed != chain {
        return Err(DocumentError::Stale);
    }
    checked_read(path, chain, binding)
}

/// Authorizes the initial stamp: a handle on the verbatim `target` whose stamp
/// equals the path's (taken first) and whose identity is `chain`'s leaf. With
/// [`Binding::Local`] the object is opened as itself and must be local. Nothing is read
/// here: the caller reads only through the handle this returns, sized from it.
pub(crate) fn authorize(
    target: &str,
    chain: &str,
    binding: Binding,
) -> Result<(std::fs::File, Stamp, u64), DocumentError> {
    let local = binding == Binding::Local;
    let frozen = frozen_identity(chain).ok_or(DocumentError::Conflict)?;
    let before = geppio_platform::file_stamp(target).ok_or(DocumentError::Unavailable)?;
    if local && before.attributes & geppio_platform::NOT_LOCAL != 0 {
        return Err(DocumentError::Unsupported);
    }
    let meta = std::fs::symlink_metadata(target).map_err(|_| DocumentError::Unavailable)?;
    if meta.len() > DOCUMENT_LIMIT as u64 {
        return Err(DocumentError::Oversized);
    }
    // A scanned result is opened as itself; any other read opens the object at the path as
    // itself first and refuses a name surrogate (a link or junction swapped in at the leaf)
    // before anything behind it is opened.
    let raced = if binding == Binding::Inspected {
        DocumentError::Conflict
    } else {
        DocumentError::Stale
    };
    let file = if local {
        geppio_platform::open_read(target, true).map_err(|_| DocumentError::Unavailable)?
    } else {
        match geppio_platform::open_read_granted(target) {
            Ok(file) => file,
            Err(geppio_platform::GrantedOpen::Surrogate) => return Err(raced),
            Err(geppio_platform::GrantedOpen::Io) => return Err(DocumentError::Unavailable),
        }
    };
    let initial = geppio_platform::handle_stamp(&file).ok_or(DocumentError::Unavailable)?;
    if initial != before {
        return Err(DocumentError::Conflict);
    }
    // Another object than the chain's leaf: a grant's frozen chain is stale; the chain this read inspected itself was raced.
    if !same_identity(initial.identity, frozen) {
        return Err(raced);
    }
    if local && initial.attributes & geppio_platform::NOT_LOCAL != 0 {
        return Err(DocumentError::Unsupported);
    }
    let size = file
        .metadata()
        .map_err(|_| DocumentError::Unavailable)?
        .len();
    if size > DOCUMENT_LIMIT as u64 {
        return Err(DocumentError::Oversized);
    }
    Ok((file, initial, size))
}

/// [`authorize`], then the read and the checks after it.
fn checked_read(
    path: &str,
    chain: &str,
    binding: Binding,
) -> Result<(Evidence, Decoded), DocumentError> {
    let target = plain(path)?;
    let (mut file, initial, size) = authorize(&target, chain, binding)?;
    // One byte past the authorized size tells growth apart.
    let mut bytes = Vec::with_capacity(size as usize);
    (&mut file)
        .take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| DocumentError::Unavailable)?;
    if bytes.len() > DOCUMENT_LIMIT {
        return Err(DocumentError::Oversized);
    }
    let decoded = codec::decode(&bytes)?;
    let after = geppio_platform::handle_stamp(&file).ok_or(DocumentError::Unavailable)?;
    let length = file
        .metadata()
        .map_err(|_| DocumentError::Unavailable)?
        .len();
    drop(file);
    // The path's stamp brackets the last chain check, so a swap and a swap back between the
    // two cannot pass.
    let first = geppio_platform::file_stamp(&target);
    let again = store::inspect(path, Expect::File, &mut HostFs).map_err(explorer)?;
    let last = geppio_platform::file_stamp(&target);
    if after != initial
        || first != Some(after)
        || last != Some(after)
        || length != bytes.len() as u64
        || again.chain != chain
    {
        return Err(DocumentError::Conflict);
    }
    let fingerprint = fingerprint(&bytes);
    Ok((
        Evidence {
            path: path.to_owned(),
            chain: chain.to_owned(),
            stamp: after,
            size: length,
            bytes,
            fingerprint,
        },
        decoded,
    ))
}

/// Opens a file for a new document: [`read`] plus its name and label.
pub fn open(path: &str) -> Result<Opened, DocumentError> {
    let (evidence, decoded) = read(path)?;
    Ok(opened(path, evidence, decoded))
}

/// Opens a scanned search result through its frozen `chain` ([`read_frozen`]).
pub fn open_frozen(path: &str, chain: &str) -> Result<Opened, DocumentError> {
    let (evidence, decoded) = read_frozen(path, chain)?;
    Ok(opened(path, evidence, decoded))
}

/// Opens a listed file (the Explorer, Quick Open) through its frozen `chain`
/// ([`read_granted`]).
pub fn open_granted(path: &str, chain: &str) -> Result<Opened, DocumentError> {
    let (evidence, decoded) = read_granted(path, chain)?;
    Ok(opened(path, evidence, decoded))
}

fn opened(path: &str, evidence: Evidence, decoded: Decoded) -> Opened {
    let (name, label) = name_and_label(path);
    Opened {
        evidence,
        decoded,
        name,
        label,
    }
}

/// The file still holds exactly what `original` froze (`sameEvidence`); a read refusal
/// propagates (the file is gone, or is no longer supported text). With `frozen` the read is
/// bound to `original`'s chain as a scanned result's ([`read_frozen`]): the path must still
/// carry it, the file must be local and is opened as itself, and the handle must be the
/// chain's leaf before a byte is read.
fn unchanged(original: &Evidence, frozen: bool) -> Result<bool, DocumentError> {
    let (disk, _) = if frozen {
        read_frozen(&original.path, &original.chain)?
    } else {
        read(&original.path)?
    };
    Ok(disk == *original)
}

/// Whether the injected fault after a rename fires (never outside tests).
fn fault_after_rename() -> bool {
    #[cfg(test)]
    {
        FAIL_AFTER_RENAME.with(|fault| fault.replace(false))
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// Where a test does what another program may, between a rename of the application's own and
/// the check of the file at its new name, `path` (nothing outside tests).
pub(crate) fn after_rename(path: &str) {
    #[cfg(test)]
    if let Some(run) = AFTER_RENAME.with(std::cell::RefCell::take) {
        run(path);
    }
    #[cfg(not(test))]
    let _ = path;
}

/// The same file system object: volume, index and creation time (the link count may move).
pub fn same_file(a: geppio_platform::Identity, b: geppio_platform::Identity) -> bool {
    same_identity(a, b)
}

fn same_identity(a: geppio_platform::Identity, b: geppio_platform::Identity) -> bool {
    a.volume_serial == b.volume_serial
        && a.file_index == b.file_index
        && a.creation_time == b.creation_time
}

/// Whether `now`, read at the name the application just gave the file, is the file `before`
/// describes ([`FileId::renamed_from`](geppio_core::explorer::FileId::renamed_from)), with the
/// same bytes.
pub fn renamed_from(before: &Evidence, now: &Evidence) -> bool {
    let (own, found) = (before.stamp.identity, now.stamp.identity);
    file_id(found).renamed_from(file_id(own)) && before.bytes == now.bytes
}

/// A random temporary name in the target's folder (`.geppio-<uuid>.tmp`): 128 bits from
/// the process's randomly seeded hasher keys, the time and a counter. Exclusive creation
/// is the collision guarantee; the name only needs to be unpredictable enough not to
/// collide.
fn temporary_name() -> String {
    use std::hash::{BuildHasher as _, Hasher as _};
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let word = |salt: u64| {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(nanos);
        hasher.write_u64(count);
        hasher.write_u64(salt);
        hasher.write_u32(std::process::id());
        hasher.finish()
    };
    let (a, b) = (word(1), word(2));
    format!(
        ".geppio-{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}.tmp",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        0x8000 | (b >> 48) & 0x3fff,
        b & 0xffff_ffff_ffff
    )
}

/// Saves `bytes` over the file `original` describes (see the module documentation).
/// Returns the new evidence, or `original` itself when the bytes are unchanged.
pub fn save(original: &Evidence, bytes: &[u8]) -> Result<Evidence, DocumentError> {
    save_checked(original, bytes, false, &|| true)
}

/// The filtered replacement's write over a reviewed file (`replaceSearchFile`'s
/// `replaceBytes`): [`save`] with every comparison of the target bound to the scan's frozen
/// chain ([`read_frozen`]), and `current` (the caller's authority: the preview, the root and
/// the window) checked with each comparison and after the rename. A caller that went before
/// the rename is `stale` and nothing is replaced; after it, `unconfirmed`.
pub fn save_frozen(
    original: &Evidence,
    bytes: &[u8],
    current: &dyn Fn() -> bool,
) -> Result<Evidence, DocumentError> {
    save_checked(original, bytes, true, current)
}

fn save_checked(
    original: &Evidence,
    bytes: &[u8],
    frozen: bool,
    current: &dyn Fn() -> bool,
) -> Result<Evidence, DocumentError> {
    let check = || -> Result<(), DocumentError> {
        if !unchanged(original, frozen)? {
            return Err(DocumentError::Conflict);
        }
        if !current() {
            return Err(DocumentError::Stale);
        }
        Ok(())
    };
    check()?;
    if bytes == original.bytes.as_slice() {
        return Ok(original.clone());
    }
    // The Windows read-only attribute.
    if original.stamp.attributes & READ_ONLY != 0 {
        return Err(DocumentError::Write);
    }
    let folder = paths::parent(&original.path).ok_or(DocumentError::Unsupported)?;
    let name = paths::basename(&original.path).to_owned();
    // The folder is held as the identity the chain froze from before the temporary exists
    // until the replacement is done: it cannot be renamed, moved or replaced meanwhile, and
    // the temporary is created, renamed and (when the save does not commit) deleted through
    // its own handle under it.
    let folder_identity =
        frozen_identity(original.parent_chain()).ok_or(DocumentError::Conflict)?;
    let pin = geppio_platform::pin_folder(&plain(folder)?, folder_identity)
        .ok_or(DocumentError::Conflict)?;
    let temporary_name = temporary_name();
    let temporary = paths::join(folder, &temporary_name);
    // A temporary that was created but could not be deleted again (`Unknown`) may hold
    // bytes in the folder: the outcome is unconfirmed, as for a new file.
    let mut staged =
        geppio_platform::create_in(&pin, &temporary_name).map_err(|outcome| match outcome {
            CreateOutcome::Unknown => DocumentError::Unconfirmed,
            CreateOutcome::Exists | CreateOutcome::Denied => DocumentError::Write,
        })?;
    let identity = staged.identity();
    // The temporary read back as the object this host created (for a frozen write: through
    // the chain its own identity and the pinned folder's make, local and opened as itself).
    let read_created = |path: &str, identity: geppio_platform::Identity| {
        if frozen {
            let chain = format!("{}/{}", identity_text(identity), original.parent_chain());
            read_bound(path, &chain, Binding::Local)
        } else {
            read(path)
        }
    };
    let staged_ready = (|| -> Result<(), DocumentError> {
        let mut file = staged.file().ok_or(DocumentError::Write)?;
        file.write_all(bytes).map_err(|_| DocumentError::Write)?;
        file.sync_all().map_err(|_| DocumentError::Write)?;
        check()?;
        let (ready, _) = read_created(&temporary, identity).map_err(|_| DocumentError::Conflict)?;
        if ready.parent_chain() != original.parent_chain()
            || !same_identity(ready.stamp.identity, identity)
            || ready.bytes != bytes
        {
            return Err(DocumentError::Conflict);
        }
        check()
    })();
    // Before the rename a refusal deletes the temporary through its handle; a temporary that
    // could not be deleted makes the outcome unconfirmed (it holds the new bytes).
    if let Err(code) = staged_ready {
        return Err(if staged.discard() {
            code
        } else {
            DocumentError::Unconfirmed
        });
    }
    match staged.rename_replace(&pin, &name) {
        RenameOutcome::Moved => {}
        RenameOutcome::Denied => {
            // Nothing was replaced: the temporary goes (through its handle), then the
            // target is compared once more.
            let discarded = staged.discard();
            drop(pin);
            return match unchanged(original, frozen) {
                Ok(true) if discarded => Err(DocumentError::Write),
                _ => Err(DocumentError::Unconfirmed),
            };
        }
        RenameOutcome::Exists | RenameOutcome::Unknown => return Err(DocumentError::Unconfirmed),
    }
    // The new name may have given the file the creation time of one that had it moments before:
    // the handle that was renamed, which can be no other file, says which, and the read-back is
    // held to the whole identity.
    let renamed = staged.file().and_then(geppio_platform::handle_identity);
    staged.close();
    drop(pin);
    after_rename(&original.path);
    if fault_after_rename() {
        return Err(DocumentError::Unconfirmed);
    }
    let identity = renamed.ok_or(DocumentError::Unconfirmed)?;
    let (evidence, _) =
        read_created(&original.path, identity).map_err(|_| DocumentError::Unconfirmed)?;
    if !same_identity(evidence.stamp.identity, identity)
        || evidence.bytes != bytes
        || evidence.parent_chain() != original.parent_chain()
        || !current()
    {
        return Err(DocumentError::Unconfirmed);
    }
    Ok(evidence)
}

/// A Save As destination after its checks: the folder's chain, and the existing file's
/// evidence when the name is taken (it needs the native confirmation, then [`save`]).
#[derive(Clone, Debug)]
pub struct Destination {
    pub path: String,
    pub parent_chain: String,
    pub existing: Option<Evidence>,
}

/// Checks a Save As destination (`saveAs` up to the overwrite confirmation): an absolute
/// drive path at most 8192 bytes long, a valid basename, no `.git` component, outside every
/// protected folder, in a plain folder; an existing name must be a supported text file.
pub fn destination(
    path: &str,
    protected: &[std::path::PathBuf],
) -> Result<Destination, DocumentError> {
    let name = paths::basename(path);
    if path.len() > 8192
        || !paths::lexical(path)
        || names::created(name).is_err()
        || path.split('\\').any(names::is_git)
        || protected.is_empty()
        || crate::host_fs::inside_protected(path, protected)
    {
        return Err(DocumentError::Unsupported);
    }
    let folder = paths::parent(path).ok_or(DocumentError::Unsupported)?;
    let parent_chain = store::inspect(folder, Expect::Directory, &mut HostFs)
        .map_err(explorer)?
        .chain;
    let existing = match std::fs::symlink_metadata(plain(path)?) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(DocumentError::Unavailable),
        Ok(_) => {
            let (evidence, _) = read(path)?;
            if evidence.parent_chain() != parent_chain {
                return Err(DocumentError::Conflict);
            }
            Some(evidence)
        }
    };
    Ok(Destination {
        path: path.to_owned(),
        parent_chain,
        existing,
    })
}

/// Writes `bytes` to the new file `destination` names (no file existed when it was
/// checked): exclusive creation under the pinned folder, flush, then the read-back. A
/// refusal before the creation keeps everything as it was; a refusal before the flush
/// deletes the new file through its handle (`unconfirmed` if that delete fails); any doubt
/// after the flush is `unconfirmed`.
pub fn create(destination: &Destination, bytes: &[u8]) -> Result<Evidence, DocumentError> {
    let folder = paths::parent(&destination.path).ok_or(DocumentError::Unsupported)?;
    let name = paths::basename(&destination.path);
    let same_folder = || {
        store::inspect(folder, Expect::Directory, &mut HostFs)
            .is_ok_and(|evidence| evidence.chain == destination.parent_chain)
    };
    // The folder is held as the identity its chain froze through the creation and the write.
    let folder_identity =
        frozen_identity(&destination.parent_chain).ok_or(DocumentError::Conflict)?;
    let pin = geppio_platform::pin_folder(&plain(folder)?, folder_identity)
        .ok_or(DocumentError::Conflict)?;
    if !same_folder() {
        return Err(DocumentError::Conflict);
    }
    let target = plain(&destination.path)?;
    let mut created = match geppio_platform::create_in(&pin, name) {
        Ok(created) => created,
        Err(CreateOutcome::Exists) => return Err(DocumentError::Conflict),
        Err(CreateOutcome::Denied) => return Err(DocumentError::Write),
        Err(CreateOutcome::Unknown) => return Err(DocumentError::Unconfirmed),
    };
    let identity = created.identity();
    // Until it is written and flushed, a refusal deletes the new file through its handle.
    let refuse = |created: geppio_platform::PinnedFile, code: DocumentError| {
        if created.discard() {
            code
        } else {
            DocumentError::Unconfirmed
        }
    };
    let leaf = geppio_platform::file_identity(&target);
    if !leaf.is_some_and(|l| same_identity(l, identity)) || !same_folder() {
        return Err(refuse(created, DocumentError::Conflict));
    }
    let written = created
        .file()
        .is_some_and(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()).is_ok());
    if !written {
        return Err(refuse(created, DocumentError::Write));
    }
    created.keep();
    created.close();
    drop(pin);
    let (evidence, _) = read(&destination.path).map_err(|_| DocumentError::Unconfirmed)?;
    if !same_identity(evidence.stamp.identity, identity)
        || evidence.bytes != bytes
        || evidence.parent_chain() != destination.parent_chain
    {
        return Err(DocumentError::Unconfirmed);
    }
    Ok(evidence)
}

/// Rereads the file `original` describes (`reload`): its folder chain must be the one the
/// document was opened in, and two complete reads must agree.
pub fn reload(original: &Evidence) -> Result<(Evidence, Decoded), DocumentError> {
    reload_at(&original.path, original.parent_chain())
}

/// [`reload`] of the file at `path`, whose folders have the chain `parents`.
pub(crate) fn reload_at(path: &str, parents: &str) -> Result<(Evidence, Decoded), DocumentError> {
    let (candidate, decoded) = read(path)?;
    if candidate.parent_chain() != parents {
        return Err(DocumentError::Conflict);
    }
    let (verified, _) = read(path)?;
    if verified != candidate {
        return Err(DocumentError::Conflict);
    }
    Ok((verified, decoded))
}

/// What a test runs during a write in the place of another program, with the path the write is
/// about to make or made ([`after_rename`]).
#[cfg(test)]
pub(crate) type Meanwhile = Box<dyn FnOnce(&str)>;

#[cfg(test)]
thread_local! {
    /// Test-only fault: the next write on this thread fails its read-back after the rename,
    /// as if the result could not be confirmed.
    pub(crate) static FAIL_AFTER_RENAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Test-only: what [`after_rename`] runs, once, after the next rename on this thread.
    static AFTER_RENAME: std::cell::RefCell<Option<Meanwhile>> =
        const { std::cell::RefCell::new(None) };
}

/// After the next rename on this thread, `run` does what another program may, with the path of
/// the file there.
#[cfg(all(test, windows))]
pub(crate) fn run_after_rename(run: impl FnOnce(&str) + 'static) {
    AFTER_RENAME.set(Some(Box::new(run)));
}

/// After the next rename on this thread another program deletes the file at the new name and
/// writes one with the same bytes and the same creation time there: only the index tells the two
/// apart. The system gives a freed name's creation time to the next file by itself, but not on
/// every volume nor after a while, so the test sets it.
#[cfg(all(test, windows))]
pub(crate) fn swap_after_rename() {
    run_after_rename(|path| {
        let file = std::fs::metadata(path).and_then(|file| file.created());
        let (bytes, created) = (std::fs::read(path), file.expect("the renamed file"));
        std::fs::remove_file(path).expect("the name is free");
        std::fs::write(path, bytes.expect("the renamed file")).expect("another file");
        crate::testkit::set_created_at(path.as_ref(), created);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_labels_and_temporaries() {
        assert_eq!(
            name_and_label(r"C:\proj\src\a.ts"),
            ("a.ts".to_owned(), "src/a.ts".to_owned())
        );
        assert_eq!(
            name_and_label(r"C:\a.txt"),
            ("a.txt".to_owned(), "a.txt".to_owned())
        );
        assert_eq!(
            names_below(r"C:\Proj", r"c:\proj\src\a.ts"),
            Some(vec!["src".to_owned(), "a.ts".to_owned()])
        );
        assert_eq!(names_below(r"C:\Proj", r"C:\Project\a.ts"), None);
        // Case variants of different UTF-8 lengths never slice off a character boundary.
        assert_eq!(names_below("C:\\K", "C:\\\u{212A}\\a.txt"), None);
        assert_eq!(names_below("C:\\\u{212A}", "C:\\k\\a.txt"), None);
        assert_eq!(names_below(r"C:\Proj", r"C:\Proj"), None);
        let (a, b) = (temporary_name(), temporary_name());
        assert_ne!(a, b);
        assert!(a.starts_with(".geppio-") && a.ends_with(".tmp") && a.len() == 48);
        assert!(names::created(&a).is_ok());
    }

    /// A disposable canonical folder under the temp folder, removed afterwards.
    #[cfg(windows)]
    struct Scratch(std::path::PathBuf);

    #[cfg(windows)]
    impl Scratch {
        fn new(tag: &str) -> Self {
            let unique = format!(
                "geppio-docfs-{tag}-{}-{}",
                std::process::id(),
                temporary_name()
            );
            let base = std::fs::canonicalize(std::env::temp_dir()).expect("temp");
            let root = base.join(unique);
            std::fs::create_dir(&root).expect("scratch");
            Self(root)
        }
        /// The plain drive spelling of a child.
        fn path(&self, name: &str) -> String {
            let text = self.0.join(name).to_str().expect("unicode").to_owned();
            text.strip_prefix(r"\\?\")
                .map(str::to_owned)
                .unwrap_or(text)
        }
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .expect("list")
                .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    #[cfg(windows)]
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(windows)]
    #[test]
    #[allow(clippy::permissions_set_readonly_false)]
    fn read_save_and_conflicts_keep_exact_bytes() {
        let dir = Scratch::new("save");
        let path = dir.path("a.txt");
        std::fs::write(&path, b"\xef\xbb\xbfol\xc3\xa1\r\nb\n").expect("seed");
        let (evidence, decoded) = read(&path).expect("read");
        assert_eq!((decoded.text.as_str(), decoded.bom), ("olá\r\nb\n", true));
        // Unchanged bytes write nothing.
        assert_eq!(save(&evidence, &evidence.bytes).expect("same"), evidence);
        let next = codec::encode("novo\r\n", true).expect("encode");
        let saved = save(&evidence, &next).expect("save");
        assert_eq!(std::fs::read(&path).expect("bytes"), next);
        assert_ne!(
            saved.stamp.identity.file_index,
            evidence.stamp.identity.file_index
        );
        assert_eq!(
            dir.names(),
            vec!["a.txt".to_owned()],
            "no temporary is left"
        );
        // An external change after the read is a conflict and keeps the disk bytes.
        std::fs::write(&path, b"externo").expect("external");
        assert_eq!(save(&saved, b"x"), Err(DocumentError::Conflict));
        assert_eq!(std::fs::read(&path).expect("bytes"), b"externo");
        let (reloaded, decoded) = reload(&saved).expect("reload");
        assert_eq!(decoded.text, "externo");
        // A read-only target refuses before any temporary exists.
        let mut permissions = std::fs::metadata(&path).expect("meta").permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions.clone()).expect("readonly");
        let (locked, _) = read(&path).expect("read");
        assert_eq!(save(&locked, b"y"), Err(DocumentError::Write));
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).expect("writable");
        assert_eq!(dir.names(), vec!["a.txt".to_owned()]);
        let _ = reloaded;
    }

    /// The fingerprint is the SHA-256 of the bytes as lowercase hex (the standard's examples).
    #[test]
    fn fingerprints_are_the_sha256_of_the_bytes() {
        assert_eq!(
            fingerprint(b"").as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
        assert_eq!(
            fingerprint(b"abc").as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
    }

    /// An explicit open of a listed file never follows a name surrogate swapped in at the leaf:
    /// a junction (and a symbolic link, when this account may create one) is refused before
    /// anything behind it is opened; a plain file opens as itself.
    #[cfg(windows)]
    #[test]
    fn granted_opens_refuse_name_surrogates_at_the_leaf() {
        assert!(
            geppio_platform::name_surrogate(0xA000_000C),
            "IO_REPARSE_TAG_SYMLINK"
        );
        assert!(
            geppio_platform::name_surrogate(0xA000_0003),
            "IO_REPARSE_TAG_MOUNT_POINT"
        );
        assert!(
            !geppio_platform::name_surrogate(0x9000_001A),
            "IO_REPARSE_TAG_CLOUD_6"
        );
        let dir = Scratch::new("surrogate");
        let outside = Scratch::new("surrogate-outside");
        std::fs::write(outside.0.join("segredo.txt"), b"segredo").expect("seed");
        let plain_file = dir.path("a.txt");
        std::fs::write(&plain_file, b"valor").expect("seed");
        assert!(geppio_platform::open_read_granted(&plain(&plain_file).unwrap()).is_ok());
        let junction = dir.path("atalho");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&junction)
            .arg(&outside.0)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        assert!(made, "mklink /J must succeed in the temp folder");
        let refused = geppio_platform::open_read_granted(&plain(&junction).unwrap());
        assert!(
            matches!(refused, Err(geppio_platform::GrantedOpen::Surrogate)),
            "{refused:?}"
        );
        // A file symbolic link needs the privilege or Developer Mode; checked when available.
        let (evidence, _) = read(&plain_file).expect("read");
        std::fs::remove_file(&plain_file).expect("remove");
        let linked = std::process::Command::new("cmd")
            .args(["/c", "mklink"])
            .arg(&plain_file)
            .arg(outside.0.join("segredo.txt"))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if linked {
            let target = plain(&plain_file).unwrap();
            assert!(matches!(
                geppio_platform::open_read_granted(&target),
                Err(geppio_platform::GrantedOpen::Surrogate)
            ));
            assert_eq!(
                authorize(&target, &evidence.chain, Binding::Granted).err(),
                Some(DocumentError::Stale)
            );
            let _ = std::fs::remove_file(&plain_file);
        }
        let _ = std::process::Command::new("cmd")
            .args(["/c", "rmdir"])
            .arg(&junction)
            .status();
    }

    /// The pinned folder's ancestors cannot be renamed while the pin is held (the rename's
    /// destination is built from the pinned folder's path), and neither can the folder.
    #[cfg(windows)]
    #[test]
    fn a_pinned_folder_and_its_ancestors_cannot_be_renamed() {
        let dir = Scratch::new("pin");
        let outer = dir.0.join("a");
        let inner = outer.join("b");
        std::fs::create_dir_all(&inner).expect("folders");
        let inner_path = dir.path(r"a\b");
        let identity =
            geppio_platform::file_identity(&plain(&inner_path).unwrap()).expect("identity");
        let pin = geppio_platform::pin_folder(&plain(&inner_path).unwrap(), identity).expect("pin");
        assert!(std::fs::rename(&outer, dir.0.join("a2")).is_err());
        assert!(std::fs::rename(&inner, outer.join("b2")).is_err());
        drop(pin);
        std::fs::rename(&outer, dir.0.join("a2")).expect("free once released");
    }

    /// A save over a file that another program deleted and wrote anew moments before, as a
    /// version control checkout does: the system gives the new file, and then the saved one,
    /// the creation time of the deleted one, and the save is confirmed all the same.
    #[cfg(windows)]
    #[test]
    fn a_save_over_a_file_written_anew_moments_before_is_confirmed() {
        let dir = Scratch::new("anew");
        for (name, frozen) in [("a.txt", false), ("b.txt", true)] {
            let path = dir.path(name);
            let write = |over: &Evidence, bytes: &[u8]| {
                let saved = if frozen {
                    save_frozen(over, bytes, &|| true)
                } else {
                    save(over, bytes)
                };
                saved.unwrap_or_else(|code| panic!("{name}: {code:?}"))
            };
            crate::testkit::until_a_freed_name_gives_its_time(|| {
                std::fs::write(&path, b"first\n").expect("seed");
                crate::testkit::set_created(path.as_ref());
                let (deleted, _) = read(&path).expect("read");
                std::fs::remove_file(&path).expect("the name is free");
                std::fs::write(&path, b"second\n").expect("written anew");
                let (evidence, _) = read(&path).expect("read");
                let saved = write(&evidence, b"third\n");
                assert_eq!(std::fs::read(&path).expect("bytes"), b"third\n");
                let (before, after) = (evidence.stamp.identity, saved.stamp.identity);
                assert_ne!(before.file_index, after.file_index, "another file");
                // The evidence is the file's that is there now: the next save goes ahead.
                write(&saved, b"fourth\n");
                assert_eq!(std::fs::read(&path).expect("bytes"), b"fourth\n");
                let given = deleted.stamp.identity.creation_time;
                [before.creation_time, after.creation_time] == [given; 2]
            });
        }
        assert_eq!(dir.names(), ["a.txt", "b.txt"], "no temporary is left");
    }

    /// The read-back of a save is held to the file it wrote: another one with the same bytes,
    /// put there before the check, is not confirmed.
    #[cfg(windows)]
    #[test]
    fn a_file_put_in_the_place_of_the_saved_one_is_not_confirmed() {
        let dir = Scratch::new("swapped");
        let path = dir.path("a.txt");
        for frozen in [false, true] {
            std::fs::write(&path, b"first\n").expect("seed");
            let (evidence, _) = read(&path).expect("read");
            swap_after_rename();
            let saved = if frozen {
                save_frozen(&evidence, b"second\n", &|| true)
            } else {
                save(&evidence, b"second\n")
            };
            assert_eq!(saved, Err(DocumentError::Unconfirmed), "frozen: {frozen}");
            assert_eq!(std::fs::read(&path).expect("bytes"), b"second\n");
        }
    }

    /// A document follows its file to the new name when it is the same one with the same
    /// bytes, whatever its creation time.
    #[test]
    fn a_renamed_document_is_the_same_file_with_the_same_bytes() {
        let evidence = |index: u64, created: u64, bytes: &[u8]| Evidence {
            path: r"C:\p\a.txt".to_owned(),
            chain: format!("7:{index}:{created}/7:1:1000"),
            stamp: Stamp {
                identity: geppio_platform::Identity {
                    volume_serial: 7,
                    file_index: index,
                    creation_time: created,
                    links: 1,
                },
                attributes: 0,
                change_time: created,
            },
            size: bytes.len() as u64,
            bytes: bytes.to_vec(),
            fingerprint: None,
        };
        let own = evidence(3, 3000, b"text");
        assert!(renamed_from(&own, &evidence(3, 3000, b"text")));
        assert!(renamed_from(&own, &evidence(3, 1000, b"text")));
        assert!(!renamed_from(&own, &evidence(4, 3000, b"text")));
        assert!(!renamed_from(&own, &evidence(3, 3000, b"other")));
    }

    /// A file that another program puts at the destination once it was checked is never
    /// replaced: the creation takes only a name that is free.
    #[cfg(windows)]
    #[test]
    fn a_file_that_appears_after_the_check_is_kept() {
        let dir = Scratch::new("meanwhile");
        let protected = vec![std::path::PathBuf::from(r"C:\geppio-protected-none")];
        let checked = destination(&dir.path("notes.txt"), &protected).expect("destination");
        assert!(checked.existing.is_none());
        std::fs::write(dir.path("notes.txt"), b"outside\n").expect("another program's file");
        let refused = create(&checked, b"mine\n").unwrap_err();
        assert_eq!(refused, DocumentError::Conflict);
        let kept = std::fs::read(dir.path("notes.txt")).expect("bytes");
        assert_eq!(kept, b"outside\n");
    }

    #[cfg(windows)]
    #[test]
    fn refusals_and_save_as() {
        let dir = Scratch::new("as");
        let binary = dir.path("b.bin");
        std::fs::write(&binary, b"a\0b").expect("seed");
        assert_eq!(read(&binary).unwrap_err(), DocumentError::Unsupported);
        let big = dir.path("big.txt");
        std::fs::write(&big, vec![b'x'; DOCUMENT_LIMIT + 1]).expect("seed");
        assert_eq!(read(&big).unwrap_err(), DocumentError::Oversized);
        assert_eq!(
            read(&dir.path("missing.txt")).unwrap_err(),
            DocumentError::Unavailable
        );
        let protected = vec![std::path::PathBuf::from(r"C:\geppio-protected-none")];
        let fresh = destination(&dir.path("novo.md"), &protected).expect("destination");
        assert!(fresh.existing.is_none());
        let evidence = create(&fresh, b"# Novo\n").expect("create");
        assert_eq!(std::fs::read(&evidence.path).expect("bytes"), b"# Novo\n");
        // The name is now taken: a second create refuses; the destination reports the file.
        assert_eq!(create(&fresh, b"x").unwrap_err(), DocumentError::Conflict);
        let taken = destination(&dir.path("novo.md"), &protected).expect("taken");
        assert_eq!(taken.existing.as_ref(), Some(&evidence));
        let inside = vec![dir.0.clone()];
        assert_eq!(
            destination(&dir.path("x.txt"), &inside).unwrap_err(),
            DocumentError::Unsupported
        );
        assert_eq!(
            destination(&dir.path(".git"), &protected).unwrap_err(),
            DocumentError::Unsupported
        );
        assert_eq!(
            destination(&dir.path("a:b"), &protected).unwrap_err(),
            DocumentError::Unsupported
        );
    }
}
