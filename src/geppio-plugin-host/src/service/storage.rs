//! A plugin's own data: a key/value store per installation, within the storage budget
//! (`budget::DEFAULTS`: at most 1,024 keys and 1,048,576 bytes of keys and values written as
//! the host writes them; one value at most 65,536 bytes). A value over its limit, or one that
//! would take the store past its quota, is refused `budgetExceeded`/`storage`, with nothing
//! changed.
//!
//! Where the values are kept is a [`DataStore`], given to the broker by its caller
//! (`broker::Setup::data`): [`MemoryStore`] holds them for the host's run, and
//! [`DataFiles`](crate::DataFiles) keeps them in the data folder, one file per installation,
//! behind the same trait, so nothing that dispatches changes. The counts the quota is checked
//! against (keys, bytes) come from the store itself. A store that fails, or holds a file it
//! cannot read, answers the plugin `failed` with the host's storage failure code, never `null`
//! and never text, and the plugin goes on; its problems, with the installation they concern,
//! are kept for the application to show.

use std::collections::BTreeMap;

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{Failure, HostFailure, ReplyError};
use geppio_plugin_api::{Budget, Capability, Json, StorageKey, limits};

use super::caller_of;
use crate::authority::Permit;
use crate::identity::{Installation, InstallationId};
use crate::time::Monotonic;

/// A failure of the store that keeps plugins' own data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StoreError {
    /// What the store keeps could not be read: the system failed.
    Read,
    /// What the store keeps is not what this build reads: it is kept as it is, never written
    /// over, and the plugin's data is unavailable for the host's run.
    Unreadable(DataFault),
    /// A change could not be kept.
    Write,
}

/// Why kept data is unreadable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DataFault {
    /// Larger than the file may be.
    Size,
    /// Not a plain file: a link, a folder, a file with another name reaching it.
    Object,
    /// Another kind of file.
    Kind,
    /// A version of the format this build does not read.
    Version,
    /// Not JSON, or not the record of its version.
    Form,
    /// Another installation's data.
    Owner,
    /// A key the plugin contract refuses.
    Key,
    /// A value deeper or larger than the plugin contract allows.
    Value,
    /// More keys or bytes than the storage budget.
    Quota,
}

/// A problem of the store, with the installation it concerns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StoreProblem {
    /// The installation whose data it concerns.
    pub installation: InstallationId,
    /// What went wrong.
    pub error: StoreError,
}

/// What one installation's data takes: its keys, and the bytes of its keys and values as the
/// host writes them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Usage {
    /// How many keys.
    pub keys: usize,
    /// The bytes of the keys and of the values as the host writes them.
    pub bytes: usize,
}

/// Where plugins' own data is kept, by installation (the whole installation: publisher,
/// plugin id and installation id). The broker checks the budget and the authority; a store
/// only keeps.
pub trait DataStore: std::fmt::Debug {
    /// Prepares `owner`'s data, as an instance of it starts at `now` (a store on disk reads
    /// it).
    fn load(&mut self, owner: &Installation, now: Monotonic) -> Result<(), StoreError>;
    /// The value of `key` of `owner`.
    fn value(&self, owner: &Installation, key: &str) -> Result<Option<Json>, StoreError>;
    /// Sets `key` of `owner` to `value`.
    fn put(&mut self, owner: &Installation, key: &str, value: Json) -> Result<(), StoreError>;
    /// Removes `key` of `owner`, also when absent.
    fn remove(&mut self, owner: &Installation, key: &str) -> Result<(), StoreError>;
    /// `owner`'s keys, sorted by their UTF-8 bytes.
    fn keys(&self, owner: &Installation) -> Result<Vec<String>, StoreError>;
    /// What `owner`'s data takes now.
    fn usage(&self, owner: &Installation) -> Result<Usage, StoreError>;
    /// Removes everything of `owner`.
    fn forget(&mut self, owner: &Installation) -> Result<(), StoreError>;
    /// Hands what changed to be kept, at the host's tick at `now`; its failures come back
    /// through [`DataStore::problems`].
    fn flush(&mut self, now: Monotonic);
    /// When [`DataStore::flush`] next has something to hand over, read at `now`; `None` when
    /// nothing waits. A thread that drives the host sleeps until then.
    fn next_due(&self, now: Monotonic) -> Option<Monotonic>;
    /// Hands everything not kept yet over at once, whatever the delays: the host is going
    /// away.
    fn flush_all(&mut self);
    /// The problems since the last call, for the application to show.
    fn problems(&mut self) -> Vec<StoreProblem>;
}

/// One installation's values and what they take.
#[derive(Debug, Default)]
struct Kept {
    values: BTreeMap<String, Json>,
    bytes: usize,
}

/// The values in memory, for the host's run: nothing to load, flush or report.
#[derive(Debug, Default)]
pub struct MemoryStore {
    kept: BTreeMap<Installation, Kept>,
}

impl MemoryStore {
    /// An empty store.
    pub fn new() -> MemoryStore {
        MemoryStore::default()
    }
}

/// What an entry takes of the quota: its key's bytes and its value as the host writes it.
fn size(key: &str, value: &Json) -> usize {
    key.len().saturating_add(value.encoded_len())
}

impl DataStore for MemoryStore {
    fn load(&mut self, _owner: &Installation, _now: Monotonic) -> Result<(), StoreError> {
        Ok(())
    }

    fn value(&self, owner: &Installation, key: &str) -> Result<Option<Json>, StoreError> {
        Ok(self
            .kept
            .get(owner)
            .and_then(|kept| kept.values.get(key))
            .cloned())
    }

    fn put(&mut self, owner: &Installation, key: &str, value: Json) -> Result<(), StoreError> {
        let kept = self.kept.entry(owner.clone()).or_default();
        let added = size(key, &value);
        let old = kept.values.insert(key.to_owned(), value);
        kept.bytes = kept
            .bytes
            .saturating_sub(old.map_or(0, |old| size(key, &old)))
            .saturating_add(added);
        Ok(())
    }

    fn remove(&mut self, owner: &Installation, key: &str) -> Result<(), StoreError> {
        if let Some(kept) = self.kept.get_mut(owner)
            && let Some(old) = kept.values.remove(key)
        {
            kept.bytes = kept.bytes.saturating_sub(size(key, &old));
        }
        Ok(())
    }

    fn keys(&self, owner: &Installation) -> Result<Vec<String>, StoreError> {
        Ok(self
            .kept
            .get(owner)
            .map(|kept| kept.values.keys().cloned().collect())
            .unwrap_or_default())
    }

    fn usage(&self, owner: &Installation) -> Result<Usage, StoreError> {
        Ok(self.kept.get(owner).map_or(Usage::default(), |kept| Usage {
            keys: kept.values.len(),
            bytes: kept.bytes,
        }))
    }

    fn forget(&mut self, owner: &Installation) -> Result<(), StoreError> {
        self.kept.remove(owner);
        Ok(())
    }

    fn flush(&mut self, _now: Monotonic) {}

    fn next_due(&self, _now: Monotonic) -> Option<Monotonic> {
        None
    }

    fn flush_all(&mut self) {}

    fn problems(&mut self) -> Vec<StoreProblem> {
        Vec::new()
    }
}

/// Every installation's own data, within its budget, in the store the broker was given.
#[derive(Debug)]
pub(crate) struct Storage {
    store: Box<dyn DataStore>,
    /// Failures of loading and forgetting, for the application to show.
    problems: Vec<StoreProblem>,
}

/// The most problems kept unread.
const PROBLEMS: usize = 64;

fn over() -> ReplyError {
    ReplyError::BudgetExceeded(Budget::Storage)
}

fn failed(_: StoreError) -> ReplyError {
    ReplyError::Failed(Failure::Host(HostFailure::Storage))
}

impl Storage {
    /// The data kept in `store`.
    pub(crate) fn new(store: Box<dyn DataStore>) -> Storage {
        Storage {
            store,
            problems: Vec::new(),
        }
    }

    fn note(&mut self, installation: &Installation, outcome: Result<(), StoreError>) {
        if let Err(error) = outcome
            && self.problems.len() < PROBLEMS
        {
            self.problems.push(StoreProblem {
                installation: installation.id(),
                error,
            });
        }
    }

    /// Prepares `installation`'s data as an instance of it starts at `now`.
    pub(crate) fn load(&mut self, installation: &Installation, now: Monotonic) {
        let loaded = self.store.load(installation, now);
        self.note(installation, loaded);
    }

    /// Whether `installation` may set `key` to `value`: the value within its limit, the store
    /// within its keys and bytes, as the store counts them, once the value replaces the one it
    /// may have.
    pub(crate) fn fits(
        &self,
        installation: &Installation,
        key: &StorageKey,
        value: &Json,
    ) -> Result<(), ReplyError> {
        if value.encoded_len() > limits::STORAGE_VALUE_BYTES {
            return Err(over());
        }
        let usage = self.store.usage(installation).map_err(failed)?;
        let old = self
            .store
            .value(installation, key.as_str())
            .map_err(failed)?;
        let count = usage.keys.saturating_add(usize::from(old.is_none()));
        let bytes = usage
            .bytes
            .saturating_sub(old.map_or(0, |old| size(key.as_str(), &old)))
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
        let value = self
            .store
            .value(&installation, key.as_str())
            .map_err(failed)?;
        Ok(value.unwrap_or_else(Json::null))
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
        self.store
            .put(&installation, key.as_str(), value)
            .map_err(failed)?;
        Ok(Json::null())
    }

    /// Deletes `key`, also when absent.
    pub(crate) fn delete(&mut self, permit: Permit, key: &StorageKey) -> Result<Json, ReplyError> {
        let installation = caller_of(&permit, Capability::Storage)?;
        self.store
            .remove(&installation, key.as_str())
            .map_err(failed)?;
        Ok(Json::null())
    }

    /// Every key, sorted by their UTF-8 bytes.
    pub(crate) fn keys(&self, permit: Permit) -> Result<Json, ReplyError> {
        let installation = caller_of(&permit, Capability::Storage)?;
        let keys: Vec<serde_json::Value> = self
            .store
            .keys(&installation)
            .map_err(failed)?
            .into_iter()
            .map(serde_json::Value::String)
            .collect();
        Json::from_host_value(serde_json::Value::Array(keys))
            .map_err(|_| ReplyError::Failed(Failure::Host(HostFailure::Storage)))
    }

    /// Removes `installation`'s data: the person asked for it as they uninstalled its plugin,
    /// or its plugin's identity changed.
    pub(crate) fn forget(&mut self, installation: &Installation) {
        let forgotten = self.store.forget(installation);
        self.note(installation, forgotten);
    }

    /// Hands what changed to be kept, at the host's tick.
    pub(crate) fn flush(&mut self, now: Monotonic) {
        self.store.flush(now);
    }

    /// When [`Storage::flush`] next has something to hand over ([`DataStore::next_due`]).
    pub(crate) fn next_due(&self, now: Monotonic) -> Option<Monotonic> {
        self.store.next_due(now)
    }

    /// Hands everything not kept yet over at once, as the host is dropped.
    pub(crate) fn flush_all(&mut self) {
        self.store.flush_all();
    }

    /// The store's problems since the last call.
    pub(crate) fn problems(&mut self) -> Vec<StoreProblem> {
        let mut problems = std::mem::take(&mut self.problems);
        problems.extend(self.store.problems());
        problems
    }
}
