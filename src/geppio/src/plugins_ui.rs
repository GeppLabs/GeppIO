//! The window's side of the plugins' thread: it starts with the plugins the application has, and
//! while one was started, what the thread tells is taken here, at most once a frame, for the
//! plugins' areas ([`crate::areas`]); what is missing of them is told to the person
//! ([`crate::plugins_bell`]) and noted in the diagnostics folder
//! ([`crate::plugins_told`]).
//!
//! The window is woken for what is to be acted on, and for what a plugin does in view.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use geppio_app_core::plugins::{
    Over, Plugins, Report, RuntimeProblem, StartProblem, Viewers, listed_as,
};
use geppio_app_core::protected::Choosable;
use geppio_core::projects::PluginInstallation;
use geppio_fs::{Disk, Profile, Writer};
use geppio_plugin_api::LocalText;
use geppio_plugin_host::broker::Placement;
use gpui::{App, AppContext, Context, Entity, FocusHandle, IntoElement, SharedString, Window};

use crate::areas::{self, AreaKey, Areas, Files, Known, ListChanged, Placed, Seen, ShowAsked, Why};
use crate::automation::Shown;
use crate::crash::now_seconds;
use crate::plugins_bell::PluginsBell;
use crate::plugins_start::{self, Had};
use crate::plugins_told::Told;
use crate::projects_fs::Projects;
use crate::regions::SidebarMode;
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
    /// Where the window last said that they are.
    placed: Placed,
    /// Every one that is installed, the disabled ones with them.
    installed: Vec<Offered>,
    /// The window did not take the last list of their widgets: the person was dragging something.
    pub(crate) owes_list: bool,
    /// What is around each of them in its frame: one for each widget that was in a frame since the
    /// window opened, so no more than the installed plugins have declared.
    around: BTreeMap<AreaKey, Around>,
    /// The plugins that GeppIO has, for what the place of a widget says that nobody lists.
    pub(crate) known: Vec<Known>,
    /// What the person is told of them.
    bell: PluginsBell,
}

/// What is around an area in its frame.
#[derive(Clone)]
pub(crate) struct Around {
    pub(crate) focus: FocusHandle,
    /// The id of what its place says while nothing of its plugin shows there. It is made of a number
    /// of its own, never of a name that a plugin gives: two of them may give the same.
    pub(crate) notice: SharedString,
}

/// A plugin with which a project may be shared.
struct Offered {
    installation: PluginInstallation,
    name: LocalText,
    /// Whether it was installed before this start.
    known: bool,
}

impl PluginsHere {
    /// The plugins that the person can choose to see a project of `projects`, each by its name in
    /// the language of `cx`: not one whose id the list may still have of another.
    pub(crate) fn to_choose(&self, projects: &Projects, cx: &App) -> Vec<Choosable> {
        let locale = areas::locale(crate::i18n::choice(cx).locale());
        let offered = self.installed.iter();
        let offered = offered.filter(|one| one.known || projects.may_share_with(&one.installation));
        let choosable = offered.map(|one| Choosable {
            installation: one.installation.clone(),
            name: one.name.get(locale).to_owned(),
        });
        choosable.collect()
    }

    /// What the window draws first of all for the areas, in each of its frames.
    pub(crate) fn frame(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<impl IntoElement + use<>> {
        self.areas.as_ref()?;
        Some(areas::frame(&self.drawing, window, cx))
    }

    /// What is around the area `key` in its frame.
    pub(crate) fn around(&mut self, key: &AreaKey, cx: &App) -> Around {
        let number = self.around.len() + 1;
        let around = self.around.entry(key.clone());
        let around = around.or_insert_with(|| Around {
            focus: cx.focus_handle(),
            notice: format!("plugin-notice-{number}").into(),
        });
        around.clone()
    }

    /// Why the layout's widget of the type `type_id`, which is a plugin's, is not listed.
    pub(crate) fn why_missing(&self, type_id: &str, cx: &App) -> Why {
        let Some(known) = Known::find(&self.known, type_id) else {
            return Why::NotInstalled;
        };
        match &self.areas {
            Some(areas) => areas.read(cx).why_missing(known, type_id),
            None => known.untold(false, false),
        }
    }
}

impl Workbench {
    /// Starts the plugins of `had`, and the task that takes what their thread tells; each of them
    /// sees the projects that the person shared with it. When none is to run there is none of this,
    /// and the list of projects is not read for it; the window knows all the same which there are.
    pub(crate) fn start_plugins(&mut self, had: &Had, window: &Window, cx: &mut Context<Self>) {
        self.have_plugins(had);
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
                // Before there is a host: it has no views of before to begin with.
                let installed = had.installed.iter().map(|one| &one.installation);
                let viewers = Viewers::new(installed, &had.known);
                self.show_projects_to(thread.clone(), viewers, cx);
                match plugins_start::start(thread, had.clone(), folder, locale) {
                    Ok(()) => {
                        self.show_plugins(files_of(had), window, cx);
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
        self.tell_of_plugins(&report, cx);
    }

    /// The window knows which plugins there are, by which names to tell of them, and with which a
    /// project may be shared.
    pub(crate) fn have_plugins(&mut self, had: &Had) {
        self.plugins.known = Known::of(had);
        self.plugins.bell = PluginsBell::of(had);
        let known = had.known.all().unwrap_or_default();
        let offered = had.installed.iter().filter_map(|one| {
            Some(Offered {
                installation: listed_as(&one.installation)?,
                name: one.manifest.name().clone(),
                known: known.contains(&one.installation),
            })
        });
        self.plugins.installed = offered.collect();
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
        let areas = cx.new(|cx| Areas::new(plugins, read, window, cx));
        #[cfg(any(test, feature = "automation"))]
        areas.update(cx, |areas, _| {
            areas.paints = self.automation.paints.clone();
        });
        cx.subscribe(&areas, |wb, _, _: &ListChanged, cx| wb.list_plugins(cx))
            .detach();
        cx.subscribe(&areas, |wb, _, asked: &ShowAsked, cx| {
            wb.brings_into_view(asked, cx);
        })
        .detach();
        self.plugins.areas = Some(areas);
    }

    /// Tells the areas where the scene has them, once the frame that is being drawn is drawn, or at
    /// once when none is, and only when that moved; gives the height of the Sidebar's widgets in it.
    /// It is asked in each frame, and as the window is minimised or shows again: a minimised one
    /// draws none.
    pub(crate) fn follow_scene(&mut self, window: &Window, cx: &mut Context<Self>) -> f32 {
        let (_, frames, sidebar_world) = self.scene();
        let Some(areas) = self.plugins.areas.clone() else {
            return sidebar_world;
        };
        let dragging = self.dragging();
        if self.plugins.owes_list && !dragging {
            cx.defer_in(window, |wb, _, cx| wb.list_plugins(cx));
        }
        let maximized = self.maximized_surface().map(str::to_owned);
        let seen = Seen {
            minimised: self.disk.hidden,
            code: self.code_active(),
            editing: self.editing(),
            dragging,
            sidebar: self.regions.mode() != SidebarMode::Hidden,
            bottom: self.regions.shown_bottom() > 0.0,
            maximized: maximized.as_deref(),
        };
        if let Some((placements, locked)) = self.plugins.placed.moved(seen, &frames) {
            let placements = placements.clone();
            if placements.values().any(|at| *at == Placement::Shown) {
                self.automation.shown(Shown::Plugin);
            }
            cx.defer_in(window, move |_, _, cx| {
                areas.update(cx, |areas, cx| {
                    areas.lock(locked, cx);
                    areas.want(&placements, cx);
                });
            });
        }
        sidebar_world
    }

    /// Takes what the plugins' thread tells until it is over: what is missing is told and noted, and
    /// the areas follow the rest.
    pub(crate) fn follow_plugins(&self, window: &Window, cx: &mut Context<Self>) {
        let changed = self.plugins.held.thread.changed();
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let take = || {
                let goes_on = this.update_in(cx, |this, window, cx| {
                    let report = this.plugins.held.thread.take();
                    this.tell_of_plugins(&report, cx);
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

    /// What the test build says of the plugins' areas ([`Areas::traced`]); null without a plugin.
    #[cfg(any(test, feature = "automation"))]
    pub(crate) fn trace_plugins(&self, cx: &App) -> serde_json::Value {
        let areas = self.plugins.areas.as_ref();
        areas.map_or(serde_json::Value::Null, |areas| areas.read(cx).traced())
    }

    /// Tells the person what `report` says is missing, or no longer is, and notes it.
    pub(crate) fn tell_of_plugins(&mut self, report: &Report, cx: &mut Context<Self>) {
        self.note_of_plugins(report, cx);
        let locale = areas::locale(crate::i18n::choice(cx).locale());
        let (bell, told) = (&mut self.plugins.bell, PluginsBell::is_for(report));
        if told {
            let at = now_seconds() as f64 * 1_000.0;
            bell.follow(report, &mut self.panels.notifications, locale, at);
        }
        // Also with a report that has nothing for the list: something may have waited for one.
        let said = bell.says(&mut self.toasts, locale, geppui::now(cx));
        if told || said {
            cx.notify();
        }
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

/// What reads the files of the plugins of `had`, which are in memory already.
pub(crate) fn files_of(had: &Had) -> areas::ReadFiles {
    let had = had.clone();
    Arc::new(move |of| {
        let mut installed = had.installed.iter().enumerate();
        let (place, one) = installed.find(|(_, one)| one.installation.id() == of)?;
        let files = Arc::clone(had.files.get(&of)?);
        let own = (&one.installation, &one.manifest);
        Files::of(place, own, Arc::new(move |path| files.get(path).cloned()))
    })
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
