//! Whose a widget is, in every place that names one. A plugin gives its widget any title, also that
//! of one of GeppIO's, so the plugin's name goes with it. The name comes from what registered the
//! surface, never from a text that a plugin could choose to look like GeppIO.
//!
//! - **A sentence, a label and a tooltip** have both in one text, which is what a widget is called
//!   for whoever asks ([`Surface::called`], and the title of its type in the layout's model).
//! - **Three places have the two side by side,** and only they read the title alone: the heading of
//!   its frame, its tile in the catalog and its line in the form of a bar.
use geppio_app_core::surfaces::{Surface, SurfaceId};
use geppio_core::workbench::WidgetType;
use geppui::{Accessible, AutomationId, Metrics, Theme, css_weight, own_order, titled};
use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, ParentElement, Role, SharedString, Stateful,
    Styled, div,
};

use crate::catalog::Tile;
use crate::i18n::{self, Msg, Text, TextArg};
use crate::identity::kebab;
use crate::workbench::Workbench;

/// How much more of its room the title of a widget gives up than the name beside it: all of it
/// first, but for its beginning.
const TITLE_FIRST: f32 = 10_000.0;

/// The beginning of a title that stays while there is a name beside it, by which a person knows one
/// widget of a plugin from another: so many letters, and the least room that one of them takes. A
/// shorter title has no more than it needs, so that nothing stands between it and the name.
const BEGINNING: (usize, f32) = (16, 5.0);

/// The name of whose a widget is: `plugin`, or GeppIO.
pub(crate) fn name(plugin: Option<&SharedString>) -> SharedString {
    plugin.map_or_else(|| "GeppIO".into(), own_order)
}

/// The sentence `msg` about the widget that is `called` so.
pub(crate) fn about(msg: Msg, called: &TextArg) -> SharedString {
    i18n::text(&Text::new(msg).arg(called.clone()))
}

/// What the heading of a frame says.
pub(crate) struct Heading {
    /// What the widget is called in a sentence and in a label.
    pub(crate) called: TextArg,
    /// Its title alone, which only the heading has, with the name of the plugin beside it.
    title: SharedString,
    plugin: Option<SharedString>,
    /// The frame, in the ids of the heading's elements.
    place: String,
}

impl Heading {
    /// The title, and beside it the name of its plugin; the title gives up its room first, down to
    /// its beginning, and the tooltip has all of both. The heading of a closed panel is a `bar`, and
    /// a panel is never a plugin's.
    pub(crate) fn row(self, bar: bool, m: Metrics, t: Theme) -> AnyElement {
        let (most, least) = BEGINNING;
        let beginning = self.title.chars().take(most).count() as f32 * least;
        let title = div().min_w_0().child(self.title);
        let Some(plugin) = self.plugin else {
            // `.widget-heading > strong` wraps a long title ("Explorador de / arquivos") and the
            // heading grows; a closed panel's 31px bar keeps one line.
            let title = if bar { one_line(title) } else { title };
            return title.into_any_element();
        };
        let name = own_order(plugin);
        let owner = div()
            .automation_id(format!("widget-plugin-{}", self.place))
            .accessible(Role::Label, name.clone())
            .min_w_0()
            .text_size(m.px(11.0))
            .font_weight(css_weight(400.0))
            .text_color(t.text_muted)
            .child(name);
        let row = div()
            .id(format!("widget-heading-{}", self.place))
            .flex()
            .items_center()
            .min_w_0()
            .gap(m.px(8.0))
            .child(one_line(title.min_w(m.px(beginning))).flex_shrink(TITLE_FIRST))
            .child(one_line(owner));
        whole(row, format!("widget-heading-{}", self.place), &self.called)
    }
}

/// `el`, whose id is `key`, with a tooltip that has all of what the widget is `called`: its room may
/// have cut that.
fn whole(el: Stateful<Div>, key: String, called: &TextArg) -> AnyElement {
    titled(el, key, Some(i18n::current().arg(called))).into_any_element()
}

/// `el` on one line, that ends in dots where the room does.
fn one_line<E: Styled>(el: E) -> E {
    el.overflow_hidden().whitespace_nowrap().text_ellipsis()
}

/// The label of a tile in the catalog, in a room of two lines: the title in both, or in the first
/// with the name of its plugin in the second. All of these two is in the label's own tooltip.
pub(crate) fn tile_label(tile: &Tile, m: Metrics, t: Theme) -> AnyElement {
    let line = |size: f32, weight: f32| {
        let el = div().w_full().text_center().text_size(m.px(size));
        el.line_height(m.px(12.0)).font_weight(css_weight(weight))
    };
    let title = line(10.5, 500.0).text_color(t.text);
    let title = title.child(tile.bare.clone());
    match &tile.plugin {
        // `-webkit-line-clamp: 2`.
        None => div().child(title.line_clamp(2)).into_any_element(),
        Some(_) => {
            let plugin = line(9.5, 400.0).text_color(t.text_muted);
            let plugin = plugin.child(name(tile.plugin.as_ref()));
            let key = format!("catalog-name-{}", kebab(&tile.id));
            let label = div().id(key.clone());
            let label = label.child(one_line(title)).child(one_line(plugin));
            whole(label, key, &tile.title)
        }
    }
}

/// The label of the widget type `type_id` in the form of a bar: its title alone, over whose it is
/// ([`Workbench::beside`] has the two).
pub(crate) fn form_label(
    type_id: &str,
    (title, plugin): (SharedString, Option<SharedString>),
    m: Metrics,
    t: Theme,
) -> Div {
    let line = |size: f32, line: f32| div().text_size(m.px(size)).line_height(m.px(line));
    let title = line(11.0, 15.0).font_weight(css_weight(550.0)).child(title);
    let owner = name(plugin.as_ref());
    let whose = line(10.0, 14.0).text_color(t.text_muted);
    let label = div().flex().flex_col().min_w_0().child(title);
    if plugin.is_none() {
        return label.child(whose.child(owner));
    }
    let id = format!("bar-widget-plugin-{}", kebab(type_id));
    let whose = whose
        .automation_id(id)
        .accessible(Role::Label, owner.clone());
    label.child(whose.child(owner))
}

impl Workbench {
    /// The heading of the surface `id` in the frame `place` of a window.
    pub(crate) fn heading(&self, id: &SurfaceId, place: &str) -> Heading {
        let surface = self.surfaces.get(id);
        let none = || i18n::t(Msg::WidgetsUnavailable);
        Heading {
            called: self.surface_called(id),
            title: surface.map_or_else(none, Surface::bare_title),
            plugin: surface.and_then(Surface::plugin).cloned(),
            place: kebab(place),
        }
    }

    /// The title of the widget type `ty` alone and the name of its plugin, for a place that has them
    /// side by side; no name when it is GeppIO's.
    pub(crate) fn beside(&self, ty: &WidgetType) -> (SharedString, Option<SharedString>) {
        let surface = self.surfaces.of_type(&ty.id);
        let plugins = surface.and_then(|own| Some((own.bare_title(), own.plugin()?.clone())));
        match plugins {
            Some((title, plugin)) => (title, Some(plugin)),
            None => (i18n::current().arg(&ty.title), None),
        }
    }
}

#[cfg(test)]
mod tests;
