//! The texts a code editor shows: its find widget's labels, tooltips, toggle glyphs and
//! match count, and the notice of a refused edit in a read-only editor.
//!
//! They are part of the [`crate::Labels`] a host installs (English by default); every editor
//! reads them when it draws.
use gpui::SharedString;

/// The code editor's texts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorLabels {
    /// The find input's placeholder and name.
    pub find: SharedString,
    /// The replace input's placeholder and name.
    pub replace: SharedString,
    /// The find widget's accessible name.
    pub find_replace: SharedString,
    /// The match-case toggle's name and tooltip.
    pub match_case: SharedString,
    /// The whole-word toggle's name and tooltip.
    pub whole_word: SharedString,
    /// The regular-expression toggle's name and tooltip.
    pub regex: SharedString,
    /// The previous-match button's name and tooltip.
    pub previous: SharedString,
    /// The next-match button's name and tooltip.
    pub next: SharedString,
    /// The find-in-selection toggle's name and tooltip.
    pub in_selection: SharedString,
    /// The close button's name and tooltip.
    pub close: SharedString,
    /// The chevron that shows or hides the replace row.
    pub toggle_replace: SharedString,
    /// The replace-one button's name and tooltip.
    pub replace_one: SharedString,
    /// The replace-all button's name and tooltip.
    pub replace_all: SharedString,
    /// The preserve-case toggle's name and tooltip.
    pub preserve_case: SharedString,
    /// The match count when nothing matches.
    pub no_results: SharedString,
    /// The match count: `{0}` is the current match (or `?`), `{1}` the total.
    pub count: SharedString,
    /// Appended to a focused input's placeholder once its history has entries.
    pub history_hint: SharedString,
    /// Shown above the caret after an edit was refused in a read-only editor.
    pub read_only: SharedString,
    /// The glyph drawn on the match-case toggle.
    pub match_case_glyph: SharedString,
    /// The glyph drawn on the whole-word toggle.
    pub whole_word_glyph: SharedString,
    /// The glyph drawn on the regular-expression toggle.
    pub regex_glyph: SharedString,
    /// The glyph drawn on the preserve-case toggle.
    pub preserve_case_glyph: SharedString,
}

impl Default for EditorLabels {
    /// The English texts.
    fn default() -> Self {
        Self {
            find: "Find".into(),
            replace: "Replace".into(),
            find_replace: "Find / Replace".into(),
            match_case: "Match case (Alt+C)".into(),
            whole_word: "Match whole word (Alt+W)".into(),
            regex: "Use regular expression (Alt+R)".into(),
            previous: "Previous match (Shift+F3)".into(),
            next: "Next match (F3)".into(),
            in_selection: "Find in selection (Alt+L)".into(),
            close: "Close (Escape)".into(),
            toggle_replace: "Toggle replace".into(),
            replace_one: "Replace (Ctrl+Shift+1)".into(),
            replace_all: "Replace all (Ctrl+Alt+Enter)".into(),
            preserve_case: "Preserve case (Alt+P)".into(),
            no_results: "No results".into(),
            count: "{0} of {1}".into(),
            history_hint: " (\u{21c5} for history)".into(),
            read_only: "Cannot edit in a read-only editor".into(),
            match_case_glyph: "Aa".into(),
            whole_word_glyph: "ab".into(),
            regex_glyph: ".*".into(),
            preserve_case_glyph: "AB".into(),
        }
    }
}

impl EditorLabels {
    /// The match count for the `position` (1-based, or `?`) of `total` matches.
    pub fn count(&self, position: &str, total: &str) -> String {
        crate::labels::fill(&self.count, &[position, total])
    }
}
