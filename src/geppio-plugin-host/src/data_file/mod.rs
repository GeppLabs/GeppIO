//! A plugin's own data on disk: one file per installation in the data folder's `plugin-data`
//! folder, format `geppio-plugin-data`, version 1 (`docs/architecture/data.md`), kept by
//! [`DataFiles`], the [`DataStore`](crate::DataStore) the application gives the broker.
//!
//! **The file's name** is derived from the installation's identity only
//! ([`geppio_fs::profile::plugin_data_name`]): the SHA-256 of its publisher, plugin id and
//! installation id, joined by NUL bytes (none of them can hold one), in lowercase hexadecimal.
//! No text a plugin chose reaches it, it is a valid name on every system, and two identities
//! never share one. The file also names its owner, and is read only for that installation.
//!
//! **Reading** is strict: the rules of `geppio-format` (size, syntax, unique keys, depth,
//! kind and version, then exactly the fields of the version), then the owner, each key by the
//! storage key's grammar, each value within the plugin contract's depth and size, and the
//! whole within the storage budget (1,024 keys, 1 MiB of keys and values as the host writes
//! them). Any refusal makes the file unreadable as a whole: it is kept as it is, never written
//! over, the plugin's storage answers `failed` with the host's storage code for the host's
//! run, and the problem reaches the host ([`DataFault`](crate::DataFault)).
//!
//! **Writing** produces the file compact, its fields in a fixed order and the keys in the
//! bytes' order, so what was read is written back as the same bytes; nothing is written that
//! this reader would refuse.

mod store;

use std::collections::BTreeMap;

use geppio_format::{Format, FormatError, Plain};
use geppio_fs::{FileName, FsError};
use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::{Json, StorageKey, limits};
use serde::{Deserialize, Serialize};

pub use store::{DataFiles, DataProblems, HANDOVER_MS, LARGE_BYTES, LARGE_HANDOVER_MS};

use crate::identity::Installation;
use crate::service::DataFault;

/// The format: its kind, version and size limit (`geppio_fs::limits::PLUGIN_DATA`).
pub const FORMAT: Format = Format {
    kind: "geppio-plugin-data",
    version: 1,
    max_bytes: geppio_fs::limits::PLUGIN_DATA,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRecord {
    kind: String,
    version: u32,
    owner: OwnerRecord,
    values: BTreeMap<String, Plain>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct OwnerRecord {
    publisher: String,
    id: String,
    installation: String,
}

fn owner_record(owner: &Installation) -> OwnerRecord {
    OwnerRecord {
        publisher: owner.plugin().publisher.to_string(),
        id: owner.plugin().id.as_str().to_owned(),
        installation: owner.id().to_string(),
    }
}

/// The name of `owner`'s file in the `plugin-data` folder.
pub fn file_name(owner: &Installation) -> Result<FileName, FsError> {
    geppio_fs::profile::plugin_data_name(&identity(owner))
}

/// The bytes a file's name is derived from: the installation's publisher, plugin id and
/// installation id, joined by NUL bytes, after the format's kind.
fn identity(owner: &Installation) -> Vec<u8> {
    let record = owner_record(owner);
    let mut bytes = Vec::new();
    for part in [
        FORMAT.kind,
        &record.publisher,
        &record.id,
        &record.installation,
    ] {
        bytes.extend_from_slice(part.as_bytes());
        bytes.push(0);
    }
    bytes
}

/// One installation's values, and what they take of the storage budget.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Values {
    pub(crate) values: BTreeMap<String, Json>,
    /// The bytes of the keys and of the values as the host writes them.
    pub(crate) bytes: usize,
}

/// What an entry takes of the quota: its key's bytes and its value as the host writes it.
pub(crate) fn size(key: &str, value: &Json) -> usize {
    key.len().saturating_add(value.encoded_len())
}

/// The file's text for `owner`'s `values`.
fn encode(owner: &Installation, values: &Values) -> Result<String, FormatError> {
    let record = FileRecord {
        kind: FORMAT.kind.to_owned(),
        version: FORMAT.version,
        owner: owner_record(owner),
        values: values
            .values
            .iter()
            .map(|(key, value)| (key.clone(), value.plain().clone()))
            .collect(),
    };
    geppio_format::write(&record)
}

/// The values the file's `bytes` hold for `owner`, every check made (see the module
/// documentation).
fn decode(bytes: &[u8], owner: &Installation) -> Result<Values, DataFault> {
    let text = core::str::from_utf8(bytes).map_err(|_| DataFault::Form)?;
    let record: FileRecord = geppio_format::read(text, &FORMAT).map_err(|error| match error {
        FormatError::TooLarge => DataFault::Size,
        FormatError::WrongKind => DataFault::Kind,
        FormatError::UnsupportedVersion => DataFault::Version,
        _ => DataFault::Form,
    })?;
    if record.owner != owner_record(owner) {
        return Err(DataFault::Owner);
    }
    let keys = usize::try_from(DEFAULTS.storage_keys()).unwrap_or(usize::MAX);
    let quota = usize::try_from(DEFAULTS.storage_bytes()).unwrap_or(usize::MAX);
    if record.values.len() > keys {
        return Err(DataFault::Quota);
    }
    let mut values = Values::default();
    for (key, plain) in record.values {
        StorageKey::parse(&key).map_err(|_| DataFault::Key)?;
        let value = Json::from_plain(plain).map_err(|_| DataFault::Value)?;
        if value.encoded_len() > limits::STORAGE_VALUE_BYTES {
            return Err(DataFault::Value);
        }
        values.bytes = values.bytes.saturating_add(size(&key, &value));
        values.values.insert(key, value);
    }
    if values.bytes > quota {
        return Err(DataFault::Quota);
    }
    Ok(values)
}

#[cfg(test)]
mod disk_tests;
#[cfg(test)]
mod tests;
