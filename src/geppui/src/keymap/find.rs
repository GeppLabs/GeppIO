//! The code editor's find widget: its actions, its key contexts and its default keys. The
//! widget's inputs are text fields; the bindings that must win over a text field's own
//! (Enter) name the field inside the widget's input and come after the text field's in the
//! defaults. F3, the option toggles and Alt+Enter are the editor's actions
//! ([`super::editor`]), which act the same with the focus in the widget.
use gpui::actions;

use super::{ANY, Keymap, bind_each, editor, text_field};

/// The key context of the find widget.
pub const CONTEXT: &str = "CodeEditorFind";
/// The key context of its find input.
pub const QUERY: &str = "FindQuery";
/// The key context of its replace input.
pub const REPLACE: &str = "FindReplace";

actions!(
    geppui_find,
    [
        /// Closes the find widget and returns to the text.
        Close,
        /// The input's previous history entry.
        HistoryPrevious,
        /// The input's next history entry.
        HistoryNext,
        /// The next match.
        NextMatch,
        /// The previous match.
        PreviousMatch,
        /// Replaces the current match.
        ReplaceOne,
        /// Replaces every match.
        ReplaceAll,
        /// Selects the find input's text and focuses it.
        FocusQuery,
        /// Opens the replace row, selects its text and focuses it.
        FocusReplace,
        /// With the replace row open: the replace input.
        NextInput,
        /// With the replace row open: the find input.
        PreviousInput,
    ]
);

/// The find widget's default keys.
pub fn bindings() -> Keymap {
    let mut k = Keymap::new();
    let input = format!("{CONTEXT} > {}", text_field::CONTEXT);
    let query = format!("{QUERY} > {}", text_field::CONTEXT);
    let replace = format!("{REPLACE} > {}", text_field::CONTEXT);
    bind_each(&mut k, &ANY, "escape", Close, CONTEXT);
    bind_each(&mut k, &[""], "up", HistoryPrevious, CONTEXT);
    bind_each(&mut k, &[""], "down", HistoryNext, CONTEXT);
    bind_each(&mut k, &[""], "enter", NextMatch, &query);
    bind_each(&mut k, &["shift-"], "enter", PreviousMatch, &query);
    bind_each(&mut k, &["", "shift-"], "enter", ReplaceOne, &replace);
    bind_each(
        &mut k,
        &["ctrl-alt-", "ctrl-alt-shift-"],
        "enter",
        ReplaceAll,
        &input,
    );
    let alt = ["alt-", "alt-shift-"];
    bind_each(&mut k, &alt, "enter", editor::SelectAllMatches, &input);
    bind_each(&mut k, &["ctrl-shift-"], "1", ReplaceOne, CONTEXT);
    bind_each(&mut k, &["ctrl-"], "f", FocusQuery, CONTEXT);
    bind_each(&mut k, &["ctrl-"], "h", FocusReplace, CONTEXT);
    bind_each(&mut k, &[""], "tab", NextInput, CONTEXT);
    bind_each(&mut k, &["shift-"], "tab", PreviousInput, CONTEXT);
    k
}
