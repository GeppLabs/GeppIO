//! The view of an area: it draws the latest tree and the latest values it was given, and tells what
//! the person did in it.
//!
//! **What it is held to.** Everything of a tree is drawn inside the area's bounds, below what
//! GeppIO draws over it; content that is higher scrolls, so nothing is cut without a sign of it.
//! The focus never comes into the area by a tree: a node that has the focus and can have it no more
//! gives it to the area, so that no key acts where nobody sees it.
//!
//! **When it is drawn.** After it was given something that it shows, after the person did something
//! in it that it keeps, and whenever the whole window is. It has no clock, and asks for another
//! frame only when the one under way showed something that changes it: where the focus went, or how
//! high something is.

use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::protocol::{UiHappened, UiValue};
use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_api::view::{NodeKey, Target};
use geppui::focus::ControlFocus;
use geppui::{RowState, layers, scroll_area};
use gpui::{
    AnyElement, App, Axis, Context, Div, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, SharedString, Styled, Window, div,
    prelude::FluentBuilder,
};

use super::{Application, Happened};
use crate::act::{Did, Seen, Tell};
use crate::draw::{self, DRAW_COST, DrawRows, Drawn, Pen};
use crate::kept::{Bar, Held, Kept, Place, Shown};
use crate::look::Look;
use crate::prepared::{Piece, Prepared, Same};
use crate::values::Values;

/// The view of an area.
pub(super) struct Area {
    /// The id of the latest tree's area; none before the first one.
    id: Option<SharedString>,
    plugin: SharedString,
    application: Application,
    pub(super) shown: Option<Arc<Prepared>>,
    /// Whether `shown` was not drawn yet.
    fresh: bool,
    values: Arc<Values>,
    pub(super) kept: Kept,
    pub(super) focus: FocusHandle,
    pub(super) bar: Bar,
    /// A number that changes with what may change how high its content is: another tree, other
    /// values that show, another tab.
    contents: u64,
    /// Whether the focus was in the area when it was drawn last, and the last act at which it was.
    inside: bool,
    inside_at: Option<u64>,
    /// The field that the person is in and what it is in, from the root on, for the rows of lists.
    way: Vec<Arc<Piece>>,
    /// Where the plugin asked the focus to go; the next draw puts it there.
    asked: Option<Asked>,
    /// How many times it asked.
    asks: u64,
    /// The node of a row that the focus goes to once the row is drawn.
    arriving: Option<Same>,
    /// What has the focus and was not drawn yet, though its row may be: it is in a list.
    leaving: Option<Place>,
    /// What the draw under way still has: the rows of lists come after the rest.
    left: usize,
    tell: Tell,
    rows: DrawRows,
    #[cfg(test)]
    pub(super) draws: usize,
    /// The rows of lists that it was asked for.
    #[cfg(test)]
    pub(super) built: usize,
}

/// A move of the focus that the plugin asked for.
struct Asked {
    target: Option<Target>,
    /// The act of the person that it answers.
    act: u64,
    number: u64,
}

impl EventEmitter<Happened> for Area {}

impl Focusable for Area {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Area {
    pub(super) fn new(
        plugin: SharedString,
        application: Application,
        cx: &mut Context<Self>,
    ) -> Self {
        // An area that is gone keeps nothing and draws nothing.
        let (told, drawn) = (cx.weak_entity(), cx.weak_entity());
        let tell: Tell = Rc::new(move |same, seen, did, cx| {
            let _ = told.update(cx, |area, cx| area.did(same, seen, did, cx));
        });
        let rows: DrawRows = Rc::new(move |list, rows, window, cx| {
            drawn
                .update(cx, |area, cx| area.draw_rows(list, rows, window, cx))
                .unwrap_or_default()
        });
        let (values, kept) = (Arc::default(), Kept::default());
        kept.go_by(&values);
        Self {
            id: None,
            plugin,
            application,
            shown: None,
            fresh: false,
            values,
            kept,
            focus: cx.focus_handle(),
            bar: Bar::default(),
            contents: 0,
            inside: false,
            inside_at: None,
            way: Vec::new(),
            asked: None,
            asks: 0,
            arriving: None,
            leaving: None,
            left: 0,
            tell,
            rows,
            #[cfg(test)]
            draws: 0,
            #[cfg(test)]
            built: 0,
        }
    }

    /// Draws `prepared` from now on; gives back what it drew.
    pub(super) fn show(
        &mut self,
        prepared: Option<Arc<Prepared>>,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Prepared>> {
        if let Some(prepared) = &prepared {
            self.id = Some(prepared.area().into());
        }
        self.fresh = true;
        self.contents += 1;
        self.way.clear();
        cx.notify();
        std::mem::replace(&mut self.shown, prepared)
    }

    /// Goes by `values` from now on; gives back those it went by.
    pub(super) fn set(&mut self, values: Arc<Values>, cx: &mut Context<Self>) -> Arc<Values> {
        let reads = self.shown.as_ref().map_or(&[][..], |shown| shown.reads());
        if self.values.differs(&values, reads) {
            self.contents += 1;
            cx.notify();
        }
        self.kept.go_by(&values);
        std::mem::replace(&mut self.values, values)
    }

    /// Asks the next draw to move the focus.
    pub(super) fn focus_on(
        &mut self,
        target: Option<Target>,
        act: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_move(act, window, cx) {
            return;
        }
        self.asks += 1;
        let number = self.asks;
        self.asked = Some(Asked {
            target,
            act,
            number,
        });
        cx.notify();
        // The next frame draws the area, if it is on screen. If it is not, what was asked is over
        // by the one after: the focus never moves when the area shows again, minutes later.
        let own = cx.weak_entity();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, cx| {
                let _ = own.update(cx, |area, _| {
                    area.asked.take_if(|asked| asked.number == number);
                });
            });
        });
    }

    /// Whether the answer to the act `act` may still move the focus here: the person did nothing
    /// since, the focus did not leave the area, and no layer that keeps the keyboard is open over
    /// it.
    fn may_move(&self, act: u64, window: &Window, cx: &App) -> bool {
        let left = self.inside_at == Some(act) && !self.focus.contains_focused(window, cx);
        act == (self.application.last)(cx)
            && !left
            && !layers::behind_exclusive(&self.focus, window, cx)
    }

    /// The person did this to a node on screen, which they saw as `seen` says. What the node holds
    /// already is nothing new: a key that stays on a row, a press on the option that is chosen.
    pub(super) fn did(&mut self, same: &Same, mut seen: Seen, did: Did, cx: &mut Context<Self>) {
        let target = same.1.clone();
        let typed = matches!(did, Did::Typed(_));
        let chose = |target: Target, key: NodeKey| {
            let value = key.clone();
            let held = Held::Chosen(Some(key));
            (UiHappened::Select { target, value }, Some(held))
        };
        let (what, held) = match did {
            Did::Pressed => {
                let target = Some(target);
                (UiHappened::Activate { target }, None)
            }
            Did::Submitted(value) => (UiHappened::Submit { target, value }, None),
            Did::Turned => {
                let on = !self.kept.is_on(same);
                let value = UiValue::Flag(on);
                (UiHappened::Change { target, value }, Some(Held::On(on)))
            }
            Did::Typed(text) => {
                let value = UiValue::Text(text.clone());
                (UiHappened::Change { target, value }, Some(Held::Text(text)))
            }
            Did::Chose(key) => chose(target, key),
            Did::WentTo(number) => {
                let Some(key) = self.kept.key_of(same, number) else {
                    return;
                };
                chose(target, key)
            }
            Did::Activated(number) => {
                // Nobody activates a row that they did not choose: another may have come to its
                // place, which the person did not see.
                let key = self.kept.key_of(same, number);
                let Some(row) = key.filter(|key| self.kept.chosen(same) == Some(key)) else {
                    return;
                };
                seen.kind = Kind::ListItem;
                let target = Some(Target::row_of(target.key().clone(), row));
                (UiHappened::Activate { target }, None)
            }
        };
        if held
            .as_ref()
            .is_some_and(|held| self.kept.is_held(same, held))
        {
            return;
        }
        let act = (self.application.act)(cx);
        // A field tells the word that was being composed in it once the focus has left it, and with
        // it the area perhaps: who wrote it was here, and the answer does not bring them back.
        if self.inside || typed {
            self.inside_at = Some(act);
        }
        if let Some(held) = held {
            self.kept.did(same, held, act);
            if same.0 == Kind::Tabs {
                self.contents += 1;
            }
            cx.notify();
        }
        cx.emit(Happened { act, what, seen });
    }

    /// Draws what `left` pays for, `beside` something that scrolls or not ([`Pen::beside`]).
    fn draw<R>(
        &mut self,
        left: usize,
        beside: bool,
        window: &Window,
        cx: &mut App,
        draw: impl FnOnce(&mut Pen<'_>) -> R,
    ) -> R {
        let look = Look::of(window, cx);
        let mut pen = Pen {
            values: &self.values,
            look: &look,
            application: &self.application,
            plugin: &self.plugin,
            run: self.shown.as_ref().map_or(0, |shown| shown.run().number),
            kept: &mut self.kept,
            tell: &self.tell,
            rows: &self.rows,
            window,
            cx,
            left,
            within: self.id.clone().unwrap_or_default(),
            stay: (self.contents, self.bar.handle.bounds().size),
            place: &self.bar.handle,
            spent: false,
            said_more: false,
            way: &self.way,
            beside,
            aside: false,
        };
        let drawn = draw(&mut pen);
        self.left = pen.left;
        drawn
    }

    /// Draws rows of a list, which come into view with it.
    fn draw_rows(
        &mut self,
        list: &Shown,
        rows: &[RowState],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        #[cfg(test)]
        {
            self.built += rows.len();
        }
        let Some(own) = list.list() else {
            return Vec::new();
        };
        let drawn = self.draw(self.left, false, window, cx, |pen| {
            rows.iter()
                .map(|state| draw::row(list.row(&own, state.index), state, pen))
                .collect()
        });
        if let Some(key) = own.key() {
            self.settle_rows(key, window, cx);
        }
        drawn
    }

    /// Puts the focus where it belongs once the nodes are drawn, but the rows of lists.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.arriving, self.leaving) = (None, None);
        let shown = self.shown.clone();
        let asked = self.asked.take();
        if let Some(asked) = asked.filter(|asked| self.may_move(asked.act, window, cx)) {
            let way = asked.target.zip(shown.as_ref());
            let way = way.and_then(|(target, shown)| self.way_to(&target, shown));
            window.focus(&way.unwrap_or_else(|| self.focus.clone()), cx);
            // The nodes were drawn as if the focus were where it was. A frame is asked for: to
            // notify the area while it is drawn would wait for the next thing that happens. One
            // that goes on into a row draws the area by that.
            if self.arriving.is_none() {
                window.request_animation_frame();
            }
            return;
        }
        let Some(shown) = shown else { return };
        let Some(lost) = self.kept.lost(window).cloned() else {
            return;
        };
        // A node in a row was not drawn yet: whether it is in view is known with its list's rows.
        let waits = shown.answers(&lost.0, &self.values)
            && lost
                .0
                .1
                .list()
                .is_some_and(|list| self.kept.way_into_list(list).is_some());
        if waits {
            self.leaving = Some(lost);
        } else {
            window.focus(&self.focus, cx);
        }
    }

    /// The focus that a person finds in the node `target`: none when nobody can act on it now. For
    /// what is in a list it is that of the list, until the row is drawn.
    fn way_to(&mut self, target: &Target, shown: &Prepared) -> Option<FocusHandle> {
        let piece = shown.find(target)?;
        let same = piece.same()?;
        if !shown.answers(same, &self.values) {
            return None;
        }
        let Some(list) = target.list() else {
            return self.kept.way_in(piece);
        };
        let way = self.kept.way_into_list(list)?;
        match target.row() {
            None => self.kept.go_to_row(list, target.key()),
            Some(row) => {
                self.kept.bring_row(list, row);
                self.arriving = Some(same.clone());
            }
        }
        Some(way)
    }

    /// Puts the focus where it belongs once rows of `list` are drawn: a node that was waited for
    /// takes it, and one that is out of view now leaves it to the list.
    fn settle_rows(&mut self, list: &NodeKey, window: &mut Window, cx: &mut Context<Self>) {
        let of_list = |same: &Same| same.1.list() == Some(list);
        let arrives = self.arriving.as_ref().filter(|same| of_list(same));
        let arrives = arrives.and_then(|same| {
            let shown = self.shown.as_ref()?;
            self.kept.way_in(shown.find(&same.1)?)
        });
        let leaves = self.leaving.take_if(|place| of_list(&place.0));
        let next = arrives.or_else(|| {
            leaves.filter(|place| !self.kept.is_drawn(place))?;
            self.kept.way_into_list(list)
        });
        if let Some(next) = next {
            self.arriving = None;
            // The list has said by now that it has the focus, and in one frame only one thing may.
            // Something else of the frame may take the keyboard until then, as a dialog that opens
            // does, and keeps it.
            let (was, area) = (window.focused(cx), self.focus.clone());
            window.defer(cx, move |window, cx| {
                let stays = window.focused(cx) == was;
                if stays && !layers::behind_exclusive(&area, window, cx) {
                    window.focus(&next, cx);
                }
            });
        }
    }

    /// The area around what is drawn of its tree: a named group that scrolls when that is higher.
    fn frame(
        &self,
        id: SharedString,
        root: Option<Drawn>,
        bar: bool,
        window: &Window,
        cx: &App,
    ) -> Div {
        let look = Look::of(window, cx);
        let name = (self.application.area)(&self.plugin, cx);
        let keys = self.focus.is_focused(window) && window.last_input_was_keyboard();
        // Tab comes to the area only while its keys do something: they scroll it.
        let focus = ControlFocus::from(&self.focus).tab_stop(self.bar.is_higher());
        let content = root.map(|root| {
            div()
                .flex()
                .flex_col()
                .min_h_full()
                // Something in it scrolls, so it is no higher than the area while the rest fits.
                .when(root.yields, |el| el.h_full().min_h(root.least))
                .child(root.element)
        });
        div()
            .relative()
            .size_full()
            .child(
                scroll_area(id, &self.bar.handle)
                    .when(!bar, |scrolls| scrolls.auto_gutter())
                    .gutter(draw::BAR.0, draw::BAR.1)
                    .keyboard(focus, Role::Group, name)
                    .children(content),
            )
            .children(keys.then(|| draw::ring(&look)))
    }
}

impl Render for Area {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.draws += 1;
        }
        if std::mem::take(&mut self.fresh) {
            match &self.shown {
                Some(shown) => self.kept.follow(shown),
                None => {
                    // What it kept goes with the tree, but no key is left without a place.
                    if self.focus.contains_focused(window, cx) {
                        window.focus(&self.focus, cx);
                    }
                    self.bar = Bar::default();
                    self.kept = Kept::default();
                    self.kept.go_by(&self.values);
                }
            }
        }
        self.inside = self.focus.contains_focused(window, cx);
        if self.inside {
            self.inside_at = Some((self.application.last)(cx));
        }
        self.way = self
            .shown
            .as_ref()
            .zip(self.kept.is_writing_in(window, cx))
            .map_or_else(Vec::new, |(shown, field)| shown.way_to(field));
        self.kept.begin(window);
        let root = self.shown.clone().and_then(|shown| {
            self.draw(DRAW_COST, shown.scrolls(), window, cx, |pen| {
                draw::piece(shown.root(), Axis::Vertical, pen)
            })
        });
        self.settle(window, cx);
        let look = Look::of(window, cx);
        let outside = div()
            .size_full()
            .font_family(geppui::fonts(cx).ui.name.clone())
            .text_size(look.metrics.px(12.0))
            .line_height(look.metrics.px(18.0))
            .text_color(look.theme.text);
        let Some(id) = self.id.clone() else {
            // It has no name before its first tree.
            return outside.track_focus(&self.focus);
        };
        let (bar, contents) = (self.bar.clone(), self.contents);
        let higher = bar.is_higher();
        let shows = bar.draw((contents, bar.handle.bounds().size));
        let area = self.frame(id, root, shows, window, cx);
        let own = cx.weak_entity();
        outside
            .on_children_prepainted(move |_, window, cx| {
                // The draw knew the size of the area before this one, and by whether it is higher
                // Tab comes to the area, with the bar or without.
                let now = bar.laid_out((contents, bar.handle.bounds().size));
                let changes = now != shows || bar.is_higher() != higher;
                // The row that the focus was to go into was not drawn: its list keeps it, and shows
                // it.
                let stays = own.read_with(cx, |area, _| area.arriving.is_some());
                if changes || stays.unwrap_or(false) {
                    window.request_animation_frame();
                }
            })
            .child(area)
    }
}
