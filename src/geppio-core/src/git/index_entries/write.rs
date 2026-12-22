//! The index that Git's status reads in a private folder, written from the entries read
//! ([`super`]): it says them and whether the index is sparse, and nothing else of the one they
//! came from. The repository's own index is never written so; the one write there is Git's.

use std::ops::Range;

use super::super::listing::Tracked;
use super::{DETAILS, EXTENDED, Entries, INTENDED, SKIP};

/// The name of an extension and its length, before its data.
const HEAD: usize = 8;

impl Entries<'_> {
    /// An index of version 2, or 3 where an entry has marks: each entry with its file details,
    /// object, stage, name and marks as they were read; the cache of trees, made of them here,
    /// or the mark of a sparse index, which gets no such cache; the checksum.
    ///
    /// One of version 2 that Git wrote right after a commit, with its checksum and no extension
    /// but the cache of trees, comes out byte for byte.
    pub fn written(&self) -> Vec<u8> {
        self.write(&self.marks)
    }

    /// [`Self::written`] with the submodules `names` marked to be skipped; `None` unless each
    /// of them is an entry, not in conflict.
    pub fn written_closing(&self, names: &[&str]) -> Option<Vec<u8>> {
        let mut marks = self.marks.clone();
        for name in names {
            let own = |entry: &Tracked| (entry.name.as_str(), entry.stage).cmp(&(name, 0));
            let at = self.listed.binary_search_by(own).ok()?;
            if !self.listed[at].submodule() {
                return None;
            }
            marks[at] |= SKIP;
        }
        Some(self.write(&marks))
    }

    fn write(&self, marks: &[u16]) -> Vec<u8> {
        let (name, data) = match self.sparse {
            true => (b"sdir", Vec::new()),
            false => (b"TREE", self.trees()),
        };
        let marked = marks.iter().any(|marks| *marks != 0);
        // An entry is at most its fixed bytes, its marks, its name and eight zeros.
        let entries = self.listed.iter().zip(&self.fixed);
        let most = entries.map(|(entry, fixed)| fixed.len() + entry.name.len() + 10);
        let most = 12 + most.sum::<usize>() + HEAD + data.len() + self.format.bytes();
        let mut out = Vec::with_capacity(most);
        out.extend(b"DIRC");
        out.extend(if marked { 3u32 } else { 2 }.to_be_bytes());
        out.extend(number(self.listed.len()));
        for ((entry, fixed), marks) in self.listed.iter().zip(&self.fixed).zip(marks) {
            let start = out.len();
            let (kept, flags) = fixed.split_at(fixed.len() - 2);
            let mut flags = u16::from_be_bytes([flags[0], flags[1]]) & !EXTENDED;
            if *marks != 0 {
                flags |= EXTENDED;
            }
            out.extend(kept);
            out.extend(flags.to_be_bytes());
            if *marks != 0 {
                out.extend(marks.to_be_bytes());
            }
            out.extend(entry.name.as_bytes());
            // One to eight zeros, up to a multiple of eight bytes.
            let end = start + (out.len() - start + 1).next_multiple_of(8);
            out.resize(end, 0);
        }
        if self.sparse || !self.listed.is_empty() {
            out.extend(name);
            out.extend(number(data.len()));
            out.extend(data);
        }
        let checksum = self.format.digest(&out);
        out.extend(checksum);
        out
    }

    /// The cache of trees: the name that the tree of each folder would have, with its number of
    /// entries, so Git passes over a folder whose tree is the commit's. Git takes both without a
    /// look at the entries, so the ones an index brings are not in what is written.
    fn trees(&self) -> Vec<u8> {
        self.tree(0..self.listed.len(), 0).1
    }

    /// The object name of the tree of `entries`, the ones in one folder, whose names have it in
    /// their first `from` bytes; and what the cache holds of it after the folder's name: its
    /// number of entries, that of the folders in it, its object name and those folders. A tree
    /// has no object name, nor has any that holds it, where an entry is in conflict or only
    /// intended, which no tree has. A folder with the name of an entry beside it is left out,
    /// and what holds it has no object name either: to pass over its entries, Git would count
    /// them from that one on.
    ///
    /// It goes down as many folders as a name has, 32 at most.
    fn tree(&self, entries: Range<usize>, from: usize) -> (Option<Vec<u8>>, Vec<u8>) {
        let below = |at: usize| self.listed[at].name.as_bytes().get(from..).unwrap_or(&[]);
        let mut content = Some(Vec::new());
        let mut folders: Vec<(&[u8], Vec<u8>)> = Vec::new();
        // The names of the entries that are in no folder of this one, in their order.
        let mut files: Vec<&[u8]> = Vec::new();
        let mut at = entries.start;
        while at < entries.end {
            let (entry, name) = (&self.listed[at], below(at));
            let (mode, name, object) = match name.iter().position(|&byte| byte == b'/') {
                Some(end) => {
                    let own = |other: &usize| below(*other).starts_with(&name[..=end]);
                    let next = (at..entries.end).take_while(own).count() + at;
                    let (object, held) = self.tree(at..next, from + end + 1);
                    at = next;
                    let alone = files.binary_search(&&name[..end]).is_err();
                    if alone {
                        folders.push((&name[..end], held));
                    }
                    ("40000", &name[..end], object.filter(|_| alone))
                }
                None => {
                    let whole = entry.stage == 0 && self.marks[at] & INTENDED == 0;
                    let object = &self.fixed[at][DETAILS..DETAILS + self.format.bytes()];
                    at += 1;
                    files.push(name);
                    (entry.mode, name, whole.then(|| object.to_vec()))
                }
            };
            // The order of the index is the one of a tree.
            content = content.zip(object).map(|(mut content, object)| {
                content.extend([mode.as_bytes(), b" ", name, b"\0", &object].concat());
                content
            });
        }
        let object = content.map(|content| self.format.object_digest("tree", &content));
        // Git looks for a folder among them by the length of its name first.
        folders.sort_by_key(|(name, _)| (name.len(), *name));
        let count = match object {
            Some(_) => entries.len().to_string(),
            None => "-1".to_owned(),
        };
        let mut held = format!("\0{count} {}\n", folders.len()).into_bytes();
        held.extend(object.iter().flatten());
        for (name, folder) in folders {
            held.extend(name);
            held.extend(folder);
        }
        (object, held)
    }
}

/// A count or a length of an index: 32 bits, as in the one it was read from.
fn number(count: usize) -> [u8; 4] {
    (count as u32).to_be_bytes()
}
