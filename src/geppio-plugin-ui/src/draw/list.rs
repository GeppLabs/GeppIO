//! A list and its rows. The library lays the rows out when it knows which are in view, after the
//! rest of the area was drawn; it asks for those alone, whatever the number of the others.

use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::view::kind::Kind;
use geppui::focus::ControlFocus;
use geppui::{ListRows, RowKey, RowState};
use gpui::{
    AnyElement, App, Axis, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Window, div, prelude::FluentBuilder, transparent_black,
};

use super::place::Room;
use super::turn::Turn;
use super::{Drawn, InView, Pen, id, not_shown, ring, stack, wide};
use crate::act::Did;
use crate::kept::Shown;
use crate::look::ROW;
use crate::prepared::{Piece, What, Worded};

/// The rows of a list that show.
struct Rows {
    shown: Rc<Shown>,
    /// What a row is called whose name has nothing to see.
    unnamed: SharedString,
    area: Rc<dyn InView>,
}

impl Rows {
    /// The name of the row at `index`; none when there is nothing to see in it, or when another
    /// tree came and was not drawn yet.
    fn named(&self, index: usize) -> Option<SharedString> {
        let (list, values) = (self.shown.list()?, self.shown.values()?);
        let What::ListItem { name } = self.shown.row(&list, index).what() else {
            return None;
        };
        let name = name.now(&values).filter(|name| name.seen())?;
        Some(name.text().into())
    }
}

impl ListRows for Rows {
    fn count(&self) -> usize {
        self.shown.count()
    }

    fn key(&self, index: usize) -> RowKey {
        self.shown.number(index)
    }

    fn name(&self, index: usize) -> SharedString {
        self.named(index).unwrap_or_else(|| self.unnamed.clone())
    }

    fn revision(&self) -> u64 {
        self.shown.revision
    }

    fn render(&self, rows: &[RowState], window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        self.area.rows(&self.shown, rows, window, cx)
    }
}

/// `list`: as high as its rows, up to the room there is; past it, it scrolls. Its keys and the
/// pointer choose a row; Enter or a double click activates the one that is chosen.
pub(super) fn list(
    own: &Arc<Piece>,
    label: &Worded,
    along: Axis,
    pen: &mut Pen<'_>,
) -> Option<Drawn> {
    let same = own.same()?;
    let name = pen.name(label, Kind::List);
    let (state, shown) = pen.kept.list(own, same, pen.values);
    if pen.kept.list_moves(same) {
        pen.fill.moved();
    }
    let count = shown.count();
    let focus = pen.focus(same, None);
    // The row that the keys are on shows the focus; without one, the list does.
    let bare = state.cursor().is_none()
        && focus.is_focused(pen.window)
        && pen.window.last_input_was_keyboard();
    // With no row there is nothing to see that has the focus: Tab passes over it.
    let stop = ControlFocus::from(focus).tab_stop(!pen.aside && count > 0);
    let rows = Rc::new(Rows {
        shown,
        unnamed: pen.kind(Kind::ListItem),
        area: pen.area.clone(),
    });
    let choose = pen.teller(own, same);
    let activate = choose.clone();
    let list = geppui::list(id(own), &state, rows)
        .name(name)
        .focus(stop)
        .fits_rows()
        .on_select(move |number, _, _, cx| choose.say(Did::WentTo(number), cx))
        .on_activate(move |number, _, _, cx| activate.say(Did::Activated(number), cx))
        .w_full()
        .min_h_0();
    let rows = pen.look.metrics.px(ROW) * count as f32;
    let least = stack::least_of(rows, pen);
    let element = wide(div(), along, Some(least))
        .relative()
        .flex()
        .flex_col()
        .child(list)
        .children(bare.then(|| ring(pen.look)));
    Some(Drawn {
        element: element.into_any_element(),
        yields: true,
        least,
    })
}

/// `listItem`: its children side by side. Tab goes from the list only to what is in the row that
/// the keys are on.
///
/// A row that waits is empty, and as high as it was, or as what is in it is taken to be. The first one
/// that the view has no room for shows that there is more, and those after it are empty for good: the
/// list has a place for each, and scrolls to them.
pub(crate) fn row(
    own: &Arc<Piece>,
    rows: &Shown,
    state: &RowState,
    pen: &mut Pen<'_>,
) -> AnyElement {
    let look = pen.look;
    let (t, m) = (&look.theme, look.metrics);
    (pen.aside, pen.within) = (pen.locked || !state.cursor, id(own));
    let children = match pen.turn(own) {
        Turn::Drawn | Turn::Bare => stack::children(own, Axis::Horizontal, pen).elements,
        Turn::Over if !std::mem::replace(&mut pen.said_more, true) => {
            vec![not_shown(pen).element]
        }
        Turn::Waits | Turn::Letters => {
            let had = rows.height(state.index);
            let height = had.unwrap_or_else(|| Room::of(own, pen).height.max(m.px(ROW)));
            return div().h(height).into_any_element();
        }
        Turn::Over => return div().h(m.px(ROW)).into_any_element(),
    };
    // One that the view ends in is less than all of it.
    let saw = (!pen.over).then(|| rows.sees(state.index));
    let (least, around) = (m.px(ROW), (m.px(4.0) + m.border(1.0)) * 2.0);
    let keys = state.cursor && state.focused && pen.window.last_input_was_keyboard();
    let (chosen, hover) = (t.surface.blend(t.accent.opacity(0.18)), t.border);
    div()
        .w_full()
        .min_h(m.px(ROW))
        .px(m.px(8.0))
        .py(m.px(4.0))
        .flex()
        .items_center()
        .gap(m.px(8.0))
        .border(m.border(1.0))
        .border_color(if keys { t.accent } else { transparent_black() })
        .map(|row| {
            if state.selected {
                row.bg(chosen)
            } else {
                row.hover(move |row| row.bg(hover))
            }
        })
        .on_children_prepainted(move |inside, _, _| {
            let highest = inside.iter().map(|own| own.size.height).max();
            if let Some(saw) = &saw {
                saw(least.max(highest.unwrap_or_default() + around));
            }
        })
        .children(children)
        .into_any_element()
}
