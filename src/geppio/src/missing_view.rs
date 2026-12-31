//! The place of a widget in which nothing shows. A widget of the layout that nobody shows is one
//! ([`Workbench::missing_surface`]): its plugin is not here, is turned off or cannot have it, or it
//! is of a later GeppIO. It keeps its place, where it can be moved, resized and removed as any
//! other. Such a place says why it is empty ([`Workbench::empty_place`]), and so does that of a
//! plugin's widget whose plugin draws nothing now. No text says what the layout calls a widget: only
//! the id of its element has that, as the id of any frame has its view's.
use geppio_app_core::surfaces::{Showing, SurfaceId};
use geppio_core::workbench::registry::missing_notice;
use geppio_plugin_host::InstallationId;
use geppui::{Accessible, AutomationId, button, css_weight, scroll_area};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Role, SharedString, Styled, div};

use crate::i18n::{self, Msg};
use crate::identity::kebab;
use crate::workbench::Workbench;

/// How the surface of a widget begins whose plugin does not show it.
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

impl Workbench {
    /// What the place of the surface `id` shows, when no entry of that id can be there.
    pub(crate) fn missing_surface(
        &mut self,
        id: &SurfaceId,
        s: &Showing,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = id.as_str();
        let (says, starts) = if name.starts_with(PLUGIN) {
            let mut views = self.session.draft().organization.views.iter();
            let own = views.find(|view| surface(&view.type_id, &view.id) == *id);
            let why = own.map(|view| self.plugins.why_missing(&view.type_id, cx));
            why.map_or((Some(Msg::WidgetsUnavailable), None), |why| {
                (why.says(), why.starts())
            })
        } else if name.starts_with(WIDGET) {
            (Some(Msg::WidgetsUnknownWidget), None)
        } else {
            (Some(Msg::WidgetsUnavailable), None)
        };
        self.empty_place(&SharedString::from(name.to_owned()), says, starts, s, cx)
    }

    /// A place that says `says`, as the element `id`; `None` while something is on its way there,
    /// which is only said to who does not see that it is empty. Beside it is what starts the plugin
    /// `starts` again. What does not fit is scrolled to.
    pub(crate) fn empty_place(
        &mut self,
        id: &SharedString,
        says: Option<Msg>,
        starts: Option<InstallationId>,
        s: &Showing,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tr = i18n::tr(cx);
        let Some(says) = says.map(|says| tr.t(says)) else {
            return div()
                .automation_id(id.clone())
                .size_full()
                .accessible(Role::Paragraph, tr.t(Msg::PluginsLoading))
                .into_any_element();
        };
        let starts = starts.map(|of| {
            button(format!("{id}-start"))
                .label(tr.t(Msg::PluginsStartAgain))
                .height(28.0, 7.0)
                .disabled(s.at.locked())
                .on_click(cx.listener(move |wb, _, _, cx| {
                    if let Some(areas) = &wb.plugins.areas {
                        areas.update(cx, |areas, _| areas.starts_again(of));
                    }
                }))
        });
        let said = div()
            .automation_id(id.clone())
            .accessible(Role::Paragraph, says.clone())
            .max_w_full()
            .text_size(s.m.px(13.0))
            .line_height(s.m.px(17.0))
            .font_weight(css_weight(400.0))
            .text_color(s.t.text_muted)
            .child(says);
        scroll_area(format!("{id}-scroll"), &self.scroll_handle(id))
            .thin()
            .locked(s.at.locked())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(s.m.px(8.0))
                    .px(s.m.px(11.0))
                    .py(s.m.px(8.0))
                    .child(said)
                    .children(starts),
            )
            .into_any_element()
    }
}
