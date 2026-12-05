//! The code editor's actions, its key contexts and its default keys.
//!
//! Ctrl+K starts a fold chord: the editor's context then also holds [`CHORD`] until the
//! next key, which either sends one of the chord's actions or is swallowed.
use gpui::actions;

use super::{ANY, Keymap, bind_each};

/// The key context of the code editor's text.
pub const CONTEXT: &str = "CodeEditor";
/// The identifier the editor's context holds while a Ctrl+K chord waits for its second key.
pub const CHORD: &str = "fold_chord";

actions!(
    geppui_editor,
    [
        /// Starts the fold chord (its second key folds or unfolds).
        FoldChord,
        /// Chord: folds every region.
        FoldAll,
        /// Chord: unfolds every region.
        UnfoldAll,
        /// Chord: folds or unfolds the region at the caret.
        ToggleFold,
        /// Chord: folds the region at the caret and the regions inside it.
        FoldRecursively,
        /// Chord: unfolds the region at the caret and the regions inside it.
        UnfoldRecursively,
        /// Folds the region at the caret.
        Fold,
        /// Unfolds the region at the caret.
        Unfold,
        /// Closes the read-only notice, the find widget, the extra carets or the selection,
        /// the first of them that shows.
        Cancel,
        /// Extends the box selection one column to the left.
        ColumnLeft,
        /// Extends the box selection one column to the right.
        ColumnRight,
        /// Extends the box selection one line up.
        ColumnUp,
        /// Extends the box selection one line down.
        ColumnDown,
        /// Extends the box selection one page up.
        ColumnPageUp,
        /// Extends the box selection one page down.
        ColumnPageDown,
        /// One character to the left.
        MoveLeft,
        /// Extends the selection one character to the left.
        SelectLeft,
        /// One word to the left.
        MoveWordLeft,
        /// Extends the selection one word to the left.
        SelectWordLeft,
        /// One character to the right.
        MoveRight,
        /// Extends the selection one character to the right.
        SelectRight,
        /// One word to the right.
        MoveWordRight,
        /// Extends the selection one word to the right.
        SelectWordRight,
        /// One line up.
        MoveUp,
        /// Extends the selection one line up.
        SelectUp,
        /// One line down.
        MoveDown,
        /// Extends the selection one line down.
        SelectDown,
        /// Adds a caret on the line above.
        AddCursorAbove,
        /// Adds a caret on the line below.
        AddCursorBelow,
        /// Moves the selected lines up.
        MoveLinesUp,
        /// Moves the selected lines down.
        MoveLinesDown,
        /// Copies the selected lines above them.
        CopyLinesUp,
        /// Copies the selected lines below them.
        CopyLinesDown,
        /// Scrolls one line up without moving the caret.
        ScrollLineUp,
        /// Scrolls one line down without moving the caret.
        ScrollLineDown,
        /// To the start of the line.
        MoveLineStart,
        /// Extends the selection to the start of the line.
        SelectLineStart,
        /// To the end of the line.
        MoveLineEnd,
        /// Extends the selection to the end of the line.
        SelectLineEnd,
        /// To the start of the document.
        MoveDocStart,
        /// Extends the selection to the start of the document.
        SelectDocStart,
        /// To the end of the document.
        MoveDocEnd,
        /// Extends the selection to the end of the document.
        SelectDocEnd,
        /// One page up.
        PageUp,
        /// Extends the selection one page up.
        SelectPageUp,
        /// One page down.
        PageDown,
        /// Extends the selection one page down.
        SelectPageDown,
        /// Selects the whole document.
        SelectAll,
        /// Adds or removes a block comment around the selection.
        ToggleBlockComment,
        /// Copies the selections (or the caret lines).
        Copy,
        /// Copies, then deletes the selections (or the caret lines).
        Cut,
        /// Inserts the clipboard's text.
        Paste,
        /// Undoes the last change.
        Undo,
        /// Redoes the last undone change.
        Redo,
        /// Deletes the selection or the character on the left.
        DeleteLeft,
        /// Deletes the selection or back to the start of the word.
        DeleteWordLeft,
        /// Deletes the selection or the character on the right.
        DeleteRight,
        /// Deletes the selection or up to the end of the word.
        DeleteWordRight,
        /// Inserts a line below the caret's line.
        InsertLineBelow,
        /// Inserts a line above the caret's line.
        InsertLineAbove,
        /// Breaks the line at the caret.
        Newline,
        /// Inserts a tab, or indents the selected lines.
        Tab,
        /// Outdents the caret's or the selected lines.
        Outdent,
        /// Deletes the caret's or the selected lines.
        DeleteLines,
        /// Selects the caret's line, then the next one.
        ExpandLineSelection,
        /// Selects every occurrence of the selection or the word.
        SelectAllOccurrences,
        /// Opens the find widget.
        OpenFind,
        /// Opens the find widget with its replace row.
        OpenReplace,
        /// The next match (opens the find widget when it is closed).
        FindNext,
        /// The previous match.
        FindPrevious,
        /// Selects every match (the find widget is open).
        SelectAllMatches,
        /// Toggles Match Case (the find widget is open).
        ToggleMatchCase,
        /// Toggles Match Whole Word (the find widget is open).
        ToggleWholeWord,
        /// Toggles Use Regular Expression (the find widget is open).
        ToggleRegex,
        /// Toggles Preserve Case (the find widget is open).
        TogglePreserveCase,
        /// Toggles Find in Selection (the find widget is open).
        ToggleInSelection,
        /// Indents the selected lines.
        IndentLines,
        /// Outdents the selected lines.
        OutdentLines,
        /// Adds or removes a line comment on the selected lines.
        ToggleLineComment,
        /// Adds a caret at the next occurrence of the selection or the word.
        AddNextOccurrence,
        /// Undoes the last caret change.
        CursorUndo,
    ]
);

/// The code editor's default keys. Home, End and Page Up/Down ignore Alt; Escape ignores
/// every modifier.
pub fn bindings() -> Keymap {
    let mut k = Keymap::new();
    let c = CONTEXT;
    bind_each(&mut k, &["ctrl-"], "k", FoldChord, c);
    bind_each(&mut k, &ANY, "escape", Cancel, c);
    bind_each(&mut k, &["ctrl-", "ctrl-shift-"], "{", Fold, c);
    bind_each(&mut k, &["ctrl-shift-"], "[", Fold, c);
    bind_each(&mut k, &["ctrl-", "ctrl-shift-"], "}", Unfold, c);
    bind_each(&mut k, &["ctrl-shift-"], "]", Unfold, c);
    let column = ["ctrl-alt-shift-"];
    bind_each(&mut k, &column, "left", ColumnLeft, c);
    bind_each(&mut k, &column, "right", ColumnRight, c);
    bind_each(&mut k, &column, "up", ColumnUp, c);
    bind_each(&mut k, &column, "down", ColumnDown, c);
    bind_each(&mut k, &column, "pageup", ColumnPageUp, c);
    bind_each(&mut k, &column, "pagedown", ColumnPageDown, c);
    bind_each(&mut k, &[""], "left", MoveLeft, c);
    bind_each(&mut k, &["shift-"], "left", SelectLeft, c);
    bind_each(&mut k, &["ctrl-"], "left", MoveWordLeft, c);
    bind_each(&mut k, &["ctrl-shift-"], "left", SelectWordLeft, c);
    bind_each(&mut k, &[""], "right", MoveRight, c);
    bind_each(&mut k, &["shift-"], "right", SelectRight, c);
    bind_each(&mut k, &["ctrl-"], "right", MoveWordRight, c);
    bind_each(&mut k, &["ctrl-shift-"], "right", SelectWordRight, c);
    bind_each(&mut k, &[""], "up", MoveUp, c);
    bind_each(&mut k, &["shift-", "ctrl-shift-"], "up", SelectUp, c);
    bind_each(&mut k, &[""], "down", MoveDown, c);
    bind_each(&mut k, &["shift-", "ctrl-shift-"], "down", SelectDown, c);
    bind_each(&mut k, &["ctrl-alt-"], "up", AddCursorAbove, c);
    bind_each(&mut k, &["ctrl-alt-"], "down", AddCursorBelow, c);
    bind_each(&mut k, &["alt-"], "up", MoveLinesUp, c);
    bind_each(&mut k, &["alt-"], "down", MoveLinesDown, c);
    bind_each(&mut k, &["alt-shift-"], "up", CopyLinesUp, c);
    bind_each(&mut k, &["alt-shift-"], "down", CopyLinesDown, c);
    bind_each(&mut k, &["ctrl-"], "up", ScrollLineUp, c);
    bind_each(&mut k, &["ctrl-"], "down", ScrollLineDown, c);
    let line = ["", "alt-", "ctrl-alt-"];
    let line_shifted = ["shift-", "alt-shift-", "ctrl-alt-shift-"];
    bind_each(&mut k, &line, "home", MoveLineStart, c);
    bind_each(&mut k, &line_shifted, "home", SelectLineStart, c);
    bind_each(&mut k, &line, "end", MoveLineEnd, c);
    bind_each(&mut k, &line_shifted, "end", SelectLineEnd, c);
    bind_each(&mut k, &["ctrl-"], "home", MoveDocStart, c);
    bind_each(&mut k, &["ctrl-shift-"], "home", SelectDocStart, c);
    bind_each(&mut k, &["ctrl-"], "end", MoveDocEnd, c);
    bind_each(&mut k, &["ctrl-shift-"], "end", SelectDocEnd, c);
    bind_each(&mut k, &line, "pageup", PageUp, c);
    bind_each(&mut k, &["shift-", "alt-shift-"], "pageup", SelectPageUp, c);
    bind_each(&mut k, &line, "pagedown", PageDown, c);
    bind_each(
        &mut k,
        &["shift-", "alt-shift-"],
        "pagedown",
        SelectPageDown,
        c,
    );
    bind_each(&mut k, &["ctrl-"], "a", SelectAll, c);
    bind_each(&mut k, &["alt-shift-"], "a", ToggleBlockComment, c);
    bind_each(&mut k, &["ctrl-"], "c", Copy, c);
    bind_each(&mut k, &["ctrl-"], "insert", Copy, c);
    bind_each(&mut k, &["ctrl-"], "x", Cut, c);
    bind_each(&mut k, &["shift-"], "delete", Cut, c);
    bind_each(&mut k, &["ctrl-"], "v", Paste, c);
    let insert = ["shift-", "alt-shift-", "ctrl-alt-shift-"];
    bind_each(&mut k, &insert, "insert", Paste, c);
    bind_each(&mut k, &["ctrl-"], "z", Undo, c);
    bind_each(&mut k, &["ctrl-"], "y", Redo, c);
    bind_each(&mut k, &["ctrl-shift-"], "z", Redo, c);
    bind_each(&mut k, &["", "shift-"], "backspace", DeleteLeft, c);
    bind_each(
        &mut k,
        &["ctrl-", "ctrl-shift-"],
        "backspace",
        DeleteWordLeft,
        c,
    );
    bind_each(&mut k, &[""], "delete", DeleteRight, c);
    bind_each(&mut k, &["ctrl-"], "delete", DeleteWordRight, c);
    bind_each(&mut k, &["ctrl-"], "enter", InsertLineBelow, c);
    bind_each(&mut k, &["ctrl-shift-"], "enter", InsertLineAbove, c);
    bind_each(&mut k, &["", "shift-"], "enter", Newline, c);
    bind_each(
        &mut k,
        &["alt-", "alt-shift-"],
        "enter",
        SelectAllMatches,
        c,
    );
    bind_each(&mut k, &[""], "tab", Tab, c);
    bind_each(&mut k, &["shift-"], "tab", Outdent, c);
    bind_each(&mut k, &["ctrl-shift-"], "k", DeleteLines, c);
    bind_each(&mut k, &["ctrl-"], "l", ExpandLineSelection, c);
    bind_each(&mut k, &["ctrl-shift-"], "l", SelectAllOccurrences, c);
    bind_each(&mut k, &["ctrl-"], "f", OpenFind, c);
    bind_each(&mut k, &["ctrl-"], "h", OpenReplace, c);
    bind_each(&mut k, &[""], "f3", FindNext, c);
    bind_each(&mut k, &["shift-"], "f3", FindPrevious, c);
    let toggle = ["alt-", "alt-shift-"];
    bind_each(&mut k, &toggle, "c", ToggleMatchCase, c);
    bind_each(&mut k, &toggle, "w", ToggleWholeWord, c);
    bind_each(&mut k, &toggle, "r", ToggleRegex, c);
    bind_each(&mut k, &toggle, "p", TogglePreserveCase, c);
    bind_each(&mut k, &toggle, "l", ToggleInSelection, c);
    bind_each(&mut k, &["ctrl-"], "]", IndentLines, c);
    bind_each(&mut k, &["ctrl-"], "[", OutdentLines, c);
    bind_each(&mut k, &["ctrl-", "ctrl-shift-"], "/", ToggleLineComment, c);
    bind_each(&mut k, &["ctrl-"], "d", AddNextOccurrence, c);
    bind_each(&mut k, &["ctrl-"], "u", CursorUndo, c);
    // The chord's second keys, after the rest: in the chord they win over the same keys.
    let chord = format!("{CONTEXT} && {CHORD}");
    let either = ["ctrl-", "ctrl-shift-"];
    bind_each(&mut k, &either, "0", FoldAll, &chord);
    bind_each(&mut k, &either, "j", UnfoldAll, &chord);
    bind_each(&mut k, &either, "l", ToggleFold, &chord);
    bind_each(&mut k, &either, "[", FoldRecursively, &chord);
    bind_each(&mut k, &either, "]", UnfoldRecursively, &chord);
    k
}
