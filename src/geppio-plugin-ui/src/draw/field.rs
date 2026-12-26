//! A line to write in.

use std::sync::Arc;

use geppio_plugin_api::view::kind::Kind;
use geppui::input_frame;
use gpui::{Axis, Focusable, Styled, prelude::FluentBuilder};

use super::{Drawn, HEIGHT, Pen, RADIUS, id, wide};
use crate::prepared::{Piece, What};

/// The space at each side of the text.
const PADDING: f32 = 8.0;
/// The least room of a field in a row.
const NARROWEST: f32 = 120.0;

/// `textField`.
pub(super) fn field(own: &Arc<Piece>, along: Axis, pen: &mut Pen<'_>) -> Option<Drawn> {
    let What::TextField {
        label,
        placeholder,
        disabled,
        ..
    } = own.what()
    else {
        return None;
    };
    let same = own.same()?;
    let name = pen.name(label, Kind::TextField);
    let hint = placeholder.as_ref().and_then(|text| pen.text(text));
    let disabled = pen.is_on(disabled);
    let teller = pen.teller(own, same);
    let field = pen.kept.field(own, teller, pen.cx);
    field.update(pen.cx, |field, cx| {
        field.set_id(id(own));
        field.relabel(name, hint.unwrap_or_default());
        field.set_disabled(disabled, cx);
    });
    if !disabled {
        let focus = field.focus_handle(pen.cx).tab_stop(!pen.aside);
        pen.kept.focus_of(same, focus);
    }
    let m = pen.look.metrics;
    let element = wide(input_frame(&field), along, None)
        .height(HEIGHT, RADIUS)
        .padding(PADDING)
        .when(along == Axis::Horizontal, |el| el.min_w(m.px(NARROWEST)));
    Some(Drawn::whole(element, m.px(HEIGHT)))
}
