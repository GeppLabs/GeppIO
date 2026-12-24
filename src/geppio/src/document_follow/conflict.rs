//! The choice when a file and its tab both changed: a bar above the text says that the file
//! changed, and the person takes the disk's text or keeps theirs.
//!
//! - **Neither text is lost before the choice.** Theirs stays in the tab, with its undo history
//!   and its local copy. The disk's stays on the disk: nothing here writes the file, and every
//!   save over it is refused until the person chooses. The reading that the bar stands for is
//!   kept in memory.
//! - An answer is about the text the bar stood for when it was given ([`Shown`]), and no other.
//!   After "Keep mine" the next save replaces that text and no other: when the file holds
//!   another one by then the save is refused, and the bar comes back.
//! - Both answers are operations of the person's, so a look that began before one is not
//!   believed after it: the document has another revision by then, or the answer was refused
//!   ([`Workbench::document_file_failed`]).
//! - The bar shows in each group whose tab is in this state, takes its own height and never the
//!   focus. It comes by itself, where the first lines of the text were, so it takes no press at
//!   first ([`STILL`]). A document whose last outcome is uncertain has none: only the person's own
//!   reload settles that.
//! - What the bar says is said once, however many groups show it, and for another text only after
//!   a rest or an answer ([`Workbench::conflict_say`]); it is said again when the person comes to
//!   the tab ([`Workbench::disk_news`]).
use geppio_core::document::codec::{Decoded, DocumentError};
use geppio_core::document::follow::Millis;
use geppio_core::document::groups::Side;
use geppio_core::document::registry::{Document, DocumentId};
use geppui::{Announce, button, message_bar};
use gpui::{
    AnyElement, Context, Focusable as _, InteractiveElement as _, IntoElement as _, MouseDownEvent,
    ParentElement as _, SharedString, Styled as _, div,
};

use super::disk::{self, Reading, Version};
use super::disk_now;
use super::news::Told;
use crate::document_fs::Evidence;
use crate::i18n::{Msg, Text, TextArg};
use crate::workbench::Workbench;

/// How long a bar that has come on screen takes no press of the pointer, which may have been on its
/// way to the text. A key counts at once, since the focus has to be moved to the bar first.
const STILL: Millis = 500;

/// What the bar says.
pub(super) const CHANGED: Msg = Msg::DocumentsConflictChanged;

/// Another text that the disk holds while the tab keeps its own, for the revision that the
/// tab's rules know.
pub(super) struct Conflict {
    /// Its number in this window: the next text has another one.
    number: u64,
    /// When the bar came on screen: another text does not start that again.
    since: Millis,
    evidence: Evidence,
    decoded: Decoded,
}

impl Conflict {
    pub(super) fn version(&self) -> Version {
        Version::from(&self.evidence)
    }
}

/// What a bar on screen stands for. A press that comes after another text took its place
/// answers nothing.
#[derive(Clone, Copy)]
struct Shown {
    side: Side,
    id: DocumentId,
    number: u64,
}

/// `text` with the refusal of a changed file, its own or the reason that it gives for something
/// that stopped, in the words that send the person to the bar. A message that names a document is
/// about another one.
fn to_the_bar(text: Text) -> Text {
    match text.msg() {
        msg if msg == DocumentError::Conflict.message() => Msg::DocumentsConflictRefused.into(),
        Msg::DocumentsSaveAllFailure | Msg::DocumentsClosingStoppedNotice => {
            let args = text.args().iter().cloned().map(|arg| match arg {
                TextArg::Text(why) => to_the_bar(why).into(),
                own => own,
            });
            Text::with(text.msg(), args)
        }
        _ => text,
    }
}

impl Workbench {
    /// Keeps `text`, which the disk has now, for the person to choose; without one there is
    /// nothing to choose any more.
    pub(super) fn conflict_keep(
        &mut self,
        id: DocumentId,
        text: Option<(Evidence, Decoded)>,
        cx: &mut Context<Self>,
    ) {
        let now = disk_now(cx);
        let follow = &mut self.documents.follow;
        let Some(file) = follow.files.get_mut(&id) else {
            return;
        };
        let before = file.conflict.take();
        file.conflict = text.map(|(evidence, decoded)| {
            // The same bytes in another file, or written again, are the text already asked
            // about.
            let asked = before.as_ref();
            let same = asked.filter(|own| own.evidence.bytes == evidence.bytes);
            let number = same.map_or_else(
                || {
                    follow.asked += 1;
                    follow.asked
                },
                |own| own.number,
            );
            Conflict {
                number,
                since: asked.map_or(now, |own| own.since),
                evidence,
                decoded,
            }
        });
        let number = |own: &Conflict| own.number;
        if before.as_ref().map(number) != file.conflict.as_ref().map(number) {
            self.conflict_say(id, cx);
            cx.notify();
        }
    }

    /// Says that the file of the document `id` changed, if a bar on screen shows it now: at once,
    /// or after what is being said when the tab says so already, because of an earlier text or of
    /// a refusal that the person has just heard.
    fn conflict_say(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let documents = &self.documents;
        let shows = |side| documents.groups.group(side).selected == Some(id);
        if self.document_conflict(id).is_none() || !Side::BOTH.into_iter().any(shows) {
            return;
        }
        let how = if self.disk_says(id) == Some(DocumentError::Conflict.message()) {
            Announce::Status
        } else {
            Announce::Alert
        };
        self.disk_tell(id, how, CHANGED, cx);
    }

    /// The text on the disk that the person is asked about for the document `id`.
    fn document_conflict(&self, id: DocumentId) -> Option<&Conflict> {
        let document = self.documents.registry.get(id)?;
        let file = self.documents.follow.files.get(&id)?;
        let asks = file.revision == document.revision && !document.uncertain;
        file.conflict.as_ref().filter(|_| asks)
    }

    /// What the feedback line says of the session's document when there is no notice: its
    /// error, unless the bar above its text says that already.
    pub(crate) fn document_error(&self) -> Option<&Text> {
        let document = self.documents.current()?;
        let barred = self.document_conflict(document.id).is_some();
        let error = document.error.as_ref();
        error.filter(|error| !barred || error.msg() != DocumentError::Conflict.message())
    }

    /// `text` where the editor says something of the session's document.
    pub(crate) fn document_words(&self, text: Text) -> Text {
        match self.documents.current_id() {
            Some(id) => self.words_of(id, text),
            None => text,
        }
    }

    /// The hint of a tab: where its file is, then what the tab says of it.
    pub(crate) fn document_hint(&self, document: &Document) -> TextArg {
        document.title(|error| self.words_of(document.id, error))
    }

    /// `text`, said of the document `id`: a refusal because its own file changed sends the person
    /// to the bar while it asks, and not to "Reload from disk". The bar answers no refusal about
    /// another path. Asked each time it is shown or said, since the bar comes after some refusals
    /// and goes with its answer.
    fn words_of(&self, id: DocumentId, text: Text) -> Text {
        let file = self.documents.follow.files.get(&id);
        let of_file = file.and_then(|file| file.follow.said());
        let asks = of_file == Some(DocumentError::Conflict) && self.document_conflict(id).is_some();
        if asks { to_the_bar(text) } else { text }
    }

    /// The bar of the group `side`, when the tab it shows waits for the person's choice.
    pub(crate) fn document_conflict_bar(
        &self,
        side: Side,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.documents.groups.group(side).selected?;
        let number = self.document_conflict(id)?.number;
        let shown = Shown { side, id, number };
        let prefix = match side {
            Side::Left => "document-conflict-left",
            Side::Right => "document-conflict-right",
        };
        let named = |part: &str| SharedString::from(format!("{prefix}-{part}"));
        let tr = crate::i18n::tr(cx);
        let action = |part, label, answer: fn(&mut Self, Shown, &mut Context<Self>)| {
            button(named(part))
                .label(tr.t(label))
                .text(12.0, 400.0)
                .height(28.0, 7.0)
                .disabled(disabled)
                .on_click(cx.listener(move |this, _, _, cx| answer(this, shown, cx)))
        };
        let use_disk = action(
            "use-disk",
            Msg::DocumentsConflictUseDisk,
            Self::document_use_disk,
        );
        let keep_mine = action(
            "keep-mine",
            Msg::DocumentsConflictKeepMine,
            Self::document_keep_mine,
        );
        // What it discards is seen as the tooltip and heard after the button's name.
        let discards = tr.t(Msg::DocumentsConflictUseDiskHint);
        let bar = message_bar(prefix, tr.t(CHANGED))
            .announce(Announce::Quiet)
            .action(
                use_disk
                    .tooltip(discards.clone())
                    .accessible_description(discards),
            )
            .action(keep_mine);
        // A press that begins too early reaches nothing here: no button, and the focus stays.
        let early = cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            if !this.conflict_stands(id, cx) {
                cx.stop_propagation();
            }
        });
        let bar = div().flex_none().capture_any_mouse_down(early).child(bar);
        Some(bar.into_any_element())
    }

    /// The tab of the document `id` comes on screen, and its bar with it if it has one.
    pub(super) fn conflict_comes(&mut self, id: DocumentId, cx: &Context<Self>) {
        let now = disk_now(cx);
        let file = self.documents.follow.files.get_mut(&id);
        if let Some(conflict) = file.and_then(|file| file.conflict.as_mut()) {
            conflict.since = now;
        }
    }

    /// The bar of the document `id` has been on screen long enough to take a press.
    fn conflict_stands(&self, id: DocumentId, cx: &Context<Self>) -> bool {
        let conflict = self.document_conflict(id);
        conflict.is_some_and(|own| disk_now(cx) >= own.since + STILL)
    }

    /// The document whose bar was answered, now the session's: `None` when something holds the
    /// documents, or when that bar is no longer the one on screen.
    fn conflict_answered(&mut self, shown: Shown, cx: &mut Context<Self>) -> Option<DocumentId> {
        let Shown { side, id, number } = shown;
        let conflict = self.document_conflict(id)?;
        if conflict.number != number || self.documents_disabled() {
            return None;
        }
        if self.documents.groups.active != side {
            self.document_focus_group(side, Some(Some(id)), cx);
        }
        // The person knows what the tab says of its file, and what comes after the answer is news.
        self.documents.follow.turned = false;
        let file = self.documents.follow.files.get_mut(&id)?;
        file.told = Told::default();
        Some(id)
    }

    /// "Use the disk version": the text that the bar stands for becomes the tab's; the draft,
    /// its undo history and its local copy go. When the file holds another text by now, or
    /// none, nothing is taken: that is a refusal like a save's, so the feedback line says it,
    /// and the tab asks about the text that is there, or says that the file is gone.
    fn document_use_disk(&mut self, shown: Shown, cx: &mut Context<Self>) {
        let Some(id) = self.conflict_answered(shown, cx) else {
            return;
        };
        let Some(Conflict { evidence, .. }) = self.document_conflict(id) else {
            return;
        };
        let (path, version) = (evidence.path.clone(), Version::from(evidence));
        let parents = evidence.parent_chain().to_owned();
        let (captured, resolved) = self.document_resolving(&[id]);
        self.document_begin(cx);
        let read = (self.documents.follow)
            .spawn(cx, move || disk::read_if_other(&path, version, &parents));
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                match this.conflict_take(id, read) {
                    Some((evidence, decoded)) => {
                        this.document_reloaded(id, evidence, decoded, cx);
                        this.recovery_retire(vec![id], captured, resolved, cx);
                        this.documents_changed(cx);
                    }
                    None => this.document_file_failed(id, DocumentError::Conflict, cx),
                }
                this.document_end(cx);
                this.conflict_focus(shown, cx);
            });
        })
        .detach();
    }

    /// The text that the bar of the document `id` stands for, which is over then, if the file
    /// still holds it: `read` is what it holds now, `None` when it is the very file.
    fn conflict_take(
        &mut self,
        id: DocumentId,
        read: Option<Reading>,
    ) -> Option<(Evidence, Decoded)> {
        let kept = &mut self.documents.follow.files.get_mut(&id)?.conflict;
        match read {
            None => kept.take().map(|own| (own.evidence, own.decoded)),
            Some(Reading::Text(evidence, decoded)) => {
                let same = kept.take_if(|own| own.evidence.bytes == evidence.bytes);
                same.map(|_| (evidence, decoded))
            }
            Some(Reading::Refused(_) | Reading::Missing | Reading::Unsettled) => None,
        }
    }

    /// "Keep mine": the tab keeps its text, its undo history and its local copy, and the text
    /// that the bar stood for is what the next save replaces. The file is not written.
    fn document_keep_mine(&mut self, shown: Shown, cx: &mut Context<Self>) {
        let Some(id) = self.conflict_answered(shown, cx) else {
            return;
        };
        let draft = self.documents.registry.get(id).map(|own| &own.draft);
        if draft == self.document_conflict(id).map(|own| &own.decoded.text) {
            // The two texts are one by now, and so are the two answers. The tab would have no
            // change of its own after this one, and take a third text by itself: the file is
            // compared first.
            return self.document_use_disk(shown, cx);
        }
        let Some(file) = self.documents.follow.files.get_mut(&id) else {
            return;
        };
        let said = file.follow.said();
        let Some((evidence, Decoded { text, .. })) = self.conflict_take(id, None) else {
            return;
        };
        self.disk_unsay(id, said);
        self.documents.evidence.insert(id, evidence);
        self.documents.registry.rebased(id, text);
        self.documents.disk_version += 1;
        self.document_sync_editing(cx);
        self.documents_changed(cx);
        self.conflict_focus(shown, cx);
        cx.notify();
    }

    /// The person goes on in the text whose bar they answered.
    fn conflict_focus(&mut self, shown: Shown, cx: &Context<Self>) {
        if let Some(editor) = self.documents.view(shown.id, shown.side) {
            self.pending_handle_focus = Some(editor.focus_handle(cx));
        }
    }

    /// Both answers of the left group's bar about the text `number`, one after the other,
    /// whatever is on screen.
    #[cfg(test)]
    pub(crate) fn conflict_answers(&mut self, id: DocumentId, number: u64, cx: &mut Context<Self>) {
        let side = Side::Left;
        let shown = Shown { side, id, number };
        self.document_keep_mine(shown, cx);
        self.document_use_disk(shown, cx);
    }
}
