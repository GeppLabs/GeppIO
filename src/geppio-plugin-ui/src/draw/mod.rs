//! From a node to what is drawn of it, by its kind. Nothing is kept here: what goes on from one
//! draw to the next is the area's ([`crate::kept`]).

mod choice;
mod content;
mod controls;
pub(crate) mod cost;
mod field;
mod list;
mod stack;
mod tabs;

use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::view::Flag;
use geppio_plugin_api::view::NodeKey;
use geppio_plugin_api::view::kind::Kind;
use geppui::focus::ControlFocus;
use geppui::{Accessible, AutomationId, RowState};
use gpui::{
    AnyElement, App, Axis, Div, FocusHandle, IntoElement, ParentElement, Pixels, Role,
    ScrollHandle, SharedString, Styled, Window, div,
};

use crate::act::{Seen, Tell, Teller};
use crate::kept::{Kept, Shown, Stay};
use crate::look::Look;
use crate::prepared::{Piece, Same, What, Worded};
use crate::surface::Application;
use crate::values::Values;
use crate::words::MORE;

pub(crate) use cost::DRAW_COST;
pub(crate) use list::row;

/// The height of a control, and its corner.
const HEIGHT: f32 = 28.0;
const RADIUS: f32 = 7.0;
/// The room that the bar of what scrolls takes at its side while there is one, and the bar's width.
pub(crate) const BAR: (f32, f32) = (12.0, 5.0);

/// Draws rows of a list, each with its state, when the list knows which are in view: after the
/// area drew the rest.
pub(crate) type DrawRows =
    Rc<dyn Fn(&Shown, &[RowState], &mut Window, &mut App) -> Vec<AnyElement>>;

/// What a draw goes by.
pub(crate) struct Pen<'a> {
    pub(crate) values: &'a Arc<Values>,
    pub(crate) look: &'a Look,
    pub(crate) application: &'a Application,
    /// The name of the plugin, said on what leaves its area.
    pub(crate) plugin: &'a SharedString,
    /// The run of the plugin that gave the tree.
    pub(crate) run: u64,
    pub(crate) kept: &'a mut Kept,
    pub(crate) tell: &'a Tell,
    pub(crate) rows: &'a DrawRows,
    pub(crate) window: &'a Window,
    pub(crate) cx: &'a mut App,
    /// What this draw may still cost ([`DRAW_COST`]).
    pub(crate) left: usize,
    /// Whether something was more than was left: nothing else is drawn.
    pub(crate) spent: bool,
    /// Whether what is drawn says already that there is more.
    pub(crate) said_more: bool,
    /// The field that the person is in and what it is in, from the root on. They are drawn whatever
    /// is left: nothing goes from under a person's hands. Only the field is free: what it is in is
    /// paid for like the rest, and past the budget there is no more of it than the way to the
    /// field.
    pub(crate) way: &'a [Arc<Piece>],
    /// The id of the area, or of the row, that is drawn.
    pub(crate) within: SharedString,
    /// What is drawn, by the number that changes with its height, and the size of the area
    /// ([`crate::kept::Bar`]).
    pub(crate) stay: Stay,
    /// Where the area is.
    pub(crate) place: &'a ScrollHandle,
    /// Whether what is drawn stands beside something that scrolls, or may: how high it is matters
    /// before it is laid out.
    pub(crate) beside: bool,
    /// Whether what is drawn is in a row that the keys of its list are not on: Tab passes over it.
    pub(crate) aside: bool,
}

impl Pen<'_> {
    fn is_on(&self, flag: &Flag) -> bool {
        flag.is_on(|bind| self.values.flag(bind))
    }

    /// Takes `cost` from what is left. If that is less, the draw is over.
    fn pay(&mut self, cost: usize) -> bool {
        let left = self.left.checked_sub(cost).filter(|_| !self.spent);
        self.spent |= left.is_none();
        self.left = left.unwrap_or(self.left);
        left.is_some()
    }

    /// Whether `piece` is the field that the person is in, or holds it.
    fn is_on_way(&self, piece: &Piece) -> bool {
        self.way.iter().any(|own| std::ptr::eq(&**own, piece))
    }

    /// Whether `piece`, which shows, is drawn: it is paid for, or it is on the way to the person.
    fn takes(&mut self, piece: &Piece) -> bool {
        let paid = !self.spent && {
            let cost = cost::of(piece, self);
            self.pay(cost)
        };
        paid || self.is_on_way(piece)
    }

    /// The focus of a node that can have it now, or of its option `part`.
    fn focus(&mut self, same: &Same, part: Option<&NodeKey>) -> FocusHandle {
        self.kept.focus(same, part, self.cx)
    }

    /// The same, as a control takes it: a stop of Tab, but in a row that is passed over.
    fn stop(&mut self, same: &Same, part: Option<&NodeKey>) -> ControlFocus {
        ControlFocus::from(self.focus(same, part)).tab_stop(!self.aside)
    }

    /// What a node tells by, as it is drawn now.
    fn teller(&self, own: &Piece, same: &Same) -> Teller {
        Teller {
            tell: self.tell.clone(),
            same: same.clone(),
            seen: Seen {
                kind: own.kind(),
                revision: own.what().revision(),
                run: self.run,
            },
        }
    }

    /// What the application calls a kind.
    fn kind(&self, kind: Kind) -> SharedString {
        (self.application.kind)(kind, self.cx)
    }

    /// The text as it is drawn now; none when there is none to draw.
    fn text(&self, text: &Worded) -> Option<SharedString> {
        Some(text.now(self.values)?.text().into())
    }

    /// What a place of one line shows of it.
    fn line(&self, text: &Worded) -> Option<SharedString> {
        Some(text.now(self.values)?.in_a_line().text().into())
    }

    /// Whether there is anything to see in the text now.
    fn seen(&self, text: &Worded) -> bool {
        text.now(self.values).is_some_and(|words| words.seen())
    }

    /// The name of a node of `kind`: its text, or the kind when there is nothing to see in it.
    fn name(&self, text: &Worded, kind: Kind) -> SharedString {
        let text = self.text(text).filter(|_| self.seen(text));
        text.unwrap_or_else(|| self.kind(kind))
    }

    /// The same for one that a tooltip shows too, which is a place of one line.
    fn name_on_a_line(&self, text: &Worded, kind: Kind) -> SharedString {
        let text = self.line(text).filter(|_| self.seen(text));
        text.unwrap_or_else(|| self.kind(kind))
    }
}

/// What is drawn of a node.
pub(crate) struct Drawn {
    pub(crate) element: AnyElement,
    /// Whether it gives way when what it is in has no room for all of it: something in it scrolls.
    /// Anything else keeps its height.
    pub(crate) yields: bool,
    /// Its height, or the least that it gives way to. The nodes beside what scrolls keep theirs by
    /// it: without it, one could be drawn over another.
    pub(crate) least: Pixels,
}

impl Drawn {
    /// What keeps its `height`.
    fn whole(element: impl IntoElement, height: Pixels) -> Drawn {
        Drawn {
            element: element.into_any_element(),
            yields: false,
            least: height,
        }
    }
}

/// What is drawn of `piece` in a stack that goes `along`; nothing for a node that is hidden, which
/// takes no room, nor past what the draw may cost, but one sign for all of that.
pub(crate) fn piece(piece: &Arc<Piece>, along: Axis, pen: &mut Pen<'_>) -> Option<Drawn> {
    if !piece.is_shown(pen.values) {
        return None;
    }
    if !pen.takes(piece) {
        let said = std::mem::replace(&mut pen.said_more, true);
        return (!said).then(|| not_shown(pen));
    }
    match piece.what() {
        What::Column(style) => Some(stack::stack(piece, style, Axis::Vertical, along, pen)),
        What::Row(style) => Some(stack::stack(piece, style, Axis::Horizontal, along, pen)),
        What::Scroll => stack::scroll(piece, along, pen),
        What::Divider => Some(stack::divider(along, pen)),
        What::Text { .. } => content::text(piece, along, pen),
        What::Icon { icon, color, label } => {
            Some(content::icon(piece, *icon, *color, label.as_ref(), pen))
        }
        What::Badge { text, color } => content::badge(piece, text, *color, along, pen),
        What::Empty { title, body, icon } => {
            let texts = (title, body.as_ref());
            Some(content::empty(piece, texts, *icon, along, pen))
        }
        What::Button { .. } => controls::button(piece, along, pen),
        What::TextField { .. } => field::field(piece, along, pen),
        What::Toggle(own) | What::Checkbox(own) => controls::switch(piece, own, along, pen),
        What::Select(own) => choice::select(piece, own, along, pen),
        What::Segmented(own) => choice::segmented(piece, own, along, pen),
        What::List { label, .. } => list::list(piece, label, along, pen),
        What::Tabs { label, .. } => tabs::tabs(piece, label, along, pen),
        // Their list and their tabs draw them.
        What::ListItem { .. } | What::Tab { .. } => None,
    }
}

/// What stands for the node that a draw does not pay for, and for all that comes after it: a person
/// sees that there is more.
fn not_shown(pen: &Pen<'_>) -> Drawn {
    let own = div()
        .flex_none()
        .automation_id(SharedString::from(format!("{}-not-shown", pen.within)))
        .accessible(Role::Paragraph, MORE)
        .child(MORE);
    Drawn::whole(own, pen.look.metrics.px(18.0))
}

/// The line around what has the keyboard and shows it in no other way, to be put over it.
pub(crate) fn ring(look: &Look) -> Div {
    div()
        .absolute()
        .inset_0()
        .border(look.metrics.border(1.0))
        .border_color(look.theme.accent)
}

/// `element` as a node of a stack that goes `along`. It may get narrower than what it holds, so a
/// long text is cut and does not push what comes after it out; it gets shorter only when it `gives`
/// way, and down to that height ([`Drawn::least`]).
fn placed<E: Styled>(element: E, along: Axis, gives: Option<Pixels>, grow: bool) -> E {
    let element = element.min_w_0().max_w_full();
    let element = match (gives, along) {
        // Its height is that of the row it is in, or it would never have less than it needs.
        (Some(least), Axis::Horizontal) => element.min_h(least).self_stretch(),
        (Some(least), Axis::Vertical) => element.min_h(least),
        (None, _) => element,
    };
    match (along, grow) {
        (_, true) => element.flex_1(),
        (Axis::Vertical, false) if gives.is_none() => element.flex_none(),
        _ => element,
    }
}

/// [`placed`], for what has no width of its own: it takes all of its column's, or what the rest of
/// its row leaves.
fn wide<E: Styled>(element: E, along: Axis, gives: Option<Pixels>) -> E {
    let element = placed(element, along, gives, along == Axis::Horizontal);
    match along {
        Axis::Vertical => element.w_full(),
        Axis::Horizontal => element,
    }
}

/// The id of a node, as an element's.
fn id(own: &Piece) -> SharedString {
    SharedString::from(own.id())
}
