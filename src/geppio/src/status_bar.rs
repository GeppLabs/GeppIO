//! The status bar (both experiences): the project's Git (while a folder is open), the document's
//! and the terminal's summaries, what the plugins add, then where the cursor is and the version.
use geppio_app_core::place::{abs, normal_line};
use geppio_app_core::status::{OwnItem, Side, StatusFrame, StatusItem, StatusItems};
use geppio_core::geometry::Rect;
use geppui::{Accessible, AutomationId, fitting_row, icon};
use gpui::{
    AnyElement, Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString,
    Stateful, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
};

use crate::i18n::{self, Msg};
use crate::workbench::{VERSION, Workbench};

/// How wide the text of a plugin's item is, whatever it says: a new text moves nothing, and none
/// takes more than its own place. The rest of a longer one is cut.
const TEXT_WIDTH: f32 = 120.0;

/// GeppIO's items, in their order.
static OWN: [OwnItem<Workbench>; 5] = [
    OwnItem {
        side: Side::Start,
        draw: |wb, frame, items, _| items.extend(wb.git_status_item(frame.m, frame.t)),
    },
    OwnItem {
        side: Side::Start,
        draw: |wb, _, items, _| items.push(wb.document_item()),
    },
    OwnItem {
        side: Side::Start,
        draw: |wb, frame, items, cx| items.push(wb.terminal_item(frame, cx)),
    },
    OwnItem {
        side: Side::End,
        draw: |wb, frame, items, cx| {
            let details = wb.document_status_items(frame.m, frame.t, frame.locked, cx);
            items.extend(details.into_iter().flatten());
        },
    },
    OwnItem {
        side: Side::End,
        draw: |_, frame, items, _| {
            if !frame.narrow {
                items.push(div().child(VERSION).into_any_element());
            }
        },
    },
];

/// The items of a new window.
pub(crate) fn built_in() -> StatusItems<Workbench> {
    StatusItems::new(&OWN)
}

impl Workbench {
    /// The bar, at `at` of the window.
    pub(crate) fn status_bar(
        &self,
        frame: &StatusFrame,
        at: Rect,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (m, t) = (frame.m, frame.t);
        let gap = if frame.narrow { 5.0 } else { 10.0 };
        let mut group = |side| {
            let mut items = Vec::new();
            for item in self.status.own(side) {
                (item.draw)(self, frame, &mut items, cx);
            }
            div().flex().items_center().gap(m.px(gap)).children(items)
        };
        let (start, end) = (group(Side::Start), group(Side::End));
        // Half of the space between two items at each side of a plugin's, so that the row has no
        // width of its own to take from GeppIO's.
        let plugins = self.status.plugins().iter().enumerate();
        let plugins = plugins.map(|(at, item)| {
            let place = div().flex().items_center().px(m.px(gap / 2.0));
            // The line before the plugins' items is in the place of the first, and goes with it.
            let line = (at == 0).then(|| {
                let line = div().flex_none().w(m.border(1.0)).h(m.px(12.0));
                let line = line.mt(m.px(-4.0)).mr(m.px(gap));
                line.bg(t.status_foreground.opacity(0.4))
            });
            place
                .children(line)
                .child(self.plugin_item(item, frame, cx))
        });
        let plugins: Vec<Div> = plugins.collect();
        abs(m, at)
            .id("status-bar")
            .accessible(gpui::Role::ContentInfo, i18n::t(Msg::WorkbenchStatusBar))
            .bg(t.status_surface)
            .border_t(m.border(1.0))
            .border_color(t.border)
            .flex()
            .justify_between()
            .px(m.px(11.0))
            .text_size(m.px(11.0))
            .line_height(m.px(normal_line(11.0)))
            .text_color(t.status_foreground)
            .whitespace_nowrap()
            // The 15px line is centred at a fractional offset and rounded up.
            .items_start()
            .pt(m.ceil(4.5))
            .child(start)
            .when(!plugins.is_empty(), |el| {
                el.child(fitting_row().children(plugins))
            })
            .child(end.min_w_0().overflow_hidden())
    }

    /// What the open document is doing.
    fn document_item(&self) -> AnyElement {
        let (state, title) = self.document_status();
        let label = div().id("status-document").child(i18n::t(state.label()));
        geppui::titled(label, "status-document", Some(title)).into_any_element()
    }

    /// The terminal's summary, which opens GeppIO Code's terminal. A failure has the danger colour.
    fn terminal_item(&self, frame: &StatusFrame, cx: &mut Context<Self>) -> AnyElement {
        let (label, title, failed) = self.terminal_status(cx);
        let button = self
            .item_button("status-terminal".into(), label.clone(), frame, cx)
            .when(failed, |el| el.text_color(Self::terminal_danger()))
            .when(!frame.locked, |el| {
                el.on_click(cx.listener(|this, _, window, cx| this.reveal_terminal(window, cx)))
            })
            .child(label);
        geppui::titled(button, "status-terminal", Some(title)).into_any_element()
    }

    /// The item of a plugin: its icon and its text. That it is a plugin's and the plugin's name come
    /// first in the tooltip and for a screen reader.
    fn plugin_item(
        &self,
        item: &StatusItem<Self>,
        frame: &StatusFrame,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = item.id().clone();
        let m = frame.m;
        let name = i18n::f(Msg::WorkbenchPluginItem, &[item.plugin(), item.title()]);
        let text = item.text().cloned().map(geppui::own_order);
        let act = item.act();
        let button = self
            .item_button(id.clone(), name.clone(), frame, cx)
            .when_some(text.clone(), |el, text| el.accessible_description(text))
            .when(!frame.locked, |el| {
                el.on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
            })
            .gap(m.px(5.0))
            .child(
                icon(item.icon(), m)
                    .size(12.0)
                    .color(frame.t.status_foreground),
            )
            .when_some(text, |el, text| {
                let place = div().flex_none().w(m.px(TEXT_WIDTH));
                el.child(place.overflow_hidden().text_ellipsis().child(text))
            });
        geppui::titled(button, id, Some(name)).into_any_element()
    }

    /// `.status-terminal`: a borderless 23px button; its focus outline is 1px inside.
    fn item_button(
        &self,
        id: SharedString,
        name: SharedString,
        frame: &StatusFrame,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (m, fg) = (frame.m, frame.t.status_foreground);
        let focus = self.controls.handle(id.clone(), cx);
        div()
            .automation_id(id)
            .accessible(gpui::Role::Button, name)
            .when(!frame.locked, |el| el.track_focus(&focus))
            .flex()
            .items_center()
            .h(m.px(23.0))
            .mt(m.px(-4.0))
            .px(m.px(2.0))
            .border(m.border(1.0))
            .border_color(Hsla::transparent_black())
            .focus_visible(move |st| st.border_color(fg))
            .cursor_pointer()
    }
}
