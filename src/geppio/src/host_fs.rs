//! The host's read-only file calls the file modules share: the verbatim spelling every call
//! receives ([`verbatim`]), the Explorer's `lstat` (one open of the object as itself,
//! [`geppio_platform::file_status`]), `realpath` and listing over the standard library
//! ([`HostFs`]), the canonical spellings the
//! protected-folder checks compare ([`overlaps_protected`], [`inside_protected`]) and the text
//! form of an identity in a chain ([`frozen_identity`], [`identity_text`]).
//!
//! Every host call receives the same verbatim spelling (the verbatim prefix plus the drive path
//! the core validated), so the standard library and the identity query always name the same
//! object, and Win32 normalization never rewrites a component: a trailing dot or space stays
//! part of the name and a name like `COM1 .txt` is never mapped to a DOS device. Listing
//! enumerates one entry at a time and decodes each name through the path authority
//! ([`geppio_fs::ListedName::from_os`]); the model stops at its own limit.
use std::path::{Path, PathBuf};

use geppio_core::explorer::ExplorerError;
use geppio_core::explorer::listing::{Stat, StatKind};
use geppio_core::explorer::store::ExplorerFs;
use geppio_fs::ListedName;

/// The verbatim form of a drive path (`C:\x` → `\\?\C:\x`). The core only hands out
/// lexical drive paths; anything else is refused rather than guessed.
pub fn verbatim(path: &str) -> Result<String, ExplorerError> {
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

    /// The longest identity text this host writes ([`IDENTITY_TEXT_BYTES`]).
    fn identity_bytes(&self) -> usize {
        IDENTITY_TEXT_BYTES
    }

    /// `realpath`: the canonical spelling without the verbatim `\\?\` prefix; a canonical
    /// UNC path or one that is not Unicode cannot be compared and is refused.
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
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
fn stat_of(status: geppio_platform::Status) -> Stat {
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
        identity: identity_text(identity),
    }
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

/// The identity a frozen chain recorded for its first object (`volume:index:creation`).
pub fn frozen_identity(chain: &str) -> Option<geppio_platform::Identity> {
    let mut parts = chain.split('/').next()?.split(':');
    let identity = geppio_platform::Identity {
        volume_serial: parts.next()?.parse().ok()?,
        file_index: parts.next()?.parse().ok()?,
        creation_time: parts.next()?.parse().ok()?,
        links: 1,
    };
    parts.next().is_none().then_some(identity)
}

/// The longest text of an identity ([`identity_text`]): a 32-bit volume serial (10 decimal
/// digits at most), a 64-bit file index and a 64-bit creation time (20 each), and the two
/// colons between them. A creation counts the identity it has not witnessed yet at this
/// length against the Explorer's byte budget, so it is never refused once written.
pub const IDENTITY_TEXT_BYTES: usize = 10 + 1 + 20 + 1 + 20;

/// The text form of an identity in a chain.
pub fn identity_text(id: geppio_platform::Identity) -> String {
    format!(
        "{}:{}:{}",
        id.volume_serial, id.file_index, id.creation_time
    )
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
        assert_eq!(stat_of(status(0, 0, 1)).identity, "7:42:1000");
    }

    /// The longest identity text is what a creation counts for the identity it has not
    /// witnessed yet: no identity is longer.
    #[test]
    fn no_identity_text_is_longer_than_its_bound() {
        let longest = Identity {
            volume_serial: u32::MAX,
            file_index: u64::MAX,
            creation_time: u64::MAX,
            links: 1,
        };
        assert_eq!(identity_text(longest).len(), IDENTITY_TEXT_BYTES);
        assert_eq!(HostFs.identity_bytes(), IDENTITY_TEXT_BYTES);
    }
}
