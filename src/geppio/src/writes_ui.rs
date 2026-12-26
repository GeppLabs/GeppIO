//! The window's side of the writer ([`crate::writes`]): the failures shown as messages as they
//! come back, the end of the plugins' thread and the flush when the window closes or the
//! application quits, and the Workbench's preference saves.
use geppio_fs::{FsError, Profile, Writer};
use gpui::Context;

use crate::i18n::Text;
use crate::options::Options;
use crate::plugins_ui::PluginsHeld;
use crate::workbench::Workbench;
use crate::writes::{EXIT_BOUND, writer};

/// Ends the plugins' thread, then flushes the writes, when the window `window` closes and when
/// the application quits, waiting at most [`EXIT_BOUND`] each time for both, before the process
/// ends. Without a data folder there is nothing to flush, and the thread is ended all the same.
pub fn flush_on_exit(
    profile: Option<Profile>,
    writer: Option<Writer>,
    plugins: PluginsHeld,
    window: gpui::WindowId,
    cx: &mut gpui::App,
) {
    let leave = move || plugins.leave(profile.as_ref(), writer.as_ref(), EXIT_BOUND);
    let closing = leave.clone();
    cx.on_window_closed(move |_, id| {
        if id == window {
            closing();
        }
    })
    .detach();
    cx.on_app_quit(move |_| {
        leave();
        async {}
    })
    .detach();
}

impl Workbench {
    /// Shows the writer's failures as they come back; ends the plugins' thread and flushes the
    /// writes when this window closes or the application quits. With both seen to, the plugins the
    /// application has start.
    pub(crate) fn serve_writes(
        &mut self,
        options: &Options,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let (profile, writer) = (self.profile.clone(), writer(&self.writes).cloned());
        let (plugins, id) = (
            self.plugins.held.clone(),
            window.window_handle().window_id(),
        );
        flush_on_exit(profile, writer, plugins, id, cx);
        self.watch_write_failures(cx);
        self.start_plugins(&options.plugins, window, cx);
    }

    /// Writes preferences.json; false when the write failed (the session keeps the value).
    pub(crate) fn save_prefs(&mut self, cx: &gpui::App) -> bool {
        self.prefs.theme = geppui::appearance(cx).theme_name().as_str().into();
        // A failed write keeps the session usable; the next change retries.
        self.store_prefs().is_ok()
    }
    /// Shows each failed background write, as it comes back from the writer, as the message
    /// the same write showed when it ran on the spot (none for plugins' grants and own data,
    /// which the plugin host reports itself).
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

    /// Whether a write is queued or in progress: the writer's, a copy of drafts (one waiting for
    /// its timer included), or a folder on its way to the list of projects.
    pub(crate) fn writing(&self) -> bool {
        self.writer().is_some_and(geppio_fs::Writer::busy)
            || self.documents.recovery.working()
            || self.explorer.projects().registering()
    }

    /// Writes the preferences through the writer (in the background).
    pub(crate) fn store_prefs(&mut self) -> Result<(), FsError> {
        self.prefs.save(self.profile.as_ref(), writer(&self.writes))
    }
}
