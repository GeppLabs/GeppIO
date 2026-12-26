//! The surfaces that GeppIO itself shows: what each is called, where it can be shown, and what
//! draws it. The parts of the window that show them ask the registry ([`Workbench::surfaces`]) and
//! draw through [`Workbench::surface_content`], whatever the surface is.
use geppio_app_core::surfaces::{
    Activity, Contributor, FILE_EDITOR, FILE_EXPLORER, Floating, GIT_CHANGES, Offer,
    PROJECT_REPORTS, PROJECT_SEARCH, Presentation, Showing, Surface, SurfaceId, Surfaces, TERMINAL,
    Widget,
};
use geppio_core::apps::code::EXPLORER;
use geppio_core::workbench::product;
use geppio_core::{search, workspace_tools};
use geppui::css_weight;
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div};

use crate::i18n::{self, Msg};
use crate::workbench::Workbench;
use crate::{git_view, search_view};

type Draw = fn(&mut Workbench, &Showing, &mut Window, &mut Context<Workbench>) -> AnyElement;

/// The registry of a new window.
pub(crate) fn built_in() -> Surfaces<Workbench> {
    let mut surfaces = Surfaces::default();
    for entry in entries() {
        let added = surfaces.register(entry);
        debug_assert_eq!(added, Ok(()), "each has an id and a type of its own");
    }
    surfaces
}

/// GeppIO's surfaces, after the samples of the test-only build. The widgets are in the order of
/// the catalog, the activities in that of the rail.
pub(crate) fn entries() -> Vec<Surface<Workbench>> {
    let [editor, explorer, terminal, git] = product::TYPES;
    let (width, height) = geppio_core::git::FLOATING_SIZE;
    let git_window = window("git", (width as f32, height as f32), 0.0);
    let own = [
        widget(FILE_EDITOR, Msg::WidgetsFileEditor, editor, draw_editor).with(Offer::Main),
        widget(
            FILE_EXPLORER,
            Msg::WidgetsFileExplorer,
            explorer,
            draw_explorer,
        )
        .with(activity(EXPLORER, Msg::CodeActivityExplorer, "folder")),
        widget(TERMINAL, Msg::CommonTerminal, terminal, draw_terminal).with(Offer::Bottom),
        Surface::new(
            PROJECT_SEARCH,
            Contributor::BuiltIn,
            search::texts::TITLE,
            draw_search,
        )
        .with(activity("search", search::texts::TITLE, "magnifying-glass"))
        .with(window("search", (410.0, 350.0), 1.0)),
        widget(GIT_CHANGES, geppio_core::git::TITLE, git, draw_git)
            .with(activity("git", geppio_core::git::TITLE, "git"))
            .with(git_window)
            .with_dialog(|wb: &Workbench| wb.git.comparison.is_some()),
        Surface::new(
            PROJECT_REPORTS,
            Contributor::BuiltIn,
            workspace_tools::texts::TITLE,
            draw_reports,
        )
        .with(window("tools", (480.0, 400.0), 2.0)),
    ];
    #[cfg(feature = "automation")]
    let own = crate::samples::entries().chain(own);
    own.into_iter().collect()
}

/// A surface that is a widget of the Workbench and scrolls by itself.
fn widget(id: SurfaceId, title: Msg, type_id: &'static str, draw: Draw) -> Surface<Workbench> {
    let type_id = SharedString::new_static(type_id);
    let as_widget = Widget {
        type_id,
        scrolls: true,
    };
    Surface::new(id, Contributor::BuiltIn, title, draw)
        .with(Offer::Widget(as_widget))
        .with(Offer::Maximized)
}

fn activity(key: &'static str, label: Msg, icon: &'static str) -> Offer {
    let key = SharedString::new_static(key);
    Offer::Activity(Activity::new(key, label, SharedString::new_static(icon)))
}

fn window(key: &'static str, size: (f32, f32), step: f32) -> Offer {
    let key = SharedString::new_static(key);
    Offer::Floating(Floating { key, size, step })
}

fn draw_explorer(
    wb: &mut Workbench,
    s: &Showing,
    _: &mut Window,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let (live, locked) = (s.at.live(), s.at.locked());
    wb.explorer_panel(s.width, s.height, live, locked, s.m, s.t, cx)
}

/// One live copy: the editor is in Main only, of the Workbench or of GeppIO Code.
fn draw_editor(
    wb: &mut Workbench,
    s: &Showing,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    wb.document_card(s.width, s.at.locked(), s.m, s.t, window, cx)
        .into_any_element()
}

/// One live copy: the terminal is in Main or in the Bottom of the Workbench, or in the Bottom of
/// GeppIO Code.
fn draw_terminal(
    wb: &mut Workbench,
    s: &Showing,
    _: &mut Window,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    wb.terminal_panel(s.at.locked(), s.m, s.t, cx)
}

fn draw_git(
    wb: &mut Workbench,
    s: &Showing,
    _: &mut Window,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let place = match s.at {
        Presentation::Activity => git_view::Surface::Activity,
        Presentation::Floating => git_view::Surface::Window,
        _ => git_view::Surface::Widget,
    };
    wb.git_panel(place, s.at.live(), s.at.locked(), s.m, s.t, cx)
}

fn draw_search(
    wb: &mut Workbench,
    s: &Showing,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let place = match s.at {
        Presentation::Floating => search_view::Surface::Window,
        _ => search_view::Surface::Panel,
    };
    wb.search_panel(place, s.m, s.t, window, cx)
}

fn draw_reports(
    wb: &mut Workbench,
    s: &Showing,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    wb.tools_panel(s.m, s.t, window, cx)
}

impl Workbench {
    /// The content of the surface `id` shown as `showing` says. Without an entry that offers the
    /// place, a picture is empty, as what has no picture of its own is dragged as its frame, and
    /// any other place has the placeholder.
    pub(crate) fn surface_content(
        &mut self,
        id: &SurfaceId,
        showing: Showing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.surfaces.factory(id, showing.at) {
            Some(draw) => draw(self, &showing, window, cx),
            None if matches!(showing.at, Presentation::Picture { .. }) => div().into_any_element(),
            None => placeholder(&showing),
        }
    }

    /// The title of the surface `id` in the current language.
    pub(crate) fn surface_title(&self, id: &SurfaceId) -> SharedString {
        let surface = self.surfaces.get(id);
        surface.map_or_else(|| i18n::t(Msg::WidgetsTestWidget), Surface::title)
    }

    /// Whether the surface `id` scrolls by itself in its frame.
    pub(crate) fn surface_scrolls(&self, id: &SurfaceId) -> bool {
        let widget = self.surfaces.get(id).and_then(Surface::widget);
        widget.is_some_and(|widget| widget.scrolls)
    }
}

fn placeholder(s: &Showing) -> AnyElement {
    div()
        .text_size(s.m.px(13.0))
        .line_height(s.m.px(17.0))
        .font_weight(css_weight(400.0))
        .text_color(s.t.text)
        .child(i18n::t(Msg::WidgetsTestWidget))
        .into_any_element()
}
