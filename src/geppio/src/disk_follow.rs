//! What the window shows of the disk follows it: the files of the open documents
//! ([`crate::document_follow`]) and the folders of the Explorer's tree
//! ([`crate::explorer_follow`]). Each of the two says when something of its own is to be looked at,
//! looks, and takes what it found. Here is what they share: the watches ([`crate::disk_watch`]),
//! the timer, the window's activation and the end of a frame.
//!
//! - What is watched is derived in one place ([`Workbench::disk_follow`]) from the documents'
//!   evidence and the open project, whatever opened, saved, renamed or closed them.
//! - At rest there is no timer: one runs while something waits for its time.
//! - The window's activation has every open file looked at, and every folder that shows where the
//!   project is not watched; while it is, only the project's own folder and those that could not be
//!   read. A watch that ended starts again then.
use std::sync::Arc;
use std::time::Duration;

use geppio_core::document::registry::DocumentId;
use geppio_core::explorer::NodeId;
use geppio_core::explorer::follow::Millis;
use geppio_platform::watch::Reach;
use gpui::{Context, Task, Window};

use crate::disk_watch::{File, Folder, Watching};
use crate::explorer_follow::ExplorerFollow;
use crate::host_fs::frozen_identity;
use crate::signal::Signal;
use crate::workbench::Workbench;

/// The least time between two looks at everything because the window became active.
const LOOKED: Millis = 1_000;

/// What the window follows on the disk.
#[derive(Default)]
pub(crate) struct DiskFollow {
    watches: Vec<Watching>,
    /// What the watches were derived from: the file documents with their revisions, and the open
    /// project.
    from: (Vec<(DocumentId, u64)>, Option<NodeId>),
    /// A watch that ended is to start again.
    again: bool,
    /// The watches mark it; `listen` awaits it from the first watch on.
    signal: Arc<Signal>,
    listen: Option<Task<()>>,
    /// The timer in flight, and when it ends.
    armed: Option<(Millis, Task<()>)>,
    /// When the window's activation last had everything looked at.
    looked: Option<Millis>,
    /// The folders of the Explorer's tree. The open documents keep their own
    /// ([`crate::document_follow::DocumentFollow`]).
    pub(crate) tree: ExplorerFollow,
}

impl Workbench {
    /// Looks at the disk again each time the window becomes active.
    pub(crate) fn disk_follow_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.disk_look_again(cx);
            }
        })
        .detach();
    }

    /// Whether [`Self::disk_follow`] has something to do. Asked at each frame: it compares a
    /// few numbers and nothing else.
    fn disk_waits(&self, cx: &gpui::App) -> bool {
        let project = self.explorer.session().root().map(|root| root.id);
        let (documents, watched) = &self.disk.from;
        self.disk.again
            || *watched != project
            || !documents.iter().copied().eq(self.file_documents())
            || self.documents_wait(cx)
            || self.tree_waits()
    }

    /// Asked by the frame that is being drawn and `began` at that time of GeppUI's clock: its end
    /// does what waits for it, if anything does.
    pub(crate) fn disk_defer(&self, began: f64, window: &mut Window, cx: &mut Context<Self>) {
        if self.git_wants_drain() || self.disk_waits(cx) {
            #[cfg(test)]
            self.documents_draw(cx);
            cx.defer_in(window, move |this, _, cx| this.disk_drain(began, cx));
        }
    }

    /// What waited for the end of the frame that `began` then: how long it took, Git's next
    /// question, and the files and the folders there are now.
    fn disk_drain(&mut self, began: f64, cx: &mut Context<Self>) {
        self.documents_drawn(began, cx);
        self.git_drain(cx);
        self.disk_follow(cx);
    }

    /// Follows the files that the open documents have now and the folders that show, and looks at
    /// what was held back.
    fn disk_follow(&mut self, cx: &mut Context<Self>) {
        let project = self.explorer.session().root().map(|root| root.id);
        let place = self.explorer.project_place();
        // The project is known before its folder is: the next frame asks again.
        if project.is_some() && place.is_none() {
            return;
        }
        let now = disk_now(cx);
        let from = (self.file_documents().collect::<Vec<_>>(), project);
        let derives = self.disk.again || self.disk.from != from;
        // The folders that show are unknown to a watch that starts now.
        let renewed = derives && self.project_watch().is_none();
        if derives {
            let folder = place.as_ref().map(|(_, folder)| folder.as_str());
            self.disk_derive(&from.0, folder, now, cx);
            self.disk.from = from;
            self.disk.again = false;
        }
        self.tree_follow(renewed, now);
        self.disk_look_due(now, cx);
    }

    /// The open project's folder, to watch with everything in it.
    fn project_folder(&self) -> Option<Folder> {
        let (_, path, chain) = self.explorer.project_known()?;
        Some(Folder {
            path,
            identity: frozen_identity(&chain)?,
            reach: Reach::Subtree,
        })
    }

    /// The watch of the open project's folder, if it has one.
    pub(crate) fn project_watch(&self) -> Option<&Watching> {
        let folder = self.project_folder()?;
        let mut watches = self.disk.watches.iter();
        watches.find(|watch| *watch.folder() == folder)
    }

    /// The watches that the files of `documents` need, and the project's `folder`.
    fn disk_derive(
        &mut self,
        documents: &[(DocumentId, u64)],
        folder: Option<&str>,
        now: Millis,
        cx: &mut Context<Self>,
    ) {
        // The project's folder is watched for the tree, with or without an open file in it.
        let project = self.project_folder().map(|folder| (folder, Vec::new()));
        let mut wanted: Vec<(Folder, Vec<File>)> = project.into_iter().collect();
        for (folder, file) in self.documents_follow(documents, folder) {
            match wanted.iter_mut().find(|(own, _)| *own == folder) {
                Some((_, files)) => files.push(file),
                None => wanted.push((folder, vec![file])),
            }
        }
        let disk = &mut self.disk;
        // A watch that nothing needs ends here.
        let needed = |watch: &Watching| wanted.iter().any(|(folder, _)| folder == watch.folder());
        disk.watches.retain(needed);
        for (folder, files) in wanted {
            let held = disk.watches.iter().find(|own| *own.folder() == folder);
            if let Some(watch) = held {
                self.documents.follow.hear(watch.follow(files), now);
            } else {
                let watch = Watching::start(folder, files, disk.signal.clone());
                disk.watches.push(watch);
            }
        }
        if disk.listen.is_none() && !disk.watches.is_empty() {
            let signal = disk.signal.clone();
            disk.listen = Some(cx.spawn(async move |this, cx| {
                loop {
                    signal.wait().await;
                    if this.update(cx, |this, cx| this.disk_heard(cx)).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    /// A watch named documents or folders: a document is looked at once it is quiet, a folder soon
    /// after its first notice.
    fn disk_heard(&mut self, cx: &mut Context<Self>) {
        let now = disk_now(cx);
        for watch in &self.disk.watches {
            self.documents.follow.hear(watch.take(), now);
            for (id, names) in watch.take_changed() {
                self.disk.tree.hear(id, names, now);
            }
        }
        self.disk_look_due(now, cx);
    }

    /// The window became active: every open file is looked at, and every folder that shows where
    /// the project is not watched; while it is, only the project's own folder and those that could
    /// not be read. A watch that ended starts again.
    fn disk_look_again(&mut self, cx: &mut Context<Self>) {
        let now = disk_now(cx);
        let watched = self.project_watch().is_some_and(|watch| !watch.is_over());
        let disk = &mut self.disk;
        let nothing = self.documents.follow.is_empty() && disk.tree.is_empty();
        if nothing || disk.looked.is_some_and(|at| now < at + LOOKED) {
            return;
        }
        disk.looked = Some(now);
        disk.tree.activated(watched, now);
        self.documents.follow.activated(now);
        let watches = disk.watches.len();
        disk.watches.retain(|watch| !watch.is_over());
        disk.again |= disk.watches.len() < watches;
        self.disk_follow(cx);
        self.disk_look_due(now, cx);
    }

    /// Looks at the folders and the files that are due, and sets the timer for the next one. It
    /// follows every change of what one waits for.
    pub(crate) fn disk_look_due(&mut self, now: Millis, cx: &mut Context<Self>) {
        self.tree_look_due(now, cx);
        self.documents_look_due(now, cx);
        self.disk_arm(now, cx);
    }

    /// One timer, for the first file or folder that is due after `now`; one for later ends with
    /// it. A timer that ends before that stays, and sets the next one: hints that keep coming do
    /// not set one each.
    fn disk_arm(&mut self, now: Millis, cx: &mut Context<Self>) {
        let due = self.documents.follow.due().chain(self.disk.tree.due());
        let Some(at) = due.filter(|at| *at > now).min() else {
            return;
        };
        let armed = self.disk.armed.as_ref();
        if armed.is_some_and(|(armed, _)| *armed <= at) {
            return;
        }
        let timer = cx.spawn(async move |this, cx| {
            let wait = Duration::from_millis(at - now);
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.disk.armed = None;
                // The two clocks may differ by a little: what the timer was for is due.
                this.disk_look_due(disk_now(cx).max(at), cx);
            });
        });
        self.disk.armed = Some((at, timer));
    }
}

/// GeppUI's clock, which the view tests move, in whole milliseconds.
pub(crate) fn disk_now(cx: &gpui::App) -> Millis {
    geppui::now(cx).max(0.0) as Millis
}

/// Runs `f` once `gate` lets it, and gives what it found once `late` does: how a test holds back
/// what asks the disk. One task waits at a signal, so the documents and the tree have their own.
#[cfg(test)]
pub(crate) async fn held_back<R>(
    gate: Option<Arc<Signal>>,
    late: Option<Arc<Signal>>,
    f: impl FnOnce() -> R,
) -> R {
    if let Some(gate) = gate {
        gate.wait().await;
    }
    let found = f();
    if let Some(late) = late {
        late.wait().await;
    }
    found
}

/// What the test times takes `time`: the clock goes on by it.
#[cfg(test)]
pub(crate) fn lasts(time: Millis, cx: &mut gpui::App) {
    if time > 0 {
        let clock = &mut cx.global_mut::<geppui::Appearance>().clock;
        clock.drive(clock.now() + time as f64);
    }
}

#[cfg(test)]
impl DiskFollow {
    pub(crate) fn watches(&self) -> &[Watching] {
        &self.watches
    }
}
