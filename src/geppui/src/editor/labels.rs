//! The texts a code editor shows: its find widget's labels, tooltips and match count, and
//! the notice of a refused edit in a read-only editor.
//!
//! They are English by default. An application that shows another language installs its
//! own with [`EditorLabels::install`] (again whenever its language changes); every editor
//! reads them when it draws.
use gpui::{App, Global, SharedString};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorLabels {
    /// The find input's placeholder and name.
    pub find: SharedString,
    /// The replace input's placeholder and name.
    pub replace: SharedString,
    /// The find widget's accessible name.
    pub find_replace: SharedString,
    pub match_case: SharedString,
    pub whole_word: SharedString,
    pub regex: SharedString,
    pub previous: SharedString,
    pub next: SharedString,
    pub in_selection: SharedString,
    pub close: SharedString,
    /// The chevron that shows or hides the replace row.
    pub toggle_replace: SharedString,
    pub replace_one: SharedString,
    pub replace_all: SharedString,
    pub preserve_case: SharedString,
    /// The match count when nothing matches.
    pub no_results: SharedString,
    /// The match count: `{0}` is the current match (or `?`), `{1}` the total.
    pub count: SharedString,
    /// Appended to a focused input's placeholder once its history has entries.
    pub history_hint: SharedString,
    /// Shown above the caret after an edit was refused in a read-only editor.
    pub read_only: SharedString,
}

impl Default for EditorLabels {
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
        }
    }
}

impl Global for EditorLabels {}

impl EditorLabels {
    /// Makes these the labels of every editor of the application.
    pub fn install(self, cx: &mut App) {
        cx.set_global(self);
    }

    /// The labels the application installed, or the English defaults.
    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_default()
    }

    /// The match count for the `position` (1-based, or `?`) of `total` matches.
    pub fn count(&self, position: &str, total: &str) -> String {
        let mut out = String::with_capacity(self.count.len() + position.len() + total.len());
        let mut rest = self.count.as_ref();
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let tail = &rest[open..];
            if let Some(after) = tail.strip_prefix("{0}") {
                out.push_str(position);
                rest = after;
            } else if let Some(after) = tail.strip_prefix("{1}") {
                out.push_str(total);
                rest = after;
            } else {
                out.push('{');
                rest = &tail[1..];
            }
        }
        out.push_str(rest);
        out
    }
}
