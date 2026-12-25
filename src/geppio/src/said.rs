//! What a screen reader says of the window's messages. One element outside the panels
//! ([`geppui::Announcer`]) says each of them when the thing happens: whether the place that shows
//! it is on screen or not, once however many places show it, and again when it happens again.
//! Where a message is drawn it is only read ([`Announce::Quiet`]).
//!
//! A [`Notice`] is news from the moment it is made until a frame takes it
//! ([`Workbench::say_news`]). What leaves no notice is said where it happens
//! ([`Workbench::say`]), and what answers each key once the typing stopped ([`Saying`]). What a
//! person opens and finds once (a menu's own message, a dialog's) says itself where it is drawn.
use std::time::Duration;

use geppio_core::document::registry::{DocumentId, SaveStatus, named_error};
use geppio_core::explorer::News;
use geppui::Announce;
use gpui::{Context, Task};

use crate::i18n::{Msg, Text};
use crate::workbench::Workbench;

/// How long after the last key the answer to what was typed is said.
pub(crate) const SAID_AFTER: Duration = Duration::from_millis(500);

/// A message that a place of the window shows until its next one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notice {
    pub text: Text,
    /// How it is to be said, until it was.
    news: Option<Announce>,
}

impl Notice {
    /// What became of something: said after what is being said.
    pub(crate) fn done(text: impl Into<Text>) -> Self {
        Self::outcome(text, false)
    }

    /// Why something that the person asked for was not done: said at once.
    pub(crate) fn refused(text: impl Into<Text>) -> Self {
        Self::outcome(text, true)
    }

    /// Words that another message says.
    pub(crate) fn shown(text: impl Into<Text>) -> Self {
        let (text, news) = (text.into(), None);
        Self { text, news }
    }

    /// What became of several things: a refusal when one of them was `refused`.
    pub(crate) fn outcome(text: impl Into<Text>, refused: bool) -> Self {
        let how = if refused {
            Announce::Alert
        } else {
            Announce::Status
        };
        let (text, news) = (text.into(), Some(how));
        Self { text, news }
    }

    /// Takes the place of what `line` shows, unless that is the same message: what comes in a row
    /// (with each key, each page of output, each step of a resize) is said once, until another
    /// message takes its place.
    pub(crate) fn once_in(self, line: &mut Option<Self>) {
        if line.as_ref().map(Self::msg) != Some(self.msg()) {
            *line = Some(self);
        }
    }

    /// Whether it is a refusal that nobody heard yet.
    pub(crate) fn is_refusal(&self) -> bool {
        self.news == Some(Announce::Alert)
    }

    /// Its words, for another message that says them.
    pub(crate) fn leave(&mut self) -> Text {
        self.news = None;
        self.text.clone()
    }

    /// The message that its words are made from.
    pub(crate) fn msg(&self) -> Msg {
        self.text.msg()
    }

    /// How to say it and its words, the first time it is asked.
    pub(crate) fn news(&mut self) -> Option<(Announce, Text)> {
        let how = self.news.take()?;
        Some((how, self.text.clone()))
    }
}

/// Where the answer to what the person types in a field is on its way to be said: each key has
/// an answer of its own, so it is said once the typing stopped.
#[derive(Default)]
pub(crate) enum Saying {
    /// It was said, or nothing was typed.
    #[default]
    Over,
    /// Keys may still come, for [`SAID_AFTER`] from the last one.
    Typing(#[allow(dead_code, reason = "the wait lives as long as it is held")] Task<()>),
    /// The typing stopped: the answer is said as soon as it is there.
    Due,
}

impl Saying {
    /// A key was typed: `due` is called when none comes after it for [`SAID_AFTER`].
    pub(crate) fn typing(
        cx: &mut Context<Workbench>,
        due: impl FnOnce(&mut Workbench, &mut Context<Workbench>) + 'static,
    ) -> Self {
        Self::Typing(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAID_AFTER).await;
            let _ = this.update(cx, due);
        }))
    }
}

impl Workbench {
    /// Says `text`, once, from the next frame, after what became news before it.
    pub(crate) fn say(&mut self, how: Announce, text: &Text, cx: &mut Context<Self>) {
        self.say_news(cx);
        self.voice.say(how, crate::i18n::tr(cx).text(text));
        cx.notify();
    }

    /// Says what became news in the places that keep a message. The editor's waits for the end
    /// of the operation that runs, whose line says so until then, and Edit's for the end of a
    /// gesture, which hides it.
    pub(crate) fn say_news(&mut self, cx: &mut Context<Self>) {
        let tab = self.disk_news().map(|text| (Announce::Status, text));
        let (documents, search) = (&mut self.documents, &mut self.search);
        let line = documents.notice.as_mut().filter(|_| !documents.busy);
        let own = |news: News| Notice::outcome(news.text, news.refused).news();
        let [error, write] = self.explorer.news().map(|news| news.and_then(own));
        let terminal = self.terminal.update(cx, |terminal, _| {
            terminal.feedback.as_mut().and_then(Notice::news)
        });
        let git = self.git.news.take().map(|text| (Announce::Alert, text));
        let search = search.feedback.as_mut().and_then(Notice::news);
        let line = line.and_then(Notice::news);
        let line = line.map(|(how, text)| (how, self.document_words(text)));
        let edit = (self.toasts).news(self.edit.feedback_active(geppui::now(cx)));
        let edit = edit.map(|text| text.map(|text| (Announce::Status, text)));
        let news = [line, tab, error, write, search, git, terminal];
        for (how, text) in news.into_iter().chain(edit).flatten() {
            self.voice.say(how, crate::i18n::tr(cx).text(&text));
        }
    }

    /// The person's save of the document on screen ended: the editor's line says it, unless
    /// another message took the line meanwhile.
    pub(crate) fn say_saved(&mut self, cx: &mut Context<Self>) {
        if self.documents.notice.is_none() {
            self.say(Announce::Status, &self.document_feedback(), cx);
        }
    }

    /// The document `id` was saved, and its tab closes: no line says it any more.
    pub(crate) fn say_saved_closing(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        if let Some(document) = self.documents.registry.get(id) {
            let saved = named_error(&document.name, SaveStatus::Saved.label());
            self.say(Announce::Status, &saved, cx);
        }
    }
}
