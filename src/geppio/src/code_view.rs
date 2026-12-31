//! GeppIO Code's presentation:
//! - the activity rail "Atividades do Editor" on the Workbench rail frame, with a button for each
//!   surface that is an activity ([`crate::surfaces`]);
//! - the Sidebar, with the panel of the selected activity;
//! - the editor card in Main and the terminal card in the Bottom tray, each with the surface that
//!   takes the whole region.
//!
//! Each panel sits exactly on the Workbench region port it replaces. Two controls of the rail are
//! no activity: Quick Open opens [`crate::quick_open_view`], and "Abrir relatórios do projeto" the
//! reports window ([`crate::tools_view`]).
use geppio_app_core::surfaces::{Activity, Presentation, Showing, Surface};
use geppui::{Accessible, Metrics, Rect, Theme, icon_button};
use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, Styled, Window, div,
};

use crate::bars::{BAR_PITCH, HOME_TOP};
use crate::i18n::Msg;
use crate::workbench::Workbench;

/// `.editor-region-panel` / `.direct-file-editor`: a 12px card on the surface colour.
fn card(m: Metrics, t: Theme) -> Div {
    div()
        .rounded(m.px(12.0))
        .border(m.border(1.0))
        .border_color(t.border)
        .bg(t.surface)
        .overflow_hidden()
}

/// What a [`card`] of this size, border included, shows as `at` says.
fn in_card(at: Presentation, (width, height): (f32, f32), m: Metrics, t: Theme) -> Showing {
    let (width, height) = (width - 2.0, height - 2.0);
    Showing {
        at,
        width,
        height,
        m,
        t,
    }
}

/// GeppIO Code's panel state for this session (the search session is
/// [`crate::search_view::SearchUi`]).
pub struct CodeUi {
    pub rail_scroll: ScrollHandle,
}

impl CodeUi {
    pub fn new(_: &mut Context<Workbench>) -> Self {
        Self {
            rail_scroll: ScrollHandle::new(),
        }
    }
}

impl Workbench {
    /// The activity rail ("Atividades do Editor"): the first activity in the header cell; Quick
    /// Open, the other activities and the reports in the tools column; the account controls in the
    /// footer. Activities are toggles without a selected look (only the current one is marked).
    pub(crate) fn code_rail(
        &mut self,
        m: Metrics,
        t: Theme,
        rail: geppio_core::Rect,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let tr = crate::i18n::tr(cx);
        let presence = self.code_sidebar_presence();
        let state = &self.apps.code;
        let button = |own: &Activity, size: f32, glyph: f32| {
            let key = own.key.clone();
            icon_button(format!("code-activity-{key}"), own.icon.clone())
                .label(own.label())
                .size(size, glyph)
                .color(t.text_muted)
                .pressed(state.pressed(&key, presence))
                .on_click(cx.listener(move |this, _, _, cx| this.select_code_activity(&key, cx)))
        };
        // The first activity has the header to itself.
        let mut activities = self.surfaces.iter().filter_map(Surface::activity);
        let header = activities.next().map(|own| {
            div()
                .id("code-rail-primary")
                .absolute()
                .left(m.px(7.0))
                .top(m.px(HOME_TOP))
                .child(button(own, 34.0, 23.0))
                .into_any_element()
        });
        // Quick Open (`QuickOpenControl`), then the reports window.
        let quick_open = icon_button("code-quick-open", "document-magnifying-glass")
            .label(tr.t(geppio_core::search::quick_open::LABEL))
            .color(t.text_muted)
            .disabled(!self.quick_open_available())
            .on_click(cx.listener(|this, _, _, cx| {
                let opener = this.controls.handle("code-quick-open", cx);
                this.quick_open_show(Some(opener), cx);
            }));
        let mut tools = vec![quick_open];
        tools.extend(activities.map(|own| button(own, 32.0, 20.0)));
        tools.push(self.tools_rail_button(t, cx));
        let column_h = 18.0 + tools.len() as f32 * BAR_PITCH - (BAR_PITCH - 32.0);
        let buttons = tools
            .into_iter()
            .enumerate()
            .map(|(i, b)| {
                div()
                    .absolute()
                    .left(m.px(8.0))
                    .top(m.px(9.0 + i as f32 * BAR_PITCH))
                    .child(b)
                    .into_any_element()
            })
            .collect();
        // The account controls both rails share.
        let footer = self.rail_account(m, t, tr, window, cx).into();
        let scroll = self.apps.ui.rail_scroll.clone();
        self.rail_frame(
            m,
            t,
            rail,
            header,
            (buttons, column_h, &scroll),
            Vec::new(),
            footer,
            cx,
        )
    }

    /// What heads the Sidebar: the name of the selected activity (`rail.heading`).
    pub(crate) fn code_heading(&self) -> SharedString {
        let shown = self.surfaces.of_activity(&self.apps.code.activity);
        let shown = shown.and_then(Surface::activity);
        shown.map(Activity::label).unwrap_or_default()
    }

    /// The selected activity's panel on the Sidebar port; none while the port has no area
    /// (`hidden`) or no surface shows the activity.
    pub(crate) fn code_sidebar_panel(
        &mut self,
        width: f32,
        height: f32,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let shown = self.surfaces.of_activity(&self.apps.code.activity)?;
        let shown = shown.id.clone();
        let showing = in_card(Presentation::Activity, (width, height), m, t);
        let content = self.surface_content(&shown, showing, window, cx);
        Some(
            card(m, t)
                .w(m.px(width))
                .h(m.px(height))
                .child(content)
                .into_any_element(),
        )
    }

    /// The file editor on the Main port: the window's documents in a
    /// card ([`crate::document_view`]). Below a 700px-wide card the toolbar keeps only 18px
    /// icons.
    pub(crate) fn code_editor(
        &mut self,
        rect: Rect,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let showing = in_card(Presentation::Main, (rect.w, rect.h), m, t);
        let content = self.code_region(showing, window, cx);
        let name = crate::i18n::tr(cx).t(Msg::CodeEditorRegion);
        geppio_app_core::place::abs(m, rect)
            .child(
                card(m, t)
                    .id("code-editor")
                    .accessible(gpui::Role::Region, name)
                    .size_full()
                    .children(content),
            )
            .into_any_element()
    }

    /// `TerminalView` in the Bottom tray (`.direct-terminal`): the window's live terminal in a
    /// card ([`crate::terminal_view`]).
    pub(crate) fn code_terminal(
        &mut self,
        tray: geppio_core::Rect,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The tray's border and its padding are around the card.
        let size = (tray.w as f32 - 24.0, tray.h as f32 - 20.0);
        let showing = in_card(Presentation::Bottom, size, m, t);
        let panel = self.code_region(showing, window, cx);
        card(m, t)
            .id("code-terminal")
            .size_full()
            .children(panel)
            .into_any_element()
    }

    /// What fills a region of GeppIO Code: the surface that offers it, when there is one.
    fn code_region(
        &mut self,
        showing: Showing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.surfaces.first(showing.at)?.id.clone();
        Some(self.surface_content(&id, showing, window, cx))
    }
}
