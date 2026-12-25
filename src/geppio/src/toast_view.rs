//! The window's toast: the latest message, for a moment ([`geppio_app_core::toasts`] has its
//! rules), with the warnings that stay while their reason holds. A gesture of Edit hides the
//! message until it ends. The window's voice says each message once, as it comes
//! ([`crate::said`]); the toast is only read.
use geppio_core::shell;
use geppui::{Announce, toast};
use gpui::{AnyElement, Context, IntoElement};

use crate::i18n::{Msg, Text};
use crate::workbench::Workbench;

impl Workbench {
    /// The toast of this frame, if it has words. The geometry warning stays while a region is
    /// infeasible; a transaction message joins it.
    /// An App's presentation shows only the transaction messages: the Workbench's geometry,
    /// recovery and panel notices stay with the hidden Workbench (`workbenchVisible &&`).
    pub(crate) fn toast_layer(&mut self, now: f64, cx: &mut Context<Self>) -> Option<AnyElement> {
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
        let first =
            (stays && self.toasts.latest().is_none()).then(|| self.session.message().clone());
        let hidden = self.edit.feedback_active(now);
        let latest = match self.toasts.latest() {
            Some((message, _)) if stays => message.cloned(),
            _ if stays => first.clone(),
            _ => self.toasts.text(now, hidden).cloned(),
        };
        self.toasts.stand([notice.clone(), warning.clone(), first]);
        // A message that only shows asks for no frame: its timer draws the window at its end.
        self.toasts
            .end_on_time(now, |this: &mut Self| &mut this.toasts, cx);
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
