//! What the area draws, all at once and then what is in view, from one budget.

use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::view::NodeKey;
use geppui::{GroupKey, RowState, TabWay};
use gpui::{
    AnyElement, App, Context, Div, ElementId, FocusHandle, InteractiveElement, Stateful,
    WeakEntity, Window, div,
};

use super::Area;
use crate::draw::{self, Flowing, InView, Pen, Why, Within, flow};
use crate::flat::Laid;
use crate::kept::Shown;
use crate::look::Look;
use crate::prepared::Same;

/// An area as the library asks it for what is in view. One that is gone draws nothing.
pub(super) struct Drawer(pub(super) WeakEntity<Area>);

impl InView for Drawer {
    fn rows(
        &self,
        list: &Shown,
        rows: &[RowState],
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let area = &self.0;
        let drawn = area.update(cx, |area, cx| area.draw_rows(list, rows, window, cx));
        drawn.unwrap_or_default()
    }

    fn part(
        &self,
        own: &Flowing,
        index: usize,
        why: Why,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let area = &self.0;
        let drawn = area.update(cx, |area, cx| {
            #[cfg(any(test, feature = "test-support"))]
            {
                area.parts += 1;
            }
            area.draw(false, window, cx, |pen| flow::part(own, index, why, pen))
        });
        drawn.ok().flatten()
    }

    fn stop(
        &self,
        laid: &Laid,
        index: usize,
        way: TabWay,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<FocusHandle> {
        let area = &self.0;
        let stop = area.update(cx, |area, cx| area.stop_in(laid, index, way, window, cx));
        stop.ok().flatten()
    }

    fn copies(&self, same: &Same, text: Arc<str>, cx: &mut App) {
        let _ = self.0.update(cx, |area, cx| area.copies(same, text, cx));
    }

    fn tab(&self, laid: &Laid, tab: GroupKey, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let panel = laid.tab(tab).and_then(|own| {
            let area = &self.0;
            let panel = area.update(cx, |area, cx| {
                area.draw(false, window, cx, |pen| flow::panel(&own, pen))
            });
            panel.ok()
        });
        panel.unwrap_or_else(|| div().id(ElementId::Integer(tab)))
    }
}

impl Area {
    /// Draws what is left for, `beside` something that scrolls or not ([`Pen::beside`]).
    pub(super) fn draw<R>(
        &mut self,
        beside: bool,
        window: &Window,
        cx: &mut App,
        draw: impl FnOnce(&mut Pen<'_>) -> R,
    ) -> R {
        let look = self.look(window, cx);
        let mut pen = Pen {
            tree: self.shown.as_ref(),
            values: &self.values,
            look: &look,
            application: &self.application,
            plugin: &self.plugin,
            run: self.shown.as_ref().map_or(0, |shown| shown.run().number),
            kept: &mut self.kept,
            tell: &self.tell,
            area: &self.drawer,
            window,
            cx,
            fill: &mut self.fill,
            part: 0,
            within: self.id.clone(),
            stay: (self.contents, self.size),
            laid: self.contents + self.ends,
            place: self.bar.handle(),
            over: false,
            said_more: false,
            way: &self.way,
            beside,
            aside: self.locked,
            locked: self.locked,
            in_view: true,
        };
        draw(&mut pen)
    }

    /// What all that it shows costs, worked out as far as `most`.
    #[cfg(test)]
    pub(in crate::surface) fn price(
        &mut self,
        most: usize,
        window: &Window,
        cx: &mut App,
    ) -> usize {
        self.draw(false, window, cx, |pen| {
            let root = pen.tree.map(|tree| tree.root().clone());
            root.map_or(0, |root| {
                let (again, _) = draw::cost::whole(&root, most, pen);
                assert_eq!(draw::cost::whole_again(&root, most, pen), again);
                again
            })
        })
    }

    /// What the draw under way looks like: what it draws in view, one after the other, goes by one
    /// look.
    pub(super) fn look(&mut self, window: &Window, cx: &App) -> Rc<Look> {
        #[cfg(test)]
        {
            self.looks += usize::from(self.look.is_none());
        }
        let new = || Rc::new(Look::of(window, cx));
        self.look.get_or_insert_with(new).clone()
    }

    /// Draws rows of a list, which come into view with it.
    fn draw_rows(
        &mut self,
        list: &Shown,
        rows: &[RowState],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.built += rows.len();
        }
        let Some(own) = list.list() else {
            return Vec::new();
        };
        if let Some(tree) = &self.shown {
            self.fill.goes_into(Within::of(tree, &own));
        }
        let drawn = self.draw(false, window, cx, |pen| {
            let row = |state: &RowState| draw::row(list.row(&own, state.index), list, state, pen);
            rows.iter().map(row).collect()
        });
        if let Some(key) = own.key() {
            let are_there = |key: &NodeKey| {
                let mut rows = rows.iter();
                rows.any(|state| list.row(&own, state.index).key() == Some(key))
            };
            self.settle_rows(key, are_there, window, cx);
        }
        drawn
    }
}
