//! Open documents follow their files: a program that changes a file of an open tab is seen.
//! The rules, and when a file is looked at, are [`Follow`]'s; [`crate::disk_watch`] says that a
//! file may have changed; [`disk`] looks at it and reads it. Here an answer meets the window. The
//! watches, the timer and the window's activation are [`crate::disk_follow`]'s.
//!
//! - Nothing here locks an editor or starts an operation: the person goes on typing while a
//!   file is looked at and read.
//! - An answer is applied in the update that compares it with the document as it is then. It is
//!   dropped, and the file looked at again, when the document has another confirmed text by
//!   then, or while something holds it ([`Workbench::disk_holds`]): an operation, Edit, the
//!   window's close, or text that its input method has not finished.
//! - **What the person typed is never replaced**: [`Follow::read`] decides, from the draft of
//!   that same update.
//! - What an answer costs this thread is measured: its application, and the first frame after a
//!   text was taken, where a long text costs the most. The next text waits by that
//!   ([`Follow::took`]).
//! - Neither Git nor the Explorer is told: these are not writes of the application.
//! - When a file and its tab both changed, the person chooses ([`conflict`]).
//! - What a document says of its file, and when it is said: [`news`].
use std::collections::HashMap;

use geppio_core::document::codec::{Decoded, DocumentError};
use geppio_core::document::follow::{Facts, Follow, Found, Millis, Seen, Step};
use geppio_core::document::registry::{self, Document, DocumentId};
use geppio_fs::path::native as paths;
use geppio_platform::watch::Reach;
use geppui::Announce;
use gpui::{Context, Task};

use crate::disk_follow::disk_now;
use crate::disk_watch::{File, Folder};
use crate::document_fs::{self, Evidence};
use crate::host_fs::frozen_identity;
use crate::said::Notice;
use crate::workbench::Workbench;

mod conflict;
mod disk;
mod news;

use conflict::Conflict;
use disk::{Reading, Version};
pub(crate) use disk::{gone, is_folder, save_known};
use news::Told;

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
    told: Told,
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
    /// The files that are due while something holds their documents: each is looked at when its
    /// document is free.
    held: Vec<DocumentId>,
    /// How many texts the person was asked about: the last one's number ([`Conflict`]).
    asked: u64,
    /// Another tab came on screen, and what it says of its file was not said yet.
    turned: bool,
    #[cfg(test)]
    pub(crate) tests: Tests,
}

impl DocumentFollow {
    /// Whether no open document has a file.
    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The files of `documents` may have changed: each is looked at once it is quiet.
    pub(crate) fn hear(&mut self, documents: impl IntoIterator<Item = DocumentId>, now: Millis) {
        for id in documents {
            if let Some(file) = self.files.get_mut(&id) {
                file.follow.hint(now);
            }
        }
    }

    /// The window became active: every open file is looked at.
    pub(crate) fn activated(&mut self, now: Millis) {
        for file in self.files.values_mut() {
            file.follow.look(now);
        }
    }

    /// When each file that waits is to be looked at. The end of a look asks again.
    pub(crate) fn due(&self) -> impl Iterator<Item = Millis> {
        let waiting = self.files.values().filter(|file| !file.looking);
        waiting.filter_map(|file| file.follow.due())
    }

    /// Runs `f` off the interface's thread.
    fn spawn<R: Send + 'static>(
        &self,
        cx: &mut Context<Workbench>,
        f: impl FnOnce() -> R + Send + 'static,
    ) -> Task<R> {
        #[cfg(test)]
        let (gate, late) = (self.tests.gate.clone(), self.tests.late.clone());
        #[cfg(test)]
        let f = crate::disk_follow::held_back(gate, late, f);
        #[cfg(not(test))]
        let f = async move { f() };
        cx.background_executor().spawn(f)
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
    /// The documents that have a file, each with the revision of its last confirmed text.
    pub(crate) fn file_documents(&self) -> impl Iterator<Item = (DocumentId, u64)> {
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

    /// Whether a document waits for the end of a frame: it took a text that none showed yet, or
    /// its file is due and nothing holds it any more.
    pub(crate) fn documents_wait(&self, cx: &gpui::App) -> bool {
        let follow = &self.documents.follow;
        follow.files.values().any(|file| file.fresh)
            || follow.held.iter().any(|id| !self.disk_holds(*id, cx))
    }

    /// The frame that `began` then is drawn: its time counts for each text it was the first to
    /// have.
    pub(crate) fn documents_drawn(&mut self, began: f64, cx: &Context<Self>) {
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
    pub(crate) fn documents_draw(&self, cx: &mut Context<Self>) {
        let follow = &self.documents.follow;
        if follow.files.values().any(|file| file.fresh) {
            crate::disk_follow::lasts(follow.tests.drawing, cx);
        }
    }

    /// The files of `documents` are followed from now on, and no other: each with the folder to
    /// watch for it, which is the project's `folder` for a file inside it.
    pub(crate) fn documents_follow(
        &mut self,
        documents: &[(DocumentId, u64)],
        folder: Option<&str>,
    ) -> Vec<(Folder, File)> {
        let evidence = &self.documents.evidence;
        let files = &mut self.documents.follow.files;
        files.retain(|id, _| documents.iter().any(|(own, _)| own == id));
        let mut places = Vec::with_capacity(documents.len());
        for &(id, revision) in documents {
            files.entry(id).or_default().at(revision);
            let place = evidence.get(&id).and_then(|file| place_of(file, folder));
            places.extend(place.map(|(folder, path)| (folder, (id, path))));
        }
        places
    }

    /// Looks at the files that are due, and holds back those whose documents are not free.
    pub(crate) fn documents_look_due(&mut self, now: Millis, cx: &mut Context<Self>) {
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
        crate::disk_follow::lasts(self.documents.follow.tests.applying, cx);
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
                self.document_take_disk(id, evidence, decoded.text, decoded.bom, cx);
                if !quiet && self.documents.current_id() == Some(id) {
                    // A notice that is left is about something else: it may be the only word of
                    // an operation that failed, so the reload does not take its place.
                    let line = &mut self.documents.notice;
                    line.get_or_insert_with(|| Notice::shown(registry::RELOADED));
                    self.disk_tell(id, Announce::Status, registry::RELOADED, cx);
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
}

#[cfg(test)]
pub(crate) use news::REST;

/// What the tests hold back and count.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Tests {
    /// While it is set, every look and every read waits for it before it starts.
    pub gate: Option<std::sync::Arc<crate::signal::Signal>>,
    /// While it is set, what a look or a read found waits for it before it is an answer.
    pub late: Option<std::sync::Arc<crate::signal::Signal>>,
    pub looks: usize,
    pub reads: usize,
    /// How long it takes to apply what was read, and to draw the first frame after a text was
    /// taken: the clock goes on by it.
    pub applying: Millis,
    pub drawing: Millis,
}

#[cfg(test)]
impl DocumentFollow {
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
