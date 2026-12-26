//! A row of the Explorer's tree as a frame draws it ([`crate::explorer_tree`] prepares it):
//! the icon, the name, the Git badge, the rename pencil (shown on the focused row or under
//! the pointer) and the tooltips, with the open file's fill, the hover fill and the outline
//! after a key over the whole row; and a folder's line, "Empty folder", its refused listing
//! with "Try again" or its listing in progress with Stop, across the row and of its
//! own height. Only the rows the tree builds are drawn, at each frame.
//!
//! The row's controls tell the host what they want ([`Intent`]); a copy without the host's
//! callback takes no input, and a copy without ids repeats none of the live copy's.
use std::rc::Rc;

use geppio_core::explorer::shown::Inline;
use geppio_core::explorer::{NodeId, NodeKind, write};
use geppui::{Accessible, AutomationId, Metrics, Theme, button, css_weight, icon, titled};
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::i18n::{Msg, Text, TextArg, Tr};

/// A row's height (`.explorer-row`), CSS pixels; a folder's line has its own.
pub(crate) const ROW: f32 = 24.0;
/// The row's edge, which carries the outline after a key, CSS pixels.
pub(crate) const EDGE: f32 = 1.0;
/// The room before the triangle inside the edge: the triangle starts 6px in.
pub(crate) const PAD_LEFT: f32 = 3.0;
/// The room after the badge and the pencil inside the edge.
pub(crate) const PAD_RIGHT: f32 = 5.0;

/// What a row's control asks of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Intent {
    /// The pencil: rename the file.
    Rename(NodeId),
    /// "Try again": list the open folders again.
    Retry,
    /// Stop: stop the listing of the operation with this ticket, the one whose row was drawn.
    Stop(u64),
}

/// The host's answer to the rows' controls.
pub(crate) type Intents = Rc<dyn Fn(Intent, &mut Window, &mut App)>;

/// A shown row, prepared once per frame.
#[derive(Clone, Debug)]
pub(crate) enum Prepared {
    /// A file, a folder, or an entry that nothing can be done with.
    Node {
        id: NodeId,
        kind: NodeKind,
        /// The entry's own name (the pencil's label names it).
        name: SharedString,
        /// The name the row shows.
        label: SharedString,
        /// The Git badge and its description, in the window's language.
        badge: Option<(SharedString, SharedString)>,
        /// Why nothing can be done with the entry, in the window's language.
        refused: Option<SharedString>,
        /// The row's tooltip: the name it shows, and [`title`] if there is something to say of it.
        title: SharedString,
    },
    /// A folder's line under it, in the window's language.
    Line {
        folder: NodeId,
        line: Inline,
        text: SharedString,
    },
    /// A folder's listing in progress, in the window's language: its operation's ticket, its
    /// count, the button's label and the button's name, which names the folder.
    Progress {
        ticket: u64,
        folder: NodeId,
        text: SharedString,
        stop: SharedString,
        name: SharedString,
    },
}

impl Prepared {
    /// The name assistive technology reads and type-ahead matches.
    pub(crate) fn name(&self) -> SharedString {
        match self {
            Self::Node { label, .. } => label.clone(),
            Self::Line { text, .. } | Self::Progress { text, .. } => text.clone(),
        }
    }

    /// The description read after the name: why nothing can be done with the entry, or the Git
    /// badge's.
    pub(crate) fn description(&self) -> Option<SharedString> {
        match self {
            Self::Node { badge, refused, .. } => {
                let badge = badge.as_ref().map(|(_, description)| description);
                refused.as_ref().or(badge).cloned()
            }
            Self::Line { .. } | Self::Progress { .. } => None,
        }
    }
}

/// The tooltip of a row with something to say of its entry: the entry's `name`, then that.
pub(crate) fn title(tr: Tr, name: TextArg, said: Text) -> SharedString {
    tr.text(&Text::new(Msg::ExplorerRowTitle).arg(name).arg(said))
}

/// What one drawn copy shows besides the rows.
#[derive(Clone)]
pub(crate) struct Look {
    /// The Explorer is busy or locked: rows dimmed, the pencil and "Try again" off.
    pub disabled: bool,
    /// The file whose open was confirmed: its row keeps the fill.
    pub active: Option<NodeId>,
    /// The host's answer to the rows' controls; none for a copy that takes no input.
    pub intents: Option<Intents>,
    /// The controls carry their ids; not in the static copy, which would repeat them.
    pub ids: bool,
}

/// The metrics, theme and language a frame draws rows with.
#[derive(Clone, Copy)]
pub(crate) struct Ink {
    pub m: Metrics,
    pub t: Theme,
    pub tr: Tr,
}

impl Ink {
    pub(crate) fn of(window: &Window, cx: &App) -> Self {
        Self {
            m: geppui::metrics(window, cx),
            t: geppui::theme(cx),
            tr: crate::i18n::tr(cx),
        }
    }
}

impl Look {
    fn live(&self) -> bool {
        self.intents.is_some()
    }

    /// Calls the host with `intent`, from a row's control.
    fn ask(&self, intent: Intent) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let intents = self.intents.clone();
        move |_, window, cx| {
            cx.stop_propagation();
            if let Some(intents) = &intents {
                intents(intent, window, cx);
            }
        }
    }

    /// The content of a row after its indentation and triangle: a node's icon, name, badge
    /// and pencil; a folder's line across the whole row. `current`: the tree holds the focus
    /// and its cursor is on this row.
    pub(crate) fn content(&self, row: &Prepared, current: bool, i: Ink) -> AnyElement {
        match row {
            Prepared::Node {
                id,
                kind,
                name,
                label,
                badge,
                ..
            } => self.node(*id, *kind, name, label, badge.as_ref(), current, i),
            Prepared::Line { folder, line, text } => self.line(*folder, *line, text, i),
            Prepared::Progress {
                ticket,
                folder,
                text,
                stop,
                name,
            } => self.progress((*ticket, *folder), text, (stop, name), i),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn node(
        &self,
        id: NodeId,
        kind: NodeKind,
        name: &str,
        label: &SharedString,
        badge: Option<&(SharedString, SharedString)>,
        current: bool,
        i: Ink,
    ) -> AnyElement {
        let Ink { m, t, .. } = i;
        let content = div()
            .size_full()
            .flex()
            .items_center()
            .gap(m.px(4.0))
            .min_w_0()
            .pl(m.px(2.0))
            .child(
                icon(
                    if kind == NodeKind::Directory {
                        "folder"
                    } else {
                        "document"
                    },
                    m,
                )
                .size(15.0)
                .color(t.text),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label.clone()),
            )
            .child(self.trailing(id, kind, name, badge, current, i));
        // Tests find a row's content, to place its indentation and triangle.
        #[cfg(test)]
        let content = content.automation_id(format!("explorer-content-{}", id.0));
        content.into_any_element()
    }

    /// The trailing `.explorer-git-badge` and `.explorer-row-rename` (a file row's pencil,
    /// shown on hover or on the focused row; hidden, it takes no room).
    fn trailing(
        &self,
        id: NodeId,
        kind: NodeKind,
        name: &str,
        badge: Option<&(SharedString, SharedString)>,
        current: bool,
        i: Ink,
    ) -> impl IntoElement {
        let Ink { m, t, tr } = i;
        let badge = badge.map(|(text, description)| {
            let badge_id = SharedString::from(format!("explorer-badge-{}", id.0));
            let shown = div().id(badge_id.clone());
            let shown = if self.ids {
                shown
                    .automation_id(badge_id.clone())
                    .accessible_name(description.clone())
            } else {
                shown
            };
            titled(
                shown
                    .flex_none()
                    .flex()
                    .justify_center()
                    .min_w(m.px(14.0))
                    .px(m.px(3.0))
                    .rounded(m.px(3.0))
                    .border(m.border(1.0))
                    .border_color(t.border)
                    .text_size(m.px(11.0))
                    .line_height(m.px(15.0))
                    .font_weight(css_weight(600.0))
                    .text_color(t.accent)
                    .child(text.clone()),
                badge_id,
                Some(description.clone()),
            )
        });
        let gap = if badge.is_some() { 4.0 } else { 0.0 };
        let live = self.live();
        div()
            .ml_auto()
            .flex_none()
            .flex()
            .items_center()
            .children(badge)
            .when(kind == NodeKind::File, |el| {
                let reason = write::rename_reason(self.disabled || !live, Some(kind));
                let pencil = SharedString::from(format!("explorer-rename-{}", id.0));
                let label = tr.f(Msg::ExplorerRenameNamed, &[name]);
                let tip = reason.map_or_else(|| label.clone(), |r| tr.t(r));
                let control = div().id(pencil.clone());
                let control = if self.ids {
                    control
                        .automation_id(pencil.clone())
                        .accessible(gpui::Role::Button, label)
                } else {
                    control
                };
                // The wrapper has an id: the framework applies a hover style that changes the
                // layout (the pencil's width) only to an element with one.
                el.child(
                    div()
                        .id(SharedString::from(format!("explorer-pencil-{}", id.0)))
                        .flex_none()
                        .overflow_hidden()
                        .when(current, |el| el.ml(m.px(gap)))
                        .when(!current, |el| el.w(m.px(0.0)).opacity(0.0))
                        .group_hover(group(id), move |s| s.w_auto().ml(m.px(gap)).opacity(1.0))
                        .child(titled(
                            control
                                .flex()
                                .items_center()
                                .px(m.px(3.0))
                                .py(m.px(1.0))
                                .rounded(m.px(4.0))
                                .when(reason.is_some(), |el| el.opacity(0.5))
                                .when(reason.is_none() && live, |el| {
                                    el.cursor_pointer()
                                        .hover(move |s| s.bg(t.control_hover))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(self.ask(Intent::Rename(id)))
                                })
                                .child(icon("pencil-square", m).size(14.0).color(t.text)),
                            pencil,
                            Some(tip),
                        )),
                )
            })
    }

    /// A folder's line, at the tree's left edge: "Empty folder", or its refused
    /// listing (`.explorer-inline-error`) with "Try again", wrapped. The row is named by the
    /// line's text. The window says a refusal once, as the operation that asked ends, and not
    /// each time its row comes into view.
    fn line(&self, folder: NodeId, line: Inline, text: &SharedString, i: Ink) -> AnyElement {
        let Ink { m, t, tr } = i;
        if line == Inline::Empty {
            return div()
                .w_full()
                .px(m.px(10.0))
                .py(m.px(6.0))
                .text_color(t.text_muted)
                .child(text.clone())
                .into_any_element();
        }
        let label = tr.t(Msg::ExplorerRetry);
        // The static copy draws the button's label alone: no control, no id to repeat.
        let retry = if self.ids {
            button(SharedString::from(format!("explorer-retry-{}", folder.0)))
                .plain()
                .label(label)
                .text(12.0, 400.0)
                .foreground(t.text_muted)
                .disabled(self.disabled || !self.live())
                .on_click(self.ask(Intent::Retry))
                .into_any_element()
        } else {
            div().text_size(m.px(12.0)).child(label).into_any_element()
        };
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(m.px(4.0))
            .px(m.px(10.0))
            .py(m.px(6.0))
            .text_color(t.text_muted)
            .child(div().child(text.clone()))
            .child(retry)
            .into_any_element()
    }

    /// A folder's listing in progress, at the tree's left edge: "Listing… N items" and Stop,
    /// wrapped. Stop acts while the Explorer is busy, which it is while it lists, and only on
    /// the listing of the operation `ticket`, whose row this is.
    fn progress(
        &self,
        (ticket, folder): (u64, NodeId),
        text: &SharedString,
        (stop, name): (&SharedString, &SharedString),
        i: Ink,
    ) -> AnyElement {
        let Ink { m, t, .. } = i;
        // The static copy draws the button's label alone: no control, no id to repeat.
        let button = if self.ids {
            button(SharedString::from(format!("explorer-stop-{}", folder.0)))
                .plain()
                .label(stop.clone())
                .accessible_name(name.clone())
                .text(12.0, 400.0)
                .foreground(t.text_muted)
                .disabled(!self.live())
                .on_click(self.ask(Intent::Stop(ticket)))
                .into_any_element()
        } else {
            div()
                .text_size(m.px(12.0))
                .child(stop.clone())
                .into_any_element()
        };
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(m.px(4.0))
            .px(m.px(10.0))
            .py(m.px(6.0))
            .text_color(t.text_muted)
            .child(div().child(text.clone()))
            .child(button)
            .into_any_element()
    }

    /// A node's row as a whole (`.explorer-row`), around the tree's `element` (its
    /// indentation, triangle and content): the open file's fill, the hover fill, the outline
    /// after a key, the tooltip and the room before the triangle, over the whole row as
    /// always. A folder's line is its content alone.
    pub(crate) fn whole(
        &self,
        row: &Prepared,
        element: AnyElement,
        outline: bool,
        i: Ink,
    ) -> AnyElement {
        let Prepared::Node {
            id, refused, title, ..
        } = row
        else {
            return element;
        };
        let Ink { m, t, .. } = i;
        let item = SharedString::from(format!("explorer-item-{}", id.0));
        let edge = if outline {
            t.accent
        } else {
            gpui::transparent_black()
        };
        let whole = div()
            .id(item.clone())
            .group(group(*id))
            .w_full()
            .min_w_0()
            .h(m.px(ROW))
            .border(m.border(EDGE))
            .border_color(edge)
            .pl(m.px(PAD_LEFT))
            .pr(m.px(PAD_RIGHT))
            .cursor_pointer()
            .when(self.active == Some(*id), |el| {
                el.bg(t.surface.blend(t.accent.opacity(0.18)))
            })
            .hover(move |s| s.bg(t.border))
            .when(refused.is_some() || self.disabled, |el| el.opacity(0.6))
            .child(element);
        // The hover only shows the tooltip: no eased progress, so a row that comes under a
        // resting pointer as the tree scrolls asks for no frame of its own.
        titled(whole, item, Some(title.clone()))
            .still()
            .into_any_element()
    }
}

/// The hover group of node `id`'s row: its pencil shows while the pointer is over the row.
fn group(id: NodeId) -> SharedString {
    SharedString::from(format!("explorer-row-{}", id.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;

    /// What is read after the name. The tooltip is both.
    #[test]
    fn a_row_s_description_is_why_it_is_refused_or_its_badge() {
        let row = |badge: Option<&'static str>, refused: Option<&'static str>| Prepared::Node {
            id: NodeId(1),
            kind: NodeKind::File,
            name: "a.txt".into(),
            label: "a.txt".into(),
            badge: badge.map(|said| ("M".into(), said.into())),
            refused: refused.map(Into::into),
            title: "a.txt".into(),
        };
        for (badge, refused, said) in [
            (None, None, None),
            (Some("changed"), None, Some("changed")),
            (None, Some("no access"), Some("no access")),
            (Some("changed"), Some("no access"), Some("no access")),
        ] {
            let row = row(badge, refused);
            assert_eq!(row.description(), said.map(Into::into));
        }
        let title = title(
            Tr(Locale::En),
            "a.txt".into(),
            Msg::GitStatusModified.into(),
        );
        assert_eq!(title, "a.txt — Modified");
    }
}
