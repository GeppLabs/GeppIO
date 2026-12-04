//! The `draft-recovery.v1` file (see [`encode_generation`] and
//! [`decode_generation`]): a 4-byte big-endian header length, a JSON header
//! (`{"schemaVersion":1,"enabled":…,"records":[{"key","version","name","bom","length","hash"}…]}`,
//! byte for byte as `JSON.stringify` writes it) and then each record's raw UTF-8 text in
//! order. The header describes slices of raw UTF-8 by length and SHA-256, so JSON escaping
//! cannot amplify the source quota.
use crate::digest::sha256_hex;
use crate::explorer::names::valid_basename;
use crate::json::{self, Json, ObjectWriter};

use super::RecoveryChoice;
use crate::document::{DOCUMENT_LIMIT, SESSION_BYTES, SESSION_COUNT};

/// The primary slot's file name in the profile.
pub const RECOVERY_FILE: &str = "draft-recovery.v1";
/// Largest JSON header.
pub const HEADER_LIMIT: usize = 16 * 1024;
/// Largest file: every draft byte of a session, the header and its length.
pub const FILE_LIMIT: usize = SESSION_BYTES + HEADER_LIMIT + 4;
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
    let mut header = String::new();
    let mut object = ObjectWriter::new(&mut header);
    object
        .number("schemaVersion", 1.0)
        .bool("enabled", generation.enabled);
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
        records.push(record);
    }
    object.raw("records", |out| {
        json::write_array(out, &records, |out, record| {
            ObjectWriter::new(out)
                .string("key", &record.key)
                .string("version", &record.version)
                .string("name", &record.name)
                .bool("bom", record.bom)
                .number("length", record.text.len() as f64)
                .string("hash", &sha256_hex(record.text.as_bytes()))
                .end();
        })
    });
    object.end();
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

/// No property outside `allowed` (missing ones fail their own checks).
fn exact_keys(object: &json::JsonObject, allowed: &[&str]) -> bool {
    object.keys().all(|key| allowed.contains(&key))
}

/// `Number.isSafeInteger(n) && n >= 0`.
fn safe_length(value: &Json) -> Option<usize> {
    let n = value.as_f64()?;
    // A safe integer is exact as `u64`; a 32-bit `usize` may still not hold it.
    (n.is_finite() && n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 && n >= 0.0)
        .then_some(n as u64)
        .and_then(|n| usize::try_from(n).ok())
}

/// Strict UTF-8 (a byte-order mark is kept, as `ignoreBOM: true` does),
/// exactly the header fields, every slice's length and hash, the limits, and no
/// trailing bytes.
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
    let header = json::parse(header).map_err(|_| Invalid)?;
    let header = header.as_object().ok_or(Invalid)?;
    if !exact_keys(header, &["schemaVersion", "enabled", "records"])
        || header.get("schemaVersion").and_then(Json::as_f64) != Some(1.0)
    {
        return Err(Invalid);
    }
    let enabled = header
        .get("enabled")
        .and_then(Json::as_bool)
        .ok_or(Invalid)?;
    let items = header
        .get("records")
        .and_then(Json::as_array)
        .ok_or(Invalid)?;
    if items.len() > SESSION_COUNT {
        return Err(Invalid);
    }
    let mut offset = end;
    let mut total = 0usize;
    let mut records: Vec<StoredDraft> = Vec::with_capacity(items.len());
    for item in items {
        let object = item.as_object().ok_or(Invalid)?;
        let field = |key| object.get(key).and_then(Json::as_str);
        let (key, version, name) = (field("key"), field("version"), field("name"));
        let bom = object.get("bom").and_then(Json::as_bool);
        let length = object.get("length").and_then(safe_length);
        let (Some(key), Some(version), Some(name), Some(bom), Some(length)) =
            (key, version, name, bom, length)
        else {
            return Err(Invalid);
        };
        let cost = length
            .checked_add(if bom { BOM_COST } else { 0 })
            .ok_or(Invalid)?;
        let stop = offset.checked_add(length).ok_or(Invalid)?;
        if !exact_keys(object, &["key", "version", "name", "bom", "length", "hash"])
            || !document_token(key)
            || !document_token(version)
            || !valid_basename(name)
            || cost > DOCUMENT_LIMIT
            || stop > bytes.len()
        {
            return Err(Invalid);
        }
        let source = &bytes[offset..stop];
        offset = stop;
        total = total.checked_add(cost).ok_or(Invalid)?;
        if object.get("hash").and_then(Json::as_str) != Some(sha256_hex(source).as_str()) {
            return Err(Invalid);
        }
        let text = std::str::from_utf8(source).map_err(|_| Invalid)?;
        records.push(StoredDraft {
            key: key.to_owned(),
            version: version.to_owned(),
            name: name.to_owned(),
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
            r#"{{"schemaVersion":1,"enabled":true,"records":[{{"key":"{}","version":"{}","name":"a.txt","bom":true,"length":9007199254740991,"hash":"x"}}]}}"#,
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
        assert_eq!(safe_length(&Json::from(-1.0)), None);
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
        assert!(header.starts_with(r#"{"schemaVersion":1,"enabled":true,"records":[{"key":"00000000-0000-4000-8000-000000000001","version":"00000000-0000-4000-8000-000000000101","name":"a.txt","bom":false,"length":6,"hash":""#));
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
