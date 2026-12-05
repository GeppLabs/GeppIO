//! The virtual list's and the tree's actions, key contexts and default keys
//! ([`crate::list`](mod@crate::list), [`crate::tree`](mod@crate::tree)). The list holds the focus; its rows never do.
use super::Keymap;

/// The virtual list: moving the cursor, extending and toggling the selection, activating.
/// Ctrl and Alt combinations not listed are left to others.
pub mod list {
    use gpui::actions;

    use super::super::{Keymap, bind_each};

    /// The key context of a list that holds the focus.
    pub const CONTEXT: &str = "List";

    actions!(
        geppui_list,
        [
            /// The cursor and the selection to the previous row.
            Previous,
            /// The cursor and the selection to the next row.
            Next,
            /// The cursor and the selection to the first row.
            First,
            /// The cursor and the selection to the last row.
            Last,
            /// The cursor and the selection one page up.
            PageUp,
            /// The cursor and the selection one page down.
            PageDown,
            /// The selection extended from its anchor to the previous row (several rows).
            ExtendPrevious,
            /// The selection extended from its anchor to the next row (several rows).
            ExtendNext,
            /// The selection extended from its anchor to the first row (several rows).
            ExtendFirst,
            /// The selection extended from its anchor to the last row (several rows).
            ExtendLast,
            /// The cursor alone to the previous row (several rows).
            CursorPrevious,
            /// The cursor alone to the next row (several rows).
            CursorNext,
            /// The cursor's row in or out of the selection (several rows); selects it (one row).
            Toggle,
            /// Every row selected (several rows).
            SelectAll,
            /// Activates the cursor's row, once per press.
            Activate,
        ]
    );

    /// The list's default keys.
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        let c = CONTEXT;
        bind_each(&mut k, &[""], "up", Previous, c);
        bind_each(&mut k, &[""], "down", Next, c);
        bind_each(&mut k, &["", "ctrl-"], "home", First, c);
        bind_each(&mut k, &["", "ctrl-"], "end", Last, c);
        bind_each(&mut k, &[""], "pageup", PageUp, c);
        bind_each(&mut k, &[""], "pagedown", PageDown, c);
        bind_each(&mut k, &["shift-"], "up", ExtendPrevious, c);
        bind_each(&mut k, &["shift-"], "down", ExtendNext, c);
        bind_each(&mut k, &["shift-", "ctrl-shift-"], "home", ExtendFirst, c);
        bind_each(&mut k, &["shift-", "ctrl-shift-"], "end", ExtendLast, c);
        bind_each(&mut k, &["ctrl-"], "up", CursorPrevious, c);
        bind_each(&mut k, &["ctrl-"], "down", CursorNext, c);
        bind_each(&mut k, &["", "ctrl-"], "space", Toggle, c);
        bind_each(&mut k, &["ctrl-"], "a", SelectAll, c);
        bind_each(&mut k, &[""], "enter", Activate, c);
        k
    }
}

/// The tree over the list: Left and Right fold and unfold, or move to the parent and the
/// first child.
pub mod tree {
    use gpui::actions;

    use super::super::{Keymap, bind_each};

    /// The key context of a tree; its list inside holds the focus.
    pub const CONTEXT: &str = "Tree";

    actions!(
        geppui_tree,
        [
            /// Unfolds the cursor's node, or moves to its first child when it is unfolded.
            Expand,
            /// Folds the cursor's node, or moves to its parent when it is folded or a leaf.
            Collapse,
        ]
    );

    /// The tree's default keys.
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        bind_each(&mut k, &[""], "right", Expand, CONTEXT);
        bind_each(&mut k, &[""], "left", Collapse, CONTEXT);
        k
    }
}

/// The default keys of the list and the tree.
pub fn bindings() -> Keymap {
    let mut k = list::bindings();
    k.extend(tree::bindings());
    k
}
