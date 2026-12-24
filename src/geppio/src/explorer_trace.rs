//! The Explorer's part of the application state that the trace and the test channel read
//! ([`crate::app_state`]): the names, levels and kinds of its first rows, the remembered
//! project and the name form, never a path, and, in the test builds, where its tree is in its
//! range and the listing in flight.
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

    /// The trace's view of the remembered project: the preference, the remembered folder's
    /// name (never its path), the metadata error and the notice.
    pub(crate) fn trace_workspace(&self) -> serde_json::Value {
        let tr = crate::i18n::current();
        self.explorer
            .workspace
            .as_ref()
            .map_or(serde_json::Value::Null, |status| {
                serde_json::json!({
                    "remember": status.remember,
                    "recovery": status.recovery.as_ref().map(|r| crate::i18n::current().arg(&r.name)),
                    // The remembered tabs and drafts the popover counts (never a name).
                    "tabs": status.recovery.as_ref().map(|r| r.tabs),
                    "unsaved": status.recovery.as_ref().map(|r| r.unsaved),
                    "error": status.error.is_some(),
                    "notice": status.notice.as_ref().map(|notice| tr.text(notice)),
                    "restoring": self.explorer.restoring,
                })
            })
    }

    /// The trace's view of the name form: the operation and the field's text.
    pub(crate) fn trace_form(&self, cx: &gpui::App) -> serde_json::Value {
        self.explorer
            .form
            .as_ref()
            .map_or(serde_json::Value::Null, |form| {
                serde_json::json!({
                    "operation": form.operation.as_str(),
                    "name": self.explorer.form_field.read(cx).text(),
                    "submitting": form.submitting,
                })
            })
    }

    /// The listing in flight, for the cases (the test builds only): the folder whose
    /// progress row shows (its name, `null` when none or when the folder is not a row yet)
    /// and its count, or the count on the line under the tree; whether Stop was asked
    /// for the operation in flight or, with none in flight, whether the Explorer says that a
    /// listing stopped; and the count announced when the last listing that showed progress
    /// ended.
    #[cfg(any(test, feature = "automation"))]
    pub(crate) fn trace_explorer_listing(&self) -> serde_json::Value {
        let session = self.explorer.session();
        let tr = crate::i18n::current();
        let shown = self.explorer.tree.listing();
        let folder = shown.and_then(|shown| session.node(shown.folder));
        let listing = &self.explorer.listing;
        serde_json::json!({
            "folder": folder.map(|node| tr.arg(&node.label())),
            "count": shown.or(listing.line()).map_or(0, |shown| shown.count),
            "stopped": listing.stopped(session),
            "announced": listing.announced().map(|text| tr.text(text)),
        })
    }

    /// Where the Explorer's live tree is in its range, for the timed runs (the test builds
    /// only): the rows it shows (a folder's line counts as one), the CSS pixels it is scrolled
    /// and the most it scrolls, the rows the last frame showed and built (from, to), and how
    /// long it held the interface's thread ([`crate::explorer_took::Times`]), in microseconds:
    /// to ask for looks at the disk and take what they found, for the Explorer's changes and for
    /// the listings' progress rows, all since the window opened, and the longest stop since the
    /// last operation started. And whether a folder is due or being looked at, for the test
    /// channel.
    #[cfg(any(test, feature = "automation"))]
    pub(crate) fn trace_explorer_tree(&self) -> serde_json::Value {
        let state = self.explorer.tree.state();
        let list = state.list();
        let (shown, built) = (list.visible_range(), list.rendered_range());
        let took = self.explorer.tree.took().times();
        let us = |time: std::time::Duration| u64::try_from(time.as_micros()).unwrap_or(u64::MAX);
        serde_json::json!({
            "rows": state.shown(),
            "top": list.scroll_top(),
            "max": list.max_scroll(),
            "shown": [shown.start, shown.end],
            "built": [built.start, built.end],
            "foundUs": us(took.found),
            "syncUs": us(took.changes),
            "progressUs": us(took.progress),
            "longestStopUs": us(took.longest_stop),
            "looks": self.tree_looks(),
        })
    }
}
