//! One of some options: in a menu, or side by side.

use std::sync::Arc;

use geppio_plugin_api::view::NodeKey;
use geppio_plugin_api::view::kind::Kind;
use geppui::{Segment, SelectOption};
use gpui::{App, Axis, ParentElement, SharedString, Styled, div};

use super::{Drawn, HEIGHT, Pen, id, placed};
use crate::act::Did;
use crate::prepared::{Choice, Choosable, Piece};

/// The width of a `select` that has the room.
const WIDTH: f32 = 180.0;
/// The height of a `segmented`.
const BESIDE_HEIGHT: f32 = geppui::segmented::TRACK_HEIGHT;
/// The most of the text of one of the options side by side, in UTF-16 units: nothing else cuts it.
pub(super) const BESIDE: usize = 64;

/// `select`: the option that is chosen, and the others in a menu that says whose they are.
pub(super) fn select(
    own: &Arc<Piece>,
    choice: &Choice,
    along: Axis,
    pen: &mut Pen<'_>,
) -> Option<Drawn> {
    let same = own.same()?;
    let name = pen.name(&choice.label, Kind::Select);
    let disabled = pen.is_on(&choice.disabled);
    let chosen = pen.kept.chosen(same);
    let selected = choice.options.iter().find(|option| is(option, chosen));
    let selected = selected.map_or_else(SharedString::default, |option| (&option.id).into());
    // Only the few in view of an open menu are laid out.
    let mut keys = Vec::with_capacity(choice.options.len());
    let options = choice.options.iter().map(|option| {
        let id = SharedString::from(&option.id);
        keys.push((id.clone(), option.key.clone()));
        let text = pen.line(&option.label).unwrap_or_default();
        let off = pen.is_on(&option.disabled);
        SelectOption::from((id, text)).disabled(off)
    });
    let options: Vec<SelectOption> = options.collect();
    let focus = (!disabled).then(|| pen.stop(same, None));
    let teller = pen.teller(own, same);
    let mut select = geppui::select(id(own), options, selected)
        .label(name)
        .caption(pen.plugin.clone())
        .metrics(HEIGHT, 12.0, 18.0)
        .disabled(disabled)
        .on_change(move |id, _, cx: &mut App| {
            if let Some((_, key)) = keys.iter().find(|(own, _)| own == id) {
                teller.say(Did::Chose(NodeKey::clone(key)), cx);
            }
        });
    if let Some(focus) = focus {
        select = select.focus(focus);
    }
    let m = pen.look.metrics;
    let element = placed(div(), along, None, false)
        .w(m.px(WIDTH))
        .child(select);
    Some(Drawn::whole(element, m.px(HEIGHT)))
}

/// `segmented`: every option, each with a focus of its own.
pub(super) fn segmented(
    own: &Arc<Piece>,
    choice: &Choice,
    along: Axis,
    pen: &mut Pen<'_>,
) -> Option<Drawn> {
    let same = own.same()?;
    let name = pen.name(&choice.label, Kind::Segmented);
    let disabled = pen.is_on(&choice.disabled);
    let mut segments = Vec::with_capacity(choice.options.len());
    for option in choice.options.iter() {
        let words = option.label.now(pen.values);
        let text = words.map_or_else(SharedString::default, |own| {
            own.within(BESIDE).text().into()
        });
        let mut segment = Segment::new(&option.id, text);
        // A tooltip shows it too.
        if let Some(name) = pen.line(&option.label) {
            segment = segment.name(name);
        }
        let off = pen.is_on(&option.disabled);
        if !off && !disabled {
            segment = segment.focus(pen.stop(same, Some(&option.key)));
        }
        segments.push(segment.disabled(off));
    }
    let chosen = pen.kept.chosen(same);
    let selected = choice.options.iter().position(|option| is(option, chosen));
    let teller = pen.teller(own, same);
    let keys: Vec<Arc<NodeKey>> = choice.options.iter().map(|own| own.key.clone()).collect();
    let segmented = geppui::segmented(id(own), segments)
        .label(name)
        .selected(selected)
        .disabled(disabled)
        .tooltip_caption(pen.plugin.clone())
        .on_select(move |place, _, cx: &mut App| {
            if let Some(key) = keys.get(place) {
                teller.say(Did::Chose(NodeKey::clone(key)), cx);
            }
        });
    // What does not fit is scrolled to by the library, which goes by the room it is given here.
    let element = placed(div(), along, None, false).child(segmented);
    Some(Drawn::whole(element, pen.look.metrics.px(BESIDE_HEIGHT)))
}

fn is(option: &Choosable, chosen: Option<&NodeKey>) -> bool {
    chosen == Some(&*option.key)
}
