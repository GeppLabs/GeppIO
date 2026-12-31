//! What a person reads: texts, icons, badges and what a place shows when it has nothing.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::icon::Icon;
use geppio_plugin_api::view::Color;
use geppio_plugin_api::view::kind::TextVariant;
use geppui::{Accessible, AutomationId, empty_state, kept_text, wrapped_text};
use gpui::{
    App, Axis, Bounds, Div, ParentElement, Pixels, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::turn::Says;
use super::{Drawn, Pen, Shows, ends, id, piece, place, placed, width};
use crate::look::{BADGE, ICON, glyph};
use crate::prepared::{Piece, What, Worded};

/// `text`: its lines, each cut at its end or going on in others. It is drawn inside its own box, so
/// marks stacked over a letter cover nothing beside it. One that is more than there is for it goes as
/// far as that, in the room of the whole, and on from there in the next frame; one that is more than a
/// whole draw is cut where that ends.
pub(super) fn text(own: &Arc<Piece>, along: Axis, pen: &mut Pen<'_>) -> Shows {
    let What::Text {
        text,
        variant,
        color,
        wrap,
    } = own.what()
    else {
        return Shows::Nothing;
    };
    let words = text.now(pen.values).cloned().unwrap_or_default();
    let (words, goes_on) = match pen.says(own, words, (*variant, *wrap)) {
        Says::All(words) => (words, false),
        Says::First(words) => (words, true),
        Says::Waits => return Shows::Waits,
        Says::Over => return ends(pen),
    };
    let room = goes_on.then(|| place::Room::of(own, pen));
    let words = SharedString::from(words.text());
    let look = pen.look;
    let letters = look.letters(*variant);
    let m = look.metrics;
    let (line, lines) = (m.px(letters.line), words.split('\n').count());
    let least = line * lines as f32;
    // How many lines a text has that goes on in others depends on the width.
    let height = (*wrap && pen.beside).then(|| pen.kept.height(own.id(), least));
    let least = height.as_ref().map_or(least, |height| height.get());
    let least = room.as_ref().map_or(least, |room| room.height.max(least));
    let element = placed(div(), along, None, false)
        .overflow_hidden()
        .when_some(room.as_ref(), |el, room| el.min_h(room.height))
        .text_size(m.px(letters.size))
        .line_height(line)
        .font_weight(letters.weight)
        .text_color(color.map_or(letters.color, |color| look.color(color)))
        .when(letters.mono, |el| el.font_family(look.mono.name.clone()))
        .when_some(height, |el, height| el.on_children_prepainted(sees(height)));
    let element = said(element, own, *variant, words.clone());
    let element = if *wrap {
        element.child(wrapped_text(words).kept())
    } else if lines == 1 {
        element.truncate().child(kept_text(0_usize, words))
    } else {
        // Each line is cut by itself, so each is a text of its own; an empty one has its height.
        let lines = words.split('\n').enumerate();
        let lines = lines.map(|(at, line)| {
            let line = kept_text(at, SharedString::from(line.to_owned()));
            div().truncate().child(line)
        });
        element.flex().flex_col().children(lines)
    };
    // As wide as the whole of it asks for, and no wider than there is place: it goes on in other
    // lines as it will in the end, and nothing beside it moves.
    let whole = room.map(|room| div().flex_none().h_0().w(room.width));
    let element = element.children(whole);
    Shows::This(Drawn::whole(element, least))
}

/// What sees how high the only child of a node is, and asks for another draw when that is not the
/// `height` that this one went by.
pub(super) fn sees(
    height: Rc<Cell<Pixels>>,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) {
    move |bounds, window, _| {
        let now = bounds.first().map_or(px(0.0), |own| own.size.height);
        if height.replace(now) != now {
            window.request_animation_frame();
        }
    }
}

/// How assistive technology reads a text: as a heading, or as a paragraph.
fn said(
    element: Div,
    own: &Arc<Piece>,
    variant: TextVariant,
    words: SharedString,
) -> Stateful<Div> {
    let element = element.automation_id(id(own));
    match variant {
        TextVariant::Heading => element.accessible(Role::Heading, words).aria_level(2),
        TextVariant::Body | TextVariant::Caption | TextVariant::Code => {
            element.accessible(Role::Paragraph, words)
        }
    }
}

/// `icon`: an image when it says something, decoration when not.
pub(super) fn icon(
    own: &Arc<Piece>,
    icon: Icon,
    color: Option<Color>,
    label: Option<&Worded>,
    pen: &mut Pen<'_>,
) -> Drawn {
    let look = pen.look;
    let color = color.map_or(look.theme.text, |color| look.color(color));
    let drawn = geppui::icon(glyph(icon), look.metrics)
        .size(ICON)
        .color(color);
    let label = label.filter(|label| pen.seen(label));
    let label = label.and_then(|label| pen.text(label));
    let element = div().flex_none().child(drawn);
    let height = look.metrics.px(ICON);
    let drawn = match label {
        Some(label) => {
            let element = element.automation_id(id(own));
            Drawn::whole(element.accessible(Role::Image, label), height)
        }
        None => Drawn::whole(element, height),
    };
    drawn.beside(width::of(own, pen))
}

/// `badge`, as wide as its text wherever it is; one without a text now takes no room, or an empty
/// pill would say that something is wrong.
pub(super) fn badge(
    own: &Arc<Piece>,
    text: &Worded,
    color: Option<Color>,
    along: Axis,
    pen: &mut Pen<'_>,
) -> Option<Drawn> {
    let text = pen.text(text).filter(|_| pen.seen(text))?;
    let look = pen.look;
    let badge = geppui::badge(text)
        .id(id(own))
        .when_some(color, |badge, color| badge.color(look.color(color)));
    let breadth = width::of(own, pen);
    let element = breadth.placed(div(), along).flex().child(badge);
    Some(Drawn::whole(element, look.metrics.px(BADGE)).beside(breadth))
}

/// `empty`: what is missing, what to do about it and the buttons that do it, in the middle.
pub(super) fn empty(
    own: &Arc<Piece>,
    (title, body): (&Worded, Option<&Worded>),
    icon: Option<Icon>,
    along: Axis,
    pen: &mut Pen<'_>,
) -> Drawn {
    let title = pen.text(title).unwrap_or_default();
    let body = body.and_then(|body| pen.text(body));
    let mut buttons = Vec::with_capacity(own.children().len());
    for child in own.children() {
        buttons.extend(piece(child, Axis::Horizontal, pen).map(|own| own.element));
    }
    let gap = pen.look.metrics.px(8.0);
    let state = empty_state(title)
        .id(id(own))
        .when_some(body, |state, body| state.detail(body))
        .when_some(icon, |state, icon| state.icon(glyph(icon)))
        .when(!buttons.is_empty(), |state| {
            state.action(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(gap)
                    .children(buttons),
            )
        });
    // Its texts go on in other lines where they do not fit.
    let height = pen.beside.then(|| pen.kept.height(own.id(), px(0.0)));
    let least = height.as_ref().map_or(px(0.0), |height| height.get());
    let element = placed(div(), along, None, false)
        .overflow_hidden()
        .text_center()
        .when_some(height, |el, height| el.on_children_prepainted(sees(height)))
        .child(state);
    Drawn::whole(element, least)
}
