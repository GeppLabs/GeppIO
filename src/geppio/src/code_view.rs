//! GeppIO Code's presentation:
//! - the activity rail "Atividades do Editor" on the Workbench rail frame;
//! - the Sidebar panels: the shared Explorer ([`crate::explorer_view`]), project search
//!   and Git;
//! - the editor card in Main (the live documents of
//!   [`crate::document_view`]) and the terminal card in the Bottom tray
//!   (the live session of [`crate::terminal_view`]).
//!
//! Each panel sits exactly on the Workbench region port it replaces. The Search activity is
//! the live "Busca no projeto" panel ([`crate::search_view`]), the Git activity the live
//! "Alterações Git" panel ([`crate::git_view`]); the rail's Quick Open opens
//! [`crate::quick_open_view`]; "Abrir relatórios do projeto" opens the reports window
//! ([`crate::tools_view`]).
use geppio_core::apps::code::CodeActivity;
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
    /// The activity rail ("Atividades do Editor"): "Explorador" in
    /// the header cell; quick open, project search, Git and reports in the tools column; only
    /// "Alternar tema" in the footer. Activities are toggles without a selected look (the
    /// only the current one is marked).
    pub(crate) fn code_rail(
        &mut self,
        m: Metrics,
        t: Theme,
        rail: geppio_core::Rect,
        cx: &mut Context<Self>,
    ) -> Div {
        let tr = crate::i18n::tr(cx);
        let presence = self.code_sidebar_presence();
        let state = self.apps.code;
        let activity = |a: CodeActivity, icon: &'static str, size: f32, glyph: f32| {
            icon_button(
                SharedString::from(format!("code-activity-{}", a.id())),
                icon,
            )
            .label(tr.t(a.label()))
            .size(size, glyph)
            .color(t.text_muted)
            .pressed(state.pressed(a, presence))
            .on_click(cx.listener(move |this, _, _, cx| this.select_code_activity(a, cx)))
        };
        let header = div()
            .id("code-rail-primary")
            .absolute()
            .left(m.px(7.0))
            .top(m.px(HOME_TOP))
            .child(activity(CodeActivity::Explorer, "folder", 34.0, 23.0))
            .into_any_element();
        let search = activity(CodeActivity::Search, "magnifying-glass", 32.0, 20.0);
        let git = activity(CodeActivity::Git, "git", 32.0, 20.0);
        // Quick Open (`QuickOpenControl`), then the reports window.
        let quick_open = icon_button("code-quick-open", "document-magnifying-glass")
            .label(tr.t(geppio_core::search::quick_open::LABEL))
            .color(t.text_muted)
            .disabled(!self.quick_open_available())
            .on_click(cx.listener(|this, _, _, cx| {
                let opener =
                    geppui::button::registered_focus(&SharedString::from("code-quick-open"), cx);
                this.quick_open_show(Some(opener), cx);
            }));
        let tools = [quick_open, search, git, self.tools_rail_button(t, cx)];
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
        let footer = self.rail_account(m, t, tr, cx).into();
        let scroll = self.apps.ui.rail_scroll.clone();
        self.rail_frame(
            m,
            t,
            rail,
            Some(header),
            (buttons, column_h, &scroll),
            Vec::new(),
            footer,
            cx,
        )
    }

    /// The selected activity's panel on the Sidebar port; none
    /// while the port has no area (`hidden`).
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
        let content = match self.apps.code.activity {
            CodeActivity::Explorer => {
                self.explorer_panel(width - 2.0, height - 2.0, true, false, m, t, cx)
            }
            CodeActivity::Search => {
                self.search_panel(crate::search_view::Surface::Panel, m, t, window, cx)
            }
            CodeActivity::Git => {
                self.git_panel(crate::git_view::Surface::Activity, true, false, m, t, cx)
            }
        };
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
        let content = self.document_card(rect.w - 2.0, false, m, t, window, cx);
        let name = crate::i18n::tr(cx).t(Msg::CodeEditorRegion);
        crate::workbench::abs(m, rect.into())
            .child(
                card(m, t)
                    .id("code-editor")
                    .accessible(gpui::Role::Region, name)
                    .size_full()
                    .child(content),
            )
            .into_any_element()
    }

    /// `TerminalView` in the Bottom tray (`.direct-terminal`): the window's live terminal in a
    /// card ([`crate::terminal_view`]).
    pub(crate) fn code_terminal(
        &mut self,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = self.terminal_panel(false, m, t, cx);
        card(m, t)
            .id("code-terminal")
            .size_full()
            .child(panel)
            .into_any_element()
    }
}
