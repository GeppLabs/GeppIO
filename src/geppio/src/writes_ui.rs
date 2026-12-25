//! The window's side of the writer ([`crate::writes`]): the failures shown as messages as they
//! come back, the flush when the window closes or the application quits, and the
//! Workbench's preference saves.
use geppio_fs::{FsError, Writer};
use gpui::Context;

use crate::i18n::Text;
use crate::workbench::Workbench;
use crate::writes::{EXIT_BOUND, writer};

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
        self.prefs.theme = geppui::appearance(cx).theme_name().as_str().into();
        // A failed write keeps the session usable; the next change retries.
        self.store_prefs().is_ok()
    }
    /// Shows each failed background write, as it comes back from the writer, as the message
    /// the same write showed when it ran on the spot (none for plugins' own data, which the
    /// plugin host reports itself).
    pub(crate) fn watch_write_failures(&mut self, cx: &mut Context<Self>) {
        let Some(failures) = self.writes.as_ref().map(|writes| writes.failures.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            while let Some(failure) = failures.next().await {
                let Some(message) = crate::writes::message(&failure) else {
                    continue;
                };
                let shown = this.update(cx, |this, cx| {
                    this.toasts.show(&Text::new(message), geppui::now(cx));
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
