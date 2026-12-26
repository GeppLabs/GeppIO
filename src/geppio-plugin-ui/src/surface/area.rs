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
//!
//! **In what order.** Its tree is drawn first ([`in_view`]), then the focus goes where it belongs
//! ([`focus`]), and once the layout knows what is in view of the lists and of what is laid flat, that
//! is drawn, and the focus with it.

mod focus;
mod in_view;

use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::protocol::{UiHappened, UiValue};
use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_api::view::{NodeKey, Target};
use geppui::focus::ControlFocus;
use geppui::{Flow, scroll_area};
use gpui::{
    App, Axis, Context, Div, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, Role, SharedString, Size, Styled, Window, div,
    prelude::FluentBuilder,
};

use super::{Application, Happened};
use crate::act::{Did, Seen, Tell};
use crate::draw::{self, Drawn, InView, Purse, Scroller, flow};
use crate::kept::{Bar, Held, Kept};
use crate::look::Look;
use crate::prepared::{Piece, Prepared, Same};
use crate::values::Values;
use focus::{Asked, Going};
use in_view::Drawer;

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
    /// How large it was when it was drawn last.
    size: Size<Pixels>,
    /// A number that changes with what may change how high its content is: another tree, other
    /// values that show, another tab.
    contents: u64,
    /// Whether the focus was in the area when it was drawn last, and the last act at which it was.
    inside: bool,
    inside_at: Option<u64>,
    /// Where the person is, from the root on ([`draw::Pen::way`]), for what is drawn in view.
    way: Vec<Arc<Piece>>,
    /// Where the plugin asked the focus to go; the next draw puts it there.
    asked: Option<Asked>,
    /// How many times it asked.
    asks: u64,
    going: Going,
    /// What the draw under way looks like, and what it still has: what is in view of lists, and of
    /// what is laid flat, comes after the rest.
    look: Option<Rc<Look>>,
    purse: Purse,
    tell: Tell,
    drawer: Rc<dyn InView>,
    #[cfg(any(test, feature = "test-support"))]
    pub(super) draws: usize,
    /// The rows of lists that it was asked for.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) built: usize,
    /// The parts of what is laid flat, the same way.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) parts: usize,
    #[cfg(test)]
    pub(super) looks: usize,
}

/// What is drawn of a tree.
enum Root {
    /// Nothing before the first tree, and where its root is hidden.
    Whole(Option<Drawn>),
    /// Its parts, when it is laid flat.
    Flat(Flow),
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
        // An area that is gone keeps nothing and hears nothing.
        let told = cx.weak_entity();
        let tell: Tell = Rc::new(move |same, seen, did, cx| {
            let _ = told.update(cx, |area, cx| area.did(same, seen, did, cx));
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
            size: Size::default(),
            contents: 0,
            inside: false,
            inside_at: None,
            way: Vec::new(),
            asked: None,
            asks: 0,
            going: Going::default(),
            look: None,
            purse: Purse::default(),
            tell,
            drawer: Rc::new(Drawer(cx.weak_entity())),
            #[cfg(any(test, feature = "test-support"))]
            draws: 0,
            #[cfg(any(test, feature = "test-support"))]
            built: 0,
            #[cfg(any(test, feature = "test-support"))]
            parts: 0,
            #[cfg(test)]
            looks: 0,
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
        // Nothing in the place of nothing looks as it did.
        if prepared.is_some() || self.shown.is_some() {
            cx.notify();
        }
        std::mem::replace(&mut self.shown, prepared)
    }

    /// Its plugin has another name in the language that the person reads now.
    pub(super) fn rename(&mut self, plugin: SharedString, cx: &mut Context<Self>) {
        if self.plugin != plugin {
            self.plugin = plugin;
            cx.notify();
        }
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

    /// The area around what is drawn of its tree: a named group that scrolls when that is higher.
    fn frame(
        &self,
        id: SharedString,
        root: Root,
        bar: bool,
        look: &Look,
        window: &Window,
        cx: &App,
    ) -> Div {
        let name = (self.application.area)(&self.plugin, cx);
        let keys = self.focus.is_focused(window) && window.last_input_was_keyboard();
        // Tab comes to the area only while its keys do something: they scroll it.
        let focus = ControlFocus::from(&self.focus).tab_stop(self.bar.is_higher());
        let scrolls = match root {
            Root::Flat(flow) => Scroller::Flat(flow.keyboard(focus, Role::Group, name)),
            Root::Whole(root) => {
                let whole = scroll_area(id, self.bar.handle())
                    .when(!bar, |scrolls| scrolls.auto_gutter())
                    .gutter(draw::BAR.0, draw::BAR.1)
                    .keyboard(focus, Role::Group, name);
                Scroller::Whole(whole.children(root.map(|root| {
                    div()
                        .flex()
                        .flex_col()
                        .min_h_full()
                        // Something in it scrolls, so it is no higher than the area while the rest
                        // fits.
                        .when(root.yields, |el| el.h_full().min_h(root.least))
                        .child(root.element)
                })))
            }
        };
        div()
            .relative()
            .size_full()
            .child(scrolls)
            .children(keys.then(|| draw::ring(look)))
    }
}

impl Render for Area {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.draws += 1;
        }
        self.inside = self.focus.contains_focused(window, cx);
        if std::mem::take(&mut self.fresh) {
            match &self.shown {
                Some(shown) => self.kept.follow(shown),
                None => {
                    // What it kept goes with the tree, but no key is left without a place.
                    if self.inside {
                        window.focus(&self.focus, cx);
                    }
                    self.bar = Bar::default();
                    self.kept = Kept::default();
                    self.kept.go_by(&self.values);
                }
            }
        }
        if self.inside {
            self.inside_at = Some((self.application.last)(cx));
        }
        self.way = self.way(window, cx);
        self.kept.begin(window);
        self.purse = self.purse.next();
        self.look = None;
        let look = self.look(window, cx);
        // It goes by the last draw, also by one that was laid out in the other way.
        let bar = self.bar.clone();
        let drawn_as = (bar.draw((self.contents, self.size)), bar.is_higher());
        let root = match self.shown.clone() {
            Some(shown) if shown.is_flat() => {
                let shows = drawn_as.0;
                let parts = self.draw(false, window, cx, |pen| flow::flow(None, &bar, shows, pen));
                parts.map_or(Root::Whole(None), Root::Flat)
            }
            Some(shown) => {
                bar.whole(look.metrics.px(1.0));
                let root = self.draw(shown.scrolls(), window, cx, |pen| {
                    draw::piece(shown.root(), Axis::Vertical, pen)
                });
                Root::Whole(root)
            }
            None => Root::Whole(None),
        };
        self.settle(window, cx);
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
        let area = self.frame(id, root, drawn_as.0, &look, window, cx);
        let own = cx.weak_entity();
        outside
            .on_children_prepainted(move |bounds, window, cx| {
                let size = bounds.first().map_or_else(Size::default, |own| own.size);
                let _ = own.update(cx, |area, cx| area.laid_out(size, drawn_as, window, cx));
            })
            .child(area)
    }
}
