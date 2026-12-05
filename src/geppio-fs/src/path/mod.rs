//! Paths: [`AbsPath`], an absolute location in one of the accepted forms, and [`RelPath`],
//! validated names below a folder.
//!
//! An absolute path is a drive path (`C:\a\b`, the drive root `C:\` included) or a network
//! path (`\\server\share\a`), with `\` separators only, no empty component, no trailing
//! separator (except the drive root) and at most [`MAX_UNITS`] UTF-16 units. Every component
//! after the root passes [`crate::name::component`], the rule for folders that already exist:
//! no `.` or `..`, no control character, no stream colon or other reserved character, none of
//! the device names the shown rule refuses (`CON`, `NUL`, `COM1`…), no trailing dot or space.
//! A component the system also maps to a device only outside the verbatim form (`com0`,
//! `conin$`, `con .txt`) is an ordinary name here. The namespace and device forms (`\\?\`, `\\.\`,
//! `\??\`), drive-relative (`C:a`) and root-relative (`\a`) paths and `/` separators are
//! refused. Nothing is normalised: a path is accepted as written or refused. The system
//! receives the verbatim spelling ([`AbsPath::verbatim`]), so it never rewrites a component.
//!
//! Comparing two spellings says nothing about identity: a folder is the same folder when its
//! identity is ([`crate::witness`]). [`AbsPath::within`] compares spellings, for paths a caller
//! already resolved.
pub mod native;

use std::path::{Path, PathBuf};

use crate::error::FsError;
use crate::name::{self, FileName};

/// The longest accepted path, in UTF-16 units (the verbatim prefix not counted).
pub const MAX_UNITS: usize = 8192;
/// The most names a [`RelPath`] holds.
pub const MAX_DEPTH: usize = 64;

const SEPARATOR: char = '\\';

/// An absolute path in an accepted form (see the module documentation).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AbsPath {
    text: String,
    /// The length of the root: `C:\` (3) or `\\server\share`.
    root: usize,
}

impl AbsPath {
    /// `text` when it is an absolute path in an accepted form.
    pub fn parse(text: &str) -> Result<Self, FsError> {
        if text.encode_utf16().count() > MAX_UNITS || text.contains('/') {
            return Err(FsError::Path);
        }
        let root = root_length(text).ok_or(FsError::Path)?;
        let rest = &text[root..];
        // A drive root ends in its separator; a share root is followed by one before each
        // component. Either way no part may be empty.
        let parts = if root == 3 || rest.is_empty() {
            rest
        } else {
            rest.strip_prefix(SEPARATOR)
                .filter(|parts| !parts.is_empty())
                .ok_or(FsError::Path)?
        };
        if !parts.is_empty() {
            for part in parts.split(SEPARATOR) {
                name::component(part).map_err(|_| FsError::Path)?;
            }
        }
        Ok(Self {
            text: text.to_owned(),
            root,
        })
    }

    /// A system-given path (such as the temp folder, which ends in a separator): its one
    /// trailing separator dropped, then [`AbsPath::parse`]. Not Unicode is refused.
    pub fn from_path(path: &Path) -> Result<Self, FsError> {
        let text = path.to_str().ok_or(FsError::Path)?;
        let trimmed = match text.strip_suffix(SEPARATOR) {
            Some(rest) if !rest.ends_with(':') => rest,
            _ => text,
        };
        Self::parse(trimmed)
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn to_path_buf(&self) -> PathBuf {
        PathBuf::from(&self.text)
    }

    /// The spelling the system receives: `\\?\C:\a` or `\\?\UNC\server\share\a`, which the
    /// system takes as written.
    pub fn verbatim(&self) -> String {
        match self.text.strip_prefix(r"\\") {
            Some(network) => format!(r"\\?\UNC\{network}"),
            None => format!(r"\\?\{}", self.text),
        }
    }

    /// The root: `C:\` or `\\server\share`.
    pub fn root(&self) -> &str {
        &self.text[..self.root]
    }

    pub fn is_root(&self) -> bool {
        self.text.len() == self.root
    }

    /// The components after the root.
    pub fn components(&self) -> impl Iterator<Item = &str> {
        let rest = &self.text[self.root..];
        rest.strip_prefix(SEPARATOR)
            .unwrap_or(rest)
            .split(SEPARATOR)
            .filter(|part| !part.is_empty())
    }

    /// The last component (`None` at the root).
    pub fn name(&self) -> Option<&str> {
        self.components().last()
    }

    /// The folder that holds this path (`None` at the root).
    pub fn parent(&self) -> Option<AbsPath> {
        if self.is_root() {
            return None;
        }
        // The last separator, or the end of the root for a drive root's child (`C:\a`).
        let end = self.text.rfind(SEPARATOR)?.max(self.root);
        Some(Self {
            text: self.text[..end].to_owned(),
            root: self.root,
        })
    }

    /// This path, then each folder that holds it, up to the root.
    pub fn ancestors(&self) -> impl Iterator<Item = AbsPath> {
        std::iter::successors(Some(self.clone()), AbsPath::parent)
    }

    /// The path of `name` inside this folder.
    pub fn join(&self, name: &FileName) -> Result<AbsPath, FsError> {
        self.join_component(name.as_str())
    }

    /// The path of a component a system-given path may hold ([`name::component`]).
    pub(crate) fn join_component(&self, part: &str) -> Result<AbsPath, FsError> {
        name::component(part).map_err(|_| FsError::Path)?;
        let mut text = self.text.clone();
        if !text.ends_with(SEPARATOR) {
            text.push(SEPARATOR);
        }
        text.push_str(part);
        if text.encode_utf16().count() > MAX_UNITS {
            return Err(FsError::Path);
        }
        Ok(Self {
            text,
            root: self.root,
        })
    }

    /// The path of `relative` inside this folder.
    pub fn join_all(&self, relative: &RelPath) -> Result<AbsPath, FsError> {
        relative
            .names()
            .try_fold(self.clone(), |path, name| path.join(name))
    }

    /// Whether this path is `base` or lies under it, comparing the spellings component by
    /// component without regard to ASCII case. A spelling comparison: meaningful only between
    /// paths their caller resolved.
    pub fn within(&self, base: &AbsPath) -> bool {
        let mine: Vec<&str> = std::iter::once(self.root())
            .chain(self.components())
            .collect();
        let theirs: Vec<&str> = std::iter::once(base.root())
            .chain(base.components())
            .collect();
        mine.len() >= theirs.len()
            && mine
                .iter()
                .zip(&theirs)
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    }
}

impl std::fmt::Display for AbsPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// The root's length in `text`: a drive (`C:\`, 3) or a network share (`\\server\share`);
/// `None` for any other form.
fn root_length(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        return Some(3);
    }
    let network = text.strip_prefix(r"\\")?;
    let mut parts = network.splitn(3, SEPARATOR);
    let server = parts.next()?;
    let share = parts.next()?;
    // `\\?\`, `\\.\` and other device forms: the server must be a plain name.
    if server == "?" || server == "." || name::component(server).is_err() {
        return None;
    }
    name::component(share).ok()?;
    Some(2 + server.len() + 1 + share.len())
}

/// Names below a folder: the folders on the way, then the last name; at most [`MAX_DEPTH`]
/// names together.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RelPath {
    folders: Vec<FileName>,
    last: FileName,
}

impl RelPath {
    /// `names` in order; refused when there is none.
    pub fn new(mut names: Vec<FileName>) -> Result<Self, FsError> {
        let units: usize = names
            .iter()
            .map(|name| name.as_str().encode_utf16().count() + 1)
            .sum();
        if names.len() > MAX_DEPTH || units > MAX_UNITS {
            return Err(FsError::Path);
        }
        let last = names.pop().ok_or(FsError::Path)?;
        Ok(Self {
            folders: names,
            last,
        })
    }

    /// `text` split on `\` or `/`, each part a [`FileName`]: no empty part, so no leading,
    /// trailing or doubled separator.
    pub fn parse(text: &str) -> Result<Self, FsError> {
        let names = text
            .split(['\\', '/'])
            .map(FileName::new)
            .collect::<Result<Vec<_>, _>>()?;
        Self::new(names)
    }

    /// One name.
    pub fn single(name: FileName) -> Self {
        Self {
            folders: Vec::new(),
            last: name,
        }
    }

    /// Every name in order.
    pub fn names(&self) -> impl Iterator<Item = &FileName> {
        self.folders.iter().chain(std::iter::once(&self.last))
    }

    /// The folders on the way to the last name.
    pub fn folders(&self) -> &[FileName] {
        &self.folders
    }

    pub fn last(&self) -> &FileName {
        &self.last
    }
}

#[cfg(test)]
mod tests;
