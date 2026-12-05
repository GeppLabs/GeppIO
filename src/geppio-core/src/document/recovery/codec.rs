//! The `draft-recovery` file (see [`encode_generation`] and [`decode_generation`]): a
//! 4-byte big-endian header length, a JSON header (`kind` `geppio-draft-recovery`, `version`
//! 1: `{"kind","version","enabled","records":[{"key","revision","name","bom","length","hash"}…]}`,
//! `docs/architecture/data.md`) and then each record's raw UTF-8 text in order. The header
//! describes slices of raw UTF-8 by length and SHA-256, so JSON escaping cannot amplify the
//! source quota. A header of another kind or version makes the file unreadable: it is kept
//! and reported like any invalid file.
use serde::{Deserialize, Serialize};

use crate::digest::sha256_hex;
use crate::explorer::names::valid_basename;
use crate::stored::{self, Format};

use super::RecoveryChoice;
use crate::document::{DOCUMENT_LIMIT, SESSION_BYTES, SESSION_COUNT};

/// The primary slot's file name in the profile.
pub const RECOVERY_FILE: &str = geppio_fs::ProfileFile::DraftRecovery.name();
/// Largest JSON header.
pub const HEADER_LIMIT: usize = geppio_fs::limits::DRAFT_RECOVERY_HEADER;
/// The header's format.
pub const FORMAT: Format = Format {
    kind: "geppio-draft-recovery",
    version: 1,
    max_bytes: HEADER_LIMIT,
};

/// Version 1 of the header.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HeaderV1 {
    kind: String,
    version: u32,
    enabled: bool,
    records: Vec<RecordV1>,
}

/// One copy in the header: its key, the revision of its content, its name, its mark, and the
/// length in bytes and SHA-256 (lowercase hex) of its text.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordV1 {
    key: String,
    revision: String,
    name: String,
    bom: bool,
    length: u64,
    hash: String,
}
/// Largest file: every draft byte of a session, the header and its length.
pub const FILE_LIMIT: usize = geppio_fs::limits::DRAFT_RECOVERY;
const _: () = assert!(FILE_LIMIT == SESSION_BYTES + HEADER_LIMIT + 4);
/// Bytes a byte-order mark costs a record.
const BOM_COST: usize = 3;

/// A lowercase UUID version 4 with the RFC 4122 variant.
pub fn document_token(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(at, &b)| match at {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        })
}

/// One stored copy (`StoredDraft`): a random key that survives the copy's updates, a random
/// version per content, the name, the mark and the exact text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredDraft {
    pub key: String,
    pub version: String,
    pub name: String,
    pub bom: bool,
    pub text: String,
}

impl StoredDraft {
    pub fn choice(&self) -> RecoveryChoice {
        RecoveryChoice {
            key: self.key.clone(),
            name: self.name.clone(),
            bom: self.bom,
        }
    }
    /// Bytes the copy counts against the quotas: its UTF-8 text plus the mark.
    pub fn cost(&self) -> usize {
        self.text
            .len()
            .saturating_add(if self.bom { BOM_COST } else { 0 })
    }
}

/// The whole file (`DraftGeneration`). A disabled generation holds no records. The default
/// is what a missing file loads as: enabled and empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftGeneration {
    pub enabled: bool,
    pub records: Vec<StoredDraft>,
}

impl Default for DraftGeneration {
    fn default() -> Self {
        Self {
            enabled: true,
            records: Vec::new(),
        }
    }
}

/// The file is not a valid generation ("Invalid or changed draft generation").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Invalid;

/// Why a generation cannot be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerationError {
    /// More than eight copies, a copy over 1 MiB with its mark or 8 MiB in all
    /// (`RecoveryQuota`).
    Quota,
    /// Duplicate keys, records in a disabled generation, an invalid key, version or name,
    /// or a header over [`HEADER_LIMIT`].
    Invalid,
}

/// The exact bytes of `generation`. The checks run in a fixed
/// order, so a generation that is both over quota and invalid fails the same way.
pub fn encode_generation(generation: &DraftGeneration) -> Result<Vec<u8>, GenerationError> {
    if generation.records.len() > SESSION_COUNT {
        return Err(GenerationError::Quota);
    }
    let duplicate = generation
        .records
        .iter()
        .enumerate()
        .any(|(at, record)| generation.records[..at].iter().any(|r| r.key == record.key));
    if !generation.enabled && !generation.records.is_empty() || duplicate {
        return Err(GenerationError::Invalid);
    }
    let mut records = Vec::with_capacity(generation.records.len());
    let mut total = 0usize;
    for record in &generation.records {
        // Well-formed text always holds for a Rust string.
        if !document_token(&record.key)
            || !document_token(&record.version)
            || !valid_basename(&record.name)
        {
            return Err(GenerationError::Invalid);
        }
        let cost = record.cost();
        total = total.checked_add(cost).ok_or(GenerationError::Quota)?;
        if cost > DOCUMENT_LIMIT || total > SESSION_BYTES {
            return Err(GenerationError::Quota);
        }
        records.push(RecordV1 {
            key: record.key.clone(),
            revision: record.version.clone(),
            name: record.name.clone(),
            bom: record.bom,
            length: record.text.len() as u64,
            hash: sha256_hex(record.text.as_bytes()),
        });
    }
    let header = stored::write(&HeaderV1 {
        kind: FORMAT.kind.to_owned(),
        version: FORMAT.version,
        enabled: generation.enabled,
        records,
    })
    .map_err(|_| GenerationError::Invalid)?;
    if header.len() > HEADER_LIMIT {
        return Err(GenerationError::Invalid);
    }
    let mut bytes = Vec::with_capacity(4 + header.len() + total);
    let length = u32::try_from(header.len()).map_err(|_| GenerationError::Invalid)?;
    bytes.extend_from_slice(&length.to_be_bytes());
    bytes.extend_from_slice(header.as_bytes());
    for record in &generation.records {
        bytes.extend_from_slice(record.text.as_bytes());
    }
    Ok(bytes)
}

/// Strict UTF-8 (a byte-order mark in a text is kept), exactly the header fields of version
/// 1, every slice's length and hash, the limits, and no trailing bytes.
pub fn decode_generation(bytes: &[u8]) -> Result<DraftGeneration, Invalid> {
    let prefix: [u8; 4] = bytes
        .get(..4)
        .ok_or(Invalid)?
        .try_into()
        .map_err(|_| Invalid)?;
    let size = usize::try_from(u32::from_be_bytes(prefix)).map_err(|_| Invalid)?;
    let end = size.checked_add(4).ok_or(Invalid)?;
    if size > HEADER_LIMIT || end > bytes.len() || bytes.len() > FILE_LIMIT {
        return Err(Invalid);
    }
    let header = std::str::from_utf8(&bytes[4..end]).map_err(|_| Invalid)?;
    let header: HeaderV1 = stored::read(header, &FORMAT).map_err(|_| Invalid)?;
    let enabled = header.enabled;
    let items = header.records;
    if items.len() > SESSION_COUNT {
        return Err(Invalid);
    }
    let mut offset = end;
    let mut total = 0usize;
    let mut records: Vec<StoredDraft> = Vec::with_capacity(items.len());
    for item in items {
        let RecordV1 {
            key,
            revision: version,
            name,
            bom,
            length,
            hash,
        } = item;
        let length = usize::try_from(length).map_err(|_| Invalid)?;
        let cost = length
            .checked_add(if bom { BOM_COST } else { 0 })
            .ok_or(Invalid)?;
        let stop = offset.checked_add(length).ok_or(Invalid)?;
        if !document_token(&key)
            || !document_token(&version)
            || !valid_basename(&name)
            || cost > DOCUMENT_LIMIT
            || stop > bytes.len()
        {
            return Err(Invalid);
        }
        let source = &bytes[offset..stop];
        offset = stop;
        total = total.checked_add(cost).ok_or(Invalid)?;
        if hash != sha256_hex(source) {
            return Err(Invalid);
        }
        let text = std::str::from_utf8(source).map_err(|_| Invalid)?;
        records.push(StoredDraft {
            key,
            version,
            name,
            bom,
            text: text.to_owned(),
        });
    }
    let duplicate = records
        .iter()
        .enumerate()
        .any(|(at, record)| records[..at].iter().any(|r| r.key == record.key));
    if total > SESSION_BYTES
        || offset != bytes.len()
        || !enabled && !records.is_empty()
        || duplicate
    {
        return Err(Invalid);
    }
    Ok(DraftGeneration { enabled, records })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(n: u64) -> String {
        format!("00000000-0000-4000-8000-{n:012}")
    }
    fn record(n: u64, name: &str, text: &str) -> StoredDraft {
        StoredDraft {
            key: token(n),
            version: token(100 + n),
            name: name.to_owned(),
            bom: false,
            text: text.to_owned(),
        }
    }

    #[test]
    fn tokens_are_lowercase_v4_uuids() {
        assert!(document_token("0f1e2d3c-4b5a-4978-8796-a5b4c3d2e1f0"));
        assert!(document_token(&token(7)));
        assert!(!document_token("0F1E2D3C-4B5A-4978-8796-A5B4C3D2E1F0"));
        assert!(!document_token("0f1e2d3c-4b5a-3978-8796-a5b4c3d2e1f0"));
        assert!(!document_token("0f1e2d3c-4b5a-4978-c796-a5b4c3d2e1f0"));
        assert!(!document_token("0f1e2d3c-4b5a-4978-8796-a5b4c3d2e1f"));
    }

    #[test]
    fn huge_lengths_fail_without_wrapping() {
        // The largest safe integer as a record length: refused, never wrapped into range.
        let header = format!(
            r#"{{"kind":"geppio-draft-recovery","version":1,"enabled":true,"records":[{{"key":"{}","revision":"{}","name":"a.txt","bom":true,"length":9007199254740991,"hash":"x"}}]}}"#,
            token(1),
            token(2)
        );
        let mut bytes = (header.len() as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(header.as_bytes());
        assert_eq!(decode_generation(&bytes), Err(Invalid));
        // A header length past the buffer (and past `u32` arithmetic) is refused too.
        assert_eq!(
            decode_generation(&[0xff, 0xff, 0xff, 0xff, b'{']),
            Err(Invalid)
        );
    }

    /// A file with `header` and no texts.
    fn with_header(header: &str) -> Vec<u8> {
        let mut bytes = (header.len() as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(header.as_bytes());
        bytes
    }

    #[test]
    fn the_header_is_version_1_of_its_kind_exactly() {
        let empty = r#"{"kind":"geppio-draft-recovery","version":1,"enabled":true,"records":[]}"#;
        assert_eq!(
            decode_generation(&with_header(empty)),
            Ok(DraftGeneration::default())
        );
        assert_eq!(
            encode_generation(&DraftGeneration::default()).unwrap(),
            with_header(empty)
        );
        for header in [
            // Another version, another kind, no envelope.
            r#"{"kind":"geppio-draft-recovery","version":2,"enabled":true,"records":[]}"#,
            r#"{"kind":"geppio-workbench","version":1,"enabled":true,"records":[]}"#,
            r#"{"schemaVersion":1,"enabled":true,"records":[]}"#,
            // An unknown field, a missing one, a repeated key, a mistyped length.
            r#"{"kind":"geppio-draft-recovery","version":1,"enabled":true,"records":[],"x":0}"#,
            r#"{"kind":"geppio-draft-recovery","version":1,"records":[]}"#,
            r#"{"kind":"geppio-draft-recovery","version":1,"enabled":true,"enabled":true,"records":[]}"#,
            r#"{"kind":"geppio-draft-recovery","version":1,"enabled":true,"records":[{"key":"k","revision":"r","name":"a","bom":false,"length":-1,"hash":"x"}]}"#,
            "{",
            r#"{"kind":"geppio-draft-recovery","version":1,"enabled":true,"records":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}"#,
        ] {
            assert_eq!(
                decode_generation(&with_header(header)),
                Err(Invalid),
                "{header}"
            );
        }
    }

    #[test]
    fn generations_round_trip_byte_for_byte() {
        let generation = DraftGeneration {
            enabled: true,
            records: vec![record(1, "a.txt", "olá\r\n"), record(2, "Sem título 1", "")],
        };
        let bytes = encode_generation(&generation).unwrap();
        let size = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
        let header = std::str::from_utf8(&bytes[4..4 + size]).unwrap();
        assert!(header.starts_with(r#"{"kind":"geppio-draft-recovery","version":1,"enabled":true,"records":[{"key":"00000000-0000-4000-8000-000000000001","revision":"00000000-0000-4000-8000-000000000101","name":"a.txt","bom":false,"length":6,"hash":""#));
        assert_eq!(&bytes[4 + size..], "olá\r\n".as_bytes());
        assert_eq!(decode_generation(&bytes), Ok(generation.clone()));
        let mut extra = bytes.clone();
        extra.push(b'x');
        assert_eq!(decode_generation(&extra), Err(Invalid));
        assert_eq!(decode_generation(&bytes[..3]), Err(Invalid));
        let disabled = DraftGeneration {
            enabled: false,
            records: vec![record(1, "a", "")],
        };
        assert_eq!(encode_generation(&disabled), Err(GenerationError::Invalid));
        let mut over = generation.clone();
        over.records[0].text = "x".repeat(DOCUMENT_LIMIT - 2);
        over.records[0].bom = true;
        assert_eq!(encode_generation(&over), Err(GenerationError::Quota));
        let nine = DraftGeneration {
            enabled: true,
            records: (0..9).map(|n| record(n, "a", "")).collect(),
        };
        assert_eq!(encode_generation(&nine), Err(GenerationError::Quota));
        let mut device = generation;
        device.records[1].name = "con.txt".into();
        assert_eq!(encode_generation(&device), Err(GenerationError::Invalid));
    }
}
