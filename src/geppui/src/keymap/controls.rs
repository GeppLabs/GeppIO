//! The smaller components' actions, key contexts and default keys: the pressable element
//! (buttons, menu items, disclosures), the select, the popover (and its menu), the dialog,
//! the keyboard scroll area, the segmented control and the Board component's keyboard
//! chrome. Each submodule is one component.
use super::Keymap;

/// A pressable element ([`crate::pressable`](mod@crate::pressable)): Enter and Space activate the focused one.
/// A modified Enter or Space is left to others.
pub mod pressable {
    use gpui::actions;

    use super::super::{Keymap, bind_each};

    /// The key context of a pressable element that takes the focus.
    pub const CONTEXT: &str = "Pressable";

    actions!(
        geppui_pressable,
        [
            /// Activates the focused pressable element, as a click does.
            Activate,
        ]
    );

    /// The pressable element's default keys.
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        bind_each(&mut k, &[""], "enter", Activate, CONTEXT);
        bind_each(&mut k, &[""], "space", Activate, CONTEXT);
        k
    }
}

/// The select (`<select>`): its list's keys. The keys ignore the modifiers.
pub mod select {
    use gpui::actions;

    use super::super::{ANY, Keymap, bind_each};

    /// The key context of a select.
    pub const CONTEXT: &str = "Select";

    actions!(
        geppui_select,
        [
            /// The next option: pointed in the open list, chosen while it is closed.
            Next,
            /// The previous option.
            Previous,
            /// The first option.
            First,
            /// The last option.
            Last,
            /// Closes the open list.
            Dismiss,
            /// Closes the open list and lets the key move the focus on.
            Leave,
        ]
    );

    /// The select's default keys.
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        bind_each(&mut k, &ANY, "down", Next, CONTEXT);
        bind_each(&mut k, &ANY, "up", Previous, CONTEXT);
        bind_each(&mut k, &ANY, "home", First, CONTEXT);
        bind_each(&mut k, &ANY, "end", Last, CONTEXT);
        bind_each(&mut k, &ANY, "escape", Dismiss, CONTEXT);
        bind_each(&mut k, &ANY, "tab", Leave, CONTEXT);
        k
    }
}

/// The popover: Escape and, in a menu, the item keys. The keys ignore the modifiers.
pub mod popover {
    use gpui::actions;

    use super::super::{ANY, Keymap, bind_each};

    /// The key context of a popover.
    pub const CONTEXT: &str = "Popover";

    actions!(
        geppui_popover,
        [
            /// Runs the popover's Escape handler.
            Dismiss,
            /// The next menu item (the first when none has the focus).
            NextItem,
            /// The previous menu item (the last when none has the focus).
            PreviousItem,
            /// The first menu item.
            FirstItem,
            /// The last menu item.
            LastItem,
        ]
    );

    /// The popover's default keys.
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        bind_each(&mut k, &ANY, "escape", Dismiss, CONTEXT);
        bind_each(&mut k, &ANY, "down", NextItem, CONTEXT);
        bind_each(&mut k, &ANY, "up", PreviousItem, CONTEXT);
        bind_each(&mut k, &ANY, "home", FirstItem, CONTEXT);
        bind_each(&mut k, &ANY, "end", LastItem, CONTEXT);
        k
    }
}

/// The dialog: Tab keeps the focus inside.
pub mod dialog {
    use gpui::actions;

    use super::super::{Keymap, bind_each};

    /// The key context of a dialog's panel.
    pub const CONTEXT: &str = "Dialog";

    actions!(
        geppui_dialog,
        [
            /// The dialog's next control, wrapping to its first.
            FocusNext,
            /// The dialog's previous control, wrapping to its last.
            FocusPrevious,
        ]
    );

    /// The dialog's default keys (Ctrl+Tab is not trapped).
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        bind_each(&mut k, &["", "alt-"], "tab", FocusNext, CONTEXT);
        bind_each(
            &mut k,
            &["shift-", "alt-shift-"],
            "tab",
            FocusPrevious,
            CONTEXT,
        );
        k
    }
}

/// A scroll area with keyboard focus: arrows, pages and the ends. Shift changes only Space
/// (a page up instead of down); Ctrl and Alt leave the keys to others.
pub mod scroll_area {
    use gpui::actions;

    use super::super::{Keymap, bind_each};

    /// The key context of a scroll area that takes the focus.
    pub const CONTEXT: &str = "ScrollArea";

    actions!(
        geppui_scroll_area,
        [
            /// Scrolls one step up.
            ScrollUp,
            /// Scrolls one step down.
            ScrollDown,
            /// Scrolls one step left.
            ScrollLeft,
            /// Scrolls one step right.
            ScrollRight,
            /// Scrolls one page up.
            PageUp,
            /// Scrolls one page down.
            PageDown,
            /// Scrolls to the top.
            Top,
            /// Scrolls to the bottom.
            Bottom,
        ]
    );

    /// The scroll area's default keys.
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        let either = ["", "shift-"];
        bind_each(&mut k, &either, "up", ScrollUp, CONTEXT);
        bind_each(&mut k, &either, "down", ScrollDown, CONTEXT);
        bind_each(&mut k, &either, "left", ScrollLeft, CONTEXT);
        bind_each(&mut k, &either, "right", ScrollRight, CONTEXT);
        bind_each(&mut k, &either, "pageup", PageUp, CONTEXT);
        bind_each(&mut k, &["shift-"], "space", PageUp, CONTEXT);
        bind_each(&mut k, &either, "pagedown", PageDown, CONTEXT);
        bind_each(&mut k, &[""], "space", PageDown, CONTEXT);
        bind_each(&mut k, &either, "home", Top, CONTEXT);
        bind_each(&mut k, &either, "end", Bottom, CONTEXT);
        k
    }
}

/// The segmented control: Left and Right move the focus among its segments, whatever the
/// modifiers.
pub mod segmented {
    use gpui::actions;

    use super::super::{ANY, Keymap, bind_each};

    /// The key context of a segmented control.
    pub const CONTEXT: &str = "SegmentedControl";

    actions!(
        geppui_segmented,
        [
            /// The previous segment, wrapping to the last.
            Previous,
            /// The next segment, wrapping to the first.
            Next,
        ]
    );

    /// The segmented control's default keys.
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        bind_each(&mut k, &ANY, "left", Previous, CONTEXT);
        bind_each(&mut k, &ANY, "right", Next, CONTEXT);
        k
    }
}

/// The keyboard handle of a widget on a board (the `geppui-board-view` library sets this
/// context on a frame's grip and handles these actions): the arrows move the widget one
/// step, Shift with an arrow a long step; Ctrl with an arrow resizes it (Right and Down make
/// it larger, Left and Up smaller), with Shift a long step; Escape cancels the gesture the
/// keys are making. Ctrl together with Alt (AltGr) and Alt alone are left to others.
pub mod board {
    use gpui::actions;

    use super::super::{Keymap, bind_each};

    /// The key context of a frame's focusable grip.
    pub const CONTEXT: &str = "BoardChrome";

    actions!(
        geppui_board,
        [
            /// Moves one step left.
            StepLeft,
            /// Moves one step right.
            StepRight,
            /// Moves one step up.
            StepUp,
            /// Moves one step down.
            StepDown,
            /// Moves one long step left.
            FarLeft,
            /// Moves one long step right.
            FarRight,
            /// Moves one long step up.
            FarUp,
            /// Moves one long step down.
            FarDown,
            /// Makes the widget one step narrower.
            ResizeLeft,
            /// Makes the widget one step wider.
            ResizeRight,
            /// Makes the widget one step shorter.
            ResizeUp,
            /// Makes the widget one step taller.
            ResizeDown,
            /// Makes the widget one long step narrower.
            ResizeFarLeft,
            /// Makes the widget one long step wider.
            ResizeFarRight,
            /// Makes the widget one long step shorter.
            ResizeFarUp,
            /// Makes the widget one long step taller.
            ResizeFarDown,
            /// Cancels the gesture the keys are making; passes the key on when there is none.
            Cancel,
        ]
    );

    /// The keyboard handle's default keys.
    pub fn bindings() -> Keymap {
        let mut k = Keymap::new();
        bind_each(&mut k, &[""], "left", StepLeft, CONTEXT);
        bind_each(&mut k, &[""], "right", StepRight, CONTEXT);
        bind_each(&mut k, &[""], "up", StepUp, CONTEXT);
        bind_each(&mut k, &[""], "down", StepDown, CONTEXT);
        bind_each(&mut k, &["shift-"], "left", FarLeft, CONTEXT);
        bind_each(&mut k, &["shift-"], "right", FarRight, CONTEXT);
        bind_each(&mut k, &["shift-"], "up", FarUp, CONTEXT);
        bind_each(&mut k, &["shift-"], "down", FarDown, CONTEXT);
        bind_each(&mut k, &["ctrl-"], "left", ResizeLeft, CONTEXT);
        bind_each(&mut k, &["ctrl-"], "right", ResizeRight, CONTEXT);
        bind_each(&mut k, &["ctrl-"], "up", ResizeUp, CONTEXT);
        bind_each(&mut k, &["ctrl-"], "down", ResizeDown, CONTEXT);
        bind_each(&mut k, &["ctrl-shift-"], "left", ResizeFarLeft, CONTEXT);
        bind_each(&mut k, &["ctrl-shift-"], "right", ResizeFarRight, CONTEXT);
        bind_each(&mut k, &["ctrl-shift-"], "up", ResizeFarUp, CONTEXT);
        bind_each(&mut k, &["ctrl-shift-"], "down", ResizeFarDown, CONTEXT);
        bind_each(&mut k, &[""], "escape", Cancel, CONTEXT);
        k
    }
}

/// The default keys of every component of this module.
pub fn bindings() -> Keymap {
    let mut k = pressable::bindings();
    k.extend(select::bindings())
        .extend(popover::bindings())
        .extend(dialog::bindings())
        .extend(scroll_area::bindings())
        .extend(segmented::bindings())
        .extend(board::bindings());
    k
}
