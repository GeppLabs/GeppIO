//! A reusable code editor for GPUI hosts. It knows nothing about files, encodings or
//! documents: the host gives it text and receives its changes.
//!
//! - [`buffer`]: the LF-only text with line starts indexed in UTF-8 and UTF-16 units.
//! - [`words`]: character classes, word motions and visible columns.
//! - [`history`]: undo and redo with typing-run grouping.
//! - [`state`]: the pure model: the shared [`Document`], one view's [`Cursors`] and the
//!   [`Commands`] over both (`commands`, `lines` and `select` implement them).
//! - [`syntax`]: project-owned line tokenizers per [`Language`] and the incremental
//!   [`Highlighter`].
//! - [`search`]: literal search (case, whole words) for the multi-cursor commands.
//! - [`find`]: the find widget's search and replace (literal or regular expression,
//!   preserving case), and the session's find and replace history.
//! - [`brackets`]: bracket pairs outside strings and comments (matching, colourization).
//! - [`folding`]: folding ranges, each view's collapsed regions and the fold commands.
//! - [`occurrences`]: the word and selection occurrence highlights.
//! - [`column`](mod@column): box (column) selection.
//! - [`guides`]: indentation guides and the active one.
//! - [`style`]: font, metrics and colours (from the GeppUI theme by default).
//! - [`labels`]: the texts it shows, English unless the application installs its own.
//! - [`view`]: the GPUI view [`CodeEditor`] and its [`CodeEditorEvent`]s.
//!
//! Offsets are UTF-8 bytes of the LF text. The text never holds CR: inserted text is
//! normalized, so a host that keeps other line endings maps them itself. Displayed columns
//! count UTF-16 units from 1.
//!
//! # Views of one document
//!
//! [`CodeEditor::new`] creates a document with one view; [`CodeEditor::shared_view`] adds a
//! view of the same document. The views share
//! the text, the undo history, the versions, the indentation, the editing mode, the language
//! and the highlighting; each has its own selections, scroll, focus and find widget. An edit
//! in one view moves the other views' selections through it.
//!
//! # Change contract
//!
//! Every text change emits exactly one [`CodeEditorEvent::Changed`], from the view that
//! made it (typing, a command, the clipboard, IME, undo, redo); the other views of the same
//! document emit nothing for it (they only report [`CodeEditorEvent::SelectionChanged`]).
//! Programmatic [`CodeEditor::set_text`] emits no change.
//!
//! An [`EditorChange`] carries:
//! - `edits`: one [`TextEdit`] per replaced range. With one cursor and for most commands
//!   there is exactly one, as before. With several cursors (or for commands that touch
//!   several lines, such as comment toggles and indentation) there may be more. They never
//!   overlap and come in **descending** order of `range.start`, and every `range` is read in
//!   the text *before* the change. Because of the order, applying them one after another,
//!   each to the text the previous one left, gives the same result.
//! - `version`: grows by exactly one per change.
//! - `alternative_version`: an alternative version id (equal for equal texts reached
//!   through undo and redo).
//!
//! An undo or redo of a multi-cursor step is one change with as many edits.
//!
//! # Multiple cursors
//!
//! A view holds one or more selections; the first is the primary one (the status bar's
//! position, the platform IME's selection, the reveal target). Typing, deletion, Enter, Tab,
//! clipboard, motions and their Shift extension apply to every selection, and overlapping
//! selections merge. IME composition applies to the primary selection only: the other
//! selections follow its edits without receiving the composed text.
// The editor moves to a crate of its own (planned structure in docs/architecture/crates.md);
// the items of these modules are documented as they move.
#[allow(missing_docs)]
pub mod brackets;
#[allow(missing_docs)]
pub mod buffer;
#[allow(missing_docs)]
pub mod column;
#[allow(missing_docs)]
mod commands;
#[allow(missing_docs)]
pub mod find;
#[allow(missing_docs)]
pub mod folding;
pub mod guides;
#[allow(missing_docs)]
pub mod history;
pub mod labels;
mod lines;
#[allow(missing_docs)]
pub mod occurrences;
pub mod search;
mod select;
#[allow(missing_docs)]
pub mod state;
pub mod style;
#[allow(missing_docs)]
pub mod syntax;
#[allow(missing_docs)]
pub mod view;
#[allow(missing_docs)]
pub mod words;

pub use buffer::{Point, TextBuffer};
pub use find::{FindOptions, Matcher};
pub use folding::{FoldAction, FoldRange, Folds};
pub use history::EditKind;
pub use labels::EditorLabels;
pub use select::MAX_OCCURRENCES;
pub use state::{
    ChangeKind, Clip, Commands, Cursors, Document, Editing, EditorChange, EditorState, Indent,
    Motion, Position, Selection, TextEdit, detect_indent,
};
pub use style::{EditorColors, EditorStyle, SyntaxColors};
pub use syntax::{Highlighter, Language, LineState, Token, TokenKind, tokenize_line};
pub use view::{CodeEditor, CodeEditorEvent};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_blink;
