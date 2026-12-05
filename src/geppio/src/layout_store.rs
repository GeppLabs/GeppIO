//! The workbench document in the data folder (`workbench.json`), as the edit session's store
//! ([`WorkbenchStore`]).
//!
//! The session's interface stays synchronous. [`FileStore::get`] answers with the document as
//! this store knows it (read from disk only the first time, at startup, which the first frame
//! needs). A save hands the new document's bytes to the writer, in one of two ways:
//! - The saves the user asks for (Save, Save and finish, the compositions' saves, the bar
//!   form, archiving, restoring, moving or deleting a bar) go through [`FileStore::waited`]:
//!   the interface waits for the write's outcome, at most [`crate::writes::SAVE_BOUND`]. A
//!   conflict comes back as [`StoreError::Conflict`] and any other failure as
//!   [`StoreError::Failed`], so the session shows its own message, stays where it was (Edit
//!   stays open with its draft) and this store still knows the document it had. Past the
//!   bound the save is reported as failed and its job is cancelled if it has not started (it
//!   then never writes). A job already started runs to its end: when it then succeeds, the
//!   file holds the document the session reported as not saved, and this store's witness and
//!   contents follow it, so the next save replaces it as its own. That waiting on the
//!   interface's thread is a compromise, bounded so a slow disk cannot hold the window longer.
//! - The changes saved as they happen (the active bar, a region shown, hidden or resized, a
//!   pair divider, a presentation) go in the background ([`WorkbenchStore::set`]): the store
//!   takes the new document at once, the writer keeps only the last one queued, and a failure
//!   comes back later through the writer's failures as the session's own messages
//!   ([`crate::writes::message`]): the conflict, or the failed save. The session goes on with
//!   the document it saved; the file keeps the other content until the application is opened
//!   again.
//!
//! Either way the write checks, on the writer's thread, that the file is still the one this
//! store read or wrote. When its witness moved but its content is this store's own (an
//! attribute another program set, a write whose outcome was not confirmed), the store takes
//! the new witness and writes once more; when the file is gone, it is written again where
//! none is. Another content is never written over, and a file that cannot be read again is a
//! failure, not a conflict.
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use geppio_core::workbench::{StoreError, WorkbenchStore};
use geppio_fs::{Disk, Expect, FsError, Profile, ProfileFile, RealDisk, Writer};

/// The most of `workbench.json` that is read: the format's own limit. A larger file is not
/// read; it opens in recovery and stays on disk until a preview the person saves replaces it
/// ([`Known::Oversized`]).
const LIMIT: usize = geppio_fs::limits::WORKBENCH;

/// The most contents of unconfirmed writes a store counts as its own at once.
const UNCONFIRMED: usize = 3;

/// The workbench document's store (see the module documentation).
#[derive(Clone, Debug)]
pub struct FileStore<D: Disk = RealDisk> {
    profile: Option<Profile<D>>,
    writer: Option<Writer<D>>,
    /// The document as this store knows it.
    known: Arc<Mutex<Known>>,
    /// What the writes expect of the file, shared with the jobs on the writer's thread.
    seen: Arc<Mutex<Seen>>,
}

/// The document as the store knows it.
#[derive(Clone, Debug, Default)]
enum Known {
    /// Not read yet, or the last read failed: the next [`FileStore::get`] reads the disk.
    #[default]
    Unread,
    /// What it last read or was given (`None`: no document).
    Content(Option<Arc<str>>),
    /// A file above [`LIMIT`], not read. The session opened it in recovery as no readable
    /// document; a preview it saves replaces the file while the file is still the one found.
    Oversized,
}

/// What the store's writes expect of the file.
#[derive(Clone, Debug, Default)]
struct Seen {
    /// What a write expects to replace; `None` before the first read.
    expect: Option<Expect>,
    /// SHA-256 of the content last confirmed in the file (read, or written and read back).
    confirmed: Option<String>,
    /// SHA-256 of the contents of writes whose outcome was not confirmed since, the newest
    /// last; at most [`UNCONFIRMED`].
    unconfirmed: Vec<String>,
}

impl Seen {
    /// Whether the content `digest` is this store's own.
    fn owns(&self, digest: &str) -> bool {
        self.confirmed.as_deref() == Some(digest) || self.unconfirmed.iter().any(|d| d == digest)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn digest(bytes: &[u8]) -> String {
    geppio_core::digest::sha256_hex(bytes)
}

/// The session's error for a write that failed: a conflict, or any other failure.
fn store_error(error: FsError) -> StoreError {
    match error {
        FsError::Changed => StoreError::Conflict,
        error => StoreError::Failed(format!("layout document: {error}")),
    }
}

fn unavailable() -> StoreError {
    StoreError::Failed("native profile unavailable".into())
}

impl<D: Disk> FileStore<D> {
    /// The store of the data folder `profile`, written through `writer` (without one, a test's
    /// profile is written at once).
    pub fn new(profile: Option<Profile<D>>, writer: Option<Writer<D>>) -> Self {
        Self {
            profile,
            writer,
            known: Arc::default(),
            seen: Arc::default(),
        }
    }

    /// This store for a save the user asks for: its write is waited for, at most
    /// [`crate::writes::SAVE_BOUND`] (see the module documentation).
    pub fn waited(&mut self) -> Waited<'_, D> {
        self.saving(true)
    }

    /// This store for a save waited for ([`FileStore::waited`]) when `wait`, else for one in
    /// the background ([`WorkbenchStore::set`]).
    pub fn saving(&mut self, wait: bool) -> Waited<'_, D> {
        Waited {
            store: self,
            bound: wait.then_some(crate::writes::SAVE_BOUND),
        }
    }

    /// Writes `raw` and waits for the outcome, at most `bound`; only a write that succeeded
    /// makes it the document this store knows.
    fn write_waiting(&mut self, raw: &str, bound: Duration) -> Result<(), StoreError> {
        let profile = self.profile.as_ref().ok_or_else(unavailable)?;
        let content: Arc<str> = Arc::from(raw);
        let (seen, bytes) = (Arc::clone(&self.seen), Arc::clone(&content));
        crate::writes::run_within(
            profile,
            self.writer.as_ref(),
            ProfileFile::Workbench,
            bound,
            move |profile| write_document(profile, &seen, bytes.as_bytes()),
        )
        .and_then(|written| written)
        .map_err(store_error)?;
        *lock(&self.known) = Known::Content(Some(content));
        Ok(())
    }
}

/// One write of `bytes` while the file is what `expect` says; what the store then expects.
fn attempt<D: Disk>(
    profile: &Profile<D>,
    seen: &Mutex<Seen>,
    bytes: &[u8],
    expect: &Expect,
) -> Result<(), FsError> {
    let written = profile.write(ProfileFile::Workbench, bytes, expect, LIMIT);
    let mut seen = lock(seen);
    match written {
        Ok(witness) => {
            *seen = Seen {
                expect: Some(Expect::Unchanged(witness)),
                confirmed: Some(digest(bytes)),
                unconfirmed: Vec::new(),
            };
            Ok(())
        }
        Err(FsError::Unconfirmed) => {
            // The new content may be in place: it is this store's own too.
            seen.unconfirmed.push(digest(bytes));
            let excess = seen.unconfirmed.len().saturating_sub(UNCONFIRMED);
            seen.unconfirmed.drain(..excess);
            Err(FsError::Unconfirmed)
        }
        Err(error) => Err(error),
    }
}

/// The job of a save (on the writer's thread).
fn write_document<D: Disk>(
    profile: &Profile<D>,
    seen: &Mutex<Seen>,
    bytes: &[u8],
) -> Result<(), FsError> {
    let before = lock(seen).clone();
    let expect = before.expect.unwrap_or(Expect::Any);
    match attempt(profile, seen, bytes, &expect) {
        // Read again: only a content of this store's own, or none, lets the write go on.
        Err(FsError::Changed) => match profile.read(ProfileFile::Workbench, LIMIT) {
            Ok(None) | Err(FsError::Missing) => attempt(profile, seen, bytes, &Expect::Absent),
            Ok(Some(current)) if before.owns(&digest(&current.bytes)) => {
                attempt(profile, seen, bytes, &Expect::Unchanged(current.witness))
            }
            // Another content, larger than any of this store's own.
            Ok(Some(_)) | Err(FsError::TooLarge) => Err(FsError::Changed),
            Err(error) => Err(error),
        },
        other => other,
    }
}

impl<D: Disk> FileStore<D> {
    /// Records a file above the format's limit, found by its entry and not read: a save
    /// replaces it only while it is still that file. The error the session keeps as data.
    /// The entry is looked up after the read refused the file: it is recorded only while it is
    /// still a plain file above the limit, so a file another program put there meanwhile is
    /// never taken for the one refused.
    fn oversized(&self, profile: &Profile<D>) -> String {
        match profile.entry(ProfileFile::Workbench) {
            Ok(Some(entry)) if entry.plain_file().is_ok() && entry.witness.size > LIMIT as u64 => {
                *lock(&self.seen) = Seen {
                    expect: Some(Expect::Unchanged(entry.witness)),
                    ..Seen::default()
                };
                *lock(&self.known) = Known::Oversized;
                format!("layout document: {}", FsError::TooLarge)
            }
            // Gone, replaced or unreadable meanwhile: nothing is recorded; the store stays
            // unread, so the session's next check reads the file again and finds a conflict.
            Ok(_) => format!("layout document: {}", FsError::Changed),
            Err(error) => format!("layout document: {error}"),
        }
    }
}

impl<D: Disk> WorkbenchStore for FileStore<D> {
    /// The document as this store knows it; read from disk only while it was not read yet.
    /// Only a missing file is "no document"; any other failure, a file above the format's
    /// limit or invalid UTF-8 is an error, so the caller keeps the file instead of starting
    /// over it (it opens in recovery).
    fn get(&self) -> Result<Option<String>, String> {
        let Some(profile) = &self.profile else {
            return Ok(None);
        };
        if let Known::Content(content) = &*lock(&self.known) {
            return Ok(content.as_deref().map(str::to_owned));
        }
        // Internal reasons: the session keeps them as data and shows its own message.
        let read = match profile.read(ProfileFile::Workbench, LIMIT) {
            Err(FsError::Missing) => None,
            Err(FsError::TooLarge) => return Err(self.oversized(profile)),
            other => other.map_err(|e| format!("layout document: {e}"))?,
        };
        let text = read
            .as_ref()
            .map(|contents| String::from_utf8(contents.bytes.clone()))
            .transpose()
            .map_err(|_| "layout document is not valid UTF-8".to_owned())?;
        *lock(&self.seen) = match &read {
            None => Seen {
                expect: Some(Expect::Absent),
                ..Seen::default()
            },
            Some(contents) => Seen {
                expect: Some(Expect::Unchanged(contents.witness)),
                confirmed: Some(digest(&contents.bytes)),
                unconfirmed: Vec::new(),
            },
        };
        *lock(&self.known) = Known::Content(text.as_deref().map(Arc::from));
        Ok(text)
    }

    /// Whether the document as this store knows it is `expected`, compared in place (no copy
    /// of it on the caller's thread); read from disk only while it was not read yet.
    /// A file above the format's limit answers as no document, which is what the session
    /// that opened it in recovery observed.
    fn holds(&self, expected: Option<&str>) -> Result<bool, String> {
        match &*lock(&self.known) {
            Known::Content(content) => return Ok(content.as_deref() == expected),
            Known::Oversized => return Ok(expected.is_none()),
            Known::Unread => {}
        }
        self.get().map(|stored| stored.as_deref() == expected)
    }

    /// Takes `raw` as the document and hands it to the writer, in the background; a failure
    /// of the write itself comes back later through the writer's failures. Refused at once
    /// without a data folder or once the writer stopped. Without a writer (a test's data
    /// folder) it is written at once and its outcome returned.
    fn set(&mut self, raw: &str) -> Result<(), StoreError> {
        if self.profile.is_none() {
            return Err(unavailable());
        }
        let Some(writer) = &self.writer else {
            return self.write_waiting(raw, crate::writes::SAVE_BOUND);
        };
        let content: Arc<str> = Arc::from(raw);
        let (seen, bytes) = (Arc::clone(&self.seen), Arc::clone(&content));
        if !writer.submit(ProfileFile::Workbench, move |profile| {
            write_document(profile, &seen, bytes.as_bytes())
        }) {
            return Err(store_error(FsError::Io));
        }
        *lock(&self.known) = Known::Content(Some(content));
        Ok(())
    }
}

/// A [`FileStore`] for a save the user asks for ([`FileStore::waited`]): [`WorkbenchStore::set`]
/// waits for the write's outcome, at most `bound` (without one, it is a background save).
pub struct Waited<'a, D: Disk = RealDisk> {
    store: &'a mut FileStore<D>,
    bound: Option<Duration>,
}

impl<D: Disk> WorkbenchStore for Waited<'_, D> {
    fn get(&self) -> Result<Option<String>, String> {
        self.store.get()
    }

    fn holds(&self, expected: Option<&str>) -> Result<bool, String> {
        self.store.holds(expected)
    }

    fn set(&mut self, raw: &str) -> Result<(), StoreError> {
        match self.bound {
            Some(bound) => self.store.write_waiting(raw, bound),
            None => self.store.set(raw),
        }
    }
}

#[cfg(test)]
mod tests;
