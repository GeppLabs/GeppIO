//! The application's side of the writer ([`geppio_fs::Writer`]): every write to the data
//! folder runs on the writer's thread, never on the interface's.
//!
//! - The preferences and the layout changes saved as they happen are background writes
//!   ([`submit`]): the interface hands over the bytes and goes on; a failure comes back through
//!   [`Writes::failures`] and is shown as the message the same write showed when it ran on the
//!   spot ([`message`]).
//! - The layout saves the user asks for wait for their outcome on the interface's thread, at
//!   most [`SAVE_BOUND`] ([`run_within`], `crate::layout_store`).
//! - The remembered project, the list of projects and the copies of drafts are written from
//!   threads that already run off the interface's and need the outcome: they wait for their
//!   job ([`run`]).
//! - Closing the window and quitting end the plugins' thread and flush what is queued, waiting
//!   at most [`EXIT_BOUND`] for both (`geppio_app_core::plugins::Plugins::leave`); the crash
//!   report waits at most [`CRASH_BOUND`] (`crate::crash`).
//!
//! This module holds no window code, so the file modules may use it; the window's side (the
//! failures shown as messages, the flush when the window closes) is `crate::writes_ui`.
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use geppio_fs::{
    Disk, Failure, Failures, FileName, FsError, Profile, ProfileFile, ProfileFolder, Witness,
    WriteKey, Writer,
};
use geppio_i18n::Msg;

/// How long closing the window or quitting waits for the plugins' thread (at most half of it)
/// and then for queued writes. Past it the process ends anyway: each file then holds its old or
/// its new content, and a staging file a write left is removed by the next start.
pub const EXIT_BOUND: Duration = Duration::from_secs(2);

/// How long the crash report waits for queued writes before it is written.
pub const CRASH_BOUND: Duration = Duration::from_secs(2);

/// How long a layout save the user asks for waits for its write, on the interface's thread.
/// Past it the save is reported as failed (`crate::layout_store`).
pub const SAVE_BOUND: Duration = Duration::from_secs(1);

/// The writer and the receiver of its failures.
#[derive(Clone)]
pub struct Writes {
    pub writer: Writer,
    pub failures: Arc<Failures>,
}

/// Two handles are equal when they are the same writer.
impl PartialEq for Writes {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.failures, &other.failures)
    }
}

impl std::fmt::Debug for Writes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writes")
            .field("writer", &self.writer)
            .finish_non_exhaustive()
    }
}

impl Writes {
    /// Starts the writer of `profile`; `None` when it cannot start (nothing is then written).
    pub fn start(profile: &Profile) -> Option<Self> {
        Writer::start(profile.clone())
            .ok()
            .map(|(writer, failures)| Self {
                writer,
                failures: Arc::new(failures),
            })
    }
}

/// Queues `job` for `key` on the writer. Without a writer it runs at once where `profile`
/// allows writes from this thread (a test's profile without a writer), and is refused
/// otherwise.
pub fn submit<D: Disk>(
    profile: &Profile<D>,
    writer: Option<&Writer<D>>,
    key: ProfileFile,
    job: impl FnOnce(&Profile<D>) -> Result<(), FsError> + Send + 'static,
) -> Result<(), FsError> {
    match writer {
        Some(writer) => {
            if writer.submit(key, job) {
                Ok(())
            } else {
                Err(FsError::Io)
            }
        }
        None if profile.may_write() => job(profile),
        None => Err(FsError::Refused),
    }
}

/// The writer of `writes`, if any (a free function, so a caller can borrow another field of
/// the same value mutably meanwhile).
pub fn writer(writes: &Option<Writes>) -> Option<&Writer> {
    writes.as_ref().map(|writes| &writes.writer)
}

/// Runs `job` for `key` on the writer and waits for its result, from a thread off the
/// interface's. Without a writer, as [`submit`].
pub fn run<D: Disk, T: Send + 'static>(
    profile: &Profile<D>,
    writer: Option<&Writer<D>>,
    key: ProfileFile,
    job: impl FnOnce(&Profile<D>) -> T + Send + 'static,
) -> Result<T, FsError> {
    match writer {
        Some(writer) => writer.run(key, job),
        None if profile.may_write() => Ok(job(profile)),
        None => Err(FsError::Refused),
    }
}

/// As [`run`], waiting at most `bound` ([`Writer::run_within`]): for the interface's thread,
/// which cannot wait longer. Past it the result is [`FsError::Unconfirmed`].
pub fn run_within<D: Disk, T: Send + 'static>(
    profile: &Profile<D>,
    writer: Option<&Writer<D>>,
    key: ProfileFile,
    bound: Duration,
    job: impl FnOnce(&Profile<D>) -> T + Send + 'static,
) -> Result<T, FsError> {
    match writer {
        Some(writer) => writer.run_within(key, bound, job),
        None if profile.may_write() => Ok(job(profile)),
        None => Err(FsError::Refused),
    }
}

/// Moves `file` aside while it is still `witness`, on the writer's thread: it is renamed to
/// `<name>.unrecognized-<ms>.<extension>` beside where it was, so all of it is kept, whatever its
/// size, and nothing is replaced. A new one can be written then where none is.
pub fn set_aside<D: Disk>(
    profile: &Profile<D>,
    file: ProfileFile,
    witness: &Witness,
) -> Result<(), FsError> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let stamp = now.map_or(0, |now| now.as_millis());
    let (name, extension) = file.name().split_once('.').unwrap_or((file.name(), "old"));
    let aside = FileName::new(&format!("{name}.unrecognized-{stamp}.{extension}"))?;
    profile.rename_to(file, witness, &aside, false)
}

/// The message of a background write that failed: the one the same write showed when it ran
/// on the spot. `None` for a write of plugins' permissions or own data: the plugin host tells how
/// these stand, and the window says so ([`crate::plugins_bell`]).
pub fn message(failure: &Failure) -> Option<Msg> {
    match (&failure.key, failure.error) {
        // The plugin host tells these itself (`geppio_app_core::plugins::Report`).
        (WriteKey::InFolder(ProfileFolder::PluginData, _), _)
        | (WriteKey::File(ProfileFile::PluginGrants), _) => None,
        (WriteKey::File(ProfileFile::Preferences), _) => Some(Msg::SettingsPreferenceSessionOnly),
        (_, FsError::Changed) => Some(Msg::EditSaveConflict),
        _ => Some(Msg::EditSaveFailed),
    }
}

/// The data folder and its writer, as the features that keep files there receive them.
pub type Folder = (Option<Profile>, Option<Writer>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_show_the_message_their_write_showed() {
        let failure = |key: ProfileFile, error| {
            message(&Failure {
                key: key.into(),
                error,
            })
        };
        assert_eq!(
            failure(ProfileFile::Preferences, FsError::Io),
            Some(Msg::SettingsPreferenceSessionOnly)
        );
        assert_eq!(
            failure(ProfileFile::Workbench, FsError::Changed),
            Some(Msg::EditSaveConflict)
        );
        assert_eq!(
            failure(ProfileFile::Workbench, FsError::Unconfirmed),
            Some(Msg::EditSaveFailed)
        );
        // A plugin's data: the plugin host reports it, not the editor's save messages.
        let data = geppio_fs::FileName::new("data.json").unwrap();
        assert_eq!(
            message(&Failure {
                key: WriteKey::InFolder(ProfileFolder::PluginData, data),
                error: FsError::Changed,
            }),
            None
        );
    }

    #[test]
    fn a_failed_save_of_the_grants_shows_no_editor_message() {
        for error in [FsError::Io, FsError::Changed, FsError::Unconfirmed] {
            let key = ProfileFile::PluginGrants.into();
            assert_eq!(message(&Failure { key, error }), None);
        }
    }
}
