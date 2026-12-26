//! What the plugins add to a window. It is made again whole, from the installed plugins in their
//! order, when one of them is installed, updated, turned off or taken away, or may no longer add
//! what it did. One that crashed or is stopped keeps its place: only what it draws changes.
use geppio_app_core::surfaces::{Refused, Surface};
use geppio_core::workbench::SessionError;
use gpui::Context;

use crate::workbench::Workbench;

impl Workbench {
    /// Puts `surfaces` in the place of all that the plugins had in this window, and gives back why
    /// each of the others was refused. The widgets of the layout stay where they are, whoever
    /// left.
    ///
    /// No act of the person ends because of a plugin: while a widget, a tile or a divider is being
    /// dragged this changes nothing, neither here nor in the layout, and gives
    /// [`SessionError::GestureActive`]. The caller asks again when the act ends.
    pub(crate) fn set_contributed(
        &mut self,
        surfaces: Vec<Surface<Self>>,
        cx: &mut Context<Self>,
    ) -> Result<Vec<Refused>, SessionError> {
        let (next, refused) = self.surfaces.with_plugins(surfaces);
        let types = next.widget_types();
        // The layout is asked first: what it refuses, the window does not show either.
        self.session.set_registry(&types)?;
        self.surfaces = next;
        let catalog = &mut self.edit.catalog;
        let gone = |id: &gpui::SharedString| types.contributed(id).is_none();
        if catalog.moving.is_none() && catalog.destination.as_ref().is_some_and(gone) {
            catalog.destination = None;
        }
        cx.notify();
        Ok(refused)
    }
}
