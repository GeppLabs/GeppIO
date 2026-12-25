//! The files of a project, as Quick Open holds them.
//!
//! There may be as many as the Explorer holds, so each takes one row and its own name, written
//! once. The rows are in the order of the walk, a folder before what is in it, and each says how
//! deep it is: the path of a file and its identity chain are read off the folders before it when
//! something asks for them.
//!
//! What is in the folders that Git ignores comes after everything else, from one row on
//! ([`Inventory::ignored_from`]). The rows of the folders above such a folder come once more before
//! its own.
//!
//! The rows lie in blocks. A clone of the list shares them, so a ranking reads the list as it was
//! while the walk goes on adding to it, and neither waits for the other.

use std::fmt::Write as _;
use std::sync::Arc;

use crate::explorer::FileId;

/// A block takes no more rows once it has as many as this.
pub const BLOCK: usize = 4096;

/// A folder or a file of the list.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    identity: FileId,
    /// Bytes of its name among those of its block.
    bytes: u32,
    /// Levels below the root, whose own entries are at 1.
    pub depth: u16,
    pub folder: bool,
}

/// Rows that follow one another: a stretch of the walk.
#[derive(Clone, Debug, Default)]
pub struct Block {
    /// The names, one after the other, a folder's with a `/` after it.
    names: String,
    rows: Vec<Row>,
    files: usize,
    /// See [`Inventory::in_order`].
    pub alike: bool,
    /// The row from which on Git ignores what there is.
    ignored: Option<usize>,
}

impl Block {
    /// Adds the row of `name`, which holds a `/` at its end when it is a folder's.
    pub fn push(&mut self, name: &str, depth: usize, identity: FileId) {
        let folder = name.ends_with('/');
        self.names.push_str(name);
        self.files += usize::from(!folder);
        self.rows.push(Row {
            identity,
            // A name has 255 characters and the walk 32 levels at the most.
            bytes: name.len() as u32,
            depth: depth as u16,
            folder,
        });
    }

    /// Git ignores what the rows from the next one on say.
    pub fn ignored_from_here(&mut self) {
        self.ignored.get_or_insert(self.rows.len());
    }

    /// Whether it takes no more rows.
    pub fn is_full(&self) -> bool {
        self.rows.len() >= BLOCK
    }

    fn clear(&mut self) {
        self.names.clear();
        self.rows.clear();
        self.files = 0;
        self.alike = false;
        self.ignored = None;
    }
}

/// The list. A clone shares its blocks.
#[derive(Clone, Debug, Default)]
pub struct Inventory {
    blocks: Vec<Arc<Block>>,
    files: usize,
    alike: bool,
    ignored: Option<u64>,
}

impl Inventory {
    /// How many files it holds.
    pub fn files(&self) -> usize {
        self.files
    }

    /// The number of the row from which on Git ignores what the list holds, if there is one.
    pub fn ignored_from(&self) -> Option<u64> {
        self.ignored
    }

    /// Whether the files are in the order of the lists a person reads ([`crate::order`]), the
    /// ignored ones among themselves. They are not where two folders side by side have names that
    /// differ only in letter case.
    pub fn in_order(&self) -> bool {
        !self.alike
    }

    /// Adds `part`, the next stretch of the walk, and leaves it empty.
    pub fn append(&mut self, part: &mut Block) {
        if part.rows.is_empty() {
            return;
        }
        self.files += part.files;
        self.alike |= part.alike;
        if let (None, Some(at)) = (self.ignored, part.ignored) {
            let before: usize = self.blocks.iter().map(|block| block.rows.len()).sum();
            self.ignored = Some((before + at) as u64);
        }
        match self.blocks.last_mut().filter(|last| !last.is_full()) {
            Some(last) => {
                // A clone that shares the block keeps it as it is.
                let last = Arc::make_mut(last);
                last.names.push_str(&part.names);
                last.rows.extend_from_slice(&part.rows);
                part.clear();
            }
            None => self.blocks.push(Arc::new(std::mem::take(part))),
        }
        if let Some(last) = self.blocks.last_mut().filter(|last| last.is_full()) {
            let last = Arc::make_mut(last);
            last.names.shrink_to_fit();
            last.rows.shrink_to_fit();
        }
    }

    /// The rows in the order of the walk, each with its number and its name.
    pub fn rows(&self) -> impl Iterator<Item = (u64, &str, &Row)> {
        let rows = self.blocks.iter().flat_map(|block| {
            let mut from = 0;
            block.rows.iter().map(move |row| {
                let start = from;
                from += row.bytes as usize;
                (&block.names[start..from], row)
            })
        });
        (0..)
            .zip(rows)
            .map(|(number, (name, row))| (number, name, row))
    }

    /// The path below the root of the file in row `number`, and its identity chain, continued by
    /// `root`, the root folder's.
    pub fn file(&self, number: u64, root: &str) -> Option<(String, String)> {
        let mut place = usize::try_from(number).ok()?;
        let at = self.blocks.iter().position(|block| {
            let here = place < block.rows.len();
            if !here {
                place -= block.rows.len();
            }
            here
        })?;
        let block = &self.blocks[at];
        if block.rows[place].folder {
            return None;
        }
        // Back from the file, the next row that is a folder less deep is the one it is in, and
        // so on up to the root's.
        let before = self.blocks[..at].iter().rev();
        let parts = std::iter::once((block, &block.rows[..=place]))
            .chain(before.map(|block| (block, &block.rows[..])));
        let (mut names, mut chain, mut depth) = (Vec::new(), String::new(), u16::MAX);
        'found: for (block, rows) in parts {
            let mut end: usize = rows.iter().map(|row| row.bytes as usize).sum();
            for row in rows.iter().rev() {
                let start = end - row.bytes as usize;
                if names.is_empty() || row.folder && row.depth < depth {
                    names.push(&block.names[start..end]);
                    // Writing to a `String` cannot fail.
                    let _ = write!(chain, "{}/", row.identity);
                    depth = row.depth;
                }
                if depth <= 1 {
                    break 'found;
                }
                end = start;
            }
        }
        names.reverse();
        chain.push_str(root);
        Some((names.concat(), chain))
    }
}

#[cfg(test)]
mod tests;
