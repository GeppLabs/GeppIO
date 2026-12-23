//! The host's read-only file calls the file modules share: the verbatim spelling every call
//! receives ([`verbatim`]), the Explorer's `lstat` (one open of the object as itself,
//! [`geppio_platform::file_status`]), `realpath` and listing over the standard library
//! ([`HostFs`]), the canonical spellings the
//! protected-folder checks compare ([`overlaps_protected`], [`inside_protected`]) and an
//! object's identity as the Explorer's model holds it ([`file_id`]) and as a chain records it
//! ([`frozen_identity`], [`identity_text`]).
//!
//! Every host call receives the same verbatim spelling (the verbatim prefix plus the drive path
//! the core validated), so the standard library and the identity query always name the same
//! object, and Win32 normalization never rewrites a component: a trailing dot or space stays
//! part of the name and a name like `COM1 .txt` is never mapped to a DOS device. Listing
//! enumerates one entry at a time and decodes each name through the path authority
//! ([`geppio_fs::ListedName::from_os`]); the model stops at its own limit.
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use geppio_core::explorer::listing::{Stat, StatKind};
use geppio_core::explorer::store::ExplorerFs;
use geppio_core::explorer::{Changed, ExplorerError, FileId};
use geppio_fs::ListedName;

/// The paths asked of the system while a test notes them, by its own thread and by those that
/// look for it; one that was opened as a folder, or resolved, which follows a link there, a
/// second time with a `\` at its end.
#[cfg(test)]
pub mod asked {
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex};

    pub type Record = Arc<Mutex<Vec<String>>>;

    thread_local! {
        static HERE: RefCell<Option<Record>> = const { RefCell::new(None) };
    }

    /// Begins to note, in a new record.
    pub fn note() {
        HERE.set(Some(Record::default()));
    }

    /// Ends it: all that was noted.
    pub fn noted() -> Vec<String> {
        std::mem::take(&mut *HERE.take().unwrap().lock().unwrap())
    }

    /// The record of this thread, for one that looks for it.
    pub fn record() -> Option<Record> {
        HERE.with_borrow(Clone::clone)
    }

    /// Notes in the record of another thread.
    pub fn note_in(record: Option<Record>) {
        HERE.set(record);
    }

    pub(super) fn push(path: &str) {
        HERE.with_borrow(|record| {
            if let Some(record) = record {
                record.lock().unwrap().push(path.to_owned());
            }
        });
    }
}

/// Notes ([`asked`]) that what is at `path` is opened as a folder or resolved.
#[cfg(test)]
pub fn followed(path: &str) {
    let _ = verbatim(&format!(r"{path}\"));
}

/// The verbatim form of a drive path (`C:\x` → `\\?\C:\x`). The core only hands out
/// lexical drive paths; anything else is refused rather than guessed.
pub fn verbatim(path: &str) -> Result<String, ExplorerError> {
    #[cfg(test)]
    asked::push(path);
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
    if !drive || path.contains('\0') {
        return Err(ExplorerError::Unsupported);
    }
    Ok(format!(r"\\?\{path}"))
}

/// The host file system: every failure it cannot classify is `Unavailable`.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostFs;

impl ExplorerFs for HostFs {
    type Dir = std::fs::ReadDir;

    /// `lstat`: never follows a link. Nothing at the path is [`ExplorerError::Unavailable`].
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        status(path)?.ok_or(ExplorerError::Unavailable)
    }

    /// `lstat` of a listed entry: `Ok(None)` when nothing is at its path any more.
    fn lstat_entry(&mut self, path: &str) -> Result<Option<Stat>, ExplorerError> {
        status(path)
    }

    /// `realpath`: the canonical spelling without the verbatim `\\?\` prefix; a canonical
    /// UNC path or one that is not Unicode cannot be compared and is refused.
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        #[cfg(test)]
        followed(path);
        let path = verbatim(path)?;
        let canonical = std::fs::canonicalize(&path).map_err(|_| ExplorerError::Unavailable)?;
        plain_path(&canonical).ok_or(ExplorerError::Unsupported)
    }

    fn open_dir(&mut self, path: &str) -> Result<Self::Dir, ExplorerError> {
        let path = verbatim(path)?;
        std::fs::read_dir(&path).map_err(|_| ExplorerError::Unavailable)
    }

    /// The next name as enumerated (UTF-16 on Windows, so an unpaired surrogate is kept as
    /// [`ListedName::Invalid`] and refused by the listing rules).
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        let entry = dir.next()?;
        Some(
            entry
                .map(|entry| ListedName::from_os(&entry.file_name()))
                .map_err(|_| ExplorerError::Unavailable),
        )
    }

    /// When the folder at `folder` last changed, from one open of the folder as itself, as
    /// [`Self::lstat`]'s.
    fn changed(&mut self, folder: &str) -> Option<Changed> {
        let status = geppio_platform::file_status(&verbatim(folder).ok()?);
        changed_of(status.ok().flatten()?, clock())
    }
}

/// The object at `path` as `lstat` reports it, from one open of the object as itself
/// ([`geppio_platform::file_status`]: no access right, every sharing right, a link or
/// junction never followed): its kind, links and identity all describe that one object.
/// `Ok(None)` when nothing is at the path; any other failure is
/// [`ExplorerError::Unavailable`].
///
/// The kind follows the standard library's rule: a reparse point whose tag is a name
/// surrogate (a symbolic link, a junction or mount point) is a link; any other object is a
/// folder when it has the directory attribute, else a file, so another reparse point (a
/// cloud placeholder, for example) keeps its folder or file kind. The open asks for no access
/// right, so it reads no content and recalls nothing.
fn status(path: &str) -> Result<Option<Stat>, ExplorerError> {
    let path = verbatim(path)?;
    let status = geppio_platform::file_status(&path).map_err(|_| ExplorerError::Unavailable)?;
    Ok(status.map(stat_of))
}

/// What one open of an object reported, as `lstat` shows it (see [`status`]).
pub fn stat_of(status: geppio_platform::Status) -> Stat {
    let (attributes, identity) = (status.stamp.attributes, status.stamp.identity);
    let link = attributes & geppio_platform::REPARSE_POINT != 0
        && geppio_platform::name_surrogate(status.reparse_tag);
    let kind = if link {
        StatKind::Link
    } else if attributes & geppio_platform::DIRECTORY != 0 {
        StatKind::Directory
    } else {
        StatKind::File
    };
    Stat {
        kind,
        links: u64::from(identity.links),
        identity: file_id(identity),
    }
}

/// The units of a change time in a second: it counts 100 ns.
const SECOND: u64 = 10_000_000;

/// The seconds from 1601, where change times start, to 1970.
const TO_1970: u64 = 11_644_473_600;

/// How old a change time must be, at the least, for a change that comes after it to have
/// another one: several steps of the system's clock, the longest of which take some 16 ms.
const SETTLED: u64 = SECOND / 10;

/// The system's clock as a change time.
fn clock() -> Option<u64> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let now = u64::try_from(now.as_nanos() / 100).ok()?;
    now.checked_add(TO_1970 * SECOND)
}

/// When the folder that one open described last changed, `now` being the clock: nothing for a
/// link or a file, and nothing where the file system keeps no such time, which is 0. A time
/// ahead of the clock, which another machine may give, is never settled.
fn changed_of(status: geppio_platform::Status, now: Option<u64>) -> Option<Changed> {
    let at = status.stamp.change_time;
    let stat = stat_of(status);
    if stat.kind != StatKind::Directory || at == 0 {
        return None;
    }
    let age = now.and_then(|now| now.checked_sub(at));
    Some(Changed {
        identity: stat.identity,
        at,
        settled: age.is_some_and(|age| age >= SETTLED),
    })
}

/// A canonical path as the drive spelling the Explorer compares: `\\?\C:\x` → `C:\x`.
/// `\\?\UNC\…`, any other device form and non-Unicode paths give `None`.
pub fn plain_path(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    let bytes = text.as_bytes();
    let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
    drive.then(|| text.to_owned())
}

/// Whether choosing `project` would touch a protected folder (an app profile): `project` is
/// that folder, one of its ancestors, or lies inside it. Because the Explorer writes,
/// a project inside any protected folder. Windows paths compare without regard to case and
/// lexically; the canonical spellings of the protected folders join the list beforehand
/// ([`protected_spellings`]).
pub fn overlaps_protected(project: &str, protected: &[String]) -> bool {
    let fold = |p: &str| p.trim_end_matches('\\').to_lowercase();
    let project = fold(project);
    protected.iter().any(|dir| {
        let dir = fold(dir);
        dir == project
            || dir.starts_with(&format!("{project}\\"))
            || project.starts_with(&format!("{dir}\\"))
    })
}

/// Whether the file `path` is a protected folder or lies inside one (a Save As destination
/// that is refused: never write into an app profile). Compared like
/// [`overlaps_protected`], with the protected folders' canonical spellings.
pub fn inside_protected(path: &str, protected: &[PathBuf]) -> bool {
    let fold = |p: &str| p.trim_end_matches('\\').to_lowercase();
    let path = fold(path);
    protected_spellings(protected).iter().any(|dir| {
        let dir = fold(dir);
        path == dir || path.starts_with(&format!("{dir}\\"))
    })
}

/// The canonical drive spelling of `dir` even when it does not exist yet: the deepest
/// existing ancestor is canonicalized (links, junctions and short names resolved) and the
/// missing components are appended as they are.
pub fn canonical_with_tail(dir: &Path) -> Option<String> {
    let mut missing = Vec::new();
    let mut current = dir;
    loop {
        if let Ok(canonical) = std::fs::canonicalize(current) {
            let mut path = PathBuf::from(plain_path(&canonical)?);
            for part in missing.iter().rev() {
                path.push(part);
            }
            return path.to_str().map(str::to_owned);
        }
        missing.push(current.file_name()?.to_owned());
        current = current.parent()?;
    }
}

/// The protected folders as the check compares them: each given spelling and the canonical
/// spelling of its deepest existing ancestor with the missing tail (a junction or short name
/// may hide a profile that does not exist yet).
pub fn protected_spellings(protected: &[PathBuf]) -> Vec<String> {
    let mut out = Vec::new();
    for dir in protected {
        if let Some(text) = dir.to_str() {
            out.push(text.to_owned());
        }
        if let Some(canonical) = canonical_with_tail(dir) {
            out.push(canonical);
        }
    }
    out
}

/// An object's identity as the Explorer's model holds it.
pub fn file_id(id: geppio_platform::Identity) -> FileId {
    FileId {
        volume: u64::from(id.volume_serial),
        index: id.file_index,
        created: id.creation_time,
    }
}

/// The identity a frozen chain recorded for its first object (`volume:index:creation`).
pub fn frozen_identity(chain: &str) -> Option<geppio_platform::Identity> {
    let id = FileId::first_of(chain)?;
    Some(geppio_platform::Identity {
        volume_serial: u32::try_from(id.volume).ok()?,
        file_index: id.index,
        creation_time: id.created,
        links: 1,
    })
}

/// The text form of an identity in a chain.
pub fn identity_text(id: geppio_platform::Identity) -> String {
    file_id(id).to_string()
}

#[cfg(test)]
mod tests {
    use geppio_core::explorer::NodeKind;
    use geppio_core::explorer::listing::classify;
    use geppio_platform::{Identity, Stamp, Status};

    use super::*;

    /// A status as one open reports it.
    fn status(attributes: u32, reparse_tag: u32, links: u32) -> Status {
        Status {
            stamp: Stamp {
                identity: Identity {
                    volume_serial: 7,
                    file_index: 42,
                    creation_time: 1000,
                    links,
                },
                attributes,
                change_time: 0,
            },
            last_write: 0,
            size: 0,
            reparse_tag,
        }
    }

    /// The kind follows the standard library's rule from the attributes and the reparse tag
    /// of the one open: a name surrogate (a symbolic link, a junction or mount point) is a
    /// link, in a folder or not; any other reparse point (a cloud placeholder) keeps its
    /// folder or file kind; a file with more than one link is blocked by the listing.
    #[test]
    fn one_open_gives_the_kind_links_and_identity() {
        const DIRECTORY: u32 = geppio_platform::DIRECTORY;
        const REPARSE: u32 = geppio_platform::REPARSE_POINT;
        const SYMLINK: u32 = 0xA000_000C;
        const MOUNT_POINT: u32 = 0xA000_0003;
        const CLOUD: u32 = 0x9000_001A;
        let kind = |attributes, tag| stat_of(status(attributes, tag, 1)).kind;
        assert_eq!(kind(0, 0), StatKind::File);
        assert_eq!(kind(DIRECTORY, 0), StatKind::Directory);
        assert_eq!(kind(REPARSE, SYMLINK), StatKind::Link);
        assert_eq!(kind(DIRECTORY | REPARSE, SYMLINK), StatKind::Link);
        assert_eq!(kind(DIRECTORY | REPARSE, MOUNT_POINT), StatKind::Link);
        assert_eq!(kind(DIRECTORY | REPARSE, CLOUD), StatKind::Directory);
        assert_eq!(kind(REPARSE, CLOUD), StatKind::File);
        // A name-surrogate tag without the reparse attribute is no link.
        assert_eq!(kind(DIRECTORY, SYMLINK), StatKind::Directory);
        let shared = stat_of(status(0, 0, 2));
        assert_eq!(shared.links, 2);
        assert_eq!(classify(shared.kind, shared.links), NodeKind::Blocked);
        let identity = stat_of(status(0, 0, 1)).identity;
        assert_eq!(identity.to_string(), "7:42:1000");
    }

    /// A folder's change time is known by the folder itself: not through a link, not for a
    /// file, and not on a file system that keeps none. It is settled a tenth of a second later
    /// by the clock, and never while it is ahead of it or the clock is unknown.
    #[test]
    fn a_folder_s_change_time_is_settled_a_moment_later() {
        const DIRECTORY: u32 = geppio_platform::DIRECTORY;
        const REPARSE: u32 = geppio_platform::REPARSE_POINT;
        const MOUNT_POINT: u32 = 0xA000_0003;
        const AT: u64 = 1_000 * SECOND;
        let at = |attributes, tag, change_time, now| {
            let mut status = status(attributes, tag, 1);
            status.stamp.change_time = change_time;
            changed_of(status, now)
        };
        for (now, settled) in [
            (Some(AT + SECOND / 10), true),
            (Some(AT + SECOND / 10 - 1), false),
            (Some(AT), false),
            (Some(AT - SECOND), false),
            (None, false),
        ] {
            let found = at(DIRECTORY, 0, AT, now).expect("a folder's time");
            assert_eq!((found.at, found.settled), (AT, settled), "{now:?}");
            assert_eq!(found.identity.to_string(), "7:42:1000");
        }
        let later = Some(AT + SECOND);
        assert_eq!(at(0, 0, AT, later), None, "a file");
        assert_eq!(
            at(DIRECTORY | REPARSE, MOUNT_POINT, AT, later),
            None,
            "a link"
        );
        assert_eq!(at(DIRECTORY, 0, 0, later), None, "no time is kept");
    }

    /// The clock is the system's, in the unit of its change times: the time of a folder just
    /// made is the clock's, give or take a minute.
    #[cfg(windows)]
    #[test]
    fn a_new_folder_s_change_time_is_the_clock_s() {
        let started = clock().expect("the clock");
        let name = format!("geppio-test-changed-{}-{started}", std::process::id());
        let folder = crate::testkit::temp_folder().join(name);
        std::fs::create_dir(&folder).expect("a test folder");
        let found = HostFs.changed(folder.to_str().expect("a Unicode path"));
        std::fs::remove_dir(&folder).expect("removed");
        let at = found.expect("a folder's time").at;
        assert!(at.abs_diff(started) < 60 * SECOND, "{at} at {started}");
    }

    /// The identity a chain recorded is the one the system gave, at the extremes too; a chain
    /// that starts with none, or with a volume no system gives, has no identity to compare.
    #[test]
    fn a_chain_gives_back_the_identity_it_recorded() {
        for (volume_serial, number) in [(0, 0), (7, 42), (u32::MAX, u64::MAX)] {
            let identity = Identity {
                volume_serial,
                file_index: number,
                creation_time: number,
                links: 1,
            };
            let chain = format!("{}/7:2:2000/7:1:1000", identity_text(identity));
            assert_eq!(frozen_identity(&chain), Some(identity), "{chain}");
        }
        for chain in ["", "7:42", "x/7:1:1000", "4294967296:42:1000/7:1:1000"] {
            assert_eq!(frozen_identity(chain), None, "{chain:?}");
        }
    }
}
