//! A plugin's own data: a key/value store per installation, within the storage budget
//! (`budget::DEFAULTS`: at most 1,024 keys and 1,048,576 bytes of keys and values written as
//! the host writes them; one value at most 65,536 bytes). A value over its limit, or one that
//! would take the store past its quota, is refused `budgetExceeded`/`storage`, with nothing
//! changed.
//!
//! The values are held for the host's run: a stored form in the data folder is a later
//! version's format.

use std::collections::BTreeMap;

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{Failure, HostFailure, ReplyError};
use geppio_plugin_api::{Budget, Capability, Json, StorageKey, limits};

use super::caller_of;
use crate::authority::Permit;
use crate::identity::Installation;

/// Every installation's own data.
#[derive(Debug, Default)]
pub(crate) struct Storage {
    stores: BTreeMap<Installation, Store>,
}

/// One installation's data and its size.
#[derive(Debug, Default)]
struct Store {
    values: BTreeMap<String, Json>,
    bytes: usize,
}

fn over() -> ReplyError {
    ReplyError::BudgetExceeded(Budget::Storage)
}

/// What an entry takes of the quota: its key's bytes and its value as the host writes it.
fn size(key: &str, value: &Json) -> usize {
    key.len().saturating_add(value.encoded_len())
}

impl Storage {
    /// Whether `installation` may set `key` to `value`: the value within its limit, the store
    /// within its keys and bytes once the value replaces the one it may have.
    pub(crate) fn fits(
        &self,
        installation: &Installation,
        key: &StorageKey,
        value: &Json,
    ) -> Result<(), ReplyError> {
        if value.encoded_len() > limits::STORAGE_VALUE_BYTES {
            return Err(over());
        }
        let store = self.stores.get(installation);
        let (count, bytes) = store.map_or((0, 0), |s| (s.values.len(), s.bytes));
        let old = store.and_then(|s| s.values.get(key.as_str()));
        let count = count + usize::from(old.is_none());
        let bytes = bytes
            .saturating_sub(old.map_or(0, |old| size(key.as_str(), old)))
            .saturating_add(size(key.as_str(), value));
        let keys = usize::try_from(DEFAULTS.storage_keys()).unwrap_or(usize::MAX);
        let quota = usize::try_from(DEFAULTS.storage_bytes()).unwrap_or(usize::MAX);
        if count > keys || bytes > quota {
            return Err(over());
        }
        Ok(())
    }

    /// The value of `key`, or `null`.
    pub(crate) fn get(&self, permit: Permit, key: &StorageKey) -> Result<Json, ReplyError> {
        let installation = caller_of(&permit, Capability::Storage)?;
        Ok(self
            .stores
            .get(&installation)
            .and_then(|store| store.values.get(key.as_str()))
            .cloned()
            .unwrap_or_else(Json::null))
    }

    /// Sets `key` to `value`, within the budget ([`Storage::fits`]).
    pub(crate) fn set(
        &mut self,
        permit: Permit,
        key: StorageKey,
        value: Json,
    ) -> Result<Json, ReplyError> {
        let installation = caller_of(&permit, Capability::Storage)?;
        self.fits(&installation, &key, &value)?;
        let store = self.stores.entry(installation).or_default();
        let added = size(key.as_str(), &value);
        if let Some(old) = store.values.insert(key.as_str().to_owned(), value) {
            store.bytes = store.bytes.saturating_sub(size(key.as_str(), &old));
        }
        store.bytes = store.bytes.saturating_add(added);
        Ok(Json::null())
    }

    /// Deletes `key`, also when absent.
    pub(crate) fn delete(&mut self, permit: Permit, key: &StorageKey) -> Result<Json, ReplyError> {
        let installation = caller_of(&permit, Capability::Storage)?;
        if let Some(store) = self.stores.get_mut(&installation)
            && let Some(old) = store.values.remove(key.as_str())
        {
            store.bytes = store.bytes.saturating_sub(size(key.as_str(), &old));
        }
        Ok(Json::null())
    }

    /// Forgets `installation`'s data: its plugin's identity changed.
    pub(crate) fn forget(&mut self, installation: &Installation) {
        self.stores.remove(installation);
    }

    /// Every key, sorted by their UTF-8 bytes.
    pub(crate) fn keys(&self, permit: Permit) -> Result<Json, ReplyError> {
        let installation = caller_of(&permit, Capability::Storage)?;
        let keys: Vec<serde_json::Value> = self
            .stores
            .get(&installation)
            .map(|store| {
                store
                    .values
                    .keys()
                    .map(|key| serde_json::Value::String(key.clone()))
                    .collect()
            })
            .unwrap_or_default();
        Json::from_host_value(serde_json::Value::Array(keys))
            .map_err(|_| ReplyError::Failed(Failure::Host(HostFailure::Storage)))
    }
}
