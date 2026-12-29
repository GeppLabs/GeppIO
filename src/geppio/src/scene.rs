//! The frames of the Workbench: where each widget of the layout is, and which surface shows in it;
//! and those of the Sidebar while it floats over Main.
use geppio_app_core::surfaces::{Presentation, SurfaceId, Surfaces};
use geppio_core::layout::{Region, Size};
use geppio_core::workbench::presentations::panel_ids;
use geppio_core::workbench::{EditSession, SessionSurfaces, WorkbenchSnapshot, active_placements};
use geppui::{Metrics, Rect, Theme};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

use crate::workbench::Workbench;
use crate::{missing_view, widgets};

/// One visible frame of the scene.
#[derive(Clone, Debug)]
pub struct Frame {
    pub id: String,
    pub surface: SurfaceId,
    pub region: Region,
    /// Content coordinates inside the region port.
    pub rect: Rect,
}

/// The layout projected on `surfaces`, the frames of its widgets, each with the surface of `shown`
/// that has its type, and the height of the Sidebar's.
pub fn scene(
    session: &EditSession,
    surfaces: &SessionSurfaces,
    shown: &Surfaces<Workbench>,
) -> (WorkbenchSnapshot, Vec<Frame>, f32) {
    let (view, _) = session.view(surfaces);
    // Saved Docked/Floating presentations stay out of the normal frames (`visible`); their
    // panels arrive with the presentation layer.
    let panels = panel_ids(&view);
    let frames: Vec<Frame> = active_placements(&view, true)
        .into_iter()
        .filter(|p| !panels.contains(&p.id))
        .filter_map(|p| {
            let type_id = view.type_of(&p.id)?;
            let entry = shown.of_type(type_id).map(|entry| entry.id.clone());
            Some(Frame {
                surface: entry.unwrap_or_else(|| missing_view::surface(type_id, &p.id)),
                id: p.id.clone(),
                region: p.region,
                rect: Rect::new(p.x as f32, p.y as f32, p.width as f32, p.height as f32),
            })
        })
        .collect();
    let sidebar_world = frames
        .iter()
        .filter(|f| f.region == Region::Sidebar)
        .map(|f| f.rect.bottom())
        .fold(0.0f32, f32::max);
    (view, frames, sidebar_world)
}

impl Workbench {
    /// The scene on the window's regions as they are.
    pub(crate) fn scene(&self) -> (WorkbenchSnapshot, Vec<Frame>, f32) {
        scene(&self.session, &self.ports.surfaces, &self.surfaces)
    }

    /// The frames of the floating Sidebar, projected at the panel width: the copy that takes the
    /// input, but while the layout is edited: the docked one is open then.
    pub(crate) fn floating_frames(
        &mut self,
        width: f32,
        height: f32,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, f32) {
        let mut surfaces = self.ports.surfaces;
        surfaces.sizes.sidebar = Size::new(width as f64, height as f64);
        let (_, frames, world) = scene(&self.session, &surfaces, &self.surfaces);
        let editing = self.editing();
        let mut out = Vec::new();
        for f in frames.into_iter().filter(|f| f.region == Region::Sidebar) {
            let place = format!("floating-{}", f.id);
            let (scroll, heading) = (self.scroll_handle(&place), self.heading(&f.surface, &place));
            let at = Presentation::Widget {
                region: f.region,
                live: !editing,
                locked: editing,
            };
            let showing = widgets::showing(at, f.rect.w, f.rect.h, false, m, t);
            let content = self.surface_content(&f.surface, showing, window, cx);
            let p = m.place(f.rect);
            out.push(
                div()
                    .absolute()
                    .left(p.left)
                    .top(p.top)
                    .w(p.width)
                    .h(p.height)
                    .child(widgets::frame(
                        &f.surface,
                        heading,
                        m,
                        t,
                        content,
                        &scroll,
                        widgets::FrameLook {
                            locked: editing,
                            fill: self.surface_scrolls(&f.surface),
                            ..Default::default()
                        },
                    ))
                    .into_any_element(),
            );
        }
        (out, world)
    }
}
