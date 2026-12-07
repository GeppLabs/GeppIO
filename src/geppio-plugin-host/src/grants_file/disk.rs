//! [`GrantsFile`]: the grants file in the data folder, read once and written through the
//! writer.
//!
//! [`GrantsFile::load`] reads the file (any thread but the interface's; reads may run
//! anywhere): an absent file is an empty store; a file that cannot be read (too large, a link
//! or hard link, not the format, an invalid grant) is an error, and the file is then kept as
//! it is: this `GrantsFile` never writes over it. What the file holds for installations the
//! host no longer has is dropped as it is read. [`GrantsFile::save`] reads the store's bytes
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
//! ([`GrantsFile::needs_retry`]): the broker writes it once more, with a delay that grows.
//! One that cannot pass by itself (another program's content in the file, a refusal of the
//! system, a file never read) is not tried again until the next change.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use geppio_fs::{Disk, Expect, FsError, Profile, ProfileFile, RealDisk, Witness, Writer};

use super::problems::{FileProblem, Problems};
use super::{FORMAT, decode, encode, read};
use crate::error::HostError;
use crate::grant::GrantStore;
use crate::identity::Installation;
use crate::time::Time;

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
}

/// What the writes expect of the file, shared with the jobs on the writer's thread.
#[derive(Debug, Default)]
struct Seen {
    /// What a write expects to replace; `None` until a read found the file absent or read it.
    expect: Option<Expect>,
    /// The bytes last confirmed in the file (read, or written and read back).
    confirmed: Option<Vec<u8>>,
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
        }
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
    /// the installations the host has, is kept ([`GrantStore::retain_installed`]): grants and
    /// advanced modes never come back with a plugin installed again. On an error the file is
    /// kept as it is and [`GrantsFile::save`] refuses to write until a later load reads it.
    pub fn load(&self, installed: &[Installation], now: Time) -> Result<GrantStore, HostError> {
        let loaded = self.read_file(installed, now);
        if let Err(error) = &loaded {
            self.problems.push(FileProblem::Unreadable(error.clone()));
        }
        loaded
    }

    fn read_file(&self, installed: &[Installation], now: Time) -> Result<GrantStore, HostError> {
        let mut seen = lock(&self.seen);
        *seen = Seen::default();
        match self.profile.read(FILE, FORMAT.max_bytes) {
            Ok(None) => {
                seen.expect = Some(Expect::Absent);
                Ok(GrantStore::new())
            }
            Ok(Some(contents)) => {
                let mut store = decode(&contents.bytes, now)?;
                store.retain_installed(installed, now);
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
        let bytes = self.checked(store)?;
        let seen = Arc::clone(&self.seen);
        let Some(writer) = &self.writer else {
            let written = self.in_place(move |profile: &Profile<D>| write(profile, &seen, &bytes));
            if written.is_ok() {
                self.retry.store(false, Ordering::Release);
            }
            return written;
        };
        // On the writer's thread a failure is reported here and through the writer's own, and
        // marks the file to be saved again.
        let (problems, retry) = (self.problems.clone(), Arc::clone(&self.retry));
        let job = move |profile: &Profile<D>| {
            let written = write(profile, &seen, &bytes);
            match written {
                Ok(()) => retry.store(false, Ordering::Release),
                Err(error) => {
                    retry.store(may_pass(error), Ordering::Release);
                    problems.push(FileProblem::NotSaved(HostError::Disk(error)));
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
        let bytes = self.checked(store)?;
        let seen = Arc::clone(&self.seen);
        let job = move |profile: &Profile<D>| write(profile, &seen, &bytes);
        let written = match &self.writer {
            Some(writer) => match writer.run_within(FILE, bound, job) {
                Ok(written) => written.map_err(HostError::Disk),
                Err(error) => Err(HostError::Disk(error)),
            },
            None => self.in_place(job),
        };
        if written.is_ok() {
            self.retry.store(false, Ordering::Release);
        }
        written
    }

    /// The bytes of `store`, once its own reader reads them and the file was read.
    fn checked(&self, store: &GrantStore) -> Result<Vec<u8>, HostError> {
        let bytes = encode(store)?.into_bytes();
        read(&bytes)?;
        if lock(&self.seen).expect.is_none() {
            return Err(HostError::NotLoaded);
        }
        Ok(bytes)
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

/// The write, on the writer's thread: over the file last read or written.
fn write<D: Disk>(profile: &Profile<D>, seen: &Mutex<Seen>, bytes: &[u8]) -> Result<(), FsError> {
    let Some(expect) = lock(seen).expect else {
        return Err(FsError::Refused);
    };
    match profile.write(FILE, bytes, &expect, FORMAT.max_bytes) {
        Ok(witness) => {
            confirm(seen, witness, bytes);
            Ok(())
        }
        Err(FsError::Changed | FsError::Unconfirmed) => again(profile, seen, bytes),
        Err(error) => Err(error),
    }
}

/// After a write found the file changed, or could not confirm its own: the file as it is now
/// decides. The new bytes are there: done. This store's last content is there under another
/// witness: written over once more. Nothing is there: written where none is. Anything else is
/// another program's: kept, and the write fails.
fn again<D: Disk>(profile: &Profile<D>, seen: &Mutex<Seen>, bytes: &[u8]) -> Result<(), FsError> {
    let expect = match profile.read(FILE, FORMAT.max_bytes)? {
        None => Expect::Absent,
        Some(found) if found.bytes == bytes => {
            confirm(seen, found.witness, bytes);
            return Ok(());
        }
        Some(found) if lock(seen).confirmed.as_deref() == Some(found.bytes.as_slice()) => {
            Expect::Unchanged(found.witness)
        }
        Some(_) => return Err(FsError::Changed),
    };
    let witness = profile.write(FILE, bytes, &expect, FORMAT.max_bytes)?;
    confirm(seen, witness, bytes);
    Ok(())
}

fn confirm(seen: &Mutex<Seen>, witness: Witness, bytes: &[u8]) {
    let mut seen = lock(seen);
    seen.expect = Some(Expect::Unchanged(witness));
    seen.confirmed = Some(bytes.to_vec());
}
