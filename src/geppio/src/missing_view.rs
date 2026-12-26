//! A widget of the layout that nobody shows: its plugin is not here, or it is of a later GeppIO.
//! It keeps its place, where it can be moved, resized and removed as any other, and says why there
//! is nothing in it. No text says what the layout calls it: only the id of its element has that, as
//! the id of any frame has its view's.
use geppio_app_core::surfaces::{Showing, SurfaceId};
use geppio_core::workbench::registry::missing_notice;
use geppui::{Accessible, AutomationId, css_weight};
use gpui::{AnyElement, IntoElement, ParentElement, Role, Styled, div};

use crate::i18n::{self, Msg};
use crate::identity::kebab;

/// How the surface of a widget begins whose plugin is not here.
const PLUGIN: &str = "missing-plugin-";
/// How the surface of any other widget begins that nobody shows.
const WIDGET: &str = "missing-widget-";

/// The surface of the widget `view`, whose type `type_id` nobody shows. It has no entry, and each
/// view has one of its own, so that no two elements on screen are one.
pub(crate) fn surface(type_id: &str, view: &str) -> SurfaceId {
    let kind = match missing_notice(type_id) {
        Msg::WidgetsPluginNotInstalled => PLUGIN,
        _ => WIDGET,
    };
    SurfaceId::new(format!("{kind}{}", kebab(view)))
}

/// What the place of the surface `id` shows, when no entry of that id can be there.
pub(crate) fn notice(id: &SurfaceId, s: &Showing) -> AnyElement {
    let said = i18n::t(match id.as_str() {
        id if id.starts_with(PLUGIN) => Msg::WidgetsPluginNotInstalled,
        id if id.starts_with(WIDGET) => Msg::WidgetsUnknownWidget,
        _ => Msg::WidgetsUnavailable,
    });
    div()
        .automation_id(id.as_str().to_owned())
        .accessible(Role::Paragraph, said.clone())
        .px(s.m.px(11.0))
        .py(s.m.px(8.0))
        .text_size(s.m.px(13.0))
        .line_height(s.m.px(17.0))
        .font_weight(css_weight(400.0))
        .text_color(s.t.text_muted)
        .child(said)
        .into_any_element()
}
