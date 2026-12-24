//! Edit's toast: what became of the last transaction, for a moment, with the warnings that stay
//! while their reason holds. A gesture hides the message until it ends. The window's voice says
//! each message once, as it comes ([`crate::said`]); the toast is only read.
use geppio_core::shell;
use geppui::{Announce, toast};
use gpui::{AnyElement, IntoElement};

use super::EditUi;
use crate::i18n::{Msg, Text};
use crate::workbench::Workbench;

/// What of the toast was not said yet.
#[derive(Default)]
pub(super) struct News {
    message: Option<Text>,
    /// What stays in the toast as the last frame had it, and whether it is still to be said.
    standing: [(Option<Text>, bool); 3],
}

impl EditUi {
    /// Toast lifetime (3.2s).
    pub const TOAST_MS: f64 = 3200.0;

    /// Shows a transaction message. The same message again does not restart it (the
    /// toast follows changes of the message), and is said again once the toast is gone.
    pub fn toast(&mut self, message: &Text, now: f64) {
        let shown = self.toast.as_ref();
        let since = shown.filter(|(shown, _)| shown.as_ref() == Some(message));
        let since = since.map(|(_, at)| *at);
        if since.is_none() {
            self.toast = Some((Some(message.clone()), now));
        }
        if since.is_none_or(|at| now - at >= Self::TOAST_MS) {
            self.news.message = Some(message.clone());
        }
    }

    /// Clears the transaction message (`tx.setMessage('')`): nothing shows, the session
    /// message no longer stands in for it, and the next message shows even if it repeats the
    /// last one.
    pub fn clear_toast(&mut self, now: f64) {
        self.toast = Some((None, now));
        self.news.message = None;
    }

    /// Shows `message`, the latest one, again from `now`: a gesture that hid it just ended. It is
    /// not said again.
    pub fn rearm(&mut self, message: &Text, now: f64) {
        self.toast = Some((Some(message.clone()), now));
    }

    /// Shows and says `message` from `now`, the same one as before too: what the end of a gesture
    /// did, or why Edit does not open.
    pub fn toast_again(&mut self, message: &Text, now: f64) {
        self.rearm(message, now);
        self.news.message = Some(message.clone());
    }

    /// The message that shows at `now`: none while a gesture runs.
    pub fn toast_text(&self, now: f64) -> Option<&Text> {
        if self.feedback_active(now) {
            return None;
        }
        self.toast
            .as_ref()
            .filter(|(_, at)| now - at < Self::TOAST_MS)
            .and_then(|(m, _)| m.as_ref())
    }

    /// What stays in the toast, as the frame that is drawn has it: what comes is news.
    fn stand(&mut self, standing: [Option<Text>; 3]) {
        for (before, now) in self.news.standing.iter_mut().zip(standing) {
            if before.0 != now {
                *before = (now.clone(), now.is_some());
            }
        }
    }

    /// What the toast has to say, the first time it is asked: what came to stay, and the last
    /// message, once no gesture hides it.
    pub(crate) fn news(&mut self, now: f64) -> [Option<Text>; 4] {
        let hidden = self.feedback_active(now);
        let message = (self.news.message).take_if(|_| !hidden);
        let [panels, region, first] = (self.news.standing).each_mut().map(|(text, news)| {
            let text = text.as_ref().filter(|_| std::mem::take(news));
            text.cloned()
        });
        [panels, region, first, message]
    }
}

impl Workbench {
    /// The toast of this frame, if it has words. The geometry warning stays while a region is
    /// infeasible; a transaction message joins it.
    /// An App's presentation shows only the transaction messages: the Workbench's geometry,
    /// recovery and panel notices stay with the hidden Workbench (`workbenchVisible &&`).
    pub(crate) fn edit_toast(&mut self, now: f64) -> Option<AnyElement> {
        let workbench = !self.code_active();
        let warning = (workbench && self.geometry_warning()).then_some(Msg::EditRegionTooSmall);
        // While something stays, the transaction's latest message stays with it
        // whenever the toast is visible.
        // In recovery the toast stays up with the latest message.
        let recovery = workbench && self.session.recovery() && !self.editing();
        let notice = self.panel_notice().filter(|_| workbench);
        let [notice, warning] = [notice, warning].map(|warning| warning.map(Text::new));
        let stays = warning.is_some() || recovery || notice.is_some();
        // The session's message stands in until there was a first one.
        let first = (stays && self.edit.toast.is_none()).then(|| self.session.message().clone());
        let latest = match &self.edit.toast {
            Some((message, _)) if stays => message.clone(),
            _ if stays => first.clone(),
            _ => self.edit.toast_text(now).cloned(),
        };
        self.edit.stand([notice.clone(), warning.clone(), first]);
        // Toast texts are messages; they are rendered in the current language as they show.
        let parts: Vec<String> = [notice, warning, latest]
            .into_iter()
            .flatten()
            .map(|text| crate::i18n::text(&text).to_string())
            .filter(|text| !text.is_empty())
            .collect();
        let shown = (!parts.is_empty()).then(|| parts.join(" "))?;
        let toast = toast("toast", shown, (shell::STATUS + 16.0) as f32);
        Some(toast.announce(Announce::Quiet).into_any_element())
    }
}
