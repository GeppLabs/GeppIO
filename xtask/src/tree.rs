//! The repository's files as the checks see them: everything under the root except entries
//! named `.git`, `.local` or `target`, at any depth. Symbolic links are listed, never
//! followed. Under GeppUI's libraries the skipped entries are listed too
//! ([`walk_with_skipped`]), so that a check can refuse them.

use std::path::Path;

use crate::error::Error;

const SKIPPED: [&str; 3] = [".git", ".local", "target"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Directory,
    /// A symbolic link or another reparse point, whatever it points to.
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Relative to the repository root, with `/` separators.
    pub path: String,
    pub kind: Kind,
}

impl Entry {
    pub fn new(path: impl Into<String>, kind: Kind) -> Self {
        Self {
            path: path.into(),
            kind,
        }
    }

    pub fn is_file(&self) -> bool {
        self.kind == Kind::File
    }

    pub fn extension(&self) -> Option<&str> {
        let name = self.path.rsplit('/').next()?;
        name.rsplit_once('.').map(|(_, extension)| extension)
    }
}

/// Whether the walk skips the entry at `path`, by its name.
pub fn is_skipped(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .is_some_and(|name| SKIPPED.contains(&name))
}

/// Every entry under `root` but the skipped ones, sorted by path.
pub fn walk(root: &Path) -> Result<Vec<Entry>, Error> {
    let mut entries = walk_with_skipped(root)?;
    entries.retain(|entry| !is_skipped(&entry.path));
    Ok(entries)
}

/// Every entry under `root`, sorted by path. A skipped one ([`is_skipped`]) is listed and
/// never entered: nothing below it is read.
pub fn walk_with_skipped(root: &Path) -> Result<Vec<Entry>, Error> {
    let mut entries = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(relative) = pending.pop() {
        let directory = root.join(&relative);
        let listing =
            std::fs::read_dir(&directory).map_err(|error| Error::io(display(&relative), error))?;
        for item in listing {
            let item = item.map_err(|error| Error::io(display(&relative), error))?;
            let name = item.file_name().to_string_lossy().into_owned();
            let path = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            let file_type = item
                .file_type()
                .map_err(|error| Error::io(path.clone(), error))?;
            let kind = if file_type.is_symlink() {
                Kind::Link
            } else if file_type.is_dir() {
                Kind::Directory
            } else {
                Kind::File
            };
            if kind == Kind::Directory && !is_skipped(&path) {
                pending.push(path.clone());
            }
            entries.push(Entry::new(path, kind));
        }
    }
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(entries)
}

fn display(relative: &str) -> String {
    if relative.is_empty() {
        ".".to_owned()
    } else {
        relative.to_owned()
    }
}

#[cfg(test)]
mod tests;
