//! The application's side of the writer ([`geppio_fs::Writer`]): every write to the data
//! folder runs on the writer's thread, never on the interface's.
//!
//! - The preferences and the layout changes saved as they happen are background writes
//!   ([`submit`]): the interface hands over the bytes and goes on; a failure comes back through
//!   [`Writes::failures`] and is shown as the message the same write showed when it ran on the
//!   spot ([`message`]).
//! - The layout saves the user asks for wait for their outcome on the interface's thread, at
//!   most [`SAVE_BOUND`] ([`run_within`], `crate::layout_store`).
//! - The remembered project and the copies of drafts are written from threads that already
//!   run off the interface's and need the outcome: they wait for their job ([`run`]).
//! - Closing the window and quitting flush what is queued, waiting at most [`EXIT_BOUND`]; the
//!   crash report waits at most [`CRASH_BOUND`] (`crate::crash`).
use std::sync::Arc;
use std::time::Duration;

use geppio_fs::{Disk, Failure, Failures, FsError, Profile, ProfileFile, Writer};

use gpui::Context;

use crate::i18n::{Msg, Text};
use crate::workbench::Workbench;

/// How long closing the window or quitting waits for queued writes. Past it the process ends
/// anyway: each file then holds its old or its new content, and a staging file a write left
/// is removed by the next start.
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

/// The message of a background write that failed: the one the same write showed when it ran
/// on the spot.
pub fn message(failure: &Failure) -> Msg {
    match (failure.key, failure.error) {
        (ProfileFile::Preferences, _) => Msg::SettingsPreferenceSessionOnly,
        (_, FsError::Changed) => Msg::EditSaveConflict,
        _ => Msg::EditSaveFailed,
    }
}

/// The data folder and its writer, as the features that keep files there receive them.
pub type Folder = (Option<Profile>, Option<Writer>);

/// Flushes the writes when the window `window` closes and when the application quits, waiting
/// at most [`EXIT_BOUND`] each time, before the process ends.
pub fn flush_on_exit(writer: Option<Writer>, window: gpui::WindowId, cx: &mut gpui::App) {
    let Some(writer) = writer else {
        return;
    };
    let closing = writer.clone();
    cx.on_window_closed(move |_, id| {
        if id == window {
            closing.flush(EXIT_BOUND);
        }
    })
    .detach();
    cx.on_app_quit(move |_| {
        writer.flush(EXIT_BOUND);
        async {}
    })
    .detach();
}

impl Workbench {
    /// Shows the writer's failures as they come back and flushes the writes when this window
    /// closes or the application quits.
    pub(crate) fn serve_writes(&mut self, window: gpui::WindowId, cx: &mut Context<Self>) {
        flush_on_exit(writer(&self.writes).cloned(), window, cx);
        self.watch_write_failures(cx);
    }

    /// Writes preferences.json; false when the write failed (the session keeps the value).
    pub(crate) fn save_prefs(&mut self, cx: &gpui::App) -> bool {
        self.prefs.theme = geppui::theme(cx).name.as_str().into();
        // A failed write keeps the session usable; the next change retries.
        self.store_prefs().is_ok()
    }
    /// Shows each failed background write, as it comes back from the writer, as the message
    /// the same write showed when it ran on the spot.
    pub(crate) fn watch_write_failures(&mut self, cx: &mut Context<Self>) {
        let Some(failures) = self.writes.as_ref().map(|writes| writes.failures.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            while let Some(failure) = failures.next().await {
                let shown = this.update(cx, |this, cx| {
                    let message = Text::new(crate::writes::message(&failure));
                    this.edit.toast(&message, geppui::now(cx));
                    cx.notify();
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// The writer the data folder's writes run on.
    pub(crate) fn writer(&self) -> Option<&geppio_fs::Writer> {
        self.writes.as_ref().map(|writes| &writes.writer)
    }

    /// Whether a write is queued or in progress: the writer's, or a copy of drafts (one
    /// waiting for its timer included).
    pub(crate) fn writing(&self) -> bool {
        self.writer().is_some_and(geppio_fs::Writer::busy) || self.documents.recovery.working()
    }

    /// Writes the preferences through the writer (in the background).
    pub(crate) fn store_prefs(&mut self) -> Result<(), FsError> {
        self.prefs.save(self.profile.as_ref(), writer(&self.writes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_show_the_message_their_write_showed() {
        let failure = |key, error| message(&Failure { key, error });
        assert_eq!(
            failure(ProfileFile::Preferences, FsError::Io),
            Msg::SettingsPreferenceSessionOnly
        );
        assert_eq!(
            failure(ProfileFile::Workbench, FsError::Changed),
            Msg::EditSaveConflict
        );
        assert_eq!(
            failure(ProfileFile::Workbench, FsError::Unconfirmed),
            Msg::EditSaveFailed
        );
    }
}
