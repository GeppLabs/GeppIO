//! The text field's actions, its key context and its default keys.
use gpui::actions;

use super::{ANY, Keymap, bind_each};

/// The key context of a text field.
pub const CONTEXT: &str = "TextField";

actions!(
    geppui_text_field,
    [
        /// One character to the left, or to the selection's start.
        MoveLeft,
        /// Extends the selection one character to the left.
        SelectLeft,
        /// To the start of the word on the left.
        MoveWordLeft,
        /// Extends the selection to the start of the word on the left.
        SelectWordLeft,
        /// One character to the right, or to the selection's end.
        MoveRight,
        /// Extends the selection one character to the right.
        SelectRight,
        /// To the end of the word on the right.
        MoveWordRight,
        /// Extends the selection to the end of the word on the right.
        SelectWordRight,
        /// To the start of the text.
        MoveToStart,
        /// Extends the selection to the start of the text.
        SelectToStart,
        /// To the end of the text.
        MoveToEnd,
        /// Extends the selection to the end of the text.
        SelectToEnd,
        /// Deletes the selection, or the character on the left.
        DeleteBackward,
        /// Deletes the selection, or back to the start of the word.
        DeleteWordBackward,
        /// Deletes the selection, or the character on the right.
        DeleteForward,
        /// Deletes the selection, or up to the end of the word.
        DeleteWordForward,
        /// Selects the whole text.
        SelectAll,
        /// Copies the selection.
        Copy,
        /// Copies the selection, then deletes it.
        Cut,
        /// Replaces the selection with the clipboard's text.
        Paste,
        /// Undoes the last change.
        Undo,
        /// Redoes the last undone change.
        Redo,
        /// Submits the field (its `Submitted` event).
        Submit,
    ]
);

/// The text field's default keys. An arrow, Home, End, Backspace and Delete ignore Alt
/// (Ctrl with Alt is not Ctrl); Enter submits whatever the modifiers.
pub fn bindings() -> Keymap {
    let mut k = Keymap::new();
    let plain = ["", "alt-", "ctrl-alt-"];
    let shifted = ["shift-", "alt-shift-", "ctrl-alt-shift-"];
    bind_each(&mut k, &plain, "left", MoveLeft, CONTEXT);
    bind_each(&mut k, &shifted, "left", SelectLeft, CONTEXT);
    bind_each(&mut k, &["ctrl-"], "left", MoveWordLeft, CONTEXT);
    bind_each(&mut k, &["ctrl-shift-"], "left", SelectWordLeft, CONTEXT);
    bind_each(&mut k, &plain, "right", MoveRight, CONTEXT);
    bind_each(&mut k, &shifted, "right", SelectRight, CONTEXT);
    bind_each(&mut k, &["ctrl-"], "right", MoveWordRight, CONTEXT);
    bind_each(&mut k, &["ctrl-shift-"], "right", SelectWordRight, CONTEXT);
    let edge = ["", "ctrl-", "alt-", "ctrl-alt-"];
    let edge_shifted = ["shift-", "ctrl-shift-", "alt-shift-", "ctrl-alt-shift-"];
    bind_each(&mut k, &edge, "home", MoveToStart, CONTEXT);
    bind_each(&mut k, &edge_shifted, "home", SelectToStart, CONTEXT);
    bind_each(&mut k, &edge, "end", MoveToEnd, CONTEXT);
    bind_each(&mut k, &edge_shifted, "end", SelectToEnd, CONTEXT);
    let delete = [
        "",
        "shift-",
        "alt-",
        "alt-shift-",
        "ctrl-alt-",
        "ctrl-alt-shift-",
    ];
    let word = ["ctrl-", "ctrl-shift-"];
    bind_each(&mut k, &delete, "backspace", DeleteBackward, CONTEXT);
    bind_each(&mut k, &word, "backspace", DeleteWordBackward, CONTEXT);
    bind_each(&mut k, &delete, "delete", DeleteForward, CONTEXT);
    bind_each(&mut k, &word, "delete", DeleteWordForward, CONTEXT);
    bind_each(&mut k, &word, "a", SelectAll, CONTEXT);
    bind_each(&mut k, &word, "c", Copy, CONTEXT);
    bind_each(&mut k, &word, "x", Cut, CONTEXT);
    bind_each(&mut k, &word, "v", Paste, CONTEXT);
    bind_each(&mut k, &["ctrl-"], "z", Undo, CONTEXT);
    bind_each(&mut k, &word, "y", Redo, CONTEXT);
    bind_each(&mut k, &["ctrl-shift-"], "z", Redo, CONTEXT);
    bind_each(&mut k, &ANY, "enter", Submit, CONTEXT);
    k
}
