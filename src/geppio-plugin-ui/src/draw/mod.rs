//! From a node to what is drawn of it, by its kind. Nothing is kept here: what goes on from one
//! draw to the next is the area's ([`crate::kept`]).

mod choice;
mod content;
mod controls;
pub(crate) mod cost;
mod field;
pub(crate) mod fill;
pub(crate) mod flow;
mod known;
mod list;
mod order;
mod place;
mod scroller;
mod stack;
mod tabs;
mod turn;
mod width;
mod written;

use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::view::Flag;
use geppio_plugin_api::view::NodeKey;
use geppio_plugin_api::view::kind::Kind;
use geppui::focus::ControlFocus;
use geppui::{Accessible, AutomationId, GroupKey, RowState, TabWay};
use gpui::{
    AnyElement, App, Axis, Div, FocusHandle, IntoElement, ParentElement, Pixels, Role,
    ScrollHandle, SharedString, Stateful, Styled, Window, div, px,
};

use crate::act::{Seen, Tell, Teller};
use crate::flat::Laid;
use crate::kept::{Kept, Shown, Stay};
use crate::look::Look;
use crate::prepared::{Piece, Prepared, Same, What, Worded};
use crate::surface::Application;
use crate::values::Values;
use crate::words::MORE;
use turn::Turn;
use width::Breadth;

#[cfg(test)]
pub(crate) use fill::Told;
pub(crate) use fill::{Fill, Looks, PATIENCE, Taken};
pub(crate) use flow::{Flowing, Why};
pub(crate) use known::{Face, Size};
pub(crate) use list::row;
pub(crate) use order::Within;
pub(crate) use scroller::Scroller;

/// The corner of a control.
const RADIUS: f32 = 7.0;
/// The room that the bar of what scrolls takes at its side while there is one, and the bar's width.
pub(crate) const BAR: (f32, f32) = (12.0, 5.0);

/// What the library asks an area for once it knows what is in view: after the area drew the rest.
pub(crate) trait InView {
    /// Draws rows of a list, each with its state.
    fn rows(
        &self,
        list: &Shown,
        rows: &[RowState],
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement>;

    /// Draws part `index` of what is laid flat ([`flow::part`]).
    fn part(
        &self,
        own: &Flowing,
        index: usize,
        why: Why,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement>;

    /// The focus of what Tab stops at first in part `index`, going this way, which was not drawn yet.
    fn stop(
        &self,
        laid: &Laid,
        index: usize,
        way: TabWay,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<FocusHandle>;

    /// A person pressed the control `same`, which stood there to copy all of `text`.
    fn copies(&self, same: &Same, text: Arc<str>, cx: &mut App);

    /// What the open tab of this number is in ([`flow::panel`]).
    fn tab(&self, laid: &Laid, tab: GroupKey, window: &mut Window, cx: &mut App) -> Stateful<Div>;
}

/// Where a person is, or is to be.
#[derive(Default)]
pub(crate) struct Way {
    /// The field that they are in, or the node that has the focus, and what it is in, from the root
    /// on; and then the same of a node that is to have the focus.
    pub(crate) nodes: Vec<Arc<Piece>>,
    /// So many of these are drawn past the end of the view too: those to a field that the person is in,
    /// or to a node of something laid flat.
    pub(crate) past_the_end: usize,
    /// The written text, and the part of it, where a control of the library has the focus or is to have
    /// it. That is no node: the text is the last of the nodes then.
    pub(crate) block: Option<(Same, usize)>,
}

impl Way {
    /// Whether `piece` is on it, past the end of the view or not.
    fn has(&self, piece: &Piece, is_past_the_end: bool) -> bool {
        let end = if is_past_the_end {
            self.past_the_end
        } else {
            self.nodes.len()
        };
        let mut nodes = self.nodes[..end].iter();
        nodes.any(|own| std::ptr::eq(&**own, piece))
    }
}

/// What a draw goes by.
pub(crate) struct Pen<'a> {
    pub(crate) tree: Option<&'a Arc<Prepared>>,
    pub(crate) values: &'a Arc<Values>,
    pub(crate) look: &'a Look,
    pub(crate) application: &'a Application,
    /// The name of the plugin, said on what leaves its area.
    pub(crate) plugin: &'a SharedString,
    /// The run of the plugin that gave the tree.
    pub(crate) run: u64,
    pub(crate) kept: &'a mut Kept,
    pub(crate) tell: &'a Tell,
    pub(crate) area: &'a Rc<dyn InView>,
    pub(crate) window: &'a Window,
    pub(crate) cx: &'a mut App,
    /// What this frame may still cost, and what it leaves for the next one.
    pub(crate) fill: &'a mut Fill,
    /// What the place of a part costs that is not paid yet: its node pays for it.
    pub(crate) part: usize,
    /// Whether the view has no room for more: nothing else is drawn.
    pub(crate) over: bool,
    /// Whether what is drawn says already that there is more.
    pub(crate) said_more: bool,
    /// Where the person is, or is to be. It is drawn whatever is left: nothing goes from under a
    /// person's hands, and no focus to what is not there. Only a field that the person is in is free:
    /// the rest is paid for like anything else.
    pub(crate) way: &'a Way,
    /// The id of the area, or of the row, that is drawn.
    pub(crate) within: SharedString,
    /// What is drawn, by the number that changes with its height, and the size of the area
    /// ([`crate::kept::Bar`]).
    pub(crate) stay: Stay,
    /// The number of what is laid flat ([`crate::flat::Laid::contents`]).
    pub(crate) laid: u64,
    /// Where the area is, when it is laid out as a whole.
    pub(crate) place: &'a ScrollHandle,
    /// Whether what is drawn stands beside something that scrolls, or may: how high it is matters
    /// before it is laid out.
    pub(crate) beside: bool,
    /// Whether what is drawn is in a row that the keys of its list are not on, or in an area that is
    /// locked: Tab passes over it.
    pub(crate) aside: bool,
    pub(crate) locked: bool,
    /// Whether it is drawn for a person to see: not past an edge of the view, nor for its focuses
    /// alone.
    pub(crate) in_view: bool,
}

impl Pen<'_> {
    fn is_on(&self, flag: &Flag) -> bool {
        flag.is_on(|bind| self.values.flag(bind))
    }

    /// Whether `piece` is what the person is in, or holds it.
    fn is_on_way(&self, piece: &Piece) -> bool {
        self.way.has(piece, self.over)
    }

    /// The part of the written text `own` where the person is.
    fn is_in(&self, own: &Piece) -> Option<usize> {
        let (same, part) = self.way.block.as_ref()?;
        (own.same() == Some(same)).then_some(*part)
    }

    /// How wide the area is, CSS pixels: the window, before its first layout.
    fn width(&self) -> f32 {
        let own = Some(self.stay.1.width).filter(|own| *own > px(0.0));
        let own = own.unwrap_or(self.window.viewport_size().width);
        own / self.look.metrics.px(1.0)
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
    /// How it stands beside others in a row.
    breadth: Breadth,
}

impl Drawn {
    /// What keeps its `height`.
    fn whole(element: impl IntoElement, height: Pixels) -> Drawn {
        Drawn {
            element: element.into_any_element(),
            yields: false,
            least: height,
            breadth: Breadth::default(),
        }
    }

    /// The same, beside others in a row.
    fn beside(self, breadth: Breadth) -> Drawn {
        Drawn { breadth, ..self }
    }
}

/// What is drawn of a node, or why nothing is.
pub(crate) enum Shows {
    This(Drawn),
    /// Nothing: it is hidden, or has nothing to show, or the view ends before it.
    Nothing,
    /// Its turn comes in a later frame.
    Waits,
}

/// What is drawn of `piece` in a stack that goes `along`: an empty place while it waits, and nothing
/// for a node that is hidden, which takes no room, nor past the end of the view, but one sign for all
/// of that.
pub(crate) fn piece(piece: &Arc<Piece>, along: Axis, pen: &mut Pen<'_>) -> Option<Drawn> {
    match shows(piece, along, pen) {
        Shows::This(drawn) => Some(drawn),
        Shows::Nothing => None,
        Shows::Waits => Some(place::empty(piece, along, pen)),
    }
}

/// The same, but for the empty place.
fn shows(piece: &Arc<Piece>, along: Axis, pen: &mut Pen<'_>) -> Shows {
    if !piece.is_shown(pen.values) {
        return Shows::Nothing;
    }
    if matches!(piece.what(), What::Text { .. }) {
        return content::text(piece, along, pen);
    }
    match pen.turn(piece) {
        Turn::Drawn | Turn::Bare => {}
        Turn::Waits => return Shows::Waits,
        Turn::Letters => return Shows::This(place::letters(piece, along, pen)),
        Turn::Over => {
            written::ends_before(piece, pen);
            return ends(pen);
        }
    }
    let drawn = match piece.what() {
        What::Column(style) => Some(stack::stack(piece, style, Axis::Vertical, along, pen)),
        What::Row(style) => Some(stack::stack(piece, style, Axis::Horizontal, along, pen)),
        What::Scroll => stack::scroll(piece, along, pen),
        What::Divider => Some(stack::divider(piece, along, pen)),
        What::Written { .. } => written::whole(piece, along, pen),
        What::Icon { icon, color, label } => {
            Some(content::icon(piece, *icon, *color, label.as_ref(), pen))
        }
        What::Badge { text, color } => content::badge(piece, text, *color, along, pen),
        What::Empty { title, body, icon } => {
            let texts = (title, body.as_ref());
            Some(content::empty(piece, texts, *icon, along, pen))
        }
        What::Button { .. } => controls::button(piece, along, pen),
        What::Copy { of } => controls::copy(piece, of, along, pen),
        What::TextField { .. } => field::field(piece, along, pen),
        What::Toggle(own) | What::Checkbox(own) => controls::switch(piece, own, along, pen),
        What::Select(own) => choice::select(piece, own, along, pen),
        What::Segmented(own) => choice::segmented(piece, own, along, pen),
        What::List { label, .. } => list::list(piece, label, along, pen),
        What::Tabs { label, .. } => tabs::tabs(piece, label, along, pen),
        // A text was drawn above, and a list and `tabs` draw these.
        What::Text { .. } | What::ListItem { .. } | What::Tab { .. } => None,
    };
    drawn.map_or(Shows::Nothing, Shows::This)
}

/// The view has no room for a node: one sign stands for it and for all that comes after it.
fn ends(pen: &mut Pen<'_>) -> Shows {
    if std::mem::replace(&mut pen.said_more, true) {
        Shows::Nothing
    } else {
        Shows::This(not_shown(pen))
    }
}

/// What stands for the node that the view has no room for, and for all that comes after it: a person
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
/// long text is cut and does not push what comes after it out, and in a row it does so before what
/// keeps its width ([`Breadth`]); it gets shorter only when it `gives` way, and down to that height
/// ([`Drawn::least`]).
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
        (Axis::Vertical, false) => element,
        (Axis::Horizontal, false) => element.flex_shrink(width::FIRST),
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
