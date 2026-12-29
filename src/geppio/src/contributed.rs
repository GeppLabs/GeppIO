//! What the plugins add to a window. It is made again whole, from the installed plugins in their
//! order, when one of them is installed, updated, turned off or taken away, or may no longer add
//! what it did. When one sleeps, crashed or was stopped, its widgets and its status item keep their
//! place, and only what they show changes: a press on them is to start it again.
use geppio_app_core::status::{SecondItem, StatusItem};
use geppio_app_core::surfaces::{Refused, Surface};
use geppio_core::workbench::SessionError;
use gpui::{Context, SharedString};

use crate::workbench::Workbench;

/// All that the plugins add to a window, each kind in the order of the installed plugins.
#[derive(Default)]
pub(crate) struct Contributed {
    pub surfaces: Vec<Surface<Workbench>>,
    pub items: Vec<StatusItem<Workbench>>,
}

/// What of a [`Contributed`] the window does not take, and why.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct NotTaken {
    pub surfaces: Vec<Refused>,
    pub items: Vec<SecondItem>,
}

impl Workbench {
    /// Puts `contributed` in the place of all that the plugins had in this window, and gives back
    /// what of it is refused. The widgets of the layout stay where they are, whoever left.
    ///
    /// No act of the person ends because of a plugin: while a widget, a tile or a divider is being
    /// dragged this changes nothing, neither here nor in the layout or the bar, and gives
    /// [`SessionError::GestureActive`]. The caller asks again when the act ends. An item that has
    /// to leave does not wait for that.
    pub(crate) fn set_contributed(
        &mut self,
        contributed: Contributed,
        cx: &mut Context<Self>,
    ) -> Result<NotTaken, SessionError> {
        let (next, surfaces) = self.surfaces.with_plugins(contributed.surfaces);
        let types = next.widget_types();
        // The layout is asked first: what it refuses, the window does not show either.
        self.session.set_registry(&types)?;
        self.surfaces = next;
        let catalog = &mut self.edit.catalog;
        let gone = |id: &SharedString| types.contributed(id).is_none();
        if catalog.moving.is_none() && catalog.destination.as_ref().is_some_and(gone) {
            catalog.destination = None;
        }
        let items = self.status.set_plugins(contributed.items);
        cx.notify();
        Ok(NotTaken { surfaces, items })
    }
}

/// The parts of the item that a plugin has in the status bar which move by themselves. Only the
/// tests give a plugin one yet.
#[cfg(test)]
impl Workbench {
    /// Shows `text` in the status item of `owner`, also while something is being dragged: the
    /// layout does not hold the bar. An empty one keeps the place of the text.
    pub(crate) fn set_status_text(
        &mut self,
        owner: geppio_app_core::contributor::Owner,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if self.status.set_text(owner, text) {
            cx.notify();
        }
    }

    /// Takes the status item of `owner` out at once, also while something is being dragged: its
    /// plugin may no longer show it. One that was only stopped keeps its item.
    pub(crate) fn remove_status_item(
        &mut self,
        owner: geppio_app_core::contributor::Owner,
        cx: &mut Context<Self>,
    ) {
        if self.status.remove(owner) {
            cx.notify();
        }
    }
}
