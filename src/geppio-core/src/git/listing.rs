//! The plain rows the host reads besides status and history, every object name of the
//! repository's format: an `ls-files --stage -z` or `ls-tree -z` row, the one name
//! `write-tree` or `hash-object` prints, and what `HEAD`, a loose reference or a `packed-refs`
//! row names.

use super::failure::GitFailure;
use super::format::ObjectFormat;
use super::limits::OUTPUT;
use super::status::{decode, relative_name};

/// The output cap of `ls-files --stage -z` in `format`, so the same entries fit in both
/// formats: [`OUTPUT`] for SHA-1, whose shortest row takes 52 bytes (`<mode> <40 hex> <stage>`,
/// a tab, a one-byte path and NUL), and for a longer name as much more as each of the
/// entries that can fit there needs.
pub fn staged_cap(format: ObjectFormat) -> usize {
    let sha1 = ObjectFormat::Sha1.hex_len();
    let shortest = 6 + 1 + sha1 + 1 + 1 + 1 + 1 + 1;
    OUTPUT + (format.hex_len() - sha1) * (OUTPUT / shortest)
}

/// `^(100644|100755|120000|160000) <name> [0-3]\t<path>`: the mode, path and stage of one
/// `ls-files --stage -z` row, its path a relative name. Checked on bytes, so every slice
/// falls on an ASCII boundary.
pub fn staged(row: &str, format: ObjectFormat) -> Option<(&str, &str, u8)> {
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
    if !ok || !relative_name(&row[hex + 10..]) {
        return None;
    }
    Some((&row[..6], &row[hex + 10..], b[8 + hex] - b'0'))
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

/// Whether `value`, read from `HEAD` or a reference, names an object of `format`. With no
/// format (`None`: the original metadata is read before its configuration) a name of either
/// format is taken; the caller compares it with the private copy's, read under the format.
pub fn names_object(value: &str, format: Option<ObjectFormat>) -> bool {
    match format {
        Some(format) => format.oid(value),
        None => ObjectFormat::ALL.iter().any(|format| format.oid(value)),
    }
}

/// One row of `packed-refs`: `None` for a comment or a peeled row (`^<name>`), else its object
/// and reference (`<name> <reference>`); any other row refuses. `format` as in
/// [`names_object`].
pub fn packed_ref(
    row: &str,
    format: Option<ObjectFormat>,
) -> Result<Option<(&str, &str)>, GitFailure> {
    let peeled = row.strip_prefix('^').is_some_and(|name| match format {
        Some(format) => format.hex_name(name),
        None => ObjectFormat::of_hex_name(name).is_some(),
    });
    if row.starts_with('#') || peeled {
        return Ok(None);
    }
    match row.split_once(' ') {
        Some((name, reference)) if names_object(name, format) && !reference.is_empty() => {
            Ok(Some((name, reference)))
        }
        _ => Err(GitFailure::unsupported()),
    }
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
            assert_eq!(
                staged(&format!("100644 {name} 0\tsrc/main.ts"), format),
                Some(("100644", "src/main.ts", 0))
            );
            assert_eq!(
                staged(&format!("160000 {name} 2\tsub"), format),
                Some(("160000", "sub", 2))
            );
            for bad in [
                format!("100644 {foreign} 0\tsrc/main.ts"),
                format!("100644 {name} 4\tx"),
                format!("100600 {name} 0\tx"),
                format!("100644 {name} 0\t"),
                format!("100644 {name} 0\t.git/config"),
                format!("100644 {} 0\tx", name.to_uppercase()),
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
        assert_eq!(staged_cap(SHA1), OUTPUT);
        assert_eq!(staged_cap(SHA1), 524_288);
        // 10,082 rows of 52 bytes fit in 512 KiB; each is 24 bytes longer in SHA-256.
        assert_eq!(staged_cap(SHA256), 524_288 + 10_082 * 24);
        for path in [1usize, 11, 60, 300] {
            let row = |format: ObjectFormat| 6 + 1 + format.hex_len() + 1 + 1 + 1 + path + 1;
            let entries = staged_cap(SHA1) / row(SHA1);
            assert!(entries * row(SHA256) <= staged_cap(SHA256), "{path}");
        }
    }

    #[test]
    fn references_name_objects_of_the_format() {
        let (short, long) = ("a".repeat(40), "b".repeat(64));
        assert!(names_object(&short, Some(SHA1)) && !names_object(&short, Some(SHA256)));
        assert!(names_object(&long, Some(SHA256)) && !names_object(&long, Some(SHA1)));
        assert!(names_object(&short, None) && names_object(&long, None));
        assert!(!names_object(&"0".repeat(64), None) && !names_object("abc", None));
        let row = format!("{long} refs/heads/main");
        assert_eq!(
            packed_ref(&row, Some(SHA256)),
            Ok(Some((long.as_str(), "refs/heads/main")))
        );
        assert_eq!(
            packed_ref(&row, None),
            Ok(Some((long.as_str(), "refs/heads/main")))
        );
        let refused = Err(GitFailure::unsupported());
        assert_eq!(packed_ref(&row, Some(SHA1)), refused);
        assert_eq!(
            packed_ref(&format!("{short} refs/heads/main"), Some(SHA256)),
            refused
        );
        assert_eq!(packed_ref(&format!("^{long}"), Some(SHA256)), Ok(None));
        assert_eq!(packed_ref(&format!("^{long}"), Some(SHA1)), refused);
        assert_eq!(
            packed_ref("# pack-refs with: peeled fully-peeled sorted", Some(SHA1)),
            Ok(None)
        );
        for bad in [
            format!("{short} "),
            short.clone(),
            format!("{short}x refs/x"),
        ] {
            assert_eq!(packed_ref(&bad, Some(SHA1)), refused, "{bad}");
        }
    }
}
