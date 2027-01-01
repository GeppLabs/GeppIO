//! [`GrantsFile`]: the grants file in the data folder, read once and written through the
//! writer.
//!
//! [`GrantsFile::load`] reads the file (any thread but the interface's; reads may run
//! anywhere): an absent file is an empty store; a file that cannot be read (too large, a link
//! or hard link, not the format, an invalid grant) is an error, and the file is then kept as
//! it is: this `GrantsFile` never writes over it. What the file holds for installations the
//! host no longer has, and what the hosting app's policy forbids, is dropped as it is read.
//! [`GrantsFile::save`] reads the store's bytes
//! back by the same rules first, so it never writes a file the reader would refuse, then hands
//! them to the writer, which keeps only the newest content queued; on its thread the write
//! replaces the file atomically (staged, flushed, renamed over and read back,
//! `geppio_fs::atomic`), so a crash at any moment leaves the old or the new content, while the
//! file is still the one last read or written. When its witness moved but its content is this
//! store's own (an attribute another program set, a write whose outcome was not confirmed),
//! the write goes on over it; a file that is gone is written again; another content is never
//! written over, and that write fails through the writer's failures.
//!
//! [`GrantsFile::save_waited`] runs the same write as a job its caller waits for, at most a
//! bound, so a revocation the person asked for is on disk before the call returns, or the
//! caller learns it is not. Every problem (a file that could not be read, a save that did not
//! reach the disk, from either thread) is also reported through [`Problems`]. A queued save
//! that failed on the writer's thread in a way that may pass by itself (a failure of the
//! system, an outcome that could not be confirmed) marks the file to be saved again
//! ([`GrantsFile::needs_retry`]): the broker writes it once more, with a delay that grows. Every
//! failure there also calls the host's [`Wake`], once it is recorded, so a host asleep sees it.
//! One that cannot pass by itself (another program's content in the file, a refusal of the
//! system, a file never read) is not tried again until the next change. How the file stands after
//! each read and write is marked in the host's [`OwnFiles`].

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use geppio_fs::{Disk, Expect, FsError, Profile, ProfileFile, RealDisk, Witness, Writer};
use geppio_plugin_api::Pinned;

use super::problems::{FileProblem, Problems};
use super::{FORMAT, decode, encode, read};
use crate::authority::Policy;
use crate::error::HostError;
use crate::grant::GrantStore;
use crate::identity::Installation;
use crate::own_files::{OwnFile, OwnFiles, Wrote};
use crate::time::Time;
use crate::wake::Wake;

/// The file of the layout.
const FILE: ProfileFile = ProfileFile::PluginGrants;

/// The grants file of one data folder (see the module documentation).
#[derive(Clone, Debug)]
pub struct GrantsFile<D: Disk = RealDisk> {
    profile: Profile<D>,
    writer: Option<Writer<D>>,
    seen: Arc<Mutex<Seen>>,
    problems: Problems,
    /// A queued save failed in a way that may pass: it is to be written again.
    retry: Arc<AtomicBool>,
    /// Where it is marked how the file stands.
    own: OwnFiles,
    /// Called on the writer's thread once a queued save failed, or ended a failure.
    wake: Wake,
    /// Which plugins are official.
    table: Pinned,
}

/// What the writes expect of the file, shared with the jobs on the writer's thread.
#[derive(Default)]
struct Seen {
    /// What a write expects to replace; `None` until a read found the file absent or read it.
    expect: Option<Expect>,
    /// The bytes last confirmed in the file (read, or written and read back).
    confirmed: Option<Vec<u8>>,
    /// How many saves were asked: each takes the next number.
    asked: u64,
    /// The number of the save that confirmed them; none when a read did.
    landed: u64,
}

/// Without the bytes: the file has paths in it.
impl fmt::Debug for Seen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Seen")
            .field("expect", &self.expect)
            .field("asked", &self.asked)
            .field("landed", &self.landed)
            .finish_non_exhaustive()
    }
}

/// A save that was asked: its number and what it writes.
struct Save {
    no: u64,
    bytes: Vec<u8>,
}

fn lock(seen: &Mutex<Seen>) -> MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<D: Disk> GrantsFile<D> {
    /// The grants file of `profile`, written through `writer` (without one, only a test's
    /// profile, written from any thread, is written, at once).
    pub fn new(profile: Profile<D>, writer: Option<Writer<D>>) -> GrantsFile<D> {
        GrantsFile {
            profile,
            writer,
            seen: Arc::default(),
            problems: Problems::default(),
            retry: Arc::default(),
            own: OwnFiles::default(),
            wake: Wake::default(),
            table: Pinned::GEPPIO,
        }
    }

    /// The same file, with a table of official plugins of a test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pinning(self, table: Pinned) -> GrantsFile<D> {
        GrantsFile { table, ..self }
    }

    /// The same file, calling `wake` when a queued save failed.
    pub fn waking(self, wake: Wake) -> GrantsFile<D> {
        GrantsFile { wake, ..self }
    }

    /// The same file, marking in `own` how it stands.
    pub fn marking(self, own: OwnFiles) -> GrantsFile<D> {
        GrantsFile { own, ..self }
    }

    /// Whether a queued save failed, in a way that may pass by itself, since the last save
    /// that succeeded.
    pub fn needs_retry(&self) -> bool {
        self.retry.load(Ordering::Acquire)
    }

    /// The problems of this file, for the application to show.
    pub fn problems(&self) -> Problems {
        self.problems.clone()
    }

    /// Reads the file at `now`: the store it holds, or an empty one when there is none. Its
    /// times later than `now` are brought back to `now`, and only what concerns `installed`,
    /// the plugins that were installed before the start, is kept
    /// ([`GrantStore::retain_installed`]): grants and advanced modes never come back with a
    /// plugin installed again. Of that, only what `policy` allows is kept
    /// ([`GrantStore::retain_allowed`]): what it forbids does not wait in the file for a policy
    /// that allows it. On an error the file is kept as it is and [`GrantsFile::save`] refuses to
    /// write until a later load reads it.
    pub fn load(
        &self,
        installed: &[Installation],
        policy: &Policy,
        now: Time,
    ) -> Result<GrantStore, HostError> {
        let loaded = self.read_file(installed, policy, now);
        if let Err(error) = &loaded {
            self.problems.push(FileProblem::Unreadable(error.clone()));
        }
        self.own.read(OwnFile::Grants, loaded.is_ok());
        loaded
    }

    /// Whether a load read the file, or found none: one that was not is never written over.
    pub(crate) fn was_read(&self) -> bool {
        lock(&self.seen).expect.is_some()
    }

    /// Whether the file is known to hold what `store` keeps until revoked, and nothing else: from
    /// its last read or confirmed write. One that was never read is not, nor is one while a save
    /// asked since is out, or failed: that one may have written, or yet write, something else.
    pub(crate) fn holds(&self, store: &GrantStore) -> bool {
        let bytes = |store: &GrantStore| encode(store).ok().map(String::into_bytes);
        // Before the lock, which the writer's thread also takes.
        let (now, none) = (bytes(store), bytes(&GrantStore::new()));
        let seen = lock(&self.seen);
        if seen.landed != seen.asked {
            return false;
        }
        match seen.expect {
            None => false,
            Some(Expect::Absent) => now == none,
            Some(_) => now == seen.confirmed,
        }
    }

    fn read_file(
        &self,
        installed: &[Installation],
        policy: &Policy,
        now: Time,
    ) -> Result<GrantStore, HostError> {
        let mut seen = lock(&self.seen);
        *seen = Seen {
            asked: seen.asked,
            ..Seen::default()
        };
        match self.profile.read(FILE, FORMAT.max_bytes) {
            Ok(None) => {
                seen.expect = Some(Expect::Absent);
                Ok(GrantStore::new())
            }
            Ok(Some(contents)) => {
                let mut store = decode(&contents.bytes, self.table, now)?;
                store.retain_installed(installed, now);
                store.retain_allowed(policy, now);
                seen.expect = Some(Expect::Unchanged(contents.witness));
                seen.confirmed = Some(contents.bytes);
                Ok(store)
            }
            Err(error) => Err(HostError::Disk(error)),
        }
    }

    /// Writes what `store` keeps until revoked (see the module documentation). Its bytes are
    /// read back first: a store the reader would refuse is not written. With a writer it
    /// returns once the job is queued, and a failure comes back through the writer's
    /// failures; without one the write runs at once and its outcome is returned.
    pub fn save(&self, store: &GrantStore) -> Result<(), HostError> {
        let saved = self.queue(store);
        self.report(saved)
    }

    fn queue(&self, store: &GrantStore) -> Result<(), HostError> {
        let save = self.checked(store)?;
        let seen = Arc::clone(&self.seen);
        let Some(writer) = &self.writer else {
            let written = self.in_place(move |profile: &Profile<D>| write(profile, &seen, &save));
            if written.is_ok() {
                self.saved();
            }
            return written;
        };
        // On the writer's thread a failure is reported here and through the writer's own,
        // marks the file to be saved again, and then wakes the host.
        let (problems, retry) = (self.problems.clone(), Arc::clone(&self.retry));
        let (own, wake) = (self.own.clone(), self.wake.clone());
        let job = move |profile: &Profile<D>| {
            let written = write(profile, &seen, &save);
            match written {
                Ok(()) => {
                    retry.store(false, Ordering::Release);
                    if own.wrote(OwnFile::Grants, Wrote::Done) {
                        wake.call();
                    }
                }
                Err(error) => {
                    retry.store(may_pass(error), Ordering::Release);
                    problems.push(FileProblem::NotSaved(HostError::Disk(error)));
                    let _ = own.wrote(OwnFile::Grants, how(error));
                    wake.call();
                }
            }
            written
        };
        if writer.submit(FILE, job) {
            Ok(())
        } else {
            Err(HostError::Disk(FsError::Io))
        }
    }

    /// Writes what `store` keeps until revoked and waits for the outcome, at most `bound`
    /// (`geppio_fs::Writer::run_within`): `Ok` once the file holds it. Past the bound the
    /// outcome is `Disk(Unconfirmed)`: a write that had not started never runs, one that had
    /// runs to its end.
    pub fn save_waited(&self, store: &GrantStore, bound: Duration) -> Result<(), HostError> {
        let saved = self.wait(store, bound);
        self.report(saved)
    }

    fn wait(&self, store: &GrantStore, bound: Duration) -> Result<(), HostError> {
        let save = self.checked(store)?;
        let seen = Arc::clone(&self.seen);
        let job = move |profile: &Profile<D>| write(profile, &seen, &save);
        let written = match &self.writer {
            Some(writer) => match writer.run_within(FILE, bound, job) {
                Ok(written) => written.map_err(HostError::Disk),
                Err(error) => Err(HostError::Disk(error)),
            },
            None => self.in_place(job),
        };
        if written.is_ok() {
            self.saved();
        }
        written
    }

    /// A save its caller waited for is on the disk: whoever drives the host looks after it.
    fn saved(&self) {
        self.retry.store(false, Ordering::Release);
        let _ = self.own.wrote(OwnFile::Grants, Wrote::Done);
    }

    /// The next save, of `store`, once its own reader reads its bytes and the file was read.
    fn checked(&self, store: &GrantStore) -> Result<Save, HostError> {
        let bytes = encode(store)?.into_bytes();
        read(&bytes, self.table)?;
        let mut seen = lock(&self.seen);
        if seen.expect.is_none() {
            return Err(HostError::NotLoaded);
        }
        seen.asked += 1;
        Ok(Save {
            no: seen.asked,
            bytes,
        })
    }

    /// Runs a write without a writer: only through a profile written from any thread.
    fn in_place(
        &self,
        job: impl FnOnce(&Profile<D>) -> Result<(), FsError>,
    ) -> Result<(), HostError> {
        if self.profile.may_write() {
            job(&self.profile).map_err(HostError::Disk)
        } else {
            Err(HostError::Disk(FsError::Refused))
        }
    }

    /// Reports a save that did not reach the disk, and returns its outcome.
    fn report(&self, saved: Result<(), HostError>) -> Result<(), HostError> {
        if let Err(error) = &saved {
            self.problems.push(FileProblem::NotSaved(error.clone()));
            let ended = match error {
                HostError::Disk(error) => how(*error),
                _ => Wrote::Failed,
            };
            let _ = self.own.wrote(OwnFile::Grants, ended);
        }
        saved
    }
}

/// Whether a write that failed so may succeed if tried again without anything else changing:
/// a failure of the system, or an outcome that could not be confirmed. Another program's
/// content, a refusal, a file never read, a link and the like stay as they are.
fn may_pass(error: FsError) -> bool {
    matches!(error, FsError::Io | FsError::Unconfirmed)
}

/// How a write that failed so ended.
fn how(error: FsError) -> Wrote {
    if may_pass(error) {
        Wrote::MayPass
    } else {
        Wrote::Failed
    }
}

/// The write, on the writer's thread: over the file last read or written.
fn write<D: Disk>(profile: &Profile<D>, seen: &Mutex<Seen>, save: &Save) -> Result<(), FsError> {
    let Some(expect) = lock(seen).expect else {
        return Err(FsError::Refused);
    };
    match profile.write(FILE, &save.bytes, &expect, FORMAT.max_bytes) {
        Ok(witness) => {
            confirm(seen, witness, save);
            Ok(())
        }
        Err(FsError::Changed | FsError::Unconfirmed) => again(profile, seen, save),
        Err(error) => Err(error),
    }
}

/// After a write found the file changed, or could not confirm its own: the file as it is now
/// decides. The new bytes are there: done. This store's last content is there under another
/// witness: written over once more. Nothing is there: written where none is. Anything else is
/// another program's: kept, and the write fails.
fn again<D: Disk>(profile: &Profile<D>, seen: &Mutex<Seen>, save: &Save) -> Result<(), FsError> {
    let expect = match profile.read(FILE, FORMAT.max_bytes)? {
        None => Expect::Absent,
        Some(found) if found.bytes == save.bytes => {
            confirm(seen, found.witness, save);
            return Ok(());
        }
        Some(found) if lock(seen).confirmed.as_deref() == Some(found.bytes.as_slice()) => {
            Expect::Unchanged(found.witness)
        }
        Some(_) => return Err(FsError::Changed),
    };
    let witness = profile.write(FILE, &save.bytes, &expect, FORMAT.max_bytes)?;
    confirm(seen, witness, save);
    Ok(())
}

fn confirm(seen: &Mutex<Seen>, witness: Witness, save: &Save) {
    let mut seen = lock(seen);
    seen.expect = Some(Expect::Unchanged(witness));
    seen.confirmed = Some(save.bytes.clone());
    seen.landed = save.no;
}
