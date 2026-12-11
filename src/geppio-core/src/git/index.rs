//! The index of a repository of either object format, with that format's object names and
//! checksum. [`framed`] is what every operation checks before Git reads the index (Git does
//! not check the checksum itself), so an index of the other format refuses instead of being
//! misread. [`ordinary`] is the documented v2/v3 index the write gate accepts: special flags,
//! modes and every extension but the data-only `TREE` cache refuse before Git ever sees the
//! real index.

use std::collections::HashSet;

use super::failure::GitFailure;
use super::format::ObjectFormat;
use super::limits::NODES;
use super::sha::hex;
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

/// An entry's bytes before its name in `format`: its times, device, inode, mode, owner and
/// size (40), its object name and its flags (2): 62 for SHA-1, 74 for SHA-256.
fn fixed(format: ObjectFormat) -> usize {
    40 + format.bytes() + 2
}

/// The version (2 to 4) of an index whose signature is `DIRC`, and where its trailer of
/// `format` starts, if `bytes` holds at least the header and that trailer.
fn header(bytes: &[u8], format: ObjectFormat) -> Option<(u32, usize)> {
    let end = bytes
        .len()
        .checked_sub(format.bytes())
        .filter(|&end| end >= 12)?;
    let version = u32_at(bytes, 4);
    (&bytes[..4] == b"DIRC" && matches!(version, 2..=4)).then_some((version, end))
}

/// The framing of an index Git is about to read in a repository of `format`: the signature,
/// a version Git writes (2 to 4), no more entries than its bytes can hold (each takes at
/// least its fixed part and one byte), and a trailer that is `format`'s digest of the bytes
/// before it; or, in an index written without its checksum (an all-zero trailer), entries and
/// extensions that fill it exactly with names of `format`'s length.
pub fn framed(bytes: &[u8], format: ObjectFormat) -> Result<(), GitFailure> {
    let (version, end) = header(bytes, format).ok_or_else(GitFailure::unsupported)?;
    if u32_at(bytes, 8) as usize > (end - 12) / (fixed(format) + 1) {
        return Err(GitFailure::unsupported());
    }
    let trailer = &bytes[end..];
    let framed = if trailer.iter().all(|&b| b == 0) {
        fills(bytes, version, end, format)
    } else {
        format.digest(&bytes[..end]) == trailer
    };
    if framed {
        Ok(())
    } else {
        Err(GitFailure::unsupported())
    }
}

/// Whether the entries and extensions of an index of `version` fill `bytes[12..end]` exactly
/// with names of `format`'s length: each entry its fixed part, its extended flags (v3 and
/// later), the length of the previous name it drops (v4), its name, NUL and zero padding to
/// eight bytes (v2 and v3), with its name's length in its flags (v2 and v3); then each
/// extension a signature, a length and that many bytes.
fn fills(bytes: &[u8], version: u32, end: usize, format: ObjectFormat) -> bool {
    let mut offset = 12;
    for _ in 0..u32_at(bytes, 8) {
        let mut name = offset + fixed(format);
        if name > end {
            return false;
        }
        let flags = u16::from_be_bytes([bytes[name - 2], bytes[name - 1]]);
        if flags & 0x4000 != 0 {
            if version < 3 {
                return false;
            }
            name += 2;
        }
        let first = |from: usize, found: fn(u8) -> bool| {
            bytes
                .get(from..end)
                .and_then(|rest| rest.iter().position(|&b| found(b)))
        };
        if version == 4 {
            match first(name, |b| b & 0x80 == 0) {
                Some(last) => name += last + 1,
                None => return false,
            }
        }
        let Some(length) = first(name, |b| b == 0) else {
            return false;
        };
        let next = if version == 4 {
            name + length + 1
        } else {
            offset + (name + length + 1 - offset).div_ceil(8) * 8
        };
        if (version < 4 && usize::from(flags & 0xfff) != length.min(0xfff))
            || next > end
            || bytes[name + length..next].iter().any(|&b| b != 0)
        {
            return false;
        }
        offset = next;
    }
    while end - offset >= 8 {
        let length = u32_at(bytes, offset + 4) as usize;
        if length > end - offset - 8 {
            return false;
        }
        offset += 8 + length;
    }
    offset == end
}

/// The entries of an ordinary index of a repository of `format`, or a refusal; `None` (no
/// index file) is empty. Its checksum must be `format`'s digest: an all-zero one refuses.
pub fn ordinary(bytes: Option<&[u8]>, format: ObjectFormat) -> Result<Vec<IndexEntry>, GitFailure> {
    let Some(bytes) = bytes else {
        return Ok(Vec::new());
    };
    let fail = || GitFailure::unsupported();
    let Some((version, end)) = header(bytes, format) else {
        return Err(fail());
    };
    let count = u32_at(bytes, 8) as usize;
    if version == 4 || count > NODES || format.digest(&bytes[..end]) != bytes[end..] {
        return Err(fail());
    }
    let fixed = fixed(format);
    let mut offset = 12;
    let mut tree = false;
    let mut previous: &[u8] = &[];
    let mut entries = Vec::new();
    let mut names: HashSet<String> = HashSet::new();
    let mut parents: HashSet<String> = HashSet::new();
    for _ in 0..count {
        let start = offset;
        if offset + fixed > end {
            return Err(fail());
        }
        let flags = u16::from_be_bytes([bytes[offset + fixed - 2], bytes[offset + fixed - 1]]);
        let mode = format!("{:o}", u32_at(bytes, offset + 24));
        let object = &bytes[offset + 40..offset + 40 + format.bytes()];
        if flags & 0xf000 != 0
            || !matches!(mode.as_str(), "100644" | "100755")
            || object.iter().all(|&b| b == 0)
        {
            return Err(fail());
        }
        let nul = bytes[offset + fixed..end]
            .iter()
            .position(|&b| b == 0)
            .map(|p| p + offset + fixed)
            .ok_or_else(fail)?;
        let raw = &bytes[offset + fixed..nul];
        let name = std::str::from_utf8(raw).map_err(|_| fail())?;
        // The name's length and its parts (at most 32) are checked before any work per part.
        if raw.len() != usize::from(flags & 0xfff) || !relative_name(name) {
            return Err(fail());
        }
        let key = name.to_lowercase();
        let parts: Vec<&str> = key.split('/').collect();
        let ancestors: Vec<String> = (1..parts.len()).map(|i| parts[..i].join("/")).collect();
        if names.contains(&key)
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
            oid: hex(object),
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
    use crate::git::sha::sha1;

    const SHA1: ObjectFormat = ObjectFormat::Sha1;
    const SHA256: ObjectFormat = ObjectFormat::Sha256;

    /// A v2 index of `(name, mode, object byte)` entries plus optional extensions, with
    /// `format`'s names and checksum.
    fn build_in(
        format: ObjectFormat,
        entries: &[(&str, u32, u8)],
        extensions: &[(&[u8; 4], &[u8])],
    ) -> Vec<u8> {
        let mut out = b"DIRC".to_vec();
        out.extend(2u32.to_be_bytes());
        out.extend((entries.len() as u32).to_be_bytes());
        for (name, mode, fill) in entries {
            let start = out.len();
            out.extend([0u8; 24]);
            out.extend(mode.to_be_bytes());
            out.extend([0u8; 12]);
            out.extend(vec![*fill; format.bytes()]);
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
        let sum = format.digest(&out);
        out.extend(sum);
        out
    }

    /// Writes `index`'s checksum again after an edit, so only the edit can refuse it.
    fn resum(index: &mut [u8], format: ObjectFormat) {
        let end = index.len() - format.bytes();
        let sum = format.digest(&index[..end]);
        index[end..].copy_from_slice(&sum);
    }

    /// [`build_in`] SHA-1.
    pub(crate) fn build(entries: &[(&str, u32, u8)], extensions: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        build_in(SHA1, entries, extensions)
    }

    #[test]
    fn ordinary_entries_and_the_tree_cache() {
        let index = build(
            &[("LEIA-ME.md", 0o100644, 1), ("src/main.ts", 0o100755, 2)],
            &[(b"TREE", b"data")],
        );
        let entries = ordinary(Some(&index), SHA1).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].mode, "100755");
        assert_eq!(entries[0].oid, "01".repeat(20));
        assert_eq!(ordinary(None, SHA1).unwrap(), []);
    }

    #[test]
    fn special_indexes_refuse() {
        for format in ObjectFormat::ALL {
            let build = |entries: &[(&str, u32, u8)], extensions: &[(&[u8; 4], &[u8])]| {
                build_in(format, entries, extensions)
            };
            let refused =
                |index: Vec<u8>| ordinary(Some(&index), format) == Err(GitFailure::unsupported());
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
            // A bad checksum; a stage flag and v4, each under its own checksum.
            let mut index = build(&[("a", 0o100644, 1)], &[]);
            let last = index.len() - 1;
            index[last] ^= 1;
            assert!(refused(index));
            let mut flagged = build(&[("a", 0o100644, 1)], &[]);
            flagged[12 + fixed(format) - 2] |= 0x10;
            resum(&mut flagged, format);
            assert!(refused(flagged));
            let mut v4 = build(&[("a", 0o100644, 1)], &[]);
            v4[7] = 4;
            resum(&mut v4, format);
            assert!(refused(v4));
            // A name of 64 KiB of `/` whose flags say "4,095 or more": refused by its length
            // before any of its parts is looked at.
            let long = "/".repeat(64 * 1024);
            let mut named = build(&[(long.as_str(), 0o100644, 1)], &[]);
            let flags = 12 + fixed(format) - 2;
            named[flags..flags + 2].copy_from_slice(&0x0fffu16.to_be_bytes());
            resum(&mut named, format);
            assert!(refused(named));
        }
        // The SHA-1 checksum the builder writes is the one the SHA-1 index always had.
        let index = build(&[("a", 0o100644, 1)], &[]);
        let end = index.len() - 20;
        assert_eq!(sha1(&index[..end])[..], index[end..]);
    }

    fn bytes(hexed: &str) -> Vec<u8> {
        (0..hexed.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hexed[at..at + 2], 16).unwrap())
            .collect()
    }

    // Indexes made by Git 2.56 in SHA-256 and SHA-1 repositories holding `a.txt` and `b/c.txt`
    // (and `b/d.txt` in v4), split into their header, entries, extensions and trailer.

    /// Both files committed: v2 with the `TREE` cache and the checksum.
    const SHA256_V2: &str = concat!(
        // header
        "444952430000000200000002",
        // a.txt
        "6b1c6deb3b3fc7f46b1c6deb3b3fc7f40000000000000000000081a40000000000000000000000069f8bf964",
        "b2f278e643f6ee93dd5980698a5f515048b2a27134a294e5e33761800005612e74787400",
        // b/c.txt
        "6b1c6dec01d915c46b1c6dec01d915c40000000000000000000081a4000000000000000000000005267b1104",
        "61e28ce395ade13a0db37449165a1b993af31540a3429fb260d01ebf0007622f632e74787400000000000000",
        // TREE
        "545245450000004b003220310a9d6efda504c7006c99283a05c10969c21eec50e9917ee2b8abaac642b58aab",
        "9d62003120300a5913d8db3c048953e5c47cff6fb12c0dda4ef6db2686aa9e3bc92f05f1ec3d3a",
        // trailer
        "323e8a54fa135faf7a2b33e953dd9aed16e6a9dccfc9fa784c45e2fc40c45727",
    );

    /// The same written without its checksum (`index.skipHash`).
    const SHA256_UNCHECKED: &str = concat!(
        // header
        "444952430000000200000002",
        // a.txt
        "6b1c6dec1f49bb686b1c6dec1f49bb680000000000000000000081a40000000000000000000000069f8bf964",
        "b2f278e643f6ee93dd5980698a5f515048b2a27134a294e5e33761800005612e74787400",
        // b/c.txt
        "6b1c6dec2152b6806b1c6dec215a56740000000000000000000081a4000000000000000000000005267b1104",
        "61e28ce395ade13a0db37449165a1b993af31540a3429fb260d01ebf0007622f632e74787400000000000000",
        // TREE
        "545245450000004b003220310a9d6efda504c7006c99283a05c10969c21eec50e9917ee2b8abaac642b58aab",
        "9d62003120300a5913d8db3c048953e5c47cff6fb12c0dda4ef6db2686aa9e3bc92f05f1ec3d3a",
        // trailer
        "0000000000000000000000000000000000000000000000000000000000000000",
    );

    /// `a.txt` added and `b/c.txt` intended (extended flags: v3), without the checksum.
    const SHA256_V3_UNCHECKED: &str = concat!(
        // header
        "444952430000000300000002",
        // a.txt
        "6b1c6dfc05bbb6c46b1c6dfc05bbb6c40000000000000000000081a40000000000000000000000069f8bf964",
        "b2f278e643f6ee93dd5980698a5f515048b2a27134a294e5e33761800005612e74787400",
        // b/c.txt
        "000000000000000000000000000000000000000000000000000081a4000000000000000000000000473a0f4c",
        "3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a30372181340072000622f632e7478740000000000",
        // trailer
        "0000000000000000000000000000000000000000000000000000000000000000",
    );

    /// Three files added to a v4 index (names after the first drop part of the previous
    /// one), without the checksum.
    const SHA256_V4_UNCHECKED: &str = concat!(
        // header
        "444952430000000400000003",
        // a.txt
        "6b1c6dfb297f5c146b1c6dfb2986f6900000000000000000000081a40000000000000000000000069f8bf964",
        "b2f278e643f6ee93dd5980698a5f515048b2a27134a294e5e3376180000500612e74787400",
        // b/c.txt
        "6b1c6dfb2c40ed786b1c6dfb2c5046600000000000000000000081a4000000000000000000000005267b1104",
        "61e28ce395ade13a0db37449165a1b993af31540a3429fb260d01ebf000705622f632e74787400",
        // d.txt (`b/` kept)
        "6b1c6dfb2c5046606b1c6dfb2c5046600000000000000000000081a4000000000000000000000006ba285514",
        "738b1856cca90fb670d31feab81d28fcf1e9677305fa0aed66f399bd000705642e74787400",
        // trailer
        "0000000000000000000000000000000000000000000000000000000000000000",
    );

    /// [`SHA256_V2`] in a SHA-1 repository.
    const SHA1_V2: &str = concat!(
        // header
        "444952430000000200000002",
        // a.txt
        "6b1c6dea35368e9c6b1c6dea35368e9c0000000000000000000081a40000000000000000000000064a580070",
        "52a65fbc2fc3f910f2855f45a4058e740005612e7478740000000000",
        // b/c.txt
        "6b1c6dea374690246b1c6dea374690240000000000000000000081a400000000000000000000000565b2df87",
        "f7df3aeedef04be96703e55ac19c2cfb0007622f632e747874000000",
        // TREE
        "5452454500000033003220310acee3ab589a1600f3d2cc5c6300d125958ad64a4a62003120300a6f109a11e4",
        "750f8444debe9592dd96de1f3c7bad",
        // trailer
        "76a8265566522f7f2fcc5fcd4254f71ef37c447a",
    );

    /// [`SHA256_UNCHECKED`] in a SHA-1 repository.
    const SHA1_UNCHECKED: &str = concat!(
        // header
        "444952430000000200000002",
        // a.txt
        "6b1c6deb1a14ac846b1c6deb1a14ac840000000000000000000081a40000000000000000000000064a580070",
        "52a65fbc2fc3f910f2855f45a4058e740005612e7478740000000000",
        // b/c.txt
        "6b1c6deb1c5380606b1c6deb1c5380600000000000000000000081a400000000000000000000000565b2df87",
        "f7df3aeedef04be96703e55ac19c2cfb0007622f632e747874000000",
        // TREE
        "5452454500000033003220310acee3ab589a1600f3d2cc5c6300d125958ad64a4a62003120300a6f109a11e4",
        "750f8444debe9592dd96de1f3c7bad",
        // trailer
        "0000000000000000000000000000000000000000",
    );

    /// Two files added in a SHA-1 repository with `feature.manyFiles` (a v4 index without the
    /// checksum, with the untracked cache of an untracked `solto.txt`); the work tree's path
    /// that the cache records is replaced by as many `x`, and the cache's record of the global
    /// excludes file (its file details and object name) is cleared to zeros.
    const SHA1_MANY_FILES: &str = concat!(
        // header
        "444952430000000400000002",
        // a.txt
        "6b1c82a3014026346b1c82a3014026340000000000000000000081a40000000000000000000000064a580070",
        "52a65fbc2fc3f910f2855f45a4058e74000500612e74787400",
        // b/c.txt
        "6b1c82a3046c19f86b1c82a3046c19f80000000000000000000081a400000000000000000000000565b2df87",
        "f7df3aeedef04be96703e55ac19c2cfb000705622f632e74787400",
        // UNTR
        "554e5452000001a980094c6f636174696f6e2078787878787878787878787878787878787878787878787878",
        "7878787878787878787878787878787878787878787878787878787878787878787878787878787878787878",
        "7878787878787878787878787878787878787878787878787878787878787878787878787878787878782c20",
        "73797374656d2057696e646f7773006b1c82a2359563f46b1c82a2359563f400000000000000000000000000",
        "000000000000f000000000000000000000000000000000000000000000000000000000000000000000000000",
        "000006cc30ca8b9b10bb92f8e5c96ee94348c6c4ac93e600000000000000000000000000000000000000002e",
        "67697469676e6f72650002010100736f6c746f2e747874000000620000000002000000020000000200000000",
        "0000000000000003000000000000000000000001000000000000000000000000000000000000000100000000",
        "00000000000000006b1c82a230cca5f86b1c82a30473d79c0000000000000000000000000000000000000000",
        "6b1c82a3042e84bc6b1c82a3046c19f8000000000000000000000000000000000000000000",
        // trailer
        "0000000000000000000000000000000000000000",
    );

    /// Real indexes of both formats: the write reads an ordinary index with its own format's
    /// names and checksum only; every read takes an index whose trailer is its own format's
    /// digest, or whose entries fill it with its own format's names when it has no checksum,
    /// and refuses each of them in the other format. A corrupted trailer or entry refuses.
    #[test]
    fn the_sha256_index_and_its_trailer_are_checked() {
        let sha256 = bytes(SHA256_V2);
        let entries = ordinary(Some(&sha256), SHA256).unwrap();
        assert_eq!(
            entries,
            [
                IndexEntry {
                    name: "a.txt".into(),
                    mode: "100644".into(),
                    oid: "9f8bf964b2f278e643f6ee93dd5980698a5f515048b2a27134a294e5e3376180".into(),
                },
                IndexEntry {
                    name: "b/c.txt".into(),
                    mode: "100644".into(),
                    oid: "267b110461e28ce395ade13a0db37449165a1b993af31540a3429fb260d01ebf".into(),
                },
            ]
        );
        let sha1 = bytes(SHA1_V2);
        assert_eq!(
            ordinary(Some(&sha1), SHA1).unwrap()[1].oid,
            "65b2df87f7df3aeedef04be96703e55ac19c2cfb"
        );
        let refused = Err(GitFailure::unsupported());
        for (index, format, other) in [(&sha256, SHA256, SHA1), (&sha1, SHA1, SHA256)] {
            assert_eq!(framed(index, format), Ok(()));
            assert_eq!(framed(index, other), refused);
            assert_eq!(ordinary(Some(index), other).map(drop), refused);
            // A corrupted trailer, then an entry's byte changed under the old trailer (the
            // checksum covers the entries).
            let mut trailer = index.clone();
            *trailer.last_mut().unwrap() ^= 1;
            let mut entry = index.clone();
            entry[12 + 7] ^= 1;
            for corrupted in [trailer, entry] {
                assert_eq!(framed(&corrupted, format), refused);
                assert_eq!(ordinary(Some(&corrupted), format).map(drop), refused);
            }
        }
        // Without a checksum: read in its own format (v2, v3 and v4, the untracked cache
        // included) and refused in the other; never written.
        for (unchecked, format, other) in [
            (SHA256_UNCHECKED, SHA256, SHA1),
            (SHA256_V3_UNCHECKED, SHA256, SHA1),
            (SHA256_V4_UNCHECKED, SHA256, SHA1),
            (SHA1_UNCHECKED, SHA1, SHA256),
            (SHA1_MANY_FILES, SHA1, SHA256),
        ] {
            let index = bytes(unchecked);
            assert_eq!(framed(&index, format), Ok(()), "{unchecked}");
            assert_eq!(framed(&index, other), refused, "{unchecked}");
            assert_eq!(
                ordinary(Some(&index), format).map(drop),
                refused,
                "{unchecked}"
            );
            // One byte more or less before the trailer, a name length or a padding byte that
            // disagrees, an extension that runs past the end.
            let end = index.len() - format.bytes();
            let mut longer = index.clone();
            longer.insert(end, 0);
            let mut shorter = index.clone();
            shorter.remove(end - 1);
            for broken in [longer, shorter] {
                assert_eq!(framed(&broken, format), refused, "{unchecked}");
            }
        }
        let unchecked = bytes(SHA256_UNCHECKED);
        let fixed = fixed(SHA256);
        let mut length = unchecked.clone();
        length[12 + fixed - 1] = 4;
        // `a.txt` takes 80 bytes; `b/c.txt` after it ends in its NUL and six bytes of padding.
        let mut padding = unchecked.clone();
        padding[12 + 80 + fixed + "b/c.txt".len() + 2] = 1;
        let mut extension = unchecked.clone();
        let tree = unchecked.len() - 32 - 83;
        assert_eq!(&extension[tree..tree + 4], b"TREE");
        extension[tree + 7] += 1;
        for broken in [length, padding, extension] {
            assert_eq!(framed(&broken, SHA256), refused);
        }
        // More entries than the bytes can hold, under a right checksum.
        let mut counted = sha256.clone();
        counted[8..12].copy_from_slice(&0xffff_fff0u32.to_be_bytes());
        resum(&mut counted, SHA256);
        assert_eq!(framed(&counted, SHA256), refused);
        // Extended flags need v3.
        let mut v2 = bytes(SHA256_V3_UNCHECKED);
        v2[7] = 2;
        assert_eq!(framed(&v2, SHA256), refused);
        // The header, each under its own checksum: another signature or version; or no room
        // for the trailer.
        let mut signature = sha256.clone();
        signature[0] = b'd';
        let mut v1 = sha256.clone();
        v1[7] = 1;
        let mut v5 = sha256.clone();
        v5[7] = 5;
        for edited in [&mut signature, &mut v1, &mut v5] {
            resum(edited, SHA256);
        }
        for bad in [signature, v1, v5, sha256[..43].to_vec()] {
            assert_eq!(framed(&bad, SHA256), refused);
            assert_eq!(ordinary(Some(&bad), SHA256).map(drop), refused);
        }
        // An empty index of each format, written with or without its checksum, read in its
        // own format only: only the trailer's length tells them apart.
        for (format, other) in [(SHA256, SHA1), (SHA1, SHA256)] {
            let empty = build_in(format, &[], &[]);
            assert_eq!(framed(&empty, format), Ok(()));
            assert_eq!(framed(&empty, other), refused);
            assert_eq!(ordinary(Some(&empty), format), Ok(Vec::new()));
            let mut unchecked = empty.clone();
            unchecked[12..].fill(0);
            assert_eq!(framed(&unchecked, format), Ok(()));
            assert_eq!(framed(&unchecked, other), refused);
            assert_eq!(ordinary(Some(&unchecked), format).map(drop), refused);
        }
    }
}
