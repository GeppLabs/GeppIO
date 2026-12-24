//! What an open document says of its own file: in its tab, in the line under the editor or the
//! bar above its text, and by the window's voice ([`crate::said`]).
//!
//! - What another program did to the file of the document on screen is said after what is being
//!   said, and the choice it leaves to the person at once, with the document's name: the person
//!   may be anywhere in the window ([`Workbench::disk_tell`]). What a tab said while it was not on
//!   screen is said when the person comes to it ([`Workbench::disk_news`]).
//! - A program that writes a file again and again is said once: the same message about the same
//!   document is news again when it has not come for [`REST`], or after the person answered the
//!   bar.
//! - A refusal of the person's own operation is a notice of the line
//!   ([`Workbench::document_failed`]).
use geppio_core::document::codec::DocumentError;
use geppio_core::document::follow::Millis;
use geppio_core::document::registry::{self, DocumentId};
use geppui::Announce;
use gpui::Context;

use super::{conflict, disk_now, facts_of};
use crate::i18n::{Msg, Text};
use crate::said::Notice;
use crate::workbench::Workbench;

/// How long a message about a file does not come before it is news again.
pub(crate) const REST: Millis = 5_000;

/// The messages that came about one document's file, each with the time of the last one.
#[derive(Default)]
pub(super) struct Told(Vec<(Msg, Millis)>);

impl Told {
    /// `what` comes `now`: whether it is news.
    pub(super) fn news(&mut self, what: Msg, now: Millis) -> bool {
        let last = self.0.iter_mut().find(|(told, _)| *told == what);
        let Some((_, last)) = last else {
            self.0.push((what, now));
            return true;
        };
        now >= std::mem::replace(last, now) + REST
    }
}

impl Workbench {
    /// What the document `id` says is wrong with it.
    pub(super) fn disk_says(&self, id: DocumentId) -> Option<Msg> {
        let document = self.documents.registry.get(id)?;
        document.error.as_ref().map(Text::msg)
    }

    /// Says `what` of the file of the document `id`, by its name, when it is news ([`REST`]).
    pub(crate) fn disk_tell(
        &mut self,
        id: DocumentId,
        how: Announce,
        what: Msg,
        cx: &mut Context<Self>,
    ) {
        let now = disk_now(cx);
        let current = self.documents.current_id() == Some(id);
        let follow = &mut self.documents.follow;
        let file = follow.files.get_mut(&id);
        if file.is_some_and(|file| !file.told.news(what, now)) {
            return;
        }
        // A tab that has just come on screen says it here.
        follow.turned &= !current;
        let Some(document) = self.documents.registry.get(id) else {
            return;
        };
        // The tab of the document on screen has this name; two groups may show two of one name.
        let name = if current {
            &document.name
        } else {
            &document.label
        };
        self.say(how, &registry::named_error(name, what), cx);
    }

    /// The document `id` says `code` of its file: in its tab's tooltip and, while it is on screen,
    /// in the status bar and in the bar above its text; without that bar and without a notice, in
    /// the feedback line. No notice is written: the file of a tab that is not on screen does not
    /// take the line from the one that is. It is said of the tab on screen, unless its bar says
    /// it.
    pub(super) fn disk_say(&mut self, id: DocumentId, code: DocumentError, cx: &mut Context<Self>) {
        self.documents.registry.set_error(id, code, code.message());
        if self.documents.current_id() == Some(id) && self.document_error().is_some() {
            self.disk_tell(id, Announce::Status, code.message(), cx);
        }
        cx.notify();
    }

    /// What the document `id` last `said` of its file is no longer true: the feedback line drops
    /// it, if it is the document on screen. A notice about anything else stays.
    pub(super) fn disk_unsay(&mut self, id: DocumentId, said: Option<DocumentError>) {
        let notice = self.documents.notice.as_ref().map(Notice::msg);
        let of_file = notice == Some(registry::RELOADED)
            || said.is_some_and(|said| notice == Some(said.message()));
        if of_file && self.documents.current_id() == Some(id) {
            self.documents.notice = None;
        }
    }

    /// The document `id` becomes the session's one: that a file was reloaded is about the one that
    /// was there, and a bar that comes with a tab is new to the person, as all that the tab says
    /// of its file.
    pub(crate) fn disk_turn(&mut self, id: Option<DocumentId>, cx: &Context<Self>) {
        if self.documents.current_id() == id {
            return;
        }
        self.documents.follow.turned = true;
        if self.documents.notice.as_ref().map(Notice::msg) == Some(registry::RELOADED) {
            self.documents.notice = None;
        }
        if let Some(id) = id {
            self.conflict_comes(id, cx);
        }
    }

    /// What the tab that came on screen says of its file, once and when nothing holds the
    /// documents: what its bar says, or its error.
    pub(crate) fn disk_news(&mut self) -> Option<Text> {
        if self.documents.busy || !std::mem::take(&mut self.documents.follow.turned) {
            return None;
        }
        let error = self.documents.current()?.error.as_ref()?;
        let barred = self.document_error().is_none();
        Some(if barred {
            conflict::CHANGED.into()
        } else {
            error.clone()
        })
    }

    /// The tab `id` says something now that is not about its file, or not yet known to be.
    pub(crate) fn disk_unsaid(&mut self, id: DocumentId) {
        if let Some(file) = self.documents.follow.files.get_mut(&id) {
            file.follow.unsaid();
        }
    }

    /// The tab `id` says `code` of its own file now, because an operation of the person's on it
    /// was refused: [`Follow::refused`](super::Follow::refused) says what follows from that.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_news_again_once_it_has_rested() {
        let [gone, taken] = [DocumentError::Missing.message(), registry::RELOADED];
        let mut told = Told::default();
        assert!(told.news(gone, 100));
        // Each time it comes the rest starts again, and another message has a rest of its own.
        assert!(!told.news(gone, 100 + REST - 1));
        assert!(told.news(taken, 100 + REST));
        assert!(!told.news(gone, 100 + REST));
        assert!(!told.news(gone, 99 + 2 * REST));
        assert!(!told.news(taken, 99 + 2 * REST));
        assert!(told.news(gone, 99 + 3 * REST));
    }
}
