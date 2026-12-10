//! The list's keys and the selection moves its keys and its pointer share.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{App, Div, EntityId, FocusHandle, InteractiveElement, KeyDownEvent, Stateful, Window};

use super::{ListRows, ListState, RowHandler, SelectionMode, TYPE_AHEAD_MS};
use crate::keymap::lists::list as keys;

/// What the list's handlers share: its state, its rows, its view and the host's handlers.
#[derive(Clone)]
pub(crate) struct Shared {
    pub state: ListState,
    pub rows: Rc<dyn ListRows>,
    pub view: Option<EntityId>,
    pub on_activate: Option<RowHandler>,
    pub on_select: Option<RowHandler>,
    pub focus: FocusHandle,
}

/// How a move changes the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Move {
    /// The row becomes the cursor and the only selected row.
    Select,
    /// The selection becomes the range from the anchor to the row (several rows).
    Extend,
    /// Only the cursor moves (several rows).
    Cursor,
    /// The row goes in or out of the selection (several rows).
    Toggle,
}

impl Shared {
    /// Redraws the list's view.
    pub fn redraw(&self, window: &mut Window, cx: &mut App) {
        match self.view {
            Some(view) => cx.notify(view),
            None => window.refresh(),
        }
    }

    /// Moves the cursor to row `index` as `how` says, shows it and tells the host. A row the
    /// cursor skips is passed over ([`Shared::landing`]). A move that changes neither the
    /// cursor nor the selection (a held Down on the last row) does nothing at all.
    pub fn go(&self, index: usize, how: Move, window: &mut Window, cx: &mut App) {
        let count = self.rows.count();
        if count == 0 {
            return;
        }
        let Some(index) = self.landing(index.min(count - 1)) else {
            return;
        };
        let key = self.rows.key(index);
        {
            let mut s = self.state.0.borrow_mut();
            let several = s.selection_mode == SelectionMode::Multiple;
            let how = if several { how } else { Move::Select };
            let moved = s.cursor.map(|(_, i)| i) != Some(index);
            let reselected = match how {
                Move::Select => {
                    s.anchor_row = Some((key, index));
                    let same = s.selected.len() == 1 && s.selected.contains(&key);
                    if !same {
                        s.selected.clear();
                        s.selected.insert(key);
                    }
                    !same
                }
                // The range only changes when its moving end does.
                Move::Extend if !moved && s.anchor_row.is_some() => false,
                Move::Extend => {
                    let (_, anchor) = *s.anchor_row.get_or_insert((key, index));
                    let anchor = anchor.min(count - 1);
                    s.selected.clear();
                    for i in anchor.min(index)..=anchor.max(index) {
                        let key = self.rows.key(i);
                        s.selected.insert(key);
                    }
                    true
                }
                Move::Cursor => false,
                Move::Toggle => {
                    if !s.selected.remove(&key) {
                        s.selected.insert(key);
                    }
                    s.anchor_row = Some((key, index));
                    true
                }
            };
            if !moved && !reselected {
                return;
            }
            s.cursor = Some((key, index));
            s.pending = Some((index, super::ScrollTo::Nearest));
        }
        self.redraw(window, cx);
        if let Some(handler) = &self.on_select {
            handler(key, index, window, cx);
        }
    }

    /// Where a move to row `index` lands: `index` itself unless the cursor skips it, else the
    /// nearest row it does not skip in the move's direction (up when `index` is above the
    /// cursor), else the nearest the other way; none when it skips every row. It reads the
    /// rows next to `index` only while they are skipped.
    fn landing(&self, index: usize) -> Option<usize> {
        if !self.rows.skips(index) {
            return Some(index);
        }
        let count = self.rows.count();
        let up = self.cursor().is_some_and(|cursor| index < cursor);
        let after = || (index + 1..count).find(|i| !self.rows.skips(*i));
        let before = || (0..index).rev().find(|i| !self.rows.skips(*i));
        if up {
            before().or_else(after)
        } else {
            after().or_else(before)
        }
    }

    /// Activates row `index`.
    pub fn activate(&self, index: usize, window: &mut Window, cx: &mut App) {
        if index < self.rows.count()
            && let Some(handler) = &self.on_activate
        {
            handler(self.rows.key(index), index, window, cx);
        }
    }

    /// Adds a space to the type-ahead text when a name is being typed; whether it did.
    fn typing_space(&self, cx: &App) -> bool {
        let now = crate::appearance(cx).clock.now();
        let mut s = self.state.0.borrow_mut();
        if s.typed.0.is_empty() || now - s.typed.1 > TYPE_AHEAD_MS {
            return false;
        }
        s.typed.0.push(' ');
        s.typed.1 = now;
        true
    }

    /// The cursor's index, if any. When the rows changed since the last frame (a host change
    /// not drawn yet), the stored index may hold another row: the cursor's row is found again
    /// by its key ([`ListRows::index_of`]), and a row that went leaves the index, kept in range,
    /// as the next frame would.
    fn cursor(&self) -> Option<usize> {
        let (cursor, synced) = {
            let s = self.state.0.borrow();
            (s.cursor, s.revision)
        };
        let (key, index) = cursor?;
        if synced == Some(self.rows.revision()) {
            return Some(index);
        }
        let count = self.rows.count();
        self.rows
            .index_of(key, index)
            .or_else(|| (count > 0).then(|| index.min(count - 1)))
    }

    /// The cursor's index moved by `delta` rows, the first row without a cursor.
    fn step(&self, delta: isize) -> usize {
        self.cursor().map_or(0, |i| i.saturating_add_signed(delta))
    }
}

/// A list action: with the focus on the list itself, `f` acts; otherwise the key goes on.
fn on<A: gpui::Action>(
    shared: &Shared,
    f: impl Fn(&Shared, &mut Window, &mut App) + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let shared = shared.clone();
    move |_, window, cx| {
        if !shared.focus.is_focused(window) {
            cx.propagate();
            return;
        }
        f(&shared, window, cx);
    }
}

/// A key the list's action marked for its key-down listener, which sees whether the key is
/// a held repeat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Activate,
    Toggle,
}

/// The handler of an action that acts once per press: it marks the key for the key-down
/// listener (until the end of this dispatch) and lets the key go on to it. When one key is
/// bound to several of these actions (Space to [`keys::Toggle`] for the list and to
/// [`keys::Activate`] in a tree's context), each is dispatched in the keymap's order of
/// precedence and the first one's mark stands.
fn ask<A: gpui::Action>(
    shared: &Shared,
    asked: &Rc<Cell<Option<Asked>>>,
    what: Asked,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let (asked, focus) = (asked.clone(), shared.focus.clone());
    move |_, window, cx| {
        cx.propagate();
        if focus.is_focused(window) && asked.get().is_none() {
            asked.set(Some(what));
            let asked = asked.clone();
            cx.defer(move |_| asked.set(None));
        }
    }
}

/// The list's key context, actions and key-down listener on its focused element.
pub(crate) fn attach(root: Stateful<Div>, shared: &Shared) -> Stateful<Div> {
    let page = |s: &Shared| s.state.0.borrow().page_rows() as isize;
    let last = |s: &Shared| s.rows.count().saturating_sub(1);
    let asked = Rc::new(Cell::new(None));
    let down = {
        let (shared, asked) = (shared.clone(), asked.clone());
        move |e: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            key_down(&shared, &asked, e, window, cx)
        }
    };
    root.key_context(keys::CONTEXT)
        .on_action(on::<keys::Previous>(shared, |s, w, cx| {
            s.go(s.step(-1), Move::Select, w, cx)
        }))
        .on_action(on::<keys::Next>(shared, |s, w, cx| {
            s.go(s.step(1), Move::Select, w, cx)
        }))
        .on_action(on::<keys::First>(shared, |s, w, cx| {
            s.go(0, Move::Select, w, cx)
        }))
        .on_action(on::<keys::Last>(shared, move |s, w, cx| {
            s.go(last(s), Move::Select, w, cx)
        }))
        .on_action(on::<keys::PageUp>(shared, move |s, w, cx| {
            s.go(s.step(-page(s)), Move::Select, w, cx)
        }))
        .on_action(on::<keys::PageDown>(shared, move |s, w, cx| {
            s.go(s.step(page(s)), Move::Select, w, cx)
        }))
        .on_action(on::<keys::ExtendPrevious>(shared, |s, w, cx| {
            s.go(s.step(-1), Move::Extend, w, cx)
        }))
        .on_action(on::<keys::ExtendNext>(shared, |s, w, cx| {
            s.go(s.step(1), Move::Extend, w, cx)
        }))
        .on_action(on::<keys::ExtendFirst>(shared, |s, w, cx| {
            s.go(0, Move::Extend, w, cx)
        }))
        .on_action(on::<keys::ExtendLast>(shared, move |s, w, cx| {
            s.go(last(s), Move::Extend, w, cx)
        }))
        .on_action(on::<keys::CursorPrevious>(shared, |s, w, cx| {
            s.go(s.step(-1), Move::Cursor, w, cx)
        }))
        .on_action(on::<keys::CursorNext>(shared, |s, w, cx| {
            s.go(s.step(1), Move::Cursor, w, cx)
        }))
        .on_action(ask::<keys::Toggle>(shared, &asked, Asked::Toggle))
        .on_action(on::<keys::SelectAll>(shared, select_all))
        .on_action(ask::<keys::Activate>(shared, &asked, Asked::Activate))
        .on_key_down(down)
}

/// Every row selected (several rows); one pass over the keys, on request only, and none
/// when every row already is.
fn select_all(shared: &Shared, window: &mut Window, cx: &mut App) {
    {
        let mut s = shared.state.0.borrow_mut();
        let count = shared.rows.count();
        if s.selection_mode != SelectionMode::Multiple || s.selected.len() == count {
            return;
        }
        s.selected = (0..shared.rows.count())
            .map(|i| shared.rows.key(i))
            .collect();
    }
    shared.redraw(window, cx);
}

/// A key on the focused list: Enter asked for by [`keys::Activate`] activates the cursor's
/// row and Space asked for by [`keys::Toggle`] toggles it (or continues a name being typed),
/// once per press: their auto-repeat is taken and ignored. A typed character moves to the
/// next row whose name starts with the text typed so far.
fn key_down(
    shared: &Shared,
    asked: &Cell<Option<Asked>>,
    e: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) {
    if !shared.focus.is_focused(window) {
        return;
    }
    if let Some(what) = asked.take() {
        cx.stop_propagation();
        if e.is_held {
            return;
        }
        match what {
            Asked::Activate => {
                if let Some(index) = shared.cursor() {
                    shared.activate(index, window, cx);
                }
            }
            // While a name is being typed, Space is part of it.
            Asked::Toggle => {
                if !shared.typing_space(cx) {
                    shared.go(shared.step(0), Move::Toggle, window, cx);
                }
            }
        }
        return;
    }
    let k = &e.keystroke;
    if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
        return;
    }
    let Some(typed) = k.key_char.as_deref().filter(|c| !c.trim().is_empty()) else {
        return;
    };
    let now = crate::appearance(cx).clock.now();
    let (text, start) = {
        let mut s = shared.state.0.borrow_mut();
        if now - s.typed.1 > TYPE_AHEAD_MS {
            s.typed.0.clear();
        }
        s.typed.0.extend(typed.chars().flat_map(char::to_lowercase));
        s.typed.1 = now;
        let text = s.typed.0.clone();
        let cursor = s.cursor.map(|(_, i)| i);
        // A new text starts after the cursor; one that grows keeps the cursor's row if it
        // still matches. The same character again moves on among the rows it starts.
        let repeated = text.chars().all(|c| text.starts_with(c));
        let start = match cursor {
            Some(i) if text.chars().count() == 1 || repeated => i + 1,
            Some(i) => i,
            None => 0,
        };
        let text = if repeated {
            text.chars().take(1).collect()
        } else {
            text
        };
        (text, start)
    };
    cx.stop_propagation();
    if let Some(index) = shared.rows.find_prefix(&text, start) {
        shared.go(index, Move::Select, window, cx);
    }
}
