//! The tab strip's and the splitter's actions, key contexts and default keys
//! ([`crate::tab_strip`](mod@crate::tab_strip), [`crate::splitter`](mod@crate::splitter)).
use super::Keymap;

/// The tab strip: the arrows choose the previous or next tab (wrapping), Home and End the
/// first and last, Delete closes the active tab once per press, Ctrl+Shift with an arrow
/// moves it.
pub mod tab_strip {
    use gpui::actions;

    use super::super::{Keymap, bind_each};

    /// The key context of a tab strip that holds the focus.
    pub const CONTEXT: &str = "TabStrip";

    actions!(
        geppui_tab_strip,
        [
            /// The tab before the active one, the last after the first.
            Previous,
            /// The tab after the active one, the first after the last.
            Next,
            /// The first tab.
            First,
            /// The last tab.
            Last,
            /// Closes the active tab, once per press.
            Close,
            /// Moves the active tab one place towards the start.
            MoveBack,
            /// Moves the active tab one place towards the end.
            MoveForward,
        ]
    );

    /// The tab strip's default keys.
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        let c = CONTEXT;
        bind_each(&mut k, &[""], "left", Previous, c);
        bind_each(&mut k, &[""], "right", Next, c);
        bind_each(&mut k, &[""], "home", First, c);
        bind_each(&mut k, &[""], "end", Last, c);
        bind_each(&mut k, &[""], "delete", Close, c);
        bind_each(&mut k, &["ctrl-shift-"], "left", MoveBack, c);
        bind_each(&mut k, &["ctrl-shift-"], "right", MoveForward, c);
        k
    }
}

/// The splitter: the arrows along its axis move it a step (with Shift a long step), Home
/// and End to its limits, Enter back to its default size once per press.
pub mod splitter {
    use gpui::actions;

    use super::super::{Keymap, bind_each};

    /// The key context of a splitter that holds the focus.
    pub const CONTEXT: &str = "Splitter";

    actions!(
        geppui_splitter,
        [
            /// One step left.
            Left,
            /// One step right.
            Right,
            /// One step up.
            Up,
            /// One step down.
            Down,
            /// One long step left.
            FarLeft,
            /// One long step right.
            FarRight,
            /// One long step up.
            FarUp,
            /// One long step down.
            FarDown,
            /// The smallest size of the controlled pane.
            Smallest,
            /// The largest size of the controlled pane.
            Largest,
            /// The default size, once per press.
            Reset,
        ]
    );

    /// The splitter's default keys.
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        let c = CONTEXT;
        bind_each(&mut k, &[""], "left", Left, c);
        bind_each(&mut k, &[""], "right", Right, c);
        bind_each(&mut k, &[""], "up", Up, c);
        bind_each(&mut k, &[""], "down", Down, c);
        bind_each(&mut k, &["shift-"], "left", FarLeft, c);
        bind_each(&mut k, &["shift-"], "right", FarRight, c);
        bind_each(&mut k, &["shift-"], "up", FarUp, c);
        bind_each(&mut k, &["shift-"], "down", FarDown, c);
        bind_each(&mut k, &[""], "home", Smallest, c);
        bind_each(&mut k, &[""], "end", Largest, c);
        bind_each(&mut k, &[""], "enter", Reset, c);
        k
    }
}

/// The default keys of the tab strip and the splitter.
pub fn bindings() -> Keymap {
    let mut k = tab_strip::bindings();
    k.extend(splitter::bindings());
    k
}
