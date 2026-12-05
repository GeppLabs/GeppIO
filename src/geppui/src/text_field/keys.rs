//! The text field's keyboard commands: the actions of [`crate::keymap::text_field`], each
//! handled on the field's element.
use gpui::{ClipboardItem, Context, Div, InteractiveElement, Stateful};

use super::TextField;
use crate::field_words::{next_boundary, prev_boundary, word_end, word_start};
use crate::keymap::text_field::{
    Copy, Cut, DeleteBackward, DeleteForward, DeleteWordBackward, DeleteWordForward, MoveLeft,
    MoveRight, MoveToEnd, MoveToStart, MoveWordLeft, MoveWordRight, Paste, Redo, SelectAll,
    SelectLeft, SelectRight, SelectToEnd, SelectToStart, SelectWordLeft, SelectWordRight, Submit,
    Undo,
};

impl TextField {
    /// The field's element with a handler for each of its actions.
    pub(super) fn on_actions(el: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        el.on_action(cx.listener(|f, _: &MoveLeft, _, cx| f.step_caret(true, false, false, cx)))
            .on_action(cx.listener(|f, _: &SelectLeft, _, cx| f.step_caret(true, false, true, cx)))
            .on_action(
                cx.listener(|f, _: &MoveWordLeft, _, cx| f.step_caret(true, true, false, cx)),
            )
            .on_action(
                cx.listener(|f, _: &SelectWordLeft, _, cx| f.step_caret(true, true, true, cx)),
            )
            .on_action(cx.listener(|f, _: &MoveRight, _, cx| f.step_caret(false, false, false, cx)))
            .on_action(
                cx.listener(|f, _: &SelectRight, _, cx| f.step_caret(false, false, true, cx)),
            )
            .on_action(
                cx.listener(|f, _: &MoveWordRight, _, cx| f.step_caret(false, true, false, cx)),
            )
            .on_action(
                cx.listener(|f, _: &SelectWordRight, _, cx| f.step_caret(false, true, true, cx)),
            )
            .on_action(cx.listener(|f, _: &MoveToStart, _, cx| f.caret_to_edge(false, false, cx)))
            .on_action(cx.listener(|f, _: &SelectToStart, _, cx| f.caret_to_edge(false, true, cx)))
            .on_action(cx.listener(|f, _: &MoveToEnd, _, cx| f.caret_to_edge(true, false, cx)))
            .on_action(cx.listener(|f, _: &SelectToEnd, _, cx| f.caret_to_edge(true, true, cx)))
            .on_action(cx.listener(|f, _: &DeleteBackward, _, cx| f.delete(true, false, cx)))
            .on_action(cx.listener(|f, _: &DeleteWordBackward, _, cx| f.delete(true, true, cx)))
            .on_action(cx.listener(|f, _: &DeleteForward, _, cx| f.delete(false, false, cx)))
            .on_action(cx.listener(|f, _: &DeleteWordForward, _, cx| f.delete(false, true, cx)))
            .on_action(cx.listener(|f, _: &SelectAll, _, cx| f.select_all(cx)))
            .on_action(cx.listener(|f, _: &Copy, _, cx| f.copy(false, cx)))
            .on_action(cx.listener(|f, _: &Cut, _, cx| f.copy(true, cx)))
            .on_action(cx.listener(|f, _: &Paste, _, cx| f.paste(cx)))
            .on_action(cx.listener(|f, _: &Undo, _, cx| f.step(true, cx)))
            .on_action(cx.listener(|f, _: &Redo, _, cx| f.step(false, cx)))
            .on_action(
                cx.listener(|_, _: &Submit, _, cx| cx.emit(super::TextFieldEvent::Submitted)),
            )
    }

    /// One character (or `word`) to the left (`back`) or right; `select` extends the
    /// selection. Without them, a selection collapses to its edge on that side.
    fn step_caret(&mut self, back: bool, word: bool, select: bool, cx: &mut Context<Self>) {
        let head = self.head();
        let to = match (back, word) {
            (true, true) => word_start(&self.text, head),
            (false, true) => word_end(&self.text, head),
            (true, false) if !select && !self.selection.is_empty() => self.selection.start,
            (false, false) if !select && !self.selection.is_empty() => self.selection.end,
            (true, false) => prev_boundary(&self.text, head),
            (false, false) => next_boundary(&self.text, head),
        };
        if select {
            self.select_to(to, cx)
        } else {
            self.move_to(to, cx)
        }
    }

    /// To the start or (`end`) the end of the text; `select` extends the selection.
    fn caret_to_edge(&mut self, end: bool, select: bool, cx: &mut Context<Self>) {
        let to = if end { self.text.len() } else { 0 };
        if select {
            self.select_to(to, cx)
        } else {
            self.move_to(to, cx)
        }
    }

    /// Deletes the selection, or one character (or `word`) before (`back`) or after the
    /// caret.
    fn delete(&mut self, back: bool, word: bool, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            self.replace(self.selection.clone(), "", cx);
            return;
        }
        let head = self.head();
        let range = match (back, word) {
            (true, true) => word_start(&self.text, head)..head,
            (true, false) => prev_boundary(&self.text, head)..head,
            (false, true) => head..word_end(&self.text, head),
            (false, false) => head..next_boundary(&self.text, head),
        };
        if !range.is_empty() {
            self.replace(range, "", cx);
        }
    }

    /// Copies the selection to the clipboard; `cut` then deletes it.
    fn copy(&mut self, cut: bool, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            return;
        }
        let text = self.text[self.selection.clone()].to_owned();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if cut {
            self.replace(self.selection.clone(), "", cx);
        }
    }

    /// Replaces the selection with the clipboard's text.
    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace(self.selection.clone(), &text, cx);
        }
    }
}
