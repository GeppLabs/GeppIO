//! The tab strip: a row of tabs from a provider, one of them active, with close buttons,
//! scrolling when the tabs overflow, and reordering by drag and by keys.
//!
//! A host implements [`TabItems`] over its own tabs (the count, a stable key per tab, its
//! title, whether it closes, and the content of the tabs), keeps a [`TabStripState`] (the
//! active tab, by key) and draws [`tab_strip`]. The strip calls the host to select, close
//! and move a tab; the host changes its tabs and, when its own choice of the active tab
//! changes, tells the state ([`TabStripState::set_active`]).
//!
//! Focus: the strip is one tab stop and holds the focus itself; its tabs never do. The
//! arrows choose the previous or next tab (wrapping), Home and End the first and last, and
//! the tab chosen becomes the active one at once, as switching a tab's content is quick.
//! Delete closes the active tab once per press; Ctrl+Shift with an arrow moves it
//! ([`crate::keymap::layout::tab_strip`]). The active tab is the strip's active descendant,
//! so assistive technology announces it as the focused tab; each tab is a tab with its
//! title, its selected state and its position among the tabs, named `{strip id}-tab-{key}`,
//! and its close button `{strip id}-tab-{key}-close` (a button named by
//! [`crate::Labels::close`], reached by the pointer; Delete is its key).
//!
//! The pointer: a press on a tab activates it; dragging it beyond a few pixels shows where
//! it would land (a line between two tabs) and releasing moves it there; a drag ends without
//! a move when the button is found up. The tabs scroll sideways (the wheel turns them) and
//! the active tab is scrolled into view whenever it becomes active or moves.
//!
//! Every tab is laid out in each frame: one `key` and one `title` per tab and one `render`
//! call. The strip is meant for up to a few hundred tabs; a drag reads the tabs' places once
//! per pointer move. An idle strip schedules no frame.
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, DispatchPhase, Element, ElementId, EntityId, FocusHandle,
    GlobalElementId, InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, RenderOnce,
    Role, ScrollHandle, SharedString, StatefulInteractiveElement, Style, StyleRefinement, Styled,
    Window, div, prelude::FluentBuilder,
};

use crate::keymap::layout::tab_strip as keys;
use crate::pressable::{FocusRing, pressable};
use crate::{Accessible, AutomationId, icon, metrics};

/// How far the pointer moves a pressed tab before it is dragged, window pixels.
pub const DRAG_START: f32 = 4.0;

/// A tab's stable key: it names the tab's element and keeps it active or dragged while
/// tabs are added, closed or moved.
pub type TabKey = u64;

/// What a tab shows: handed to [`TabItems::render`] for each tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabState {
    /// The tab's index.
    pub index: usize,
    /// The tab's key.
    pub key: TabKey,
    /// The tab is the active one.
    pub active: bool,
    /// The strip holds the focus (the active tab shows it).
    pub focused: bool,
    /// The tab is being dragged.
    pub dragged: bool,
}

/// A strip's tabs, from the host's own data. The methods must not call the
/// [`TabStripState`].
pub trait TabItems {
    /// The number of tabs.
    fn count(&self) -> usize;
    /// The key of tab `index` ([`TabKey`]).
    fn key(&self, index: usize) -> TabKey;
    /// The title of tab `index`: its accessible name.
    fn title(&self, index: usize) -> SharedString;
    /// Whether tab `index` has a close button (and Delete closes it).
    fn closable(&self, _index: usize) -> bool {
        true
    }
    /// The content of every tab (its title, an icon), one per entry of `tabs`, in order;
    /// the strip draws each tab's box, its active mark and its close button around it.
    fn render(&self, tabs: &[TabState], window: &mut Window, cx: &mut App) -> Vec<AnyElement>;
}

/// What a strip calls with a tab: its key and index.
pub type TabHandler = Rc<dyn Fn(TabKey, usize, &mut Window, &mut App)>;

/// What a strip calls to move a tab: its key, its index and the index it moves to.
pub type MoveHandler = Rc<dyn Fn(TabKey, usize, usize, &mut Window, &mut App)>;

/// A tab strip's state; keep one per strip in the owning view (clones share it).
#[derive(Clone, Default)]
pub struct TabStripState(Rc<RefCell<Inner>>);

#[derive(Default)]
struct Inner {
    active: Option<TabKey>,
    /// Where the active tab was last scrolled into view.
    shown_at: Option<usize>,
    scroll: ScrollHandle,
    drag: Option<Drag>,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    key: TabKey,
    /// The pointer's x where the press was, window pixels.
    from_x: f32,
    moved: bool,
    /// The gap the tab would land in: 0 before the first tab, the count after the last.
    gap: usize,
}

impl TabStripState {
    /// A strip with no active tab.
    pub fn new() -> Self {
        Self::default()
    }

    /// The active tab's key.
    pub fn active(&self) -> Option<TabKey> {
        self.0.borrow().active
    }

    /// Makes the tab of `key` the active one (the host's own choice); it is scrolled into
    /// view at the next frame.
    pub fn set_active(&self, key: Option<TabKey>) {
        let mut s = self.0.borrow_mut();
        if s.active != key {
            s.active = key;
            s.shown_at = None;
        }
    }

    /// The tab being dragged and the gap it would land in, once it moved.
    pub fn dragging(&self) -> Option<(TabKey, usize)> {
        self.0
            .borrow()
            .drag
            .filter(|d| d.moved)
            .map(|d| (d.key, d.gap))
    }

    /// The strip's scroll offset, window pixels (zero or negative).
    pub fn scroll_offset(&self) -> Pixels {
        self.0.borrow().scroll.offset().x
    }
}

/// A tab strip; build it with [`tab_strip`].
#[derive(IntoElement)]
pub struct TabStrip {
    id: SharedString,
    state: TabStripState,
    items: Rc<dyn TabItems>,
    name: Option<SharedString>,
    height: f32,
    focus: Option<FocusHandle>,
    on_select: Option<TabHandler>,
    on_close: Option<TabHandler>,
    on_move: Option<MoveHandler>,
    style: StyleRefinement,
}

/// The tab strip `id` over `items`, with its `state`: 32px tall. Size its width as a `div`.
pub fn tab_strip(
    id: impl Into<SharedString>,
    state: &TabStripState,
    items: Rc<dyn TabItems>,
) -> TabStrip {
    TabStrip {
        id: id.into(),
        state: state.clone(),
        items,
        name: None,
        height: 32.0,
        focus: None,
        on_select: None,
        on_close: None,
        on_move: None,
        style: StyleRefinement::default(),
    }
}

impl TabStrip {
    /// The accessible name of the strip.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// The tabs' height, CSS pixels (32 by default).
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
    /// Uses a host-owned focus handle instead of the window's registered one for the id.
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
    /// Called when a tab becomes the active one (by pointer or key).
    pub fn on_select(
        mut self,
        handler: impl Fn(TabKey, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
    /// Called to close a tab (its close button, or Delete on the active tab).
    pub fn on_close(
        mut self,
        handler: impl Fn(TabKey, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
    /// Called to move a tab from one index to another (a drag, or Ctrl+Shift with an arrow);
    /// the host moves it in its own tabs.
    pub fn on_move(
        mut self,
        handler: impl Fn(TabKey, usize, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_move = Some(Rc::new(handler));
        self
    }
}

impl Styled for TabStrip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// What the strip's keys, tabs and pointer share for one frame.
#[derive(Clone)]
struct Shared {
    state: TabStripState,
    items: Rc<dyn TabItems>,
    keys: Rc<Vec<TabKey>>,
    view: Option<EntityId>,
    focus: FocusHandle,
    on_select: Option<TabHandler>,
    on_close: Option<TabHandler>,
    on_move: Option<MoveHandler>,
}

impl Shared {
    fn redraw(&self, window: &mut Window, cx: &mut App) {
        match self.view {
            Some(view) => cx.notify(view),
            None => window.refresh(),
        }
    }

    fn active(&self) -> Option<usize> {
        let active = self.state.active()?;
        self.keys.iter().position(|key| *key == active)
    }

    /// Makes tab `index` the active one and tells the host; nothing if it already is.
    fn select(&self, index: usize, window: &mut Window, cx: &mut App) {
        let Some(key) = self.keys.get(index).copied() else {
            return;
        };
        if self.state.active() == Some(key) {
            return;
        }
        self.state.set_active(Some(key));
        self.redraw(window, cx);
        if let Some(handler) = &self.on_select {
            handler(key, index, window, cx);
        }
    }

    /// Asks the host to move tab `from` to `to`; nothing when it stays.
    fn move_tab(&self, from: usize, to: usize, window: &mut Window, cx: &mut App) {
        if from == to || to >= self.keys.len() {
            return;
        }
        if let (Some(key), Some(handler)) = (self.keys.get(from).copied(), &self.on_move) {
            handler(key, from, to, window, cx);
            self.state.0.borrow_mut().shown_at = None;
            self.redraw(window, cx);
        }
    }

    /// Asks the host to close tab `index`, if it closes.
    fn close(&self, index: usize, window: &mut Window, cx: &mut App) {
        if index < self.keys.len()
            && self.items.closable(index)
            && let Some(handler) = &self.on_close
        {
            handler(self.keys[index], index, window, cx);
        }
    }

    /// A key of the strip with the focus on it: `f` with the active tab's index and the
    /// count. With the focus elsewhere the key goes on.
    fn key<A: gpui::Action>(
        &self,
        f: impl Fn(&Shared, Option<usize>, usize, &mut Window, &mut App) + 'static,
    ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        let shared = self.clone();
        move |_, window, cx| {
            if !shared.focus.is_focused(window) {
                cx.propagate();
                return;
            }
            let count = shared.keys.len();
            if count > 0 {
                f(&shared, shared.active(), count, window, cx);
            }
        }
    }
}

impl RenderOnce for TabStrip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let focus = crate::focus::control(&self.id, self.focus.clone(), window, cx);
        let count = self.items.count();
        let keys: Rc<Vec<TabKey>> = Rc::new((0..count).map(|i| self.items.key(i)).collect());
        let shared = Shared {
            state: self.state.clone(),
            items: self.items.clone(),
            keys: keys.clone(),
            view: Some(window.current_view()),
            focus: focus.clone(),
            on_select: self.on_select.clone(),
            on_close: self.on_close.clone(),
            on_move: self.on_move.clone(),
        };
        let active = shared.active();
        let (scroll, drag) = {
            let mut s = self.state.0.borrow_mut();
            // The active tab comes into view when it becomes active or moves.
            if active.is_some() && active != s.shown_at {
                if let Some(index) = active {
                    s.scroll.scroll_to_item(index);
                }
                s.shown_at = active;
            }
            (s.scroll.clone(), s.drag)
        };
        let focused = focus.is_focused(window);
        let close_label = crate::labels(cx).close.clone();
        let dragged = drag.filter(|d| d.moved).map(|d| d.key);
        let states: Vec<TabState> = keys
            .iter()
            .enumerate()
            .map(|(index, key)| TabState {
                index,
                key: *key,
                active: Some(index) == active,
                focused,
                dragged: dragged == Some(*key),
            })
            .collect();
        let contents = self.items.render(&states, window, cx);
        let tabs: Vec<AnyElement> = states
            .iter()
            .zip(contents)
            .map(|(tab, content)| {
                self.tab(tab, count, content, &shared, &close_label, m, t)
                    .into_any_element()
            })
            .collect();
        let line = drag
            .filter(|d| d.moved)
            .and_then(|d| drop_line(&scroll, d.gap, count))
            .map(|x| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(x - m.px(1.0))
                    .w(m.px(2.0))
                    .bg(t.accent)
            });
        let mut root = div()
            .automation_id(self.id.clone())
            .accessible_role(Role::TabList)
            .when_some(self.name.clone(), |el, name| el.accessible_name(name))
            .track_focus(&focus)
            .key_context(keys::CONTEXT)
            .on_action(shared.key::<keys::Previous>(|s, at, n, w, cx| {
                s.select(at.map_or(0, |i| (i + n - 1) % n), w, cx)
            }))
            .on_action(shared.key::<keys::Next>(|s, at, n, w, cx| {
                s.select(at.map_or(0, |i| (i + 1) % n), w, cx)
            }))
            .on_action(shared.key::<keys::First>(|s, _, _, w, cx| s.select(0, w, cx)))
            .on_action(shared.key::<keys::Last>(|s, _, n, w, cx| s.select(n - 1, w, cx)))
            .on_action(shared.key::<keys::MoveBack>(|s, at, _, w, cx| {
                if let Some(i) = at.filter(|i| *i > 0) {
                    s.move_tab(i, i - 1, w, cx);
                }
            }))
            .on_action(shared.key::<keys::MoveForward>(|s, at, _, w, cx| {
                if let Some(i) = at {
                    s.move_tab(i, i + 1, w, cx);
                }
            }))
            .map(|el| once_per_press(el, &shared))
            .relative()
            .flex()
            .overflow_hidden()
            .h(m.px(self.height))
            .child(
                div()
                    .id(SharedString::from(format!("{}-tabs", self.id)))
                    .flex()
                    .h_full()
                    .w_full()
                    .overflow_x_scroll()
                    .track_scroll(&scroll)
                    .children(tabs),
            )
            .children(line)
            .child(Watch { shared });
        gpui::prelude::Refineable::refine(root.style(), &self.style);
        root
    }
}

impl TabStrip {
    /// One tab's box around the provider's content: its id, role, name, state and place,
    /// the active mark, the press that activates and drags it, and its close button.
    #[allow(clippy::too_many_arguments)]
    fn tab(
        &self,
        tab: &TabState,
        count: usize,
        content: AnyElement,
        shared: &Shared,
        close_label: &SharedString,
        m: crate::Metrics,
        t: crate::Theme,
    ) -> impl IntoElement {
        let (index, key) = (tab.index, tab.key);
        let id = format!("{}-tab-{key}", self.id);
        let closable = self.items.closable(index);
        let close = closable.then(|| {
            let shared = shared.clone();
            pressable(SharedString::from(format!("{id}-close")))
                .name(close_label.clone())
                .focusable(false)
                .ring(FocusRing::None)
                .dimmed(None)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| shared.close(index, window, cx))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(m.px(16.0))
                .rounded(m.px(4.0))
                .hover(move |s| s.bg(t.control_hover))
                .child(icon("x-mark", m).size(12.0).color(t.text_muted))
        });
        let press = shared.clone();
        div()
            .automation_id(SharedString::from(id))
            .accessible(Role::Tab, self.items.title(index))
            .accessible_selected(tab.active)
            .accessible_position(index + 1, count)
            .when(tab.active, |el| el.accessible_active_descendant())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(m.px(6.0))
            .h_full()
            .px(m.px(10.0))
            .cursor_pointer()
            .text_size(m.px(12.0))
            .when(tab.active, |el| el.bg(t.surface).text_color(t.text))
            .when(!tab.active, |el| {
                el.text_color(t.text_muted)
                    .hover(move |s| s.bg(t.control_hover))
            })
            .when(tab.dragged, |el| el.opacity(0.6))
            .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
                window.focus(&press.focus, cx);
                press.state.0.borrow_mut().drag = Some(Drag {
                    key,
                    from_x: f32::from(e.position.x),
                    moved: false,
                    gap: index,
                });
                press.select(index, window, cx);
            })
            .child(content)
            .children(close)
            .when(tab.active, |el| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(m.px(2.0))
                        .bg(t.accent),
                )
            })
    }
}

/// Delete closes the active tab once per press: the action marks the key and the strip's
/// key-down listener, which sees whether the key is a held repeat, acts on it.
fn once_per_press(root: gpui::Stateful<gpui::Div>, shared: &Shared) -> gpui::Stateful<gpui::Div> {
    let asked = Rc::new(Cell::new(false));
    let ask = {
        let (asked, focus) = (asked.clone(), shared.focus.clone());
        move |_: &keys::Close, window: &mut Window, cx: &mut App| {
            cx.propagate();
            if focus.is_focused(window) {
                asked.set(true);
                let asked = asked.clone();
                cx.defer(move |_| asked.set(false));
            }
        }
    };
    let shared = shared.clone();
    root.on_action(ask)
        .on_key_down(move |e: &KeyDownEvent, window, cx| {
            if !asked.replace(false) || !shared.focus.is_focused(window) {
                return;
            }
            cx.stop_propagation();
            if !e.is_held
                && let Some(index) = shared.active()
            {
                shared.close(index, window, cx);
            }
        })
}

/// Where the line of a drop in `gap` stands, window pixels from the strip's left edge.
fn drop_line(scroll: &ScrollHandle, gap: usize, count: usize) -> Option<Pixels> {
    let origin = scroll.bounds().origin.x;
    let x = if gap < count {
        scroll.bounds_for_item(gap)?.left()
    } else {
        scroll.bounds_for_item(count.checked_sub(1)?)?.right()
    };
    Some(x - origin)
}

/// The gap a tab dragged to `x` (window pixels) lands in: after every tab whose middle is
/// left of `x`.
fn gap_at(scroll: &ScrollHandle, count: usize, x: Pixels) -> usize {
    (0..count)
        .take_while(|i| scroll.bounds_for_item(*i).is_some_and(|b| b.center().x < x))
        .count()
}

/// The strip's drag of a tab: the pointer anywhere in the window moves the drop line, a
/// release moves the tab, a pointer found without its button ends the drag.
struct Watch {
    shared: Shared,
}

impl Element for Watch {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: gpui::Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        let shared = self.shared.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            let drag = shared.state.0.borrow().drag;
            let Some(mut drag) = drag.filter(|_| phase == DispatchPhase::Bubble) else {
                return;
            };
            if e.pressed_button != Some(MouseButton::Left) {
                shared.state.0.borrow_mut().drag = None;
                if drag.moved {
                    shared.redraw(window, cx);
                }
                return;
            }
            let x = f32::from(e.position.x);
            if !drag.moved && (x - drag.from_x).abs() < DRAG_START {
                return;
            }
            let scroll = shared.state.0.borrow().scroll.clone();
            let gap = gap_at(&scroll, shared.keys.len(), e.position.x);
            let changed = !drag.moved || drag.gap != gap;
            drag.moved = true;
            drag.gap = gap;
            shared.state.0.borrow_mut().drag = Some(drag);
            if changed {
                shared.redraw(window, cx);
            }
        });
        let shared = self.shared.clone();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                return;
            }
            let Some(drag) = shared.state.0.borrow_mut().drag.take() else {
                return;
            };
            if !drag.moved {
                return;
            }
            shared.redraw(window, cx);
            // By key: the tab's index now, then the gap without it.
            if let Some(from) = shared.keys.iter().position(|key| *key == drag.key) {
                let to = if drag.gap > from {
                    drag.gap - 1
                } else {
                    drag.gap
                };
                shared.move_tab(from, to, window, cx);
            }
        });
    }
}
