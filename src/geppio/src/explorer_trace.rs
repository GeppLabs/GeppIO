//! The Explorer's part of the application state that the trace and the test channel read
//! ([`crate::app_state`]): the names, levels and kinds of its first rows, never a path, and,
//! in the test builds, where its tree is in its range.
use geppio_core::explorer::tree;

use crate::workbench::Workbench;

/// The most rows the state lists, the first ones: a large project does not make every state,
/// and so every idle wait of the test channel, build an entry per row.
pub(crate) const TRACED_ROWS: usize = 256;

impl Workbench {
    /// The trace's view of the Explorer: the names, levels, kinds and unfolded state of its
    /// first [`TRACED_ROWS`] rows, the focus, the error and the notice; never a path.
    pub(crate) fn trace_explorer(&self) -> serde_json::Value {
        let session = self.explorer.session();
        let tr = crate::i18n::current();
        let rows = tree::rows_up_to(session, TRACED_ROWS);
        // The tree's cursor, else its first row.
        let focus = self
            .explorer
            .tree
            .focused(session)
            .and_then(|id| session.node(id));
        let focus = focus.map(|node| tr.arg(&node.label()));
        serde_json::json!({
            "rows": rows
                .iter()
                .map(|row| serde_json::json!([
                    tr.arg(&row.node.label()),
                    row.level,
                    row.node.kind.as_str(),
                    session.is_expanded(row.node.id),
                ]))
                .collect::<Vec<_>>(),
            "focus": focus,
            "error": session.error().map(|error| tr.text(error)),
            "notice": session.mutation_notice().map(|notice| tr.text(notice)),
            "busy": self.explorer.busy,
            "git": self.explorer.has_git,
        })
    }

    /// Where the Explorer's live tree is in its range, for the timed runs (the test builds
    /// only): the rows it shows (a folder's line counts as one), the CSS pixels it is scrolled
    /// and the most it scrolls, and the rows the last frame showed and built (from, to).
    #[cfg(any(test, feature = "automation"))]
    pub(crate) fn trace_explorer_tree(&self) -> serde_json::Value {
        let state = self.explorer.tree.state();
        let list = state.list();
        let (shown, built) = (list.visible_range(), list.rendered_range());
        serde_json::json!({
            "rows": state.shown(),
            "top": list.scroll_top(),
            "max": list.max_scroll(),
            "shown": [shown.start, shown.end],
            "built": [built.start, built.end],
        })
    }
}
