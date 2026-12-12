//! First-parent history: the pure parsers and the retained snapshot.
//! The host runs Git; everything it reads back is checked here against the repository's
//! object format ([`ObjectFormat`]): object names, `cat-file` batch headers and frames (sizes,
//! framing and the object hash, with the format's digest), commit headers, the raw
//! NUL-delimited tree comparison, and the history budgets.

use std::collections::BTreeMap;
use std::ops::Range;

use geppio_i18n::{Msg, Text, plural};

use super::failure::{GitError, GitFailure, GitReason};
use super::format::ObjectFormat;
use super::limits::{HISTORY_COMMIT_BYTES, HISTORY_FILES, HISTORY_PAGE, OUTPUT, TEXT};
use super::status::relative_name;

/// `literal`: strict UTF-8 without control characters other than tab, LF and CR.
pub fn literal(bytes: &[u8]) -> Result<String, GitFailure> {
    super::status::text(bytes)
}

/// `lines`: [`literal`] split on LF, which must end the text.
pub fn lines(bytes: &[u8]) -> Result<Vec<String>, GitFailure> {
    let text = literal(bytes)?;
    let mut values: Vec<String> = text.split('\n').map(str::to_owned).collect();
    if values.pop().as_deref() != Some("") {
        return Err(GitFailure::unsupported());
    }
    Ok(values)
}

/// The object kinds history reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Blob,
    Commit,
}

impl ObjectKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ObjectKind::Blob => "blob",
            ObjectKind::Commit => "commit",
        }
    }
    fn cap(self) -> usize {
        match self {
            ObjectKind::Blob => TEXT,
            ObjectKind::Commit => HISTORY_COMMIT_BYTES,
        }
    }
}

/// The `cat-file --batch` input for `oids`.
pub fn batch_input(oids: &[String]) -> Vec<u8> {
    let mut input = oids.join("\n").into_bytes();
    input.push(b'\n');
    input
}

/// The checks before any `cat-file` read: at most a page of names of the format.
pub fn check_batch(oids: &[String], format: ObjectFormat) -> Result<(), GitFailure> {
    if oids.len() > HISTORY_PAGE || !oids.iter().all(|o| format.oid(o)) {
        return Err(GitFailure::unsupported());
    }
    Ok(())
}

/// The `cat-file --batch-check` headers of `oids`: one `<oid> <kind> <size>` line each, in
/// order, within the kind's size cap. Returns each header and its declared size.
pub fn batch_headers(
    output: &[u8],
    oids: &[String],
    kind: ObjectKind,
) -> Result<Vec<(String, usize)>, GitFailure> {
    let headers = lines(output)?;
    if headers.len() != oids.len() {
        return Err(GitFailure::unsupported());
    }
    headers
        .into_iter()
        .zip(oids)
        .map(|(header, expected)| {
            let fields: Vec<&str> = header.split(' ').collect();
            let size = fields.get(2).copied().unwrap_or("");
            let digits = !size.is_empty()
                && size.len() <= 15
                && size.bytes().all(|b| b.is_ascii_digit())
                && (size == "0" || !size.starts_with('0'));
            if fields.len() != 3 || fields[0] != expected || fields[1] != kind.as_str() || !digits {
                return Err(GitFailure::unsupported());
            }
            let size: usize = size.parse().map_err(|_| GitFailure::unsupported())?;
            if size > kind.cap() {
                return Err(match kind {
                    ObjectKind::Blob => {
                        GitFailure::with(GitError::Limit, GitReason::HistoryBlobSize)
                    }
                    ObjectKind::Commit => GitFailure::limit(),
                });
            }
            Ok((header, size))
        })
        .collect()
}

/// Groups the headers into `cat-file --batch` reads of at most [`OUTPUT`] bytes each:
/// the index ranges and each read's exact expected length.
pub fn batch_chunks(headers: &[(String, usize)]) -> Result<Vec<(Range<usize>, usize)>, GitFailure> {
    let mut chunks = Vec::new();
    let mut first = 0;
    while first < headers.len() {
        let (mut end, mut total) = (first, 0usize);
        while end < headers.len() {
            let frame = headers[end].1 + headers[end].0.len() + 2;
            if total + frame > OUTPUT {
                break;
            }
            total += frame;
            end += 1;
        }
        if end == first {
            return Err(GitFailure::limit());
        }
        chunks.push((first..end, total));
        first = end;
    }
    Ok(chunks)
}

/// Splits one `cat-file --batch` output into its object bodies: every frame is the header
/// line, the declared bytes and a LF, and every body hashes to its object name with the
/// format's digest.
pub fn batch_frames<'a>(
    frames: &'a [u8],
    headers: &[(String, usize)],
    oids: &[String],
    kind: ObjectKind,
    format: ObjectFormat,
) -> Result<Vec<&'a [u8]>, GitFailure> {
    let total: usize = headers.iter().map(|(h, s)| h.len() + s + 2).sum();
    if frames.len() != total || headers.len() != oids.len() {
        return Err(GitFailure::unsupported());
    }
    let mut offset = 0;
    let mut out = Vec::with_capacity(headers.len());
    for ((header, size), expected) in headers.iter().zip(oids) {
        let prefix_end = offset + header.len() + 1;
        if frames.get(offset..prefix_end - 1) != Some(header.as_bytes())
            || frames.get(prefix_end - 1) != Some(&b'\n')
        {
            return Err(GitFailure::unsupported());
        }
        let value = &frames[prefix_end..prefix_end + size];
        offset = prefix_end + size;
        if frames.get(offset) != Some(&b'\n') {
            return Err(GitFailure::unsupported());
        }
        offset += 1;
        if format.object_name(kind.as_str(), value) != *expected {
            return Err(GitFailure::unsupported());
        }
        out.push(value);
    }
    Ok(out)
}

/// A parsed commit object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub parents: Vec<String>,
    pub author: String,
    /// `new Date(seconds * 1000).toISOString()`.
    pub date: String,
    pub subject: String,
    pub message: String,
}

/// White space a subject is trimmed of: Unicode white space and U+FEFF.
fn blank(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// `<name> <<email>> <seconds> <±hhmm>` after a header keyword; returns the name and the
/// seconds. Names and e-mails hold no `<`, `>`, CR or LF.
fn signature<'a>(row: &'a str, keyword: &str) -> Option<(&'a str, i64)> {
    let rest = row.strip_prefix(keyword)?.strip_prefix(' ')?;
    let open = rest.find('<')?;
    let name = rest[..open].strip_suffix(' ')?;
    let after = &rest[open + 1..];
    let close = after.find('>')?;
    let email = &after[..close];
    let bad = |s: &str| s.contains(['<', '>', '\r', '\n']);
    if bad(name) || bad(email) {
        return None;
    }
    let tail = after[close + 1..].strip_prefix(' ')?;
    let (seconds, zone) = tail.split_once(' ')?;
    let digits = seconds.strip_prefix('-').unwrap_or(seconds);
    if digits.is_empty() || digits.len() > 12 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let zone = zone.as_bytes();
    let valid_zone = zone.len() == 5
        && matches!(zone[0], b'+' | b'-')
        && zone[1..].iter().all(u8::is_ascii_digit)
        && (zone[1] <= b'1' || (zone[1] == b'2' && zone[2] <= b'3'))
        && zone[3] <= b'5';
    if !valid_zone {
        return None;
    }
    Some((name, seconds.parse().ok()?))
}

/// Tree, parents (names of the format), author and committer in order; any other header is
/// a plain `key value` line or a continuation (signatures and merge tags stay inert data).
pub fn parse_commit(bytes: &[u8], format: ObjectFormat) -> Result<Commit, GitFailure> {
    let invalid = || GitFailure::unsupported();
    let raw = literal(bytes)?;
    let split = raw.find("\n\n").ok_or_else(invalid)?;
    let header: Vec<&str> = raw[..split].split('\n').collect();
    let message = raw[split + 2..].to_owned();
    match header.first().and_then(|row| row.strip_prefix("tree ")) {
        Some(tree) if format.oid(tree) => {}
        _ => return Err(invalid()),
    }
    let mut pos = 1;
    let mut parents = Vec::new();
    while let Some(parent) = header.get(pos).and_then(|row| row.strip_prefix("parent ")) {
        if !format.oid(parent) {
            return Err(invalid());
        }
        parents.push(parent.to_owned());
        pos += 1;
    }
    let (author, seconds) = header
        .get(pos)
        .and_then(|row| signature(row, "author"))
        .ok_or_else(invalid)?;
    pos += 1;
    if header
        .get(pos)
        .and_then(|row| signature(row, "committer"))
        .is_none()
    {
        return Err(invalid());
    }
    pos += 1;
    for row in &header[pos..] {
        if row.starts_with(' ') {
            continue;
        }
        let key = row.split_once(' ').map(|(key, _)| key);
        let plain = key.is_some_and(|key| {
            let mut chars = key.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
        if !plain || matches!(key, Some("tree" | "parent" | "author" | "committer")) {
            return Err(invalid());
        }
    }
    let subject = message
        .trim_start_matches(blank)
        .split('\n')
        .next()
        .unwrap_or("")
        .trim_end_matches(blank)
        .to_owned();
    Ok(Commit {
        parents,
        author: author.to_owned(),
        date: iso_date(seconds),
        subject,
        message,
    })
}

/// `new Date(seconds * 1000).toISOString()` (UTC, milliseconds, expanded years outside
/// 0000–9999).
pub fn iso_date(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let year = if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:06}", -year)
    } else {
        format!("+{year:06}")
    };
    format!(
        "{year}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// One side of a changed path: its object and mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Side {
    pub oid: String,
    pub mode: String,
}

/// A path a commit changed against its first parent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub id: u64,
    pub name: String,
    /// `A`, `D`, `M` or `T`.
    pub status: char,
    pub before: Side,
    pub after: Side,
}

const MODES: [&str; 5] = ["000000", "100644", "100755", "120000", "160000"];

/// The records of `diff-tree -r --raw -z --no-abbrev --no-renames`, at most
/// [`HISTORY_FILES`], each name once, every object name of the format.
pub fn changed_files(
    bytes: &[u8],
    format: ObjectFormat,
    issue: &mut impl FnMut() -> u64,
) -> Result<Vec<Changed>, GitFailure> {
    // `:<mode> <mode> <name> <name> <status>` and room to spare.
    let header_cap = 2 * format.hex_len() + 30;
    let invalid = || GitFailure::unsupported();
    let mut changes: Vec<Changed> = Vec::new();
    let mut offset = 0;
    while offset < bytes.len() {
        if changes.len() >= HISTORY_FILES {
            return Err(GitFailure::limit());
        }
        let zero = bytes[offset..]
            .iter()
            .position(|&b| b == 0)
            .map(|p| p + offset);
        let end = zero.and_then(|z| {
            bytes[z + 1..]
                .iter()
                .position(|&b| b == 0)
                .map(|p| p + z + 1)
        });
        let (Some(zero), Some(end)) = (zero, end) else {
            return Err(invalid());
        };
        if zero - offset > header_cap || end - zero > 8193 {
            return Err(invalid());
        }
        let header = literal(&bytes[offset..zero])?;
        let name = literal(&bytes[zero + 1..end])?;
        let fields: Vec<&str> = header
            .strip_prefix(':')
            .ok_or_else(invalid)?
            .split(' ')
            .collect();
        let [from, to, left, right, status] = fields[..] else {
            return Err(invalid());
        };
        let status = match status {
            "A" | "D" | "M" | "T" => status.chars().next().unwrap_or('M'),
            _ => return Err(invalid()),
        };
        if !MODES.contains(&from)
            || !MODES.contains(&to)
            || !format.hex_name(left)
            || !format.hex_name(right)
            || !relative_name(&name)
            || changes.iter().any(|c| c.name == name)
            || (from == "000000") != (status == 'A')
            || (to == "000000") != (status == 'D')
            || (from != "000000") != format.oid(left)
            || (to != "000000") != format.oid(right)
        {
            return Err(invalid());
        }
        changes.push(Changed {
            id: issue(),
            name,
            status,
            before: Side {
                oid: left.to_owned(),
                mode: from.to_owned(),
            },
            after: Side {
                oid: right.to_owned(),
                mode: to.to_owned(),
            },
        });
        offset = end + 1;
    }
    Ok(changes)
}

/// A history entry (`GitHistorySummary`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub id: u64,
    pub hash: String,
    pub author: String,
    pub date: String,
    pub subject: String,
}

/// A page of history as the views keep it (`GitHistoryPage`, pages appended).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub snapshot: u64,
    pub commits: Vec<Summary>,
    pub cursor: Option<u64>,
    pub detached: bool,
    pub unborn: bool,
    pub limited: bool,
}

/// A changed file of an expanded commit (`GitHistoryFile`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub id: u64,
    pub name: String,
    pub status: char,
}

/// An expanded commit (`GitHistoryCommit`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    pub id: u64,
    pub hash: String,
    pub author: String,
    pub date: String,
    pub subject: String,
    pub message: String,
    /// 12-digit parent names.
    pub parents: Vec<String>,
    pub files: Vec<File>,
}

impl Detail {
    /// The comparison note under the message.
    pub fn basis(&self) -> Msg {
        match self.parents.len() {
            0 => Msg::GitBasisInitial,
            1 => Msg::GitBasisFirstParent,
            _ => Msg::GitBasisMerge,
        }
    }
    /// The parent or parents and their names, or `None` for the initial commit.
    pub fn parents_line(&self) -> Option<Text> {
        (!self.parents.is_empty()).then(|| {
            let msg = plural(self.parents.len(), Msg::GitParentsOne, Msg::GitParentsOther);
            Text::new(msg).arg(self.parents.join(" · "))
        })
    }
}

/// `JSON.stringify(string).length` in UTF-8 bytes: quotes plus escapes.
pub fn json_len(value: &str) -> usize {
    2 + value
        .chars()
        .map(|c| match c {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            c if (c as u32) < 0x20 => 6,
            c => c.len_utf8(),
        })
        .sum::<usize>()
}

impl Summary {
    /// The serialized size the budgets count (its JSON serialization, with a UUID id).
    pub fn bytes(&self) -> usize {
        // {"id":"<36>","hash":…,"author":…,"date":…,"subject":…}
        2 + 5
            + 38
            + 8
            + json_len(&self.hash)
            + 10
            + json_len(&self.author)
            + 8
            + json_len(&self.date)
            + 11
            + json_len(&self.subject)
            + 4
    }
}

impl Page {
    pub fn bytes(&self) -> usize {
        96 + self.commits.iter().map(|c| c.bytes() + 1).sum::<usize>()
    }
}

impl Detail {
    pub fn bytes(&self) -> usize {
        64 + json_len(&self.hash)
            + json_len(&self.author)
            + json_len(&self.date)
            + json_len(&self.subject)
            + json_len(&self.message)
            + self.parents.iter().map(|p| json_len(p) + 1).sum::<usize>()
            + self
                .files
                .iter()
                .map(|f| 40 + 26 + json_len(&f.name))
                .sum::<usize>()
    }
}

/// The host's retained history (`GitHistoryStore` state): one snapshot pinned to a witness of
/// the references and the commit `HEAD` resolved to, its commit tokens, the next page's start
/// and the expanded commit's files.
#[derive(Clone, Debug, Default)]
pub struct HistoryState {
    pub snapshot: u64,
    pub witness: String,
    /// The commit `HEAD` resolved to when the snapshot was taken (`None` on an unborn branch).
    pub head: Option<String>,
    pub cursor: Option<u64>,
    pub next: Option<String>,
    /// Token → full object name.
    pub commits: BTreeMap<u64, String>,
    pub bytes: usize,
    /// The expanded commit's token and its changed files.
    pub detail: Option<(u64, Vec<Changed>)>,
}

impl HistoryState {
    /// The bytes an expanded commit's files retain, each side's object name of the format.
    pub fn held_bytes(files: &[Changed], format: ObjectFormat) -> usize {
        16 + files
            .iter()
            .map(|f| 40 + 26 + json_len(&f.name) + 2 * (format.hex_len() + 12 + 24))
            .sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA1: ObjectFormat = ObjectFormat::Sha1;
    const SHA256: ObjectFormat = ObjectFormat::Sha256;
    const TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    const P1: &str = "2caf44f16edb000000000000000000000000000a";

    fn commit(extra: &str, message: &str) -> Vec<u8> {
        format!(
            "tree {TREE}\nparent {P1}\nauthor GeppIO Teste <teste@example.invalid> 1767639600 -0300\ncommitter GeppIO Teste <teste@example.invalid> 1767639600 -0300\n{extra}\n{message}"
        )
        .into_bytes()
    }

    #[test]
    fn commits_parse_dates_subjects_and_inert_headers() {
        let c = parse_commit(&commit("", "Cria o projeto\n"), SHA1).unwrap();
        assert_eq!(c.parents, [P1]);
        assert_eq!(c.author, "GeppIO Teste");
        assert_eq!(c.date, "2026-01-05T19:00:00.000Z");
        assert_eq!(c.subject, "Cria o projeto");
        let signed = commit(
            "gpgsig -----BEGIN PGP SIGNATURE-----\n \n -----END PGP SIGNATURE-----\n",
            "\n  Documenta o guia de uso  \n\nExplica.\n",
        );
        let c = parse_commit(&signed, SHA1).unwrap();
        assert_eq!(c.subject, "Documenta o guia de uso");
        assert_eq!(c.message, "\n  Documenta o guia de uso  \n\nExplica.\n");
        for bad in [
            commit("parent x\n", "m"),
            commit("author A <a> 1 +0000\n", "m"),
            commit("9key value\n", "m"),
            b"tree x\n\nm".to_vec(),
            format!("tree {TREE}\nauthor A <a> 1 +2400\ncommitter A <a> 1 +0000\n\nm").into_bytes(),
            format!("tree {TREE}\nauthor A<a> 1 +0000\ncommitter A <a> 1 +0000\n\nm").into_bytes(),
            format!("tree {TREE}\nauthor A <a> 1234567890123 +0000\ncommitter A <a> 1 +0000\n\nm")
                .into_bytes(),
            format!("tree {TREE}\nauthor A <a> 1 +0000\ncommitter A <a> 1 +0000\n\n\x01")
                .into_bytes(),
        ] {
            assert_eq!(
                parse_commit(&bad, SHA1),
                Err(GitFailure::unsupported()),
                "{}",
                String::from_utf8_lossy(&bad)
            );
        }
        let root = format!("tree {TREE}\nauthor  Nome  <> -1 +0000\ncommitter A <a> 1 +0000\n\n");
        let c = parse_commit(root.as_bytes(), SHA1).unwrap();
        assert_eq!(
            (c.author.as_str(), c.date.as_str(), c.subject.as_str()),
            (" Nome ", "1969-12-31T23:59:59.000Z", "")
        );
    }

    #[test]
    fn iso_dates_match_ecmascript() {
        assert_eq!(iso_date(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_date(1_767_800_100), "2026-01-07T15:35:00.000Z");
        assert_eq!(iso_date(951_782_400), "2000-02-29T00:00:00.000Z");
        assert_eq!(iso_date(-62_198_755_200), "-000001-01-01T00:00:00.000Z");
        assert_eq!(iso_date(999_999_999_999), "+033658-09-27T01:46:39.000Z");
        assert_eq!(iso_date(253_402_300_799), "9999-12-31T23:59:59.000Z");
    }

    #[test]
    fn batch_frames_are_checked_against_sizes_and_hashes() {
        let blob = b"export const x = 1\n";
        let name = SHA1.object_name("blob", blob);
        let oids = vec![name.clone()];
        let check = format!("{name} blob {}\n", blob.len());
        let headers = batch_headers(check.as_bytes(), &oids, ObjectKind::Blob).unwrap();
        let chunks = batch_chunks(&headers).unwrap();
        assert_eq!(chunks, [(0..1, check.len() + blob.len() + 1)]);
        let mut frames = check.clone().into_bytes();
        frames.extend_from_slice(blob);
        frames.push(b'\n');
        assert_eq!(
            batch_frames(&frames, &headers, &oids, ObjectKind::Blob, SHA1).unwrap(),
            [&blob[..]]
        );
        let refused = GitFailure::unsupported();
        let mut tampered = frames.clone();
        tampered[check.len()] = b'E';
        assert_eq!(
            batch_frames(&tampered, &headers, &oids, ObjectKind::Blob, SHA1),
            Err(refused)
        );
        assert_eq!(
            batch_frames(
                &frames[..frames.len() - 1],
                &headers,
                &oids,
                ObjectKind::Blob,
                SHA1
            ),
            Err(refused)
        );
        // Wrong kind, wrong order, leading zeros and oversized blobs refuse.
        assert_eq!(
            batch_headers(check.as_bytes(), &oids, ObjectKind::Commit),
            Err(refused)
        );
        let zero = format!("{name} blob 019\n");
        assert_eq!(
            batch_headers(zero.as_bytes(), &oids, ObjectKind::Blob),
            Err(refused)
        );
        let big = format!("{name} blob {}\n", TEXT + 1);
        assert_eq!(
            batch_headers(big.as_bytes(), &oids, ObjectKind::Blob),
            Err(GitFailure::with(
                GitError::Limit,
                GitReason::HistoryBlobSize
            ))
        );
        assert_eq!(check_batch(&["0".repeat(40)], SHA1), Err(refused));
    }

    #[test]
    fn raw_tree_records() {
        let a = "1".repeat(40);
        let z = "0".repeat(40);
        let raw = format!(
            ":000000 100644 {z} {a} A\0src/novo.ts\0:100644 100644 {a} {} M\0LEIA-ME.md\0",
            "2".repeat(40)
        );
        let mut next = 10;
        let files = changed_files(raw.as_bytes(), SHA1, &mut || {
            next += 1;
            next
        })
        .unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(
            (files[0].id, files[0].status, files[0].before.mode.as_str()),
            (11, 'A', "000000")
        );
        assert_eq!(files[1].name, "LEIA-ME.md");
        let mut n = || 0;
        for bad in [
            format!(":100644 100644 {z} {a} A\0x\0"),
            format!(":000000 100644 {z} {a} R\0x\0"),
            format!(":000000 100644 {z} {a} A\0.git/x\0"),
            format!(":000000 100644 {z} {a} A\0x"),
            format!(":000000 100644 {z} {a} A\0x\0:000000 100644 {z} {a} A\0x\0"),
        ] {
            assert_eq!(
                changed_files(bad.as_bytes(), SHA1, &mut n),
                Err(GitFailure::unsupported()),
                "{bad}"
            );
        }
    }

    /// Names, `cat-file` batches, commits, raw records and the retained bytes follow the
    /// format, and a name of the other format refuses; Git's empty blob and empty tree are the
    /// known answers of the two digests.
    #[test]
    fn object_names_batches_and_records_in_both_formats() {
        assert_eq!(
            SHA256.object_name("blob", b""),
            "473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813"
        );
        assert_eq!(
            SHA256.object_name("tree", b""),
            "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"
        );
        assert_eq!(SHA1.object_name("blob", b""), SHA1.empty_blob());
        assert_eq!(SHA1.object_name("tree", b""), TREE);
        let refused = GitFailure::unsupported();
        for (format, other) in [(SHA1, SHA256), (SHA256, SHA1)] {
            // A batch of one blob, hashed with the format's digest.
            let blob = b"export const x = 1\n";
            let name = format.object_name("blob", blob);
            let oids = vec![name.clone()];
            check_batch(&oids, format).unwrap();
            assert_eq!(
                check_batch(&[other.object_name("blob", blob)], format),
                Err(refused)
            );
            let check = format!("{name} blob {}\n", blob.len());
            let headers = batch_headers(check.as_bytes(), &oids, ObjectKind::Blob).unwrap();
            let mut frames = check.into_bytes();
            frames.extend_from_slice(blob);
            frames.push(b'\n');
            assert_eq!(
                batch_frames(&frames, &headers, &oids, ObjectKind::Blob, format).unwrap(),
                [&blob[..]]
            );
            assert_eq!(
                batch_frames(&frames, &headers, &oids, ObjectKind::Blob, other),
                Err(refused)
            );
            // A commit's tree and parent.
            let (tree, parent) = (format.empty_tree(), "2".repeat(format.hex_len()));
            let signed = format!(
                "tree {tree}\nparent {parent}\nauthor A <a> 1 +0000\ncommitter A <a> 1 +0000\ngpgsig-sha256 x\n y\n\nm\n"
            );
            assert_eq!(
                parse_commit(signed.as_bytes(), format).unwrap().parents,
                std::slice::from_ref(&parent)
            );
            assert_eq!(parse_commit(signed.as_bytes(), other), Err(refused));
            let foreign = format!(
                "tree {tree}\nparent {}\nauthor A <a> 1 +0000\ncommitter A <a> 1 +0000\n\nm\n",
                "2".repeat(other.hex_len())
            );
            assert_eq!(parse_commit(foreign.as_bytes(), format), Err(refused));
            // Raw records: a SHA-256 header (146 bytes) is within its format's cap.
            let (zero, a, b) = (
                "0".repeat(format.hex_len()),
                "1".repeat(format.hex_len()),
                "2".repeat(format.hex_len()),
            );
            let raw =
                format!(":000000 100644 {zero} {a} A\0new.ts\0:100755 100755 {a} {b} M\0old.ts\0");
            let files = changed_files(raw.as_bytes(), format, &mut || 1).unwrap();
            assert_eq!(files[1].after.oid, b);
            assert_eq!(
                changed_files(raw.as_bytes(), other, &mut || 1),
                Err(refused)
            );
            // The retained bytes grow by the longer names: 2 × 2 × 24 more for SHA-256.
            let held = if format == SHA1 { 468 } else { 564 };
            assert_eq!(HistoryState::held_bytes(&files, format), held);
        }
        assert!(SHA256.oid(&"a".repeat(64)) && !SHA256.oid(&"a".repeat(40)));
    }

    #[test]
    fn object_names_and_lines() {
        assert!(SHA1.oid(&"a".repeat(40)));
        assert!(!SHA1.oid(&"0".repeat(40)) && !SHA1.oid(&"A".repeat(40)) && !SHA1.oid("abc"));
        assert_eq!(lines(b"a\nb\n").unwrap(), ["a", "b"]);
        assert_eq!(lines(b"a\nb"), Err(GitFailure::unsupported()));
        assert_eq!(json_len("a\"b"), 6);
    }
}
