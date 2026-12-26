//! The frames of the Workbench: where each widget of the layout is, and which surface shows in it.
use geppio_app_core::surfaces::{SurfaceId, Surfaces};
use geppio_core::layout::Region;
use geppio_core::workbench::presentations::panel_ids;
use geppio_core::workbench::{EditSession, SessionSurfaces, WorkbenchSnapshot, active_placements};
use geppui::Rect;

use crate::missing_view;
use crate::workbench::Workbench;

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
}
