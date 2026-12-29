//! Parts of which one shows at a time, under their titles.

use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::view::kind::Kind;
use geppui::{Accessible, AutomationId, TabItems, TabKey, TabState};
use gpui::{
    AnyElement, App, Axis, IntoElement, ParentElement, Pixels, Role, SharedString, Styled, Window,
    div, px,
};

use super::width::Breadth;
use super::{Drawn, Pen, id, placed, stack, wide};
use crate::act::Did;
use crate::look::CONTROL;
use crate::prepared::{Piece, What, Worded};
use crate::words::MORE;

/// A title is never wider: past it, it is cut.
const WIDEST: f32 = 200.0;

/// The titles of the tabs that show.
struct Titles {
    tabs: Vec<Title>,
    widest: Pixels,
}

struct Title {
    number: TabKey,
    /// What it is called, and what is drawn of that.
    name: SharedString,
    text: SharedString,
}

impl TabItems for Titles {
    fn count(&self) -> usize {
        self.tabs.len()
    }

    fn key(&self, index: usize) -> TabKey {
        self.tabs[index].number
    }

    fn title(&self, index: usize) -> SharedString {
        self.tabs[index].name.clone()
    }

    fn closable(&self, _: usize) -> bool {
        false
    }

    fn render(&self, tabs: &[TabState], _: &mut Window, _: &mut App) -> Vec<AnyElement> {
        tabs.iter()
            .map(|tab| {
                div()
                    .max_w(self.widest)
                    .truncate()
                    .child(self.tabs[tab.index].text.clone())
                    .into_any_element()
            })
            .collect()
    }
}

/// What is drawn of `tabs` but for what is in the open one.
pub(super) struct Strip {
    pub(super) element: AnyElement,
    /// The open tab, when it shows, and its name.
    open: Option<(Arc<Piece>, SharedString)>,
}

/// The titles of `tabs` in a line, which scrolls when they do not fit.
///
/// Past the end of the view they are drawn only when what the person is in is in the open tab: then
/// that one is there alone, and a sign stands for what the titles say.
pub(super) fn titles(own: &Arc<Piece>, label: &Worded, pen: &mut Pen<'_>) -> Option<Strip> {
    let same = own.same()?;
    let name = pen.name(label, Kind::Tabs);
    let (state, numbers) = pen.kept.strip(own, same);
    let chosen = pen.kept.chosen(same);
    let is_bare = pen.over;
    let mut titles = Vec::with_capacity(numbers.len());
    let mut open = None;
    for (tab, number) in std::iter::zip(own.children(), numbers) {
        let What::Tab { label } = tab.what() else {
            continue;
        };
        if !tab.is_shown(pen.values) {
            continue;
        }
        let is_open = tab.key() == chosen;
        if is_bare && !is_open {
            continue;
        }
        let name = pen.name(label, Kind::Tab);
        if is_open {
            open = Some((number, tab.clone(), name.clone()));
        }
        let text = if is_bare {
            MORE.into()
        } else {
            pen.line(label).unwrap_or_default()
        };
        titles.push(Title { number, name, text });
    }
    state.set_active(open.as_ref().map(|(number, ..)| *number));
    let m = pen.look.metrics;
    let titles = Rc::new(Titles {
        tabs: titles,
        widest: m.px(WIDEST),
    });
    let focus = pen.stop(same, None);
    let teller = pen.teller(own, same);
    let strip = geppui::tab_strip(id(own), &state, titles)
        .name(name)
        .height(CONTROL)
        .focus(focus)
        .on_select(move |number, _, _, cx| teller.say(Did::WentTo(number), cx))
        .flex_none()
        .w_full()
        .border_b(m.border(1.0))
        .border_color(pen.look.theme.border);
    Some(Strip {
        element: strip.into_any_element(),
        open: open.map(|(_, tab, name)| (tab, name)),
    })
}

/// `tabs`: the titles, and under them what the open tab holds, from top to bottom. One that is open
/// and hidden stays open, and shows nothing.
pub(super) fn tabs(
    own: &Arc<Piece>,
    label: &Worded,
    along: Axis,
    pen: &mut Pen<'_>,
) -> Option<Drawn> {
    let Strip { element, open } = titles(own, label, pen)?;
    let mut least = pen.look.metrics.px(CONTROL);
    let (mut yields, mut breadth) = (false, Breadth::default());
    let part = open.map(|(tab, name)| {
        let children = stack::children(&tab, Axis::Vertical, pen);
        let inside = children.under_each_other(px(0.0));
        least += inside;
        yields = children.yields;
        breadth = children.breadths.in_tabs();
        placed(div(), Axis::Vertical, yields.then_some(inside), false)
            .automation_id(id(&tab))
            .accessible(Role::TabPanel, name)
            .flex()
            .flex_col()
            .children(children.elements)
    });
    let whole = wide(div(), along, yields.then_some(least));
    let element = breadth
        .holds(whole, along)
        .flex()
        .flex_col()
        .child(geppui::part_ids(own.space(), element))
        .children(part);
    Some(Drawn {
        yields,
        ..Drawn::whole(element, least).beside(breadth)
    })
}
