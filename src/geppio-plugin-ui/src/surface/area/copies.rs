//! What a person copies with the control that a tree puts beside a text (`copyButton`).

use std::sync::Arc;
use std::time::Duration;

use geppui::rich_text::text_to_copy;
use gpui::{AppContext, ClipboardItem, Context};

use super::Area;
use crate::prepared::Same;

/// How long the control says that it copied: as long as the one on a code.
const COPIED: Duration = Duration::from_secs(2);

impl Area {
    /// Copies all of `text`, for which the control `same` stood there, with the marks that it
    /// shows; the control says so for a while. The text is read for that, so it is done off the
    /// interface's thread. A press that was made is carried out though its plugin ended or the area
    /// is gone by then, unless another one came.
    pub(in crate::surface) fn copies(
        &mut self,
        same: &Same,
        text: Arc<str>,
        cx: &mut Context<Self>,
    ) {
        if self.locked {
            return;
        }
        self.presses += 1;
        let (same, press, whole) = (same.clone(), self.presses, text.clone());
        let copy = cx.background_spawn(async move { text_to_copy(&whole) });
        let copies = cx.spawn(async move |area, cx| {
            let copy = copy.await;
            let is_last = area.update(cx, |area, cx| {
                let is_last = area.presses == press;
                if is_last && area.kept.has_copied(&same, &text) {
                    cx.notify();
                }
                is_last
            });
            drop(text);
            if !is_last.unwrap_or(true) {
                return;
            }
            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(copy)));
            cx.background_executor().timer(COPIED).await;
            let _ = area.update(cx, |area, cx| {
                if area.presses == press && area.kept.has_said() {
                    cx.notify();
                }
            });
        });
        copies.detach();
    }
}
