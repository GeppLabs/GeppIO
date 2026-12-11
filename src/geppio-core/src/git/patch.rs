//! The patch the index write applies (`apply --cached`), checked before it reaches Git: one
//! file's header and a binary patch, or the proven creation or deletion of an empty file,
//! with the object names of the repository's format.

use super::failure::GitFailure;
use super::format::ObjectFormat;
use super::index::IndexEntry;

/// The patch Git rendered between the trees before and after one file's change
/// (`diff-tree -p --binary --full-index`), between the index entries `old` and `target`, in a
/// repository of `format`, in exactly this shape:
/// - one `diff --git` line;
/// - for a created file `new file mode <its mode>`, for a deleted one
///   `deleted file mode <its mode>`;
/// - the `index` line, naming exactly the two entries' objects with full names of the format
///   (the null name for the missing side): `index <old>..<target> <mode>` for a changed file,
///   which loses its mode so Git keeps the mode it reads under its lock,
///   `index <null>..<target>` for a created one and `index <old>..<null>` for a deleted one;
/// - `GIT binary patch` and its data, or nothing more when an empty file (the format's empty
///   blob) is created or deleted.
///
/// Anything else refuses.
pub fn checked(
    rendered: &str,
    old: Option<&IndexEntry>,
    target: Option<&IndexEntry>,
    format: ObjectFormat,
) -> Result<String, GitFailure> {
    let refuse = GitFailure::unsupported;
    if rendered.contains("\ndiff --git ")
        || old.is_some_and(|o| !format.oid(&o.oid))
        || target.is_some_and(|t| !format.oid(&t.oid))
    {
        return Err(refuse());
    }
    let null = "0".repeat(format.hex_len());
    // The line a created or deleted file has before its `index` line, the names that line
    // gives, and the mode after them a change's line has.
    let (kind, names, mode) = match (old, target) {
        (Some(old), Some(target)) if matches!(target.mode.as_str(), "100644" | "100755") => (
            None,
            format!("index {}..{}", old.oid, target.oid),
            format!(" {}", target.mode),
        ),
        (None, Some(target)) => (
            Some(format!("new file mode {}", target.mode)),
            format!("index {null}..{}", target.oid),
            String::new(),
        ),
        (Some(old), None) => (
            Some(format!("deleted file mode {}", old.mode)),
            format!("index {}..{null}", old.oid),
            String::new(),
        ),
        _ => return Err(refuse()),
    };
    let empty_file = kind.is_some() && old.or(target).is_some_and(|e| e.oid == format.empty_blob());
    let mut rest = rendered;
    let header = next_line(&mut rest)
        .filter(|line| line.starts_with("diff --git "))
        .ok_or_else(refuse)?;
    let mut out = format!("{header}\n");
    if let Some(kind) = &kind {
        if next_line(&mut rest) != Some(kind.as_str()) {
            return Err(refuse());
        }
        out.push_str(&format!("{kind}\n"));
    }
    if next_line(&mut rest) != Some(format!("{names}{mode}").as_str())
        || !(rest.starts_with("GIT binary patch\n") || (rest.is_empty() && empty_file))
    {
        return Err(refuse());
    }
    out.push_str(&format!("{names}\n{rest}"));
    Ok(out)
}

/// The line `rest` starts with, without its newline, and `rest` moved past it.
fn next_line<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let (line, after) = rest.split_once('\n')?;
    *rest = after;
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(oid: &str, mode: &str) -> IndexEntry {
        IndexEntry {
            name: "a.txt".into(),
            mode: mode.into(),
            oid: oid.into(),
        }
    }

    const BINARY: &str = "GIT binary patch\nliteral 1\nIcmZpc00001\n\nliteral 1\nIcmZpc00001\n\n";

    /// In both formats: a change keeps its one header and binary patch, its `index` line,
    /// with names of the format, without its mode; a line of the other format's names, of
    /// other objects or another mode, or none, refuses, and so do entries of the other format
    /// or of another mode. A creation and a deletion keep their `index` line, which must name the entry and the null name; an
    /// empty file's need no binary patch, only with the format's empty blob.
    #[test]
    fn the_patch_takes_names_of_the_format() {
        for (format, other) in [
            (ObjectFormat::Sha1, ObjectFormat::Sha256),
            (ObjectFormat::Sha256, ObjectFormat::Sha1),
        ] {
            let a = "1".repeat(format.hex_len());
            let b = "2".repeat(format.hex_len());
            let (old, target) = (entry(&a, "100644"), entry(&b, "100644"));
            let header = "diff --git a/a.txt b/a.txt\n";
            let patch = format!("{header}index {a}..{b} 100644\n{BINARY}");
            assert_eq!(
                checked(&patch, Some(&old), Some(&target), format),
                Ok(format!("{header}index {a}..{b}\n{BINARY}"))
            );
            let executable = format!("{header}index {a}..{b} 100755\n{BINARY}");
            let (old_x, target_x) = (entry(&a, "100755"), entry(&b, "100755"));
            assert_eq!(
                checked(&executable, Some(&old_x), Some(&target_x), format),
                Ok(format!("{header}index {a}..{b}\n{BINARY}"))
            );
            let refused = Err(GitFailure::unsupported());
            let (c, d) = ("1".repeat(other.hex_len()), "2".repeat(other.hex_len()));
            let foreign = (entry(&c, "100644"), entry(&d, "100644"));
            for bad in [
                format!("{header}index {c}..{d} 100644\n{BINARY}"),
                format!("{header}index {b}..{a} 100644\n{BINARY}"),
                format!("{header}index {a}..{b} 100755\n{BINARY}"),
                format!("{header}index {a}..{b}\n{BINARY}"),
                format!("{header}{BINARY}"),
                format!("{patch}diff --git a/b b/b\n"),
                format!("{header}index {a}..{b} 100644\n--- a/a.txt\n+++ b/a.txt\n"),
            ] {
                assert_eq!(checked(&bad, Some(&old), Some(&target), format), refused);
            }
            assert_eq!(
                checked(&patch, Some(&foreign.0), Some(&foreign.1), format),
                refused
            );
            let foreign_patch = format!("{header}index {c}..{d} 100644\n{BINARY}");
            assert_eq!(
                checked(&foreign_patch, Some(&foreign.0), Some(&foreign.1), format),
                refused
            );
            let link = format!("{header}index {a}..{b} 120000\n{BINARY}");
            let (old_l, target_l) = (entry(&a, "120000"), entry(&b, "120000"));
            assert_eq!(
                checked(&link, Some(&old_l), Some(&target_l), format),
                refused
            );
            // A created and a deleted file with content: the line names the entry.
            let zero = "0".repeat(format.hex_len());
            let created = format!("{header}new file mode 100644\nindex {zero}..{b}\n{BINARY}");
            assert_eq!(
                checked(&created, None, Some(&target), format),
                Ok(created.clone())
            );
            let deleted = format!("{header}deleted file mode 100644\nindex {a}..{zero}\n{BINARY}");
            assert_eq!(
                checked(&deleted, Some(&old), None, format),
                Ok(deleted.clone())
            );
            for (bad, old, target) in [
                (
                    format!("{header}new file mode 100644\nindex {zero}..{a}\n{BINARY}"),
                    None,
                    Some(&target),
                ),
                (
                    format!("{header}new file mode 100644\n{BINARY}"),
                    None,
                    Some(&target),
                ),
                (
                    format!("{header}new file mode 100644\nindex {c}..{b}\n{BINARY}"),
                    None,
                    Some(&target),
                ),
                (
                    format!("{header}deleted file mode 100644\nindex {b}..{zero}\n{BINARY}"),
                    Some(&old),
                    None,
                ),
                (
                    format!("{header}deleted file mode 100644\nindex {a}..{zero} 100644\n{BINARY}"),
                    Some(&old),
                    None,
                ),
            ] {
                assert_eq!(checked(&bad, old, target, format), refused, "{bad}");
            }
            // The proven empty-file creation and deletion need no binary section.
            let empty = entry(format.empty_blob(), "100644");
            let created = format!(
                "{header}new file mode 100644\nindex {zero}..{}\n",
                format.empty_blob()
            );
            assert_eq!(
                checked(&created, None, Some(&empty), format),
                Ok(created.clone())
            );
            let deleted = format!(
                "{header}deleted file mode 100644\nindex {}..{zero}\n",
                format.empty_blob()
            );
            assert_eq!(
                checked(&deleted, Some(&empty), None, format),
                Ok(deleted.clone())
            );
            let foreign_empty = entry(other.empty_blob(), "100644");
            assert_eq!(
                checked(&created, None, Some(&foreign_empty), format),
                refused
            );
            assert_eq!(
                checked(&deleted, Some(&foreign_empty), None, format),
                refused
            );
            let unnamed = format!("{header}new file mode 100644\n");
            assert_eq!(checked(&unnamed, None, Some(&empty), format), refused);
            // An empty file's creation may also carry an empty binary patch.
            let with_binary = format!("{created}GIT binary patch\nliteral 0\nHcmV?d00001\n\n");
            assert_eq!(
                checked(&with_binary, None, Some(&empty), format),
                Ok(with_binary.clone())
            );
        }
    }

    /// The patch has exactly the shape Git gives one file's change, creation or deletion; a
    /// line out of place, missing or added refuses, in both formats.
    #[test]
    fn the_patch_has_exactly_the_shape_of_one_change() {
        for format in [ObjectFormat::Sha1, ObjectFormat::Sha256] {
            let a = "1".repeat(format.hex_len());
            let b = "2".repeat(format.hex_len());
            let zero = "0".repeat(format.hex_len());
            let (old, target) = (entry(&a, "100644"), entry(&b, "100644"));
            let header = "diff --git a/a.txt b/a.txt\n";
            let refused = Err(GitFailure::unsupported());
            let change = (Some(&old), Some(&target));
            let creation = (None, Some(&target));
            let deletion = (Some(&old), None);
            for (bad, (old, target)) in [
                // Before the header, or no header.
                (format!("\n{header}index {a}..{b} 100644\n{BINARY}"), change),
                (format!("index {a}..{b} 100644\n{BINARY}"), change),
                // A line between the header and the `index` line.
                (
                    format!("{header}similarity index 90%\nindex {a}..{b} 100644\n{BINARY}"),
                    change,
                ),
                (
                    format!("{header}old mode 100644\nnew mode 100755\nindex {a}..{b}\n{BINARY}"),
                    change,
                ),
                (
                    format!("{header}new file mode 100644\nindex {a}..{b} 100644\n{BINARY}"),
                    change,
                ),
                // A creation or deletion without its mode line, or with another mode.
                (format!("{header}index {zero}..{b}\n{BINARY}"), creation),
                (
                    format!("{header}new file mode 100755\nindex {zero}..{b}\n{BINARY}"),
                    creation,
                ),
                (
                    format!("{header}deleted file mode 100644\nindex {zero}..{b}\n{BINARY}"),
                    creation,
                ),
                (
                    format!("{header}deleted file mode 100755\nindex {a}..{zero}\n{BINARY}"),
                    deletion,
                ),
                // After the `index` line: something but the binary patch, or nothing for a
                // file with content.
                (
                    format!("{header}index {a}..{b} 100644\nBinary files differ\n"),
                    change,
                ),
                (format!("{header}index {a}..{b} 100644\n"), change),
                (
                    format!("{header}new file mode 100644\nindex {zero}..{b}\n"),
                    creation,
                ),
                (format!("{header}index {a}..{b} 100644"), change),
            ] {
                assert_eq!(checked(&bad, old, target, format), refused, "{bad}");
            }
            let empty = entry(format.empty_blob(), "100644");
            let created = format!(
                "{header}new file mode 100644\nindex {zero}..{}\n",
                format.empty_blob()
            );
            assert_eq!(
                checked(
                    &format!("{created}\\ No newline\n"),
                    None,
                    Some(&empty),
                    format
                ),
                refused
            );
        }
    }
}
