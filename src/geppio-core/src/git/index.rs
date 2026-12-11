//! The ordinary index: the documented v2/v3 index framing the write gate
//! accepts, with SHA-1 object names and checksum. Special flags, modes and every extension
//! but the data-only `TREE` cache refuse before Git ever sees the real index; so does the
//! index of a SHA-256 repository, whose checksum is not SHA-1's.

use std::collections::HashSet;

use super::failure::GitFailure;
use super::limits::NODES;
use super::sha::sha1;
use super::status::relative_name;

/// One stage-0 entry: its name, octal mode and object name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct IndexEntry {
    pub name: String,
    pub mode: String,
    pub oid: String,
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The entries of an ordinary index, or a refusal; `None` (no index file) is empty.
pub fn ordinary(bytes: Option<&[u8]>) -> Result<Vec<IndexEntry>, GitFailure> {
    let Some(bytes) = bytes else {
        return Ok(Vec::new());
    };
    let fail = || GitFailure::unsupported();
    if bytes.len() < 32 || &bytes[..4] != b"DIRC" || !matches!(u32_at(bytes, 4), 2 | 3) {
        return Err(fail());
    }
    let end = bytes.len() - 20;
    let count = u32_at(bytes, 8) as usize;
    if count > NODES || sha1(&bytes[..end])[..] != bytes[end..] {
        return Err(fail());
    }
    let mut offset = 12;
    let mut tree = false;
    let mut previous: &[u8] = &[];
    let mut entries = Vec::new();
    let mut names: HashSet<String> = HashSet::new();
    let mut parents: HashSet<String> = HashSet::new();
    for _ in 0..count {
        let start = offset;
        if offset + 62 > end {
            return Err(fail());
        }
        let flags = u16::from_be_bytes([bytes[offset + 60], bytes[offset + 61]]);
        let mode = format!("{:o}", u32_at(bytes, offset + 24));
        let object = &bytes[offset + 40..offset + 60];
        if flags & 0xf000 != 0
            || !matches!(mode.as_str(), "100644" | "100755")
            || object.iter().all(|&b| b == 0)
        {
            return Err(fail());
        }
        let nul = bytes[offset + 62..end]
            .iter()
            .position(|&b| b == 0)
            .map(|p| p + offset + 62)
            .ok_or_else(fail)?;
        let raw = &bytes[offset + 62..nul];
        let name = std::str::from_utf8(raw).map_err(|_| fail())?;
        let key = name.to_lowercase();
        let parts: Vec<&str> = key.split('/').collect();
        let ancestors: Vec<String> = (1..parts.len()).map(|i| parts[..i].join("/")).collect();
        if !relative_name(name)
            || raw.len() != usize::from(flags & 0xfff)
            || names.contains(&key)
            || parents.contains(&key)
            || ancestors.iter().any(|a| names.contains(a))
            || (!previous.is_empty() && previous >= raw)
        {
            return Err(fail());
        }
        previous = raw;
        parents.extend(ancestors);
        names.insert(key);
        entries.push(IndexEntry {
            name: name.to_owned(),
            mode,
            oid: super::sha::hex(object),
        });
        offset = start + (nul + 1 - start).div_ceil(8) * 8;
        if offset > end || bytes[nul..offset].iter().any(|&b| b != 0) {
            return Err(fail());
        }
    }
    while offset < end {
        if offset + 8 > end {
            return Err(fail());
        }
        let extension = &bytes[offset..offset + 4];
        let length = u32_at(bytes, offset + 4) as usize;
        if extension != b"TREE" || tree || length > end - offset - 8 {
            return Err(fail());
        }
        tree = true;
        offset += 8 + length;
    }
    Ok(entries)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A v2 index of `(name, mode, object byte)` entries plus optional extensions.
    pub(crate) fn build(entries: &[(&str, u32, u8)], extensions: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut out = b"DIRC".to_vec();
        out.extend(2u32.to_be_bytes());
        out.extend((entries.len() as u32).to_be_bytes());
        for (name, mode, fill) in entries {
            let start = out.len();
            out.extend([0u8; 24]);
            out.extend(mode.to_be_bytes());
            out.extend([0u8; 12]);
            out.extend([*fill; 20]);
            out.extend((name.len() as u16).to_be_bytes());
            out.extend(name.as_bytes());
            out.push(0);
            while !(out.len() - start).is_multiple_of(8) {
                out.push(0);
            }
        }
        for (name, data) in extensions {
            out.extend(*name);
            out.extend((data.len() as u32).to_be_bytes());
            out.extend(*data);
        }
        let sum = sha1(&out);
        out.extend(sum);
        out
    }

    #[test]
    fn ordinary_entries_and_the_tree_cache() {
        let index = build(
            &[("LEIA-ME.md", 0o100644, 1), ("src/main.ts", 0o100755, 2)],
            &[(b"TREE", b"data")],
        );
        let entries = ordinary(Some(&index)).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].mode, "100755");
        assert_eq!(entries[0].oid, "01".repeat(20));
        assert_eq!(ordinary(None).unwrap(), []);
    }

    #[test]
    fn special_indexes_refuse() {
        let refused = |index: Vec<u8>| ordinary(Some(&index)) == Err(GitFailure::unsupported());
        // Unsorted, duplicate (case-folded), a file over a folder, a symlink, a null object.
        assert!(refused(build(
            &[("b", 0o100644, 1), ("a", 0o100644, 1)],
            &[]
        )));
        assert!(refused(build(
            &[("A", 0o100644, 1), ("a", 0o100644, 1)],
            &[]
        )));
        assert!(refused(build(
            &[("a", 0o100644, 1), ("a/b", 0o100644, 1)],
            &[]
        )));
        assert!(refused(build(&[("a", 0o120000, 1)], &[])));
        assert!(refused(build(&[("a", 0o100644, 0)], &[])));
        // Untracked cache, split index, fsmonitor, a second TREE.
        assert!(refused(build(&[("a", 0o100644, 1)], &[(b"UNTR", b"")])));
        assert!(refused(build(&[("a", 0o100644, 1)], &[(b"link", b"")])));
        assert!(refused(build(&[("a", 0o100644, 1)], &[(b"FSMN", b"")])));
        assert!(refused(build(
            &[("a", 0o100644, 1)],
            &[(b"TREE", b""), (b"TREE", b"")]
        )));
        // A bad checksum, a stage or assume-valid flag, and v4.
        let mut index = build(&[("a", 0o100644, 1)], &[]);
        let last = index.len() - 1;
        index[last] ^= 1;
        assert!(refused(index));
        let mut flagged = build(&[("a", 0o100644, 1)], &[]);
        flagged[12 + 60] |= 0x10;
        let end = flagged.len() - 20;
        let sum = sha1(&flagged[..end]);
        flagged[end..].copy_from_slice(&sum);
        assert!(refused(flagged));
        let mut v4 = build(&[("a", 0o100644, 1)], &[]);
        v4[7] = 4;
        assert!(refused(v4));
    }

    /// The index of a SHA-256 repository (32-byte names, a SHA-256 checksum) fails the
    /// ordinary index's SHA-1 checksum. (Whether the write is offered is decided by the
    /// repository's format, in the host.)
    #[test]
    fn a_sha256_index_fails_the_sha1_checksum() {
        use crate::git::format::ObjectFormat;
        let mut index = b"DIRC".to_vec();
        index.extend(2u32.to_be_bytes());
        index.extend(1u32.to_be_bytes());
        index.extend([0u8; 24]);
        index.extend(0o100644u32.to_be_bytes());
        index.extend([0u8; 12]);
        index.extend([1u8; 32]);
        index.extend(5u16.to_be_bytes());
        index.extend(b"a.txt\0");
        while !(index.len() - 12).is_multiple_of(8) {
            index.push(0);
        }
        let sum = ObjectFormat::Sha256.digest(&index);
        index.extend(sum);
        assert_eq!(ordinary(Some(&index)), Err(GitFailure::unsupported()));
    }
}
