//! The surfaces that GeppIO itself shows: what each is called, which widget type of the layout it
//! is, and what draws it. The parts of the window that show them ask the registry
//! ([`Workbench::surfaces`]) and draw through [`Workbench::surface_content`], whatever the
//! surface is.
use geppio_app_core::surfaces::{
    Contributor, FILE_EDITOR, FILE_EXPLORER, GIT_CHANGES, Offer, Presentation, Showing, Surface,
    SurfaceId, Surfaces, TERMINAL, Widget,
};
use geppio_core::workbench::product;
use geppui::css_weight;
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div};

use crate::i18n::{self, Msg};
use crate::workbench::Workbench;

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

/// GeppIO's surfaces in the order of the catalog, after the samples of the test-only build.
pub(crate) fn entries() -> Vec<Surface<Workbench>> {
    let [editor, explorer, terminal, git] = product::TYPES;
    let own = [
        widget(FILE_EDITOR, Msg::WidgetsFileEditor, editor, draw_editor),
        widget(
            FILE_EXPLORER,
            Msg::WidgetsFileExplorer,
            explorer,
            draw_explorer,
        ),
        widget(TERMINAL, Msg::CommonTerminal, terminal, draw_terminal),
        widget(GIT_CHANGES, Msg::WidgetsGitChanges, git, draw_git),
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

fn draw_explorer(
    wb: &mut Workbench,
    s: &Showing,
    _: &mut Window,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let (live, locked) = (s.at.live(), s.at.locked());
    wb.explorer_panel(s.width, s.height, live, locked, s.m, s.t, cx)
}

/// One live copy: the editor is in Main only.
fn draw_editor(
    wb: &mut Workbench,
    s: &Showing,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    wb.document_card(s.width, s.at.locked(), s.m, s.t, window, cx)
        .into_any_element()
}

/// One live copy: the terminal is in Main or in the Bottom, never in the Sidebar.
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
    let (live, locked) = (s.at.live(), s.at.locked());
    wb.git_panel(crate::git_view::Surface::Widget, live, locked, s.m, s.t, cx)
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
