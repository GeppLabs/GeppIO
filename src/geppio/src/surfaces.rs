//! The surfaces that GeppIO itself shows: what each is called, where it can be shown, and what
//! draws it. The parts of the window that show them ask the registry ([`Workbench::surfaces`]) and
//! draw through [`Workbench::surface_content`], whatever the surface is.
use geppio_app_core::surfaces::{
    Activity, FILE_EDITOR, FILE_EXPLORER, Floating, GIT_CHANGES, Offer, PROJECT_REPORTS,
    PROJECT_SEARCH, Presentation, Showing, Surface, SurfaceId, Surfaces, TERMINAL, Widget,
};
use geppio_core::apps::code::EXPLORER;
use geppio_core::workbench::{WidgetType, product};
use geppio_core::{search, workspace_tools};
use gpui::{AnyElement, Context, IntoElement, SharedString, Window, div};

use crate::i18n::{Msg, TextArg};
use crate::workbench::Workbench;
use crate::{git_view, search_view};

type Draw = fn(&mut Workbench, &Showing, &mut Window, &mut Context<Workbench>) -> AnyElement;

/// One of GeppIO's surfaces, as data: [`entry`] is the only code that makes one.
struct Own {
    id: SurfaceId,
    is: Is,
    draw: Draw,
    in_code: Option<InCode>,
    window: Option<Floating>,
    /// Whether a dialog of its own is open.
    dialog: fn(&Workbench) -> bool,
}

/// What a surface is in the Workbench.
enum Is {
    /// The widget of this type, with its title. It scrolls by itself.
    Widget(&'static str),
    /// No widget, and called this.
    Panel(Msg),
}

/// Where a surface is in GeppIO Code.
enum InCode {
    /// The Sidebar, chosen in the rail.
    Activity {
        key: &'static str,
        label: Msg,
        icon: &'static str,
    },
    Main,
    Bottom,
}

const fn activity(key: &'static str, label: Msg, icon: &'static str) -> Option<InCode> {
    Some(InCode::Activity { key, label, icon })
}

const fn window(key: &'static str, size: (f32, f32), step: f32) -> Option<Floating> {
    let key = SharedString::new_static(key);
    Some(Floating { key, size, step })
}

const GIT_WINDOW: (f32, f32) = {
    let (width, height) = geppio_core::git::FLOATING_SIZE;
    (width as f32, height as f32)
};

/// GeppIO's surfaces. The widgets are in the order of the catalog, the activities in that of the
/// rail.
static OWN: [Own; 6] = [
    Own {
        id: FILE_EDITOR,
        is: Is::Widget(product::FILE_EDITOR),
        draw: draw_editor,
        in_code: Some(InCode::Main),
        window: None,
        dialog: no_dialog,
    },
    Own {
        id: FILE_EXPLORER,
        is: Is::Widget(product::FILE_EXPLORER),
        draw: draw_explorer,
        in_code: activity(EXPLORER, Msg::CodeActivityExplorer, "folder"),
        window: None,
        dialog: no_dialog,
    },
    Own {
        id: TERMINAL,
        is: Is::Widget(product::TERMINAL),
        draw: draw_terminal,
        in_code: Some(InCode::Bottom),
        window: None,
        dialog: no_dialog,
    },
    Own {
        id: PROJECT_SEARCH,
        is: Is::Panel(search::texts::TITLE),
        draw: draw_search,
        in_code: activity("search", search::texts::TITLE, "magnifying-glass"),
        window: window("search", (410.0, 350.0), 1.0),
        dialog: no_dialog,
    },
    Own {
        id: GIT_CHANGES,
        is: Is::Widget(product::GIT_CHANGES),
        draw: draw_git,
        in_code: activity("git", geppio_core::git::TITLE, "git"),
        window: window("git", GIT_WINDOW, 0.0),
        dialog: |wb| wb.git.comparison.is_some(),
    },
    Own {
        id: PROJECT_REPORTS,
        is: Is::Panel(workspace_tools::texts::TITLE),
        draw: draw_reports,
        in_code: None,
        window: window("tools", (480.0, 400.0), 2.0),
        dialog: no_dialog,
    },
];

fn no_dialog(_: &Workbench) -> bool {
    false
}

/// The registry of a new window: GeppIO's own surfaces, after the sample widgets when the
/// test-only build is asked for them.
pub(crate) fn built_in(samples: bool) -> Surfaces<Workbench> {
    let entries = entries();
    #[cfg(feature = "automation")]
    let entries = crate::samples::entries().filter(|_| samples).chain(entries);
    let _ = samples;
    let mut surfaces = Surfaces::default();
    for entry in entries {
        let added = surfaces.register(entry);
        debug_assert_eq!(added, Ok(()), "each has an id and a type of its own");
    }
    surfaces
}

/// The entries of [`OWN`], in its order.
pub(crate) fn entries() -> impl Iterator<Item = Surface<Workbench>> {
    let types = product::types();
    OWN.iter().filter_map(move |own| entry(own, &types))
}

/// The entry of `own`, whose widget type is one of `types`.
fn entry(own: &Own, types: &[WidgetType]) -> Option<Surface<Workbench>> {
    let id = own.id.clone();
    let mut surface = match own.is {
        Is::Widget(type_id) => {
            let declared = types.iter().find(|t| t.id == type_id)?.clone();
            let scrolls = true;
            Surface::of_widget(id, Widget { declared, scrolls }, own.draw)
        }
        Is::Panel(title) => Surface::new(id, title, own.draw),
    };
    let in_code = own.in_code.as_ref().map(|place| match *place {
        InCode::Activity { key, label, icon } => {
            let key = SharedString::new_static(key);
            Offer::Activity(Activity::new(key, label, SharedString::new_static(icon)))
        }
        InCode::Main => Offer::Main,
        InCode::Bottom => Offer::Bottom,
    });
    let offers = &mut surface.declaration.offers;
    offers.extend(in_code);
    offers.extend(own.window.clone().map(Offer::Floating));
    Some(surface.with_dialog(own.dialog))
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
    window: &mut Window,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let place = match s.at {
        Presentation::Activity => git_view::Surface::Activity,
        Presentation::Floating => git_view::Surface::Window,
        _ => git_view::Surface::Widget,
    };
    wb.git_panel(place, s.at.live(), s.at.locked(), (s.m, s.t), window, cx)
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
    /// any other place says why nothing is there.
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
            None => self.missing_surface(id, &showing, cx),
        }
    }

    /// What the surface `id` is called ([`Surface::called`]).
    pub(crate) fn surface_called(&self, id: &SurfaceId) -> TextArg {
        let surface = self.surfaces.get(id);
        surface.map_or_else(|| Msg::WidgetsUnavailable.into(), Surface::called)
    }

    /// Whether the surface `id` scrolls by itself in its frame.
    pub(crate) fn surface_scrolls(&self, id: &SurfaceId) -> bool {
        let widget = self.surfaces.get(id).and_then(Surface::widget);
        widget.is_none_or(|widget| widget.scrolls)
    }
}
