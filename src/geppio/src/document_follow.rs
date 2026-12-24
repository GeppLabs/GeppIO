//! Open documents follow their files: a program that changes a file of an open tab is seen.
//! The rules, and when a file is looked at, are [`Follow`]'s; [`crate::disk_watch`] says that a
//! file may have changed; [`disk`] looks at it and reads it. Here an answer meets the window.
//!
//! - Nothing here locks an editor or starts an operation: the person goes on typing while a
//!   file is looked at and read.
//! - An answer is applied in the update that compares it with the document as it is then. It is
//!   dropped, and the file looked at again, when the document has another confirmed text by
//!   then, or while something holds it ([`Workbench::disk_holds`]): an operation, Edit, the
//!   window's close, or text that its input method has not finished.
//! - **What the person typed is never replaced**: [`Follow::read`] decides, from the draft of
//!   that same update.
//! - At rest there is no timer: one runs while a file waits to be looked at ([`Follow::due`]).
//! - What an answer costs this thread is measured: its application, and the first frame after a
//!   text was taken, where a long text costs the most. The next text waits by that
//!   ([`Follow::took`]).
//! - The window's activation looks at every open file once: it covers what no watch reports
//!   (a program that keeps the file open, a drive that reports nothing).
//! - Neither Git nor the Explorer is told: these are not writes of the application.
//! - When a file and its tab both changed, the person chooses ([`conflict`]).
//!
//! What is followed is derived from the documents' evidence in one place
//! ([`Workbench::disk_follow`]), whatever opened, saved, renamed or closed them.
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use geppio_core::document::codec::{Decoded, DocumentError};
use geppio_core::document::follow::{Facts, Follow, Found, Millis, Seen, Step};
use geppio_core::document::registry::{self, Document, DocumentId};
use geppio_core::explorer::NodeId;
use geppio_fs::path::native as paths;
use geppio_platform::watch::Reach;
use gpui::{Context, Task, Window};

use crate::disk_watch::{File, Folder, Watching};
use crate::document_fs::{self, Evidence};
use crate::host_fs::frozen_identity;
use crate::i18n::{Msg, Text};
use crate::signal::Signal;
use crate::workbench::Workbench;

mod conflict;
mod disk;

use conflict::Conflict;
use disk::{Reading, Version};
pub(crate) use disk::{gone, save_known};

/// The least time between two looks at every open file because the window became active.
const LOOKED: Millis = 1_000;

/// One document that follows its file.
#[derive(Default)]
struct Followed {
    /// The text on the disk that the person has not chosen for or against.
    conflict: Option<Conflict>,
    follow: Follow,
    /// Its file is being looked at or read.
    looking: bool,
    /// It took a text, and no frame was drawn since.
    fresh: bool,
    /// The document's revision that the rules know.
    revision: u64,
}

impl Followed {
    /// The rules, for the document at `revision`: another one than they know has another
    /// confirmed text or another file, and what earlier answers left is about the old one.
    fn at(&mut self, revision: u64) -> &mut Follow {
        if self.revision != revision {
            self.revision = revision;
            self.conflict = None;
            self.follow.renewed();
        }
        &mut self.follow
    }
}

/// A document's revision, and what the rules ask about it.
fn facts_of(document: &Document) -> (u64, Facts) {
    let facts = Facts {
        dirty: document.dirty(),
        uncertain: document.uncertain,
    };
    (document.revision, facts)
}

/// The window's side of the open documents that follow their files.
#[derive(Default)]
pub(crate) struct DocumentFollow {
    files: HashMap<DocumentId, Followed>,
    watches: Vec<Watching>,
    /// What the files and the watches above were derived from: the file documents with their
    /// revisions, and the open project.
    from: (Vec<(DocumentId, u64)>, Option<NodeId>),
    /// A watch that ended is to start again.
    again: bool,
    /// The watches mark it; `listen` awaits it from the first watch on.
    signal: Arc<Signal>,
    listen: Option<Task<()>>,
    /// When the timer in flight ends.
    armed: Option<Millis>,
    /// The files that are due while something holds their documents: each is looked at when its
    /// document is free.
    held: Vec<DocumentId>,
    /// When the window's activation last looked at every file.
    looked: Option<Millis>,
    /// How many texts the person was asked about: the last one's number ([`Conflict`]).
    asked: u64,
    #[cfg(test)]
    pub(crate) tests: Tests,
}

impl DocumentFollow {
    /// Runs `f` off the interface's thread.
    fn spawn<R: Send + 'static>(
        &self,
        cx: &mut Context<Workbench>,
        f: impl FnOnce() -> R + Send + 'static,
    ) -> Task<R> {
        #[cfg(test)]
        let (gate, late) = (self.tests.gate.clone(), self.tests.late.clone());
        cx.background_executor().spawn(async move {
            #[cfg(test)]
            if let Some(gate) = gate {
                gate.wait().await;
            }
            let answer = f();
            #[cfg(test)]
            if let Some(late) = late {
                late.wait().await;
            }
            answer
        })
    }
}

/// The folder to watch for the file that `evidence` describes, and the file's path below it:
/// the open project's folder with everything in it when the file is inside `project`, else the
/// file's own folder ([`crate::disk_watch`] says why). The folder is the one the document was
/// opened in, by its identity.
fn place_of(evidence: &Evidence, project: Option<&str>) -> Option<(Folder, String)> {
    let inside = project.and_then(|folder| {
        let names = document_fs::names_below(folder, &evidence.path)?;
        Some((folder, names, Reach::Subtree))
    });
    let (folder, names, reach) = match inside {
        Some(inside) => inside,
        None => {
            let name = paths::basename(&evidence.path).to_owned();
            (paths::parent(&evidence.path)?, vec![name], Reach::Folder)
        }
    };
    // The chain has the file first, then each folder above it.
    let above = (evidence.chain.splitn(names.len() + 1, '/')).nth(names.len())?;
    let folder = Folder {
        path: folder.to_owned(),
        identity: frozen_identity(above)?,
        reach,
    };
    Some((folder, names.join("\\")))
}

impl Workbench {
    /// Looks at the open files again each time the window becomes active.
    pub(crate) fn documents_follow_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.disk_look_again(cx);
            }
        })
        .detach();
    }

    /// The documents that have a file, each with the revision of its last confirmed text.
    fn file_documents(&self) -> impl Iterator<Item = (DocumentId, u64)> {
        let documents = self.documents.registry.documents().iter();
        let files = documents.filter(|document| !document.untitled);
        files.map(|document| (document.id, document.revision))
    }

    /// Whether nothing may touch the document `id` now: an operation holds the documents, or an
    /// editor shows text that its input method has not finished. That text counts as typed,
    /// even while the draft is still what the disk holds.
    fn disk_holds(&self, id: DocumentId, cx: &gpui::App) -> bool {
        let editor = self.documents.any_view(id);
        self.documents_disabled()
            || editor.is_some_and(|editor| editor.read(cx).document().composing())
    }

    /// Whether [`Self::disk_follow`] has something to do. Asked at each frame: it compares a
    /// few numbers and nothing else.
    fn disk_waits(&self, cx: &gpui::App) -> bool {
        let follow = &self.documents.follow;
        let project = self.explorer.session().root().map(|root| root.id);
        follow.again
            || follow.files.values().any(|file| file.fresh)
            || follow.held.iter().any(|id| !self.disk_holds(*id, cx))
            || follow.from.1 != project
            || !follow.from.0.iter().copied().eq(self.file_documents())
    }

    /// Asked by the frame that is being drawn and `began` at that time of GeppUI's clock: its end
    /// does what waits for it, if anything does.
    pub(crate) fn disk_defer(&self, began: f64, window: &mut Window, cx: &mut Context<Self>) {
        if self.git_wants_drain() || self.disk_waits(cx) {
            #[cfg(test)]
            self.disk_draws(cx);
            cx.defer_in(window, move |this, _, cx| this.disk_drain(began, cx));
        }
    }

    /// What waited for the end of the frame that `began` then: how long it took, Git's next
    /// question, and the files the documents have now.
    fn disk_drain(&mut self, began: f64, cx: &mut Context<Self>) {
        self.disk_drawn(began, cx);
        self.git_drain(cx);
        self.disk_follow(cx);
    }

    /// The frame that `began` then is drawn: its time counts for each text it was the first to
    /// have.
    fn disk_drawn(&mut self, began: f64, cx: &Context<Self>) {
        let time = (geppui::now(cx) - began).max(0.0) as Millis;
        for file in self.documents.follow.files.values_mut() {
            if std::mem::take(&mut file.fresh) {
                file.follow.took(time);
            }
        }
    }

    /// The frame that is being drawn takes as long as the test says, if it is the first one with
    /// a text.
    #[cfg(test)]
    fn disk_draws(&self, cx: &mut Context<Self>) {
        let follow = &self.documents.follow;
        if follow.files.values().any(|file| file.fresh) {
            Tests::lasts(follow.tests.drawing, cx);
        }
    }

    /// Follows the files that the open documents have now, and looks at what was held back.
    fn disk_follow(&mut self, cx: &mut Context<Self>) {
        let project = self.explorer.session().root().map(|root| root.id);
        let place = self.explorer.project_place();
        // The project is known before its folder is: the next frame asks again.
        if project.is_some() && place.is_none() {
            return;
        }
        let now = disk_now(cx);
        let from = (self.file_documents().collect::<Vec<_>>(), project);
        if self.documents.follow.again || self.documents.follow.from != from {
            let folder = place.as_ref().map(|(_, folder)| folder.as_str());
            self.disk_derive(&from.0, folder, now, cx);
            self.documents.follow.from = from;
            self.documents.follow.again = false;
        }
        self.disk_look_due(now, cx);
    }

    /// The files and the watches of `documents`, with the project's `folder`.
    fn disk_derive(
        &mut self,
        documents: &[(DocumentId, u64)],
        folder: Option<&str>,
        now: Millis,
        cx: &mut Context<Self>,
    ) {
        let evidence = &self.documents.evidence;
        let follow = &mut self.documents.follow;
        let known = |id: &DocumentId| documents.iter().any(|(own, _)| own == id);
        follow.files.retain(|id, _| known(id));
        let mut wanted: Vec<(Folder, Vec<File>)> = Vec::new();
        for &(id, revision) in documents {
            follow.files.entry(id).or_default().at(revision);
            let place = evidence.get(&id).and_then(|file| place_of(file, folder));
            let Some((folder, path)) = place else {
                continue;
            };
            match wanted.iter_mut().find(|(own, _)| *own == folder) {
                Some((_, files)) => files.push((id, path)),
                None => wanted.push((folder, vec![(id, path)])),
            }
        }
        // A watch that no document needs ends here.
        let needed = |watch: &Watching| wanted.iter().any(|(folder, _)| folder == watch.folder());
        follow.watches.retain(needed);
        for (folder, files) in wanted {
            let held = follow.watches.iter().find(|own| *own.folder() == folder);
            let Some(watch) = held else {
                let watch = Watching::start(folder, files, follow.signal.clone());
                follow.watches.push(watch);
                continue;
            };
            for id in watch.follow(files) {
                if let Some(file) = follow.files.get_mut(&id) {
                    file.follow.hint(now);
                }
            }
        }
        if follow.listen.is_none() && !follow.watches.is_empty() {
            let signal = follow.signal.clone();
            follow.listen = Some(cx.spawn(async move |this, cx| {
                loop {
                    signal.wait().await;
                    if this.update(cx, |this, cx| this.disk_heard(cx)).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    /// A watch named documents: their files are looked at once they are quiet.
    fn disk_heard(&mut self, cx: &mut Context<Self>) {
        let now = disk_now(cx);
        let follow = &mut self.documents.follow;
        for id in follow.watches.iter().flat_map(Watching::take) {
            if let Some(file) = follow.files.get_mut(&id) {
                file.follow.hint(now);
            }
        }
        self.disk_look_due(now, cx);
    }

    /// The person changed the text of the document `id`: a text that waits for its turn there is
    /// asked about now.
    pub(crate) fn disk_typed(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let now = disk_now(cx);
        let file = self.documents.follow.files.get_mut(&id);
        if file.is_some_and(|file| file.follow.typed(now)) {
            self.disk_look_due(now, cx);
        }
    }

    /// The window became active: every open file is looked at, and a watch that ended starts
    /// again.
    fn disk_look_again(&mut self, cx: &mut Context<Self>) {
        let now = disk_now(cx);
        let follow = &mut self.documents.follow;
        if follow.files.is_empty() || follow.looked.is_some_and(|at| now < at + LOOKED) {
            return;
        }
        follow.looked = Some(now);
        for file in follow.files.values_mut() {
            file.follow.look(now);
        }
        let watches = follow.watches.len();
        follow.watches.retain(|watch| !watch.is_over());
        follow.again |= follow.watches.len() < watches;
        self.disk_follow(cx);
        self.disk_look_due(now, cx);
    }

    /// Looks at the files that are due, holds back those whose documents are not free, and sets
    /// the timer for the next one. It follows every change of what a file waits for.
    fn disk_look_due(&mut self, now: Millis, cx: &mut Context<Self>) {
        let mut due = Vec::new();
        for (id, file) in &self.documents.follow.files {
            let at = file.follow.due().filter(|_| !file.looking);
            if at.is_some_and(|at| at <= now) {
                due.push(*id);
            }
        }
        let (held, free): (Vec<_>, Vec<_>) =
            due.into_iter().partition(|id| self.disk_holds(*id, cx));
        self.documents.follow.held = held;
        for id in free {
            self.disk_look(id, cx);
        }
        self.disk_arm(now, cx);
    }

    /// One timer, for the first file that is due after `now`. A timer that ends before that
    /// stays, and sets the next one: hints that keep coming do not set one each.
    fn disk_arm(&mut self, now: Millis, cx: &mut Context<Self>) {
        let follow = &mut self.documents.follow;
        let waiting = follow.files.values().filter(|file| !file.looking);
        let later = waiting.filter_map(|file| file.follow.due().filter(|at| *at > now));
        let Some(at) = later.min() else {
            return;
        };
        if follow.armed.is_some_and(|armed| armed <= at) {
            return;
        }
        follow.armed = Some(at);
        cx.spawn(async move |this, cx| {
            let wait = Duration::from_millis(at - now);
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this.documents.follow.armed == Some(at) {
                    this.documents.follow.armed = None;
                    // The two clocks may differ by a little: what the timer was for is due.
                    this.disk_look_due(disk_now(cx).max(at), cx);
                }
            });
        })
        .detach();
    }

    /// Looks at the file of the document `id`, and reads it when it is another one.
    fn disk_look(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let revision = self.documents.registry.get(id).map(|d| d.revision);
        let evidence = self.documents.evidence.get(&id);
        let file = self.documents.follow.files.get_mut(&id);
        let (Some(revision), Some(evidence), Some(file)) = (revision, evidence, file) else {
            return;
        };
        file.at(revision).begin();
        file.looking = true;
        let (path, knows) = (evidence.path.clone(), Version::from(evidence));
        let asked = file.conflict.as_ref().map(Conflict::version);
        let parents = evidence.parent_chain().to_owned();
        #[cfg(test)]
        {
            self.documents.follow.tests.looks += 1;
        }
        let again = path.clone();
        let look = (self.documents.follow).spawn(cx, move || disk::look(&path, knows, asked));
        cx.spawn(async move |this, cx| {
            let seen = look.await;
            let read = this.update(cx, |this, cx| {
                this.disk_seen((id, revision), seen, cx).then(|| {
                    #[cfg(test)]
                    {
                        this.documents.follow.tests.reads += 1;
                    }
                    (this.documents.follow).spawn(cx, move || disk::read_again(&again, &parents))
                })
            });
            let Ok(Some(read)) = read else {
                return;
            };
            let reading = read.await;
            let _ = this.update(cx, |this, cx| this.disk_found((id, revision), reading, cx));
        })
        .detach();
    }

    /// The answer of a look. Returns whether the file is to be read.
    fn disk_seen(&mut self, asked: (DocumentId, u64), seen: Seen, cx: &mut Context<Self>) -> bool {
        let (id, _) = asked;
        let now = disk_now(cx);
        let Some(facts) = self.disk_facts(asked, now, cx) else {
            return false;
        };
        let Some(file) = self.documents.follow.files.get_mut(&id) else {
            return false;
        };
        let before = file.follow.said();
        let step = file.follow.seen(seen, facts, now);
        if step == Step::Read {
            return true;
        }
        file.looking = false;
        self.disk_apply((id, before), step, None, cx);
        self.disk_look_due(now, cx);
        false
    }

    /// The answer of a read.
    fn disk_found(&mut self, asked: (DocumentId, u64), reading: Reading, cx: &mut Context<Self>) {
        let (id, _) = asked;
        let now = disk_now(cx);
        let Some(facts) = self.disk_facts(asked, now, cx) else {
            return;
        };
        let known = self.documents.evidence.get(&id);
        let document = self.documents.registry.get(id);
        let (Some(known), Some(document)) = (known, document) else {
            return;
        };
        let (found, text) = match reading {
            Reading::Text(evidence, decoded) => {
                let read = (evidence.bytes.as_slice(), decoded.text.as_str());
                let found = Found::text(read, &known.bytes, &document.draft);
                (found, Some((evidence, decoded)))
            }
            Reading::Refused(code) => (Found::Refused(code), None),
            Reading::Missing => (Found::Missing, None),
            Reading::Unsettled => (Found::Unsettled, None),
        };
        let Some(file) = self.documents.follow.files.get_mut(&id) else {
            return;
        };
        file.looking = false;
        let before = file.follow.said();
        let step = file.follow.read(found, facts, now);
        file.fresh |= matches!(step, Step::Take { .. });
        self.disk_apply((id, before), step, text, cx);
        #[cfg(test)]
        Tests::lasts(self.documents.follow.tests.applying, cx);
        let after = disk_now(cx);
        if let Some(file) = self.documents.follow.files.get_mut(&id) {
            file.follow.took(after.saturating_sub(now));
        }
        self.disk_look_due(after, cx);
    }

    /// What the document `asked` about is now, if an answer about its file may be applied:
    /// with another confirmed text, or while something holds the document, the file is to be
    /// looked at again.
    fn disk_facts(
        &mut self,
        (id, revision): (DocumentId, u64),
        now: Millis,
        cx: &mut Context<Self>,
    ) -> Option<Facts> {
        let (now_at, facts) = self.documents.registry.get(id).map(facts_of)?;
        if now_at == revision && !self.disk_holds(id, cx) {
            return Some(facts);
        }
        let file = self.documents.follow.files.get_mut(&id)?;
        file.looking = false;
        file.follow.look(now);
        self.disk_look_due(now, cx);
        None
    }

    /// Does what the rules say, with the `text` that was read, if one was. The document `id` said
    /// `before` of its file until now.
    fn disk_apply(
        &mut self,
        (id, before): (DocumentId, Option<DocumentError>),
        step: Step,
        text: Option<(Evidence, Decoded)>,
        cx: &mut Context<Self>,
    ) {
        match (step, text) {
            (Step::Rest | Step::Read, _) | (Step::Take { .. }, None) => {}
            (Step::Settled(said), text) => {
                self.conflict_keep(id, None, cx);
                if let Some((evidence, _)) = text {
                    self.documents.evidence.insert(id, evidence);
                }
                if said.is_some() {
                    self.disk_unsay(id, said);
                    // The tab may say something else by now, which is as true as before.
                    if self.disk_says(id) == said.map(DocumentError::message) {
                        self.documents.registry.clear_error(id);
                    }
                    cx.notify();
                }
            }
            (Step::Take { quiet }, Some((evidence, decoded))) => {
                let (captured, resolved) = self.document_resolving(&[id]);
                self.disk_unsay(id, before);
                // A notice that is left is about something else: it may be the only word of an
                // operation that failed, so the reload does not take its place.
                let taken = self.documents.notice.is_some();
                if quiet || taken || self.documents.current_id() != Some(id) {
                    self.document_take_disk(id, evidence, decoded.text, decoded.bom, cx);
                } else {
                    self.document_reloaded(id, evidence, decoded, cx);
                }
                // The draft is what the disk holds: its local copy has nothing left to keep.
                self.recovery_retire(vec![id], captured, resolved, cx);
                self.document_sync_editing(cx);
                self.documents_changed(cx);
                cx.notify();
            }
            (Step::Say(code), text) => {
                // A text that was read and not taken is the one the person is asked about.
                self.conflict_keep(id, text, cx);
                if self.disk_says(id) != Some(code.message()) {
                    self.disk_unsay(id, before);
                    self.disk_say(id, code, cx);
                } else if before != Some(code) {
                    // The same word, about another path: no later answer takes it back.
                    self.disk_unsaid(id);
                }
            }
        }
    }

    /// What the document `id` says is wrong with it.
    fn disk_says(&self, id: DocumentId) -> Option<Msg> {
        let document = self.documents.registry.get(id)?;
        document.error.as_ref().map(Text::msg)
    }

    /// The document `id` says `code` of its file: in its tab's tooltip and, while it is on screen,
    /// in the status bar and in the bar above its text; without that bar and without a notice, in
    /// the feedback line. No notice is written: the file of a tab that is not on screen does not
    /// take the line from the one that is.
    fn disk_say(&mut self, id: DocumentId, code: DocumentError, cx: &mut Context<Self>) {
        self.documents.registry.set_error(id, code, code.message());
        cx.notify();
    }

    /// What the document `id` last `said` of its file is no longer true: the feedback line drops
    /// it, if it is the document on screen. A notice about anything else stays.
    fn disk_unsay(&mut self, id: DocumentId, said: Option<DocumentError>) {
        let notice = self.documents.notice.as_ref().map(Text::msg);
        let of_file = notice == Some(registry::RELOADED)
            || said.is_some_and(|said| notice == Some(said.message()));
        if of_file && self.documents.current_id() == Some(id) {
            self.documents.notice = None;
        }
    }

    /// The document `id` becomes the session's one: that a file was reloaded is about the one that
    /// was there, and a bar that comes with a tab is new to the person.
    pub(crate) fn disk_turn(&mut self, id: Option<DocumentId>, cx: &Context<Self>) {
        if self.documents.current_id() == id {
            return;
        }
        if self.documents.notice.as_ref().map(Text::msg) == Some(registry::RELOADED) {
            self.documents.notice = None;
        }
        if let Some(id) = id {
            self.conflict_comes(id, cx);
        }
    }

    /// The tab `id` says something now that is not about its file, or not yet known to be.
    pub(crate) fn disk_unsaid(&mut self, id: DocumentId) {
        if let Some(file) = self.documents.follow.files.get_mut(&id) {
            file.follow.unsaid();
        }
    }

    /// The tab `id` says `code` of its own file now, because an operation of the person's on it
    /// was refused: [`Follow::refused`] says what follows from that.
    pub(crate) fn disk_refused(
        &mut self,
        id: DocumentId,
        code: DocumentError,
        cx: &mut Context<Self>,
    ) {
        let now = disk_now(cx);
        let document = self.documents.registry.get(id).map(facts_of);
        let file = self.documents.follow.files.get_mut(&id);
        if let (Some((revision, facts)), Some(file)) = (document, file) {
            file.at(revision).refused(code, facts, now);
            self.disk_look_due(now, cx);
        }
    }
}

/// GeppUI's clock, which the view tests move, in whole milliseconds.
fn disk_now(cx: &gpui::App) -> Millis {
    geppui::now(cx).max(0.0) as Millis
}

/// What the tests hold back and count.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Tests {
    /// While it is set, every look and every read waits for it before it starts.
    pub gate: Option<Arc<Signal>>,
    /// While it is set, what a look or a read found waits for it before it is an answer.
    pub late: Option<Arc<Signal>>,
    pub looks: usize,
    pub reads: usize,
    /// How long it takes to apply what was read, and to draw the first frame after a text was
    /// taken: the clock goes on by it.
    pub applying: Millis,
    pub drawing: Millis,
}

#[cfg(test)]
impl Tests {
    fn lasts(time: Millis, cx: &mut gpui::App) {
        if time > 0 {
            let clock = &mut cx.global_mut::<geppui::Appearance>().clock;
            clock.drive(clock.now() + time as f64);
        }
    }
}

#[cfg(test)]
impl DocumentFollow {
    pub(crate) fn watches(&self) -> &[Watching] {
        &self.watches
    }

    /// The documents that follow their files, for what they wait and whether they are looked
    /// at now.
    pub(crate) fn waits(&self) -> Vec<(DocumentId, Option<Millis>, bool)> {
        let files = self.files.iter();
        let mut waits: Vec<_> = files
            .map(|(id, file)| (*id, file.follow.due(), file.looking))
            .collect();
        waits.sort();
        waits
    }

    /// The documents for which another text is kept until the person chooses.
    pub(crate) fn conflicts(&self) -> Vec<DocumentId> {
        let files = self.files.iter();
        let kept = files.filter(|(_, file)| file.conflict.is_some());
        kept.map(|(id, _)| *id).collect()
    }
}

#[cfg(test)]
mod tests;
