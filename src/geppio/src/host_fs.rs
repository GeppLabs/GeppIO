//! The host's read-only file calls the file modules share: the verbatim spelling every call
//! receives ([`verbatim`]), the Explorer's `lstat`, `realpath` and listing over the standard
//! library and [`geppio_platform::file_identity`] ([`HostFs`]), the canonical spellings the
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

    /// `lstat`: never follows a link. On Windows the standard library reports symbolic links
    /// and junctions (mount points) as links; other reparse points
    /// (cloud placeholders, for example) are their directory or file kind. The kind and the identity are read from the same verbatim path.
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        let path = verbatim(path)?;
        let meta = std::fs::symlink_metadata(&path).map_err(|_| ExplorerError::Unavailable)?;
        let kind = meta.file_type();
        let kind = if kind.is_symlink() {
            StatKind::Link
        } else if kind.is_dir() {
            StatKind::Directory
        } else if kind.is_file() {
            StatKind::File
        } else {
            StatKind::Other
        };
        let id = geppio_platform::file_identity(&path).ok_or(ExplorerError::Unavailable)?;
        Ok(Stat {
            kind,
            links: u64::from(id.links),
            identity: format!(
                "{}:{}:{}",
                id.volume_serial, id.file_index, id.creation_time
            ),
        })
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

/// The text form of an identity in a chain.
pub fn identity_text(id: geppio_platform::Identity) -> String {
    format!(
        "{}:{}:{}",
        id.volume_serial, id.file_index, id.creation_time
    )
}
