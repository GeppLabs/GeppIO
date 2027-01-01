//! Opening a project's folder: the folder picker before it, and once a folder is open its
//! registration in the list of projects ([`crate::projects_fs`]).
//!
//! The registration starts once the Explorer has the folder, off the interface's thread: a slow
//! drive holds neither the window nor the Explorer. When the application ends first, the folder
//! is registered at its next opening.

use std::time::{SystemTime, UNIX_EPOCH};

use geppio_app_core::notifications::{Level, Notification};
use geppio_app_core::plugins::{Plugins, Viewers};
use geppio_app_core::questions;
use geppio_core::document::dialogs::MessageBox;
use geppio_core::document::recovery::controls;
use geppio_core::explorer::ExplorerError;
use geppio_plugin_host::Views;
use gpui::{App, Context, Global};

use super::{After, Closing, ExplorerUi, close_warns};
use crate::explorer_fs::{MemoryBridge, Op};
use crate::host_fs::{self, HostFs};
use crate::i18n::{Msg, Text};
use crate::projects_fs::{self, OpenedFolder, Problem, Projects};
use crate::workbench::Workbench;

/// The list of projects of the application.
struct Shared(Projects);

impl Global for Shared {}

/// A window's place in the list of the projects of its data folder. Every window with that data
/// folder has the same list, which the first of them makes.
pub(super) fn window_of(
    (profile, writer): crate::writes::Folder,
    cx: &mut App,
) -> projects_fs::Window {
    let shared = cx.try_global::<Shared>();
    let shared = shared.filter(|shared| shared.0.is_of(profile.as_ref()));
    if let Some(Shared(projects)) = shared {
        return projects.window();
    }
    let projects = Projects::new(profile, writer);
    let window = projects.window();
    cx.set_global(Shared(projects));
    window
}

/// The system's clock, in milliseconds since 1970-01-01 UTC.
fn now_ms() -> u64 {
    #[cfg(test)]
    if let Some(now) = staged::now() {
        return now;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(u64::MAX))
}

/// What a person who closes the window is told when the file still gives what they took away.
fn projects_not_saved() -> MessageBox {
    MessageBox {
        title: Msg::ProjectsTitle,
        message: Msg::ProjectsCloseNotSaved.into(),
        detail: Msg::ProjectsCloseNotSavedDetail.into(),
        buttons: &[Msg::CommonOk],
        default: 0,
        cancel: 0,
        warning: true,
    }
}

impl Workbench {
    /// "Abrir pasta" in the Explorer (`session.select`).
    pub(crate) fn open_project_folder(&mut self, cx: &mut Context<Self>) {
        self.select_project_folder(false, cx);
    }

    /// The folder picker, then the inspection off the UI thread. From the project popover
    /// ("Abrir projeto", "Trocar projeto"), a new root closes the popover and shows the
    /// Explorer in GeppIO Code (`WorkspaceControls.open` → `done`). Cancel keeps the folder.
    pub(crate) fn select_project_folder(&mut self, from_popover: bool, cx: &mut Context<Self>) {
        if self.explorer_disabled() || self.project.is_lent() {
            return;
        }
        self.explorer.busy = true;
        let picked = questions::pick_folder(self.automation.hooks.project.clone(), cx);
        cx.spawn(async move |this, cx| {
            let pick = picked.await;
            let _ = this.update(cx, |this, cx| match pick {
                // The picker is modal for the window only: Edit may have started meanwhile,
                // or the window may be closing; the pick is dropped (nothing opens or is
                // remembered) and a pending close goes on.
                Some(_) if this.editing() || this.explorer.closing != Closing::Open => {
                    this.explorer.busy = false;
                    this.explorer_resume_close(cx);
                    cx.notify();
                }
                Some(path) => {
                    // A path the Explorer cannot express as text is refused like its names.
                    let path = path
                        .to_str()
                        .map(str::to_owned)
                        .ok_or(ExplorerError::Unsupported);
                    let after = if from_popover {
                        After::Done
                    } else {
                        After::Nothing
                    };
                    this.explorer_start(Op::Select(path), after, cx);
                }
                None => {
                    this.explorer.busy = false;
                    if let Some(store) = this.project.store_mut() {
                        // A canceled picker only clears the message.
                        this.explorer
                            .update(None, |s| s.select(&mut MemoryBridge(store)));
                    }
                    this.explorer_resume_close(cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// An operation ended and the Explorer shows what it left: the folder it `opened` is
    /// registered in the background, and without a folder the window has no project.
    pub(super) fn explorer_project(
        &mut self,
        opened: Option<OpenedFolder>,
        cx: &mut Context<Self>,
    ) {
        let Some(opened) = opened else {
            if self.explorer.session.root().is_none() {
                self.explorer.project.closes();
            }
            return;
        };
        let registering = self.explorer.project.opens(opened, now_ms());
        #[cfg(test)]
        let gate = staged::gate();
        let registered = cx.background_executor().spawn(async move {
            #[cfg(test)]
            if let Some(gate) = gate {
                gate.wait().await;
            }
            let was_read = registering.run(&mut HostFs, host_fs::status, projects_fs::LOOK);
            (registering, was_read)
        });
        cx.spawn(async move |this, cx| {
            let (registering, was_read) = registered.await;
            let _ = this.update(cx, |this, cx| {
                this.projects_changed(was_read, cx);
                // Until here the application is busy with it.
                drop(registering);
                this.projects_done(cx);
            });
        })
        .detach();
    }

    /// Has the plugins of `plugins` see the projects that the person shared with each of `viewers`,
    /// now and as that changes. The views are made and the list is read off the interface's thread:
    /// until then a plugin that asks is told that there is no list yet.
    pub(crate) fn show_projects_to(&self, plugins: Plugins, viewers: Viewers, cx: &App) {
        // What a start before this one had them see is of the plugins of then.
        plugins.set_projects(Views::default());
        let projects = self.explorer.projects().clone();
        let show = async move {
            projects.show_to(plugins, viewers);
            projects.load();
        };
        cx.background_executor().spawn(show).detach();
    }

    /// Something that was done with the list is over: the window's folder has its project, also when it
    /// waited for a list, the person is told what they have to know of it, and a close that waited for
    /// it goes on.
    pub(crate) fn projects_done(&mut self, cx: &mut Context<Self>) {
        // The place in the list and the folder change in one update, so they are of one opening.
        if let Some(root) = self.project.folder().map(|folder| folder.root.id) {
            self.project.registered(root, self.explorer.project.id());
        }
        self.tell_project_problems(cx);
        self.explorer_resume_close(cx);
    }

    /// Whether the window closes only once the file of the list has what it still has to get, such as
    /// a trust that the person just took back, or at the close's deadline.
    pub(super) fn close_waits_for_projects(&mut self, cx: &mut Context<Self>) -> bool {
        let waits = self.explorer.projects().writing();
        if waits {
            self.explorer.closing = Closing::Listing;
            self.explorer_close_deadline(cx);
        }
        waits
    }

    /// The close is over but for what the person is told, and waits for nothing more. They are told
    /// of the session, unless it was `remembered` and nothing of it is in doubt, and then of what
    /// was taken away from a project and is not in the file. The window goes once they answered.
    /// Whether it may close now.
    pub(super) fn close_tells(&mut self, remembered: bool, cx: &mut Context<Self>) -> bool {
        let workspace = self.explorer.workspace.as_ref();
        let error = workspace.is_some_and(|status| status.error.is_some());
        let session = close_warns(remembered, error, self.explorer.profile_warning);
        if !session && self.explorer.projects().is_saved() {
            self.explorer.closing = Closing::Done;
            return true;
        }
        self.explorer.closing = Closing::Warning;
        let owner = geppio_platform::active_window();
        cx.spawn(async move |this, cx| {
            if session {
                questions::ask(cx, owner, controls::profile_dialog()).await;
            }
            // What was on its way may be there by now.
            let saved = this.read_with(cx, |this, _| this.explorer.projects().is_saved());
            if saved.is_ok_and(|saved| !saved) {
                questions::ask(cx, owner, projects_not_saved()).await;
            }
            let _ = this.update(cx, |this, cx| {
                this.explorer.closing = Closing::Done;
                this.explorer_close_window(cx);
            });
        })
        .detach();
        false
    }

    /// What the person has to know of the list goes to the bell. The window "Projects" shows it
    /// too.
    fn tell_project_problems(&mut self, cx: &mut Context<Self>) {
        while let Some(problem) = self.explorer.projects().take_problem() {
            let (subject, message) = match problem {
                Problem::Unreadable => ("projects-unreadable", Msg::ProjectsUnreadableNotice),
                Problem::RestrictionNotSaved => {
                    ("projects-restriction", Msg::ProjectsRestrictionNotSaved)
                }
            };
            let (title, text) = (Msg::ProjectsTitle, Text::new(message));
            let told = Notification::own(subject, Level::Warning, title, text, now_ms() as f64);
            self.panels.notifications.post(told);
            cx.notify();
        }
    }
}

impl ExplorerUi {
    /// The list of projects, one for all the windows of the data folder.
    pub(crate) fn projects(&self) -> &Projects {
        self.project.projects()
    }
}

/// What a test sets for its thread: the moment, and whether the registrations are held back as
/// they start.
#[cfg(test)]
mod staged {
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;

    use crate::signal::Signal;

    thread_local! {
        static GATE: RefCell<Option<Arc<Signal>>> = const { RefCell::new(None) };
        static NOW: Cell<Option<u64>> = const { Cell::new(None) };
    }

    pub(super) fn now() -> Option<u64> {
        NOW.get()
    }

    /// The folders open at `ms` from here on.
    pub(super) fn at(ms: u64) {
        NOW.set(Some(ms));
    }

    /// What the registrations wait for, until it is dropped.
    pub(super) struct Held(Arc<Signal>);

    impl Drop for Held {
        fn drop(&mut self) {
            GATE.take();
            self.0.notify();
        }
    }

    pub(super) fn gate() -> Option<Arc<Signal>> {
        GATE.with_borrow(Clone::clone)
    }

    pub(super) fn hold() -> Held {
        let signal = Arc::<Signal>::default();
        GATE.set(Some(signal.clone()));
        Held(signal)
    }
}

#[cfg(test)]
pub(super) mod tests;
