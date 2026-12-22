//! The plain rows the host reads besides status and history, every object name of the
//! repository's format: an `ls-files -t --stage -z` or `ls-tree -z` row, the one name
//! `write-tree` or `hash-object` prints, the branch and the object Git prints for `HEAD`, the
//! rows of `packed-refs` and the tables `reftable/tables.list` names.

use super::failure::GitFailure;
use super::format::ObjectFormat;
use super::limits::OUTPUT;
use super::status::{decode, relative_name};

/// The output cap of `ls-files -t --stage -z` in `format`, so the same entries fit in both
/// formats: [`OUTPUT`] for SHA-1 without the tags, whose shortest row takes 52 bytes (`<mode>
/// <40 hex> <stage>`, a tab, a one-byte path and NUL), and for the tag and a longer name as
/// much more as each of the entries that can fit there needs.
pub fn staged_cap(format: ObjectFormat) -> usize {
    let sha1 = ObjectFormat::Sha1.hex_len();
    let shortest = 6 + 1 + sha1 + 1 + 1 + 1 + 1 + 1;
    OUTPUT + (TAG + format.hex_len() - sha1) * (OUTPUT / shortest)
}

/// The tag of an `ls-files -t` row and its space.
const TAG: usize = 2;

/// An entry of the index, as `ls-files -t --stage -z` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tracked {
    pub mode: String,
    pub name: String,
    pub stage: u8,
    /// Marked to be skipped (skip-worktree): Git does not look at its place in the working
    /// tree.
    pub skipped: bool,
}

impl Tracked {
    /// A submodule's entry that is not in conflict.
    pub fn submodule(&self) -> bool {
        self.mode == "160000" && self.stage == 0
    }
}

/// `^[HSM] (100644|100755|120000|160000) <name> [0-3]\t<path>`: one `ls-files -t --stage -z`
/// row, its path a relative name. Checked on bytes, so every slice falls on an ASCII boundary.
pub fn staged(row: &str, format: ObjectFormat) -> Option<Tracked> {
    let tag = row.as_bytes().first()?;
    let row = row.get(TAG..).filter(|_| row.as_bytes()[1] == b' ')?;
    let hex = format.hex_len();
    let b = row.as_bytes();
    let ok = b.len() > hex + 10
        && matches!(&b[..6], b"100644" | b"100755" | b"120000" | b"160000")
        && b[6] == b' '
        && row
            .get(7..7 + hex)
            .is_some_and(|name| format.hex_name(name))
        && b[7 + hex] == b' '
        && matches!(b[8 + hex], b'0'..=b'3')
        && b[9 + hex] == b'\t';
    if !ok || !matches!(tag, b'H' | b'S' | b'M') || !relative_name(&row[hex + 10..]) {
        return None;
    }
    Some(Tracked {
        mode: row[..6].to_owned(),
        name: row[hex + 10..].to_owned(),
        stage: b[8 + hex] - b'0',
        skipped: *tag == b'S',
    })
}

/// `^(100644|100755) blob <name>\t<path>`: the mode, blob and path of one `ls-tree -z` row.
pub fn tree_blob(row: &str, format: ObjectFormat) -> Option<(&str, &str, &str)> {
    let hex = format.hex_len();
    let b = row.as_bytes();
    let ok = b.len() > hex + 13
        && matches!(&b[..6], b"100644" | b"100755")
        && &b[6..12] == b" blob "
        && row
            .get(12..12 + hex)
            .is_some_and(|name| format.hex_name(name))
        && b[12 + hex] == b'\t';
    ok.then(|| (&row[..6], &row[12..12 + hex], &row[13 + hex..]))
}

/// The one object name a command printed (`write-tree`, `hash-object`), checked before it
/// becomes an argument.
pub fn printed(output: &[u8], format: ObjectFormat) -> Result<String, GitFailure> {
    let name = decode(output)?.trim();
    if !format.hex_name(name) {
        return Err(GitFailure::unsupported());
    }
    Ok(name.to_owned())
}

/// The object `rev-parse --verify HEAD` printed: a full name of `format`.
pub fn object(output: &[u8], format: ObjectFormat) -> Result<String, GitFailure> {
    let name = printed(output, format)?;
    if !format.oid(&name) {
        return Err(GitFailure::unsupported());
    }
    Ok(name)
}

/// The branch `symbolic-ref HEAD` printed (`refs/heads/<name>` and a line feed): a reference
/// name Git would create for a branch, of at most 255 UTF-16 units. Returns the reference.
pub fn branch(output: &[u8]) -> Result<String, GitFailure> {
    let refuse = GitFailure::unsupported;
    let reference = decode(output)?.strip_suffix('\n').ok_or_else(refuse)?;
    let name = reference.strip_prefix("refs/heads/").ok_or_else(refuse)?;
    let bad = reference.contains("..")
        || reference.contains("@{")
        || reference
            .chars()
            .any(|c| (c as u32) <= 32 || c as u32 == 127 || "~^:?*[\\".contains(c))
        || reference.split('/').any(|part| {
            part.is_empty()
                || part.starts_with('.')
                || part.ends_with('.')
                || part.ends_with(".lock")
        });
    if bad || name.is_empty() || name.encode_utf16().count() > 255 {
        return Err(refuse());
    }
    Ok(reference.to_owned())
}

/// One record of `packed-refs`: its object and reference (`<name> <reference>`), the object a
/// full name of `format` and the reference without spaces or control characters; anything
/// else refuses.
pub fn packed_ref(row: &str, format: ObjectFormat) -> Result<(&str, &str), GitFailure> {
    match row.split_once(' ') {
        Some((name, reference))
            if format.oid(name)
                && !reference.is_empty()
                && !reference
                    .chars()
                    .any(|c| (c as u32) <= 32 || c as u32 == 127) =>
        {
            Ok((name, reference))
        }
        _ => Err(GitFailure::unsupported()),
    }
}

/// A `packed-refs` file as Git writes it, every name of `format`: empty, or lines each ended
/// by a line feed with no empty line, the first either its header (`# pack-refs with:`) or a
/// record ([`packed_ref`]), every other a record or the peeled object (`^<name>`) of the
/// record right before it; when the header says the records are `sorted`, their references
/// come in strictly increasing byte order. Git finds a branch in a sorted file by halving it,
/// so anything else (a line of the other format's length, a comment or an empty line inside,
/// a record out of order) may lead it past the branch without failing, and it takes the
/// branch for an unborn one.
pub fn packed_refs(bytes: &[u8], format: ObjectFormat) -> Result<(), GitFailure> {
    let refuse = GitFailure::unsupported;
    let text = decode(bytes)?;
    if text.is_empty() {
        return Ok(());
    }
    let mut lines = text
        .strip_suffix('\n')
        .ok_or_else(refuse)?
        .split('\n')
        .peekable();
    let sorted = match lines.next_if(|line| line.starts_with('#')) {
        Some(header) => header
            .strip_prefix("# pack-refs with:")
            .ok_or_else(refuse)?
            .split(' ')
            .any(|t| t == "sorted"),
        None => false,
    };
    let (mut previous, mut peelable) = (None::<&str>, false);
    for line in lines {
        if let Some(name) = line.strip_prefix('^') {
            if !peelable || !format.hex_name(name) {
                return Err(refuse());
            }
            peelable = false;
            continue;
        }
        let (_, reference) = packed_ref(line, format)?;
        if sorted && previous.is_some_and(|p| p >= reference) {
            return Err(refuse());
        }
        (previous, peelable) = (Some(reference), true);
    }
    Ok(())
}

/// The tables `reftable/tables.list` names, in order: one name a line, each line ended by a
/// line feed, every name as Git makes it (`0x<min>-0x<max>-<random>.ref`, the update indexes
/// in 12 to 16 lowercase hex digits, the random part in 8) and none twice.
pub fn tables(list: &[u8]) -> Result<Vec<&str>, GitFailure> {
    let refuse = GitFailure::unsupported;
    let list = decode(list)?;
    let hex = |part: &str, sizes: std::ops::RangeInclusive<usize>| {
        sizes.contains(&part.len()) && part.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    let named = |name: &str| {
        let Some(stem) = name.strip_suffix(".ref") else {
            return false;
        };
        let parts: Vec<&str> = stem.split('-').collect();
        matches!(parts.as_slice(), [min, max, random]
            if min.strip_prefix("0x").is_some_and(|m| hex(m, 12..=16))
                && max.strip_prefix("0x").is_some_and(|m| hex(m, 12..=16))
                && hex(random, 8..=8))
    };
    let Some(body) = list.strip_suffix('\n') else {
        return if list.is_empty() {
            Ok(Vec::new())
        } else {
            Err(refuse())
        };
    };
    let names: Vec<&str> = body.split('\n').collect();
    let distinct: std::collections::HashSet<&str> = names.iter().copied().collect();
    if distinct.len() != names.len() || !names.iter().all(|name| named(name)) {
        return Err(refuse());
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA1: ObjectFormat = ObjectFormat::Sha1;
    const SHA256: ObjectFormat = ObjectFormat::Sha256;

    #[test]
    fn listing_rows_in_both_formats() {
        for (format, other) in [(SHA1, SHA256), (SHA256, SHA1)] {
            let name = "a1".repeat(format.hex_len() / 2);
            let foreign = "a1".repeat(other.hex_len() / 2);
            let entry = |mode: &str, name: &str, stage, skipped| {
                let (mode, name) = (mode.to_owned(), name.to_owned());
                Some(Tracked {
                    mode,
                    name,
                    stage,
                    skipped,
                })
            };
            assert_eq!(
                staged(&format!("H 100644 {name} 0\tsrc/main.ts"), format),
                entry("100644", "src/main.ts", 0, false)
            );
            let skipped = staged(&format!("S 160000 {name} 0\tsub"), format);
            assert_eq!(skipped, entry("160000", "sub", 0, true));
            assert!(skipped.is_some_and(|e| e.submodule()));
            let conflicted = staged(&format!("M 160000 {name} 2\tsub"), format);
            assert_eq!(conflicted, entry("160000", "sub", 2, false));
            assert!(conflicted.is_some_and(|e| !e.submodule()));
            for bad in [
                format!("H 100644 {foreign} 0\tsrc/main.ts"),
                format!("H 100644 {name} 4\tx"),
                format!("H 100600 {name} 0\tx"),
                format!("H 100644 {name} 0\t"),
                format!("H 100644 {name} 0\t.git/config"),
                format!("H 100644 {} 0\tx", name.to_uppercase()),
                format!("100644 {name} 0\tx"),
                format!("h 100644 {name} 0\tx"),
                format!("H\t100644 {name} 0\tx"),
                String::new(),
                "H".to_owned(),
                "\u{e9} ".to_owned(),
            ] {
                assert_eq!(staged(&bad, format), None, "{bad}");
            }
            assert_eq!(
                tree_blob(&format!("100644 blob {name}\tsrc/main.ts"), format),
                Some(("100644", name.as_str(), "src/main.ts"))
            );
            for bad in [
                format!("120000 blob {name}\tx"),
                format!("100644 tree {name}\tx"),
                format!("100644 blob {foreign}\tx"),
                format!("100644 blob {name}\t"),
            ] {
                assert_eq!(tree_blob(&bad, format), None, "{bad}");
            }
            assert_eq!(
                printed(format!("{name}\n").as_bytes(), format),
                Ok(name.clone())
            );
            let refused = Err(GitFailure::unsupported());
            assert_eq!(printed(format!("{foreign}\n").as_bytes(), format), refused);
            assert_eq!(printed(b"", format), refused);
        }
        // A multi-byte character where a name's digits would be never slices inside it.
        assert_eq!(
            staged(&format!("100644 é{} 0\tx", "1".repeat(39)), SHA1),
            None
        );
    }

    /// The same entries fit in `ls-files --stage -z`'s output in both formats: as many more
    /// bytes as the SHA-1 cap's most entries need for their longer names.
    #[test]
    fn the_index_listing_cap_fits_the_same_entries_in_both_formats() {
        assert_eq!(OUTPUT, 524_288);
        // 10,082 rows of 52 bytes fit in 512 KiB; the tag adds 2 bytes to each, and SHA-256 24.
        assert_eq!(staged_cap(SHA1), 524_288 + 10_082 * 2);
        assert_eq!(staged_cap(SHA256), 524_288 + 10_082 * 26);
        for path in [1usize, 11, 60, 300] {
            let row = |format: ObjectFormat| 6 + 1 + format.hex_len() + 1 + 1 + 1 + path + 1;
            let entries = OUTPUT / row(SHA1);
            for format in ObjectFormat::ALL {
                assert!(entries * (2 + row(format)) <= staged_cap(format), "{path}");
            }
        }
    }

    #[test]
    fn references_name_objects_of_the_format() {
        let (short, long) = ("a".repeat(40), "b".repeat(64));
        let row = format!("{long} refs/heads/main");
        assert_eq!(
            packed_ref(&row, SHA256),
            Ok((long.as_str(), "refs/heads/main"))
        );
        let refused = Err(GitFailure::unsupported());
        assert_eq!(packed_ref(&row, SHA1), refused);
        assert_eq!(
            packed_ref(&format!("{short} refs/heads/main"), SHA256),
            refused
        );
        assert_eq!(
            packed_ref(&format!("{} refs/heads/main", "0".repeat(64)), SHA256),
            refused
        );
        for bad in [
            format!("{short} "),
            short.clone(),
            format!("{short}x refs/x"),
            format!("^{short}"),
            "# pack-refs with: peeled fully-peeled sorted".to_owned(),
            format!("{short} refs/heads/main\r"),
            format!("{short} refs/heads/a b"),
            format!("{short} refs/heads/\u{7f}"),
        ] {
            assert_eq!(packed_ref(&bad, SHA1), refused, "{bad:?}");
        }
        // A whole file: every row of the format, or it refuses.
        let header = "# pack-refs with: peeled fully-peeled sorted \n";
        let file = format!("{header}{short} refs/heads/main\n{short} refs/tags/v1\n^{short}\n");
        let refused = Err(GitFailure::unsupported());
        assert_eq!(packed_refs(file.as_bytes(), SHA1), Ok(()));
        assert_eq!(packed_refs(file.as_bytes(), SHA256), refused);
        let mixed = format!("{header}{short} refs/heads/main\n{long} refs/tags/v1\n");
        assert_eq!(packed_refs(mixed.as_bytes(), SHA1), refused);
        assert_eq!(packed_refs(b"", SHA1), Ok(()));
        assert_eq!(packed_refs(b"\xff\n", SHA1), refused);
        // Sorted rows come in strictly increasing order; unsorted ones Git sorts itself.
        let rows = |header: &str, names: &[&str]| {
            let mut file = header.to_owned();
            for name in names {
                file.push_str(&format!("{short} {name}\n"));
            }
            file
        };
        let sorted = ["refs/heads/a", "refs/heads/main", "refs/tags/v1"];
        assert_eq!(packed_refs(rows(header, &sorted).as_bytes(), SHA1), Ok(()));
        for disorder in [
            &["refs/heads/main", "refs/heads/a"][..],
            &["refs/heads/main", "refs/heads/main"],
        ] {
            let file = rows(header, disorder);
            assert_eq!(packed_refs(file.as_bytes(), SHA1), refused, "{file}");
            let unsorted = rows("# pack-refs with: peeled \n", disorder);
            assert_eq!(packed_refs(unsorted.as_bytes(), SHA1), Ok(()), "{unsorted}");
        }
        for odd in ["refs/heads/main\r", "refs/heads/a b", "refs/heads/\u{7f}"] {
            let file = rows("", &[odd]);
            assert_eq!(packed_refs(file.as_bytes(), SHA1), refused, "{file:?}");
        }
        // Only the first line is a comment, and only the header; no empty line; a peeled
        // object right after its record.
        let main = format!("{short} refs/heads/main\n");
        let tag = format!("{short} refs/tags/v1\n");
        let peeled = format!("^{short}\n");
        assert_eq!(packed_refs(header.as_bytes(), SHA1), Ok(()));
        assert_eq!(packed_refs(main.as_bytes(), SHA1), Ok(()));
        let z = "z".repeat(1000);
        for bad in [
            format!("{header}{main}#{z}\n{tag}"),
            format!("{header}#{z}\n{main}"),
            format!("{main}{header}"),
            format!("# another comment\n{main}"),
            format!("{header}\n{main}"),
            format!("{header}{main}\n{tag}"),
            format!("\n{header}{main}"),
            format!("{header}{main}\n"),
            format!("{header}{main}{tag}").trim_end().to_owned(),
            "\n".to_owned(),
            format!("{header}{peeled}{main}"),
            format!("{header}{tag}{peeled}{peeled}"),
            format!("{peeled}{main}"),
        ] {
            assert_eq!(packed_refs(bad.as_bytes(), SHA1), refused, "{bad:?}");
        }
        let file = format!("{header}{main}{tag}{peeled}");
        assert_eq!(packed_refs(file.as_bytes(), SHA1), Ok(()));
    }

    /// What Git prints for `HEAD`: the branch `symbolic-ref` names, checked as a branch's
    /// reference, and the object `rev-parse` resolves it to, a full name of the format.
    #[test]
    fn the_head_git_prints_is_checked() {
        assert_eq!(
            branch(b"refs/heads/main\n"),
            Ok("refs/heads/main".to_owned())
        );
        assert_eq!(
            branch("refs/heads/feature/ação\n".as_bytes()),
            Ok("refs/heads/feature/ação".to_owned())
        );
        let refused = Err(GitFailure::unsupported());
        let long = format!("refs/heads/{}\n", "a".repeat(256));
        for bad in [
            "refs/heads/main",
            "refs/heads/main\n\n",
            "refs/heads/\n",
            "refs/tags/v1\n",
            "refs/heads/.invalid\n",
            "refs/heads/a..b\n",
            "refs/heads/a.lock\n",
            "refs/heads/a~1\n",
            "refs/heads/a b\n",
            "refs/heads/a//b\n",
            "refs/heads/a.\n",
            "refs/heads/a@{1}\n",
            "refs/heads/a\\b\n",
            "HEAD\n",
            "",
            &long,
        ] {
            assert_eq!(branch(bad.as_bytes()), refused, "{bad:?}");
        }
        assert_eq!(branch(b"refs/heads/\xff\n"), refused);
        for (format, other) in [(SHA1, SHA256), (SHA256, SHA1)] {
            let name = "c3".repeat(format.hex_len() / 2);
            assert_eq!(object(format!("{name}\n").as_bytes(), format), Ok(name));
            for bad in [
                "c3".repeat(other.hex_len() / 2),
                "0".repeat(format.hex_len()),
                "C3".repeat(format.hex_len() / 2),
                String::new(),
            ] {
                assert_eq!(
                    object(format!("{bad}\n").as_bytes(), format),
                    refused,
                    "{bad}"
                );
            }
        }
    }

    /// `tables.list` names Git's tables, one a line, each once; an empty list names none.
    #[test]
    fn the_reftable_list_names_git_s_tables() {
        let a = "0x000000000001-0x000000000002-f2a44531.ref";
        let b = "0x000000000003-0x00000000000a-0123abcd.ref";
        assert_eq!(tables(format!("{a}\n{b}\n").as_bytes()), Ok(vec![a, b]));
        assert_eq!(tables(b""), Ok(Vec::new()));
        let wide = "0x0000000000000001-0x0000000000000002-00000000.ref";
        assert_eq!(tables(format!("{wide}\n").as_bytes()), Ok(vec![wide]));
        let refused = Err(GitFailure::unsupported());
        for bad in [
            a.to_owned(),
            format!("{a}\n{a}\n"),
            format!("{a}\n\n"),
            "\n".to_owned(),
            format!("{a}\r\n"),
            a.to_uppercase().replace("0X", "0x").replace(".REF", ".ref") + "\n",
            "0x000000000001-0x000000000002-f2a44531.log\n".to_owned(),
            "0x00000000001-0x000000000002-f2a44531.ref\n".to_owned(),
            "0x000000000001-0x000000000002-f2a4453.ref\n".to_owned(),
            "000000000001-000000000002-f2a44531.ref\n".to_owned(),
            "0x000000000001-0x000000000002-f2a44531-x.ref\n".to_owned(),
            "../0x000000000001-0x000000000002-f2a44531.ref\n".to_owned(),
            "tables.list\n".to_owned(),
        ] {
            assert_eq!(tables(bad.as_bytes()), refused, "{bad:?}");
        }
    }
}
