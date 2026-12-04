//! The view's automation id, the ids of its parts and its accessible name.
use gpui::{Context, SharedString};

use super::CodeEditor;

impl CodeEditor {
    /// The automation id of one of the view's parts, `{id}-{part}`: for a view
    /// `document-3-editor`, its find widget's next button is `document-3-editor-find-next`.
    pub(super) fn part_id(&self, part: &str) -> SharedString {
        SharedString::from(format!("{}-{part}", self.id))
    }

    /// Accessible name (`aria-label`).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn set_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.label = Some(label.into());
        cx.notify();
    }
}
