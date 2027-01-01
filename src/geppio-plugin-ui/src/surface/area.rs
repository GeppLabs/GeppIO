//! The view of an area: it draws the latest tree and the latest values it was given, and tells what
//! the person did in it.
//!
//! **What it is held to.** Everything of a tree is drawn inside the area's bounds, below what
//! GeppIO draws over it; content that is higher scrolls, so nothing is cut without a sign of it.
//! The focus never comes into the area by a tree: a node that has the focus and can have it no more
//! gives it to the area, so that no key acts where nobody sees it. While it is locked nothing in it
//! has the focus, or takes it.
//!
//! **When it is drawn.** After it was given something that it shows, after the person did something
//! in it that it keeps, and whenever the whole window is. It has no clock, and asks for another
//! frame only when the one under way showed something that changes it, where the focus went or how
//! high something is, or left something of the view for it ([`crate::draw::Fill`]). What it is given
//! meanwhile waits for that ([`next`]). One that comes back on screen fills its view again.
//!
//! **In what order.** Its tree is drawn first ([`in_view`]), then the focus goes where it belongs
//! ([`focus`]), and once the layout knows what is in view of the lists and of what is laid flat, that
//! is drawn, and the focus with it.

mod copies;
mod focus;
mod in_view;
mod next;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::protocol::{UiHappened, UiValue};
use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_api::view::{NodeKey, Target};
use geppui::focus::ControlFocus;
use geppui::{Accessible, AutomationId, Flow, scroll_area};
use gpui::{
    App, Axis, Context, Div, EventEmitter, FocusHandle, Focusable, IntoElement, ParentElement,
    Pixels, Render, Role, SharedString, Size, Styled, Window, div, prelude::FluentBuilder,
};

use super::{Application, Happened};
use crate::act::{Did, Seen, Tell};
use crate::draw::{self, Drawn, Fill, InView, Looks, Scroller, Taken, Way, flow};
use crate::kept::{Bar, Held, Kept};
use crate::look::{Look, RING};
use crate::prepared::{Prepared, Same};
use crate::values::Values;
use focus::{Asked, Going};
use in_view::Drawer;
use next::{Begins, Next, let_go};

/// The view of an area.
pub(super) struct Area {
    id: SharedString,
    plugin: SharedString,
    application: Application,
    /// Whether nobody can do anything in it now ([`super::Lock`]).
    pub(super) locked: bool,
    pub(super) shown: Option<Arc<Prepared>>,
    values: Arc<Values>,
    next: Next,
    pub(super) kept: Kept,
    pub(super) focus: FocusHandle,
    pub(super) bar: Bar,
    /// How large it was when it was drawn last.
    size: Size<Pixels>,
    /// A number that changes with what may change how high its content is: another tree, other
    /// values that show, another tab.
    contents: u64,
    /// And one that changes with the texts that the view ends in. A control that copies one is on
    /// or off by that, and Tab stops at it or not; the bar that showed stays all the same.
    pub(super) ends: u64,
    /// Whether the focus was in the area when it was drawn last, and the last act at which it was.
    inside: bool,
    inside_at: Option<u64>,
    /// Where the person is, from the root on ([`draw::Pen::way`]), for what is drawn in view.
    way: Way,
    /// Where the plugin asked the focus to go; the next draw puts it there.
    asked: Option<Asked>,
    /// How many times it asked.
    asks: u64,
    /// How many times a person pressed a control that copies a text.
    presses: u64,
    going: Going,
    /// What the draw under way looks like, and what it still has: what is in view of lists, and of
    /// what is laid flat, comes after the rest.
    look: Option<Rc<Look>>,
    pub(super) fill: Fill,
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
    /// What each frame did, one after the other.
    #[cfg(test)]
    pub(super) told: Vec<draw::Told>,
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
        id: SharedString,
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
        cx.on_release(|area, cx| let_go(Some(area.kept.end()), cx))
            .detach();
        Self {
            id,
            plugin,
            application,
            locked: false,
            shown: None,
            values,
            next: Next::default(),
            kept,
            focus: cx.focus_handle(),
            bar: Bar::default(),
            size: Size::default(),
            contents: 0,
            ends: 0,
            inside: false,
            inside_at: None,
            way: Way::default(),
            asked: None,
            asks: 0,
            presses: 0,
            going: Going::default(),
            look: None,
            fill: Fill::default(),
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
            #[cfg(test)]
            told: Vec::new(),
        }
    }

    /// Its plugin has another name in the language that the person reads now.
    pub(super) fn rename(&mut self, plugin: SharedString, cx: &mut Context<Self>) {
        if self.plugin != plugin {
            self.plugin = plugin;
            cx.notify();
        }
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
        // It was asked for in the tree that is to come.
        let waits = self.next.is_there();
        self.asked = Some(Asked {
            target,
            act,
            number,
            waits,
            is_held: false,
        });
        cx.notify();
        // The next frame draws the area, if it is on screen. If it is not, what was asked is over by
        // the one after: the focus never moves when the area shows again, minutes later.
        let own = cx.weak_entity();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, cx| {
                let _ = own.update(cx, |area, _| {
                    let is_over = |own: &mut Asked| own.number == number && !own.is_held;
                    area.asked.take_if(is_over);
                });
            });
        });
    }

    /// The person did this to a node on screen, which they saw as `seen` says. What the node holds
    /// already is nothing new: a key that stays on a row, a press on the option that is chosen.
    pub(super) fn did(&mut self, same: &Same, mut seen: Seen, did: Did, cx: &mut Context<Self>) {
        let target = same.1.clone();
        let typed = matches!(did, Did::Typed(_));
        // Nobody can write in a field that is locked. What one tells then is the word that was being
        // composed in it as the lock came: it is in the field, and the plugin is to know it.
        if self.locked && !typed {
            return;
        }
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
        self.next.answers();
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
    fn frame(&self, root: Root, bar: bool, look: &Look, window: &Window, cx: &App) -> Div {
        let name = (self.application.area)(&self.plugin, cx);
        let keys = self.focus.is_focused(window) && window.last_input_was_keyboard();
        // Tab comes to the area only while its keys do something: they scroll it.
        let stops = self.bar.is_higher() && !self.locked;
        let focus = ControlFocus::from(&self.focus).tab_stop(stops);
        // Before its first tree there is nothing to see: it says so to who does not see that.
        let loading = self.shown.is_none().then(|| {
            div()
                .automation_id(SharedString::from(format!("{}-loading", self.id)))
                .size_full()
                .accessible(Role::Paragraph, (self.application.loading)(cx))
        });
        let scrolls = match root {
            Root::Flat(flow) => Scroller::Flat(flow.keyboard(focus, Role::Group, name)),
            Root::Whole(root) => {
                // The ring of a control has room at each edge.
                let free = look.metrics.px(RING);
                let whole = scroll_area(self.id.clone(), self.bar.handle())
                    .when(!bar, |scrolls| scrolls.auto_gutter())
                    .gutter(draw::BAR.0, draw::BAR.1)
                    .keyboard(focus, Role::Group, name);
                let whole = whole.children(loading);
                Scroller::Whole(whole.children(root.map(|root| {
                    div()
                        .flex()
                        .flex_col()
                        .p(free)
                        .min_h_full()
                        // Something in it scrolls, so it is no higher than the area while the rest
                        // fits.
                        .when(root.yields, |el| el.h_full().min_h(root.least + free * 2.0))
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

/// Whether the last frame did not have the area that is drawn now. The framework keeps this from one
/// frame to the next as it keeps the lines of the area's texts.
fn comes_back(window: &mut Window, cx: &mut App) -> bool {
    let is_new = window.use_keyed_state("is-new", cx, |_, _| Cell::new(true));
    is_new.read(cx).replace(false)
}

impl Render for Area {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.draws += 1;
        }
        self.inside = self.focus.contains_focused(window, cx);
        // The focus that was in it as the lock came, or that something else put there since.
        if self.locked && self.inside {
            window.focus(&self.focus, cx);
        }
        if comes_back(window, cx) {
            self.fill.comes_back();
            self.next.comes_back();
            self.asked.take_if(|asked| asked.is_held);
        }
        let begins = self.take(window, cx);
        if self.inside {
            self.inside_at = Some((self.application.last)(cx));
        }
        self.way = self.way(window, cx);
        self.kept.begin(self.contents, window);
        self.look = None;
        let look = self.look(window, cx);
        let taken = match (&self.shown, begins) {
            (None, _) | (_, Begins::AsItWas) => Taken::No,
            (Some(tree), Begins::Anew) => Taken::Now(tree, &self.values),
            (Some(tree), Begins::WhereItWas) => Taken::AtLast(tree, &self.values),
        };
        self.fill.begin(Looks::of(&look, window, cx), taken);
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
        let area = self.frame(root, drawn_as.0, &look, window, cx);
        let own = cx.weak_entity();
        outside
            .on_children_prepainted(move |bounds, window, cx| {
                let size = bounds.first().map_or_else(Size::default, |own| own.size);
                let _ = own.update(cx, |area, cx| area.laid_out(size, drawn_as, window, cx));
            })
            .child(area)
    }
}
