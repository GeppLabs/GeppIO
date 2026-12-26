//! The window's side of the plugins' thread: it starts with the plugins the application has, and
//! while one was started, what the thread tells is taken here, at most once a frame, for the
//! plugins' areas ([`crate::areas`]); what is missing of them is noted in the diagnostics folder
//! ([`crate::plugins_told`]).
//!
//! The window is woken for what is to be acted on, and for what a plugin does in view: no widget of
//! a layout is a plugin's yet, so nothing of one is.

use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use geppio_app_core::plugins::{Over, Plugins, Report, RuntimeProblem, StartProblem};
use geppio_fs::{Disk, Profile, Writer};
use gpui::{App, AppContext, Context, Entity, IntoElement, Window};

use crate::areas::{self, Areas};
use crate::crash::now_seconds;
use crate::plugins_start::{self, Had};
use crate::plugins_told::Told;
use crate::signal::Signal;
use crate::workbench::Workbench;

/// The least time between two reports: a thread that tells something without end wakes the window
/// once a frame, not once for each.
const FRAME: Duration = Duration::from_millis(16);

/// The plugins' thread as the window and the end of the application hold it: clones share it.
#[derive(Clone, Default)]
pub struct PluginsHeld {
    pub(crate) thread: Plugins,
    told: Told,
}

impl PluginsHeld {
    /// Ends the thread and flushes `writer` ([`Plugins::leave`]), then notes what is told last,
    /// what the disk refused of the last writes with it, and what is in no note yet: by now the
    /// window's own task may be gone. All of it waits at most `within`, the note written on a
    /// thread of its own, since a disk may hold it, and only when some of that time is left.
    pub(crate) fn leave<D: Disk>(
        &self,
        profile: Option<&Profile<D>>,
        writer: Option<&Writer<D>>,
        within: Duration,
    ) {
        let from = Instant::now();
        self.thread.leave(writer, within);
        if !self.told.add(&self.thread.take()) {
            return;
        }
        let left = within.saturating_sub(from.elapsed());
        let Some(profile) = profile.cloned().filter(|_| !left.is_zero()) else {
            return;
        };
        let (told, (done, written)) = (self.told.clone(), channel());
        let note = move || {
            told.write(&profile.diagnostics(), now_seconds());
            let _ = done.send(());
        };
        let thread = std::thread::Builder::new().name("geppio-plugin-note".to_owned());
        if thread.spawn(note).is_ok() {
            let _ = written.recv_timeout(left);
        }
    }
}

/// The plugins as the window has them.
#[derive(Default)]
pub struct PluginsHere {
    pub(crate) held: PluginsHeld,
    /// Their areas; none while no plugin was started.
    pub(crate) areas: Option<Entity<Areas>>,
    drawing: areas::Drawing,
}

impl PluginsHere {
    /// What the window draws first of all for the areas, in each of its frames.
    pub(crate) fn frame(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<impl IntoElement + use<>> {
        self.areas.as_ref()?;
        Some(areas::frame(&self.drawing, window, cx))
    }
}

impl Workbench {
    /// Starts the plugins of `had`, and the task that takes what their thread tells. When none is
    /// to run there is neither.
    pub(crate) fn start_plugins(&mut self, had: &Had, window: &Window, cx: &mut Context<Self>) {
        if !had.runs() {
            return;
        }
        let locale = areas::locale(crate::i18n::choice(cx).locale());
        // Their grants are read only by who can write them, and what they keep would be lost.
        let folder = self.profile.clone().zip(self.writer().cloned());
        let why = match folder {
            None => "nothing can be written in the data folder",
            Some(folder) => {
                let thread = &self.plugins.held.thread;
                match plugins_start::start(thread, had.clone(), folder, locale) {
                    Ok(()) => {
                        // Nothing gives the application the files of a plugin yet, but its code.
                        let read: areas::ReadFiles = Arc::new(|_| None);
                        self.show_plugins(read, window, cx);
                        return self.follow_plugins(window, cx);
                    }
                    Err(StartProblem::Thread) => "the system made no thread for them",
                    Err(StartProblem::Running) => "an earlier start of them is not over",
                }
            }
        };
        let report = Report {
            over: Some(Over::NoRuntime(RuntimeProblem(why.to_owned()))),
            ..Report::default()
        };
        self.note_of_plugins(&report, cx);
    }

    /// Has areas for the plugins of the thread, whose files `read` reads.
    pub(crate) fn show_plugins(
        &mut self,
        read: areas::ReadFiles,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let plugins = self.plugins.held.thread.clone();
        let window = (window.window_handle(), self.plugins.drawing.clone());
        self.plugins.areas = Some(cx.new(|cx| Areas::new(plugins, read, window, cx)));
    }

    /// Takes what the plugins' thread tells until it is over: what is missing is noted, and the
    /// areas follow the rest.
    pub(crate) fn follow_plugins(&self, window: &Window, cx: &mut Context<Self>) {
        let changed = self.plugins.held.thread.changed();
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let take = || {
                let goes_on = this.update_in(cx, |this, window, cx| {
                    let report = this.plugins.held.thread.take();
                    this.note_of_plugins(&report, cx);
                    let goes_on = report.over.is_none();
                    if let Some(areas) = &this.plugins.areas {
                        areas.update(cx, |areas, cx| areas.follow(report, window, cx));
                    }
                    goes_on
                });
                goes_on.unwrap_or(false)
            };
            each_frame(&changed, take, || executor.timer(FRAME)).await;
        })
        .detach();
    }

    /// Notes what `report` says is missing, once each, off this thread.
    fn note_of_plugins(&self, report: &Report, cx: &App) {
        let told = &self.plugins.held.told;
        if !told.add(report) {
            return;
        }
        let Some(profile) = self.profile.clone() else {
            return;
        };
        let told = told.clone();
        let write = async move {
            told.write(&profile.diagnostics(), now_seconds());
        };
        cx.background_executor().spawn(write).detach();
    }
}

/// Calls `take` when `changed` is marked, and not again before `frame` is over, until it answers
/// that nothing more comes.
async fn each_frame<F: Future<Output = ()>>(
    changed: &Arc<Signal>,
    mut take: impl FnMut() -> bool,
    frame: impl Fn() -> F,
) {
    loop {
        changed.wait().await;
        if !take() {
            return;
        }
        frame().await;
    }
}

#[cfg(test)]
mod tests;
