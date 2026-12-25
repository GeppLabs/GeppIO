//! [`DataFiles`]: plugins' own data kept in the data folder, one file per installation, read
//! once and written through the writer.
//!
//! **Reading.** An installation's file is read when its first instance of the host's run
//! starts ([`DataStore::load`]), on the thread that runs the host (inside a pump when a call
//! starts its provider: the read is then charged to the caller, as all that acting on its frames
//! takes, and at any other start to nobody), at most [`FORMAT`](super::FORMAT)'s size; from then on
//! its values are in memory for the run, also after an uninstall that keeps them, so a plugin's
//! requests never reach the disk. A file the reader refuses stays unreadable for the run (the
//! plugin's storage answers `failed`, the file is kept as it is and never written over, and a later
//! start reports no new problem). A read the system failed is tried again at a later start, one
//! second after the failure is seen, then twice as long each time up to a minute, so starts a caller
//! causes cannot make the host read again and again.
//!
//! **Writing.** A change only marks the installation's values. At the host's tick
//! ([`DataStore::flush`]) a file whose values changed is handed to the writer, at most once
//! every [`HANDOVER_MS`] (every [`LARGE_HANDOVER_MS`] while its data is above [`LARGE_BYTES`]),
//! counted on the monotonic clock from its last hand-over: the first change after a quiet
//! period goes at the next tick, later ones wait, and only then are the values encoded and read
//! back by the reader (so no file it would refuse is written). So a plugin that changes its
//! data at every tick costs the host one encoding and one write per interval, and a crash can
//! lose the changes of its last interval; a normal exit loses nothing: as the host is dropped,
//! every file with changes not on disk is handed over at once ([`DataStore::flush_all`]).
//!
//! Each file has one job at a time in the writer's queue (a newer one replaces it while it
//! waits). The store remembers what the newest job handed over will leave in the file, until
//! that job confirms or fails, and hands nothing over when the file already holds, or will
//! hold, the same content. On the writer's thread the job replaces the file atomically (staged,
//! flushed, renamed over and read back), while it is still the file last read or written; one
//! that holds this installation's last content under another witness is written over, one
//! that is gone is written again, and another content is never written over. A write that
//! failed in a way that may pass is handed over again at a later tick, one second after the
//! failure is seen, then twice as long each time up to a minute (the grants file's rule);
//! every failure reaches the host with the installation it concerns. Meanwhile the values in
//! memory are the plugin's data. Without a writer (a test's data folder, written from any
//! thread), the job runs at once.
//!
//! **Removing.** [`DataStore::forget`] (the person removed the data as they uninstalled the
//! plugin) empties the values at once and hands the writer the removal of the file, whatever it
//! holds, while it is still the file found. Each removal starts a new generation of the file's
//! jobs: a job handed over before it does nothing once it is asked (a write already running
//! finishes, and the removal then follows it), and a job handed over after it removes the file
//! first if the removal has not run yet, so a write that replaced a waiting removal still
//! removes the file.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use geppio_fs::profile::plugin_data_name;
use geppio_fs::{
    Disk, Expect, FileName, FsError, Profile, ProfileFolder, RealDisk, Witness, WriteKey, Writer,
};
use geppio_plugin_api::Json;

use super::{FORMAT, Values, decode, encode, identity, size};
use crate::broker::Backoff;
use crate::identity::Installation;
use crate::service::{DataFault, DataStore, StoreError, StoreProblem, Usage};
use crate::time::{Monotonic, SECOND};

/// The shortest time between two hand-overs of a file to the writer, in ms.
pub const HANDOVER_MS: u64 = 5 * SECOND;
/// The same while its data is above [`LARGE_BYTES`], in ms.
pub const LARGE_HANDOVER_MS: u64 = 30 * SECOND;
/// Data above this size, in bytes of keys and values as the host writes them, waits
/// [`LARGE_HANDOVER_MS`] between hand-overs.
pub const LARGE_BYTES: usize = 128 * 1_024;

/// The folder of the layout.
const FOLDER: ProfileFolder = ProfileFolder::PluginData;

/// A job for the writer's thread.
type Job<D> = Box<dyn FnOnce(&Profile<D>) -> Result<(), FsError> + Send>;

/// The most problems kept unread.
const PROBLEMS: usize = 64;

/// Plugins' own data in the data folder (see the module documentation).
pub struct DataFiles<D: Disk = RealDisk> {
    profile: Profile<D>,
    writer: Option<Writer<D>>,
    files: BTreeMap<Installation, File>,
    problems: Arc<Mutex<Vec<StoreProblem>>>,
}

impl<D: Disk> std::fmt::Debug for DataFiles<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DataFiles")
            .field("installations", &self.files.len())
            .finish_non_exhaustive()
    }
}

/// One installation's file.
#[derive(Debug)]
struct File {
    name: FileName,
    state: State,
    /// The values changed since they were last handed over.
    dirty: bool,
    /// When they were last handed over: the next hand-over waits its interval from then.
    handed_at: Option<Monotonic>,
    /// What the jobs know of the file, shared with them.
    shared: Arc<Mutex<Shared>>,
    /// The delays of a write handed over again after a failure that may pass.
    write_backoff: Backoff,
    /// The delays of a read tried again after the system failed it, once one failed.
    read_backoff: Option<Backoff>,
}

#[derive(Debug)]
enum State {
    /// Never read, or the system failed to read it.
    Unread,
    /// The values, the plugin's data.
    Kept(Values),
    /// The file is not one this build reads, for the host's run.
    Unreadable(DataFault),
}

/// What the store and its jobs know of the file.
#[derive(Debug, Default)]
struct Shared {
    /// What a write expects to replace; `None` until a read found the file absent or read it.
    expect: Option<Expect>,
    /// The bytes last confirmed in the file (read, or written and read back).
    confirmed: Option<Vec<u8>>,
    /// The newest job handed over, until it confirms or fails.
    handed: Option<Handed>,
    /// How many jobs were handed over: each takes the next number.
    jobs: u64,
    /// How many removals were asked: a job of an earlier generation does nothing.
    generation: u64,
    /// The generation whose removal of the file is still to do.
    removal: Option<u64>,
    /// The last job failed in a way that may pass.
    retry: bool,
    /// The bytes a write may have left in the file without confirming them: until a job
    /// confirms what the file holds (or a read finds it), its content is not known.
    unconfirmed: Option<Vec<u8>>,
}

/// A job handed over, and what it leaves in the file: its bytes, or no file.
#[derive(Debug)]
struct Handed {
    job: u64,
    leaves: Option<Vec<u8>>,
}

impl Shared {
    /// Whether the file holds, or will hold once the jobs handed over ran, exactly `bytes`;
    /// or, for `None`, no file. `false` when that is not known.
    fn will_hold(&self, bytes: Option<&[u8]>) -> bool {
        if let Some(handed) = &self.handed {
            return handed.leaves.as_deref() == bytes;
        }
        if self.unconfirmed.is_some() {
            return false;
        }
        match self.expect {
            Some(Expect::Absent) => bytes.is_none(),
            Some(_) => bytes.is_some() && self.confirmed.as_deref() == bytes,
            None => false,
        }
    }

    /// The next job, of the current generation, leaving `leaves`.
    fn hand(&mut self, leaves: Option<Vec<u8>>) -> (u64, u64) {
        self.jobs += 1;
        self.handed = Some(Handed {
            job: self.jobs,
            leaves,
        });
        (self.jobs, self.generation)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn report(problems: &Mutex<Vec<StoreProblem>>, owner: &Installation, error: StoreError) {
    let mut problems = lock(problems);
    if problems.len() < PROBLEMS {
        problems.push(StoreProblem {
            installation: owner.id(),
            error,
        });
    }
}

impl<D: Disk> DataFiles<D> {
    /// Plugins' own data in `profile`, written through `writer` (without one, only a test's
    /// profile, written from any thread, is written, at once).
    pub fn new(profile: Profile<D>, writer: Option<Writer<D>>) -> DataFiles<D> {
        DataFiles {
            profile,
            writer,
            files: BTreeMap::new(),
            problems: Arc::default(),
        }
    }

    /// `owner`'s file, as this store holds it.
    fn file(&mut self, owner: &Installation) -> Result<&mut File, StoreError> {
        if !self.files.contains_key(owner) {
            let name = plugin_data_name(&identity(owner)).map_err(|_| StoreError::Read)?;
            let file = File {
                name,
                state: State::Unread,
                dirty: false,
                handed_at: None,
                shared: Arc::default(),
                write_backoff: Backoff::default(),
                read_backoff: None,
            };
            self.files.insert(owner.clone(), file);
        }
        self.files.get_mut(owner).ok_or(StoreError::Read)
    }

    /// `owner`'s values, when they are kept.
    fn kept(&self, owner: &Installation) -> Result<&Values, StoreError> {
        match self.files.get(owner).map(|file| &file.state) {
            Some(State::Kept(values)) => Ok(values),
            Some(State::Unreadable(fault)) => Err(StoreError::Unreadable(*fault)),
            Some(State::Unread) | None => Err(StoreError::Read),
        }
    }

    /// `owner`'s values to change, marked changed.
    fn kept_mut(&mut self, owner: &Installation) -> Result<&mut Values, StoreError> {
        let file = self.files.get_mut(owner).ok_or(StoreError::Read)?;
        match &mut file.state {
            State::Kept(values) => {
                file.dirty = true;
                Ok(values)
            }
            State::Unreadable(fault) => Err(StoreError::Unreadable(*fault)),
            State::Unread => Err(StoreError::Read),
        }
    }

    /// Runs `job` for `owner`'s file on the writer's thread, or at once without a writer.
    fn submit(
        &self,
        owner: &Installation,
        name: &FileName,
        job: impl FnOnce(&Profile<D>) -> Result<(), FsError> + Send + 'static,
    ) {
        match &self.writer {
            Some(writer) => {
                let key = WriteKey::InFolder(FOLDER, name.clone());
                if !writer.submit(key, job) {
                    report(&self.problems, owner, StoreError::Write);
                }
            }
            // A test's data folder: the failure is the job's to report.
            None if self.profile.may_write() => {
                let _ = job(&self.profile);
            }
            None => report(&self.problems, owner, StoreError::Write),
        }
    }

    /// Hands `owner`'s values over to be written, unless the file holds them or will; whether
    /// it did.
    fn hand_over(&mut self, owner: &Installation) -> bool {
        let Some((name, job)) = self.prepare(owner) else {
            return false;
        };
        self.submit(owner, &name, job);
        true
    }

    /// The job that writes `owner`'s values, unless the file holds them or will.
    fn prepare(&mut self, owner: &Installation) -> Option<(FileName, Job<D>)> {
        let file = self.files.get_mut(owner)?;
        file.dirty = false;
        let State::Kept(values) = &file.state else {
            return None;
        };
        let bytes = match encode(owner, values) {
            Ok(text) => text.into_bytes(),
            Err(_) => {
                report(&self.problems, owner, StoreError::Write);
                return None;
            }
        };
        // Never a file the reader would refuse.
        if decode(&bytes, owner).as_ref() != Ok(values) {
            report(&self.problems, owner, StoreError::Write);
            return None;
        }
        let (id, generation) = {
            let mut shared = lock(&file.shared);
            let none = values.values.is_empty() && shared.will_hold(None);
            if none || shared.will_hold(Some(&bytes)) {
                // On disk already, no job pending: a retry that waited has nothing to do.
                if shared.handed.is_none() {
                    shared.retry = false;
                }
                return None;
            }
            shared.hand(Some(bytes.clone()))
        };
        let (shared, problems) = (Arc::clone(&file.shared), Arc::clone(&self.problems));
        let (name, who) = (file.name.clone(), owner.clone());
        let job = move |profile: &Profile<D>| {
            let outcome = if lock(&shared).generation == generation {
                removal(profile, &name, &shared, generation)
                    .and_then(|()| write(profile, &name, &shared, &bytes))
            } else {
                // A removal was asked after it was handed over.
                Ok(())
            };
            finish(&shared, &problems, &who, id, outcome)
        };
        Some((file.name.clone(), Box::new(job)))
    }

    /// The job that writes `owner`'s values, handed over but not run: for the tests that run
    /// it when they choose.
    #[cfg(test)]
    pub(super) fn prepared(&mut self, owner: &Installation) -> Option<Job<D>> {
        self.prepare(owner).map(|(_, job)| job)
    }

    /// Whether a write of `owner`'s file waits to be handed over again, for the tests.
    #[cfg(test)]
    pub(super) fn retry_pending(&self, owner: &Installation) -> bool {
        self.files
            .get(owner)
            .is_some_and(|file| lock(&file.shared).retry)
    }
}

impl<D: Disk> DataStore for DataFiles<D> {
    fn load(&mut self, owner: &Installation, now: Monotonic) -> Result<(), StoreError> {
        let profile = self.profile.clone();
        let file = self.file(owner)?;
        if !matches!(file.state, State::Unread) {
            return Ok(());
        }
        // After the system failed a read, the next waits its delay (a start reports nothing).
        if let Some(backoff) = &mut file.read_backoff
            && !backoff.due(now)
        {
            return Ok(());
        }
        let read = profile.read_in(FOLDER, &file.name, FORMAT.max_bytes);
        if read.is_ok() {
            file.read_backoff = None;
        }
        let mut shared = lock(&file.shared);
        if read.is_ok() {
            shared.unconfirmed = None;
        }
        let state = match read {
            Ok(None) => {
                shared.expect = Some(Expect::Absent);
                shared.confirmed = None;
                State::Kept(Values::default())
            }
            Ok(Some(contents)) => {
                shared.expect = Some(Expect::Unchanged(contents.witness));
                match decode(&contents.bytes, owner) {
                    Ok(values) => {
                        shared.confirmed = Some(contents.bytes);
                        State::Kept(values)
                    }
                    Err(fault) => State::Unreadable(fault),
                }
            }
            Err(FsError::TooLarge) => State::Unreadable(DataFault::Size),
            Err(FsError::Link | FsError::HardLinked | FsError::Kind) => {
                State::Unreadable(DataFault::Object)
            }
            Err(_) => {
                drop(shared);
                // The first failure sets when the next read is due (the first call only sets
                // it); after a later one the delay already doubled as that read became due.
                if file.read_backoff.is_none() {
                    let mut backoff = Backoff::default();
                    let _ = backoff.due(now);
                    file.read_backoff = Some(backoff);
                }
                return Err(StoreError::Read);
            }
        };
        drop(shared);
        let unreadable = match &state {
            State::Unreadable(fault) => Err(StoreError::Unreadable(*fault)),
            _ => Ok(()),
        };
        file.state = state;
        unreadable
    }

    fn value(&self, owner: &Installation, key: &str) -> Result<Option<Json>, StoreError> {
        Ok(self.kept(owner)?.values.get(key).cloned())
    }

    fn put(&mut self, owner: &Installation, key: &str, value: Json) -> Result<(), StoreError> {
        let values = self.kept_mut(owner)?;
        let added = size(key, &value);
        let old = values.values.insert(key.to_owned(), value);
        values.bytes = values
            .bytes
            .saturating_sub(old.map_or(0, |old| size(key, &old)))
            .saturating_add(added);
        Ok(())
    }

    fn remove(&mut self, owner: &Installation, key: &str) -> Result<(), StoreError> {
        let values = self.kept_mut(owner)?;
        if let Some(old) = values.values.remove(key) {
            values.bytes = values.bytes.saturating_sub(size(key, &old));
        }
        Ok(())
    }

    fn keys(&self, owner: &Installation) -> Result<Vec<String>, StoreError> {
        Ok(self.kept(owner)?.values.keys().cloned().collect())
    }

    fn usage(&self, owner: &Installation) -> Result<Usage, StoreError> {
        let values = self.kept(owner)?;
        Ok(Usage {
            keys: values.values.len(),
            bytes: values.bytes,
        })
    }

    fn forget(&mut self, owner: &Installation) -> Result<(), StoreError> {
        let problems = Arc::clone(&self.problems);
        let file = self.file(owner)?;
        file.state = State::Kept(Values::default());
        file.dirty = false;
        let (id, generation) = {
            let mut shared = lock(&file.shared);
            shared.generation += 1;
            shared.removal = Some(shared.generation);
            shared.retry = false;
            shared.hand(None)
        };
        let shared = Arc::clone(&file.shared);
        let (name, who) = (file.name.clone(), owner.clone());
        let job = move |profile: &Profile<D>| {
            let outcome = removal(profile, &name, &shared, generation);
            finish(&shared, &problems, &who, id, outcome)
        };
        let name = file.name.clone();
        self.submit(owner, &name, job);
        Ok(())
    }

    fn flush(&mut self, now: Monotonic) {
        let mut due = Vec::new();
        for (owner, file) in &mut self.files {
            let State::Kept(values) = &file.state else {
                continue;
            };
            let retry = lock(&file.shared).retry;
            if !retry {
                file.write_backoff = Backoff::default();
            }
            if !file.dirty && !retry {
                continue;
            }
            let interval = if values.bytes > LARGE_BYTES {
                LARGE_HANDOVER_MS
            } else {
                HANDOVER_MS
            };
            if file.handed_at.is_some_and(|at| now.since(at) < interval) {
                continue;
            }
            if file.dirty || file.write_backoff.due(now) {
                due.push(owner.clone());
            }
        }
        for owner in due {
            if self.hand_over(&owner)
                && let Some(file) = self.files.get_mut(&owner)
            {
                file.handed_at = Some(now);
            }
        }
    }

    fn flush_all(&mut self) {
        let kept: Vec<Installation> = self
            .files
            .iter()
            .filter(|(_, file)| matches!(file.state, State::Kept(_)))
            .map(|(owner, _)| owner.clone())
            .collect();
        for owner in kept {
            let _ = self.hand_over(&owner);
        }
    }

    fn problems(&mut self) -> Vec<StoreProblem> {
        std::mem::take(&mut *lock(&self.problems))
    }
}

/// Whether a write that failed so may succeed if tried again without anything else changing.
fn may_pass(error: FsError) -> bool {
    matches!(error, FsError::Io | FsError::Unconfirmed)
}

/// The end of job `id`: it no longer stands for what the file will hold, and its failure is
/// reported (and marks the file to be written again when it may pass).
fn finish(
    shared: &Mutex<Shared>,
    problems: &Mutex<Vec<StoreProblem>>,
    owner: &Installation,
    id: u64,
    outcome: Result<(), FsError>,
) -> Result<(), FsError> {
    {
        let mut shared = lock(shared);
        if shared
            .handed
            .as_ref()
            .is_some_and(|handed| handed.job == id)
        {
            shared.handed = None;
        }
        shared.retry = outcome.err().is_some_and(may_pass);
    }
    if outcome.is_err() {
        report(problems, owner, StoreError::Write);
    }
    outcome
}

/// The write, on the writer's thread: over the file last read or written.
fn write<D: Disk>(
    profile: &Profile<D>,
    name: &FileName,
    shared: &Mutex<Shared>,
    bytes: &[u8],
) -> Result<(), FsError> {
    let Some(expect) = lock(shared).expect else {
        return Err(FsError::Refused);
    };
    match profile.write_in(FOLDER, name, bytes, &expect, FORMAT.max_bytes) {
        Ok(witness) => {
            confirm(shared, witness, bytes);
            Ok(())
        }
        Err(FsError::Changed) => again(profile, name, shared, bytes),
        Err(FsError::Unconfirmed) => {
            unconfirmed(shared, bytes);
            again(profile, name, shared, bytes)
        }
        Err(error) => Err(error),
    }
}

/// After a write found the file changed, or could not confirm its own: the file as it is now
/// decides. The new bytes are there: done. This installation's last content (confirmed, or
/// written without being confirmed) is there under another witness: written over once more.
/// Nothing is there: written where none is. Anything else is another program's: kept, and the
/// write fails.
fn again<D: Disk>(
    profile: &Profile<D>,
    name: &FileName,
    shared: &Mutex<Shared>,
    bytes: &[u8],
) -> Result<(), FsError> {
    let expect = match profile.read_in(FOLDER, name, FORMAT.max_bytes)? {
        None => Expect::Absent,
        Some(found) if found.bytes == bytes => {
            confirm(shared, found.witness, bytes);
            return Ok(());
        }
        Some(found) if ours(&lock(shared), &found.bytes) => Expect::Unchanged(found.witness),
        Some(_) => return Err(FsError::Changed),
    };
    match profile.write_in(FOLDER, name, bytes, &expect, FORMAT.max_bytes) {
        Ok(witness) => {
            confirm(shared, witness, bytes);
            Ok(())
        }
        Err(error) => {
            if error == FsError::Unconfirmed {
                unconfirmed(shared, bytes);
            }
            Err(error)
        }
    }
}

/// Whether `found` is content this installation wrote: the last confirmed, or the bytes of a
/// write that was not confirmed.
fn ours(shared: &Shared, found: &[u8]) -> bool {
    shared.confirmed.as_deref() == Some(found) || shared.unconfirmed.as_deref() == Some(found)
}

/// A write of `bytes` may have reached the file without being confirmed: its content is not
/// known until a job confirms it or a read finds it.
fn unconfirmed(shared: &Mutex<Shared>, bytes: &[u8]) {
    lock(shared).unconfirmed = Some(bytes.to_vec());
}

/// The removal of `generation`, on the writer's thread, when it is still to do: of the file
/// found, whatever it holds.
fn removal<D: Disk>(
    profile: &Profile<D>,
    name: &FileName,
    shared: &Mutex<Shared>,
    generation: u64,
) -> Result<(), FsError> {
    if lock(shared).removal != Some(generation) {
        return Ok(());
    }
    if let Some(entry) = profile.entry_in(FOLDER, name)? {
        profile.remove_in(FOLDER, name, &entry.witness)?;
    }
    let mut shared = lock(shared);
    shared.expect = Some(Expect::Absent);
    shared.confirmed = None;
    shared.unconfirmed = None;
    if shared.removal == Some(generation) {
        shared.removal = None;
    }
    Ok(())
}

fn confirm(shared: &Mutex<Shared>, witness: Witness, bytes: &[u8]) {
    let mut shared = lock(shared);
    shared.expect = Some(Expect::Unchanged(witness));
    shared.confirmed = Some(bytes.to_vec());
    shared.unconfirmed = None;
}
