//! Where the window has the widgets of plugins, by what it draws. A plugin runs for a widget that is
//! in view, sleeps when none is, and is not told of one that has no place.
//!
//! | Placement | When |
//! | --- | --- |
//! | `Shown` | in the composition in use, with its region open and nothing over it |
//! | `Kept` | the same while the layout is edited, when it was so as that began and ever since |
//! | `Hidden` | the same in a closed region, behind GeppIO Code or a widget that is over all of Main, or in a minimised window |
//! | `Closed` | anywhere else |
//!
//! A plugin's widget is never a panel over Main (`geppio-core`'s `plugin_may_declare`), so the frames
//! of the regions are all there is.
//!
//! - **Scrolled out of its region it is still in view:** scrolling says nothing, and no plugin
//!   sleeps and wakes with the wheel.
//! - **While the layout is edited no widget starts a plugin.** One that was at work as that began
//!   goes on; one that sleeps, fails or is updated meanwhile comes back for its widget only when it
//!   ends. One that the person stopped does not come back with that: what they do in its widget then
//!   starts it, as it does when nothing is edited. So what was in view is kept there, which starts
//!   no run, and any other widget is out of view until the end: one that is placed meanwhile, since
//!   to try a place runs nothing, and one that left the view or the layout and came back. A timer of
//!   the plugin's own, or another plugin's call, still starts it, as with no widget. While something
//!   is dragged nothing is worked out at all, since the layout on screen is a trial of each step.

use std::collections::{BTreeMap, BTreeSet};

use geppio_app_core::contributor::Contributor;
use geppio_app_core::surfaces::SurfaceId;
use geppio_core::layout::Region;
use geppio_plugin_api::SurfaceName;
use geppio_plugin_host::broker::Placement;

use super::AreaKey;
use crate::scene::Frame;

/// What is over the regions of a window, and which of them are open.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Seen<'a> {
    /// Nobody can see the window: it is minimised.
    pub(crate) minimised: bool,
    /// GeppIO Code is in the place of the Workbench.
    pub(crate) code: bool,
    pub(crate) editing: bool,
    /// Something of the layout is being dragged.
    pub(crate) dragging: bool,
    /// The Sidebar is open, or shows over Main.
    pub(crate) sidebar: bool,
    pub(crate) bottom: bool,
    /// The widget that is over all of Main.
    pub(crate) maximized: Option<&'a str>,
}

/// The area of the surface `id`, when it is a plugin's.
pub(crate) fn key_of(id: &SurfaceId) -> Option<AreaKey> {
    let Contributor::Plugin(owner) = id.contributor() else {
        return None;
    };
    // It was made of one.
    let name = SurfaceName::parse(id.as_str()).ok()?;
    Some((owner.installation(), name))
}

/// Where each area was said to be last.
#[derive(Debug, Default)]
pub(crate) struct Placed {
    last: BTreeMap<AreaKey, Placement>,
    /// While the layout is edited, the areas that were in view before and ever since.
    kept: Option<BTreeSet<AreaKey>>,
}

impl Placed {
    /// Where the areas of `frames` are by what is `seen`, and whether they are locked, when one of
    /// these is not what it was. An area that is not among them is closed.
    pub(crate) fn moved(
        &mut self,
        seen: Seen,
        frames: &[Frame],
    ) -> Option<(&BTreeMap<AreaKey, Placement>, bool)> {
        if seen.dragging {
            return None;
        }
        let locked = seen.editing;
        let turned = locked != self.kept.is_some();
        if turned {
            let shown = self.last.iter().filter(|(_, at)| **at == Placement::Shown);
            self.kept = locked.then(|| shown.map(|(key, _)| key.clone()).collect());
        }
        let may = |key: &AreaKey| self.kept.as_ref().is_none_or(|kept| kept.contains(key));
        let next: BTreeMap<_, _> = frames
            .iter()
            .filter_map(|frame| {
                let key = key_of(&frame.surface)?;
                let at = match may(&key) && in_view(seen, frame) {
                    true if locked => Placement::Kept,
                    true => Placement::Shown,
                    false => Placement::Hidden,
                };
                Some((key, at))
            })
            .collect();
        if let Some(kept) = &mut self.kept {
            kept.retain(|key| next.get(key) == Some(&Placement::Kept));
        }
        if next == self.last && !turned {
            return None;
        }
        self.last = next;
        Some((&self.last, locked))
    }
}

/// Whether somebody can see the widget of `frame`, or scroll to it.
fn in_view(seen: Seen, frame: &Frame) -> bool {
    let region = match frame.region {
        Region::Main => seen.maximized.is_none_or(|over| over == frame.id),
        Region::Sidebar => seen.sidebar,
        Region::Bottom => seen.bottom,
    };
    region && !seen.minimised && !seen.code
}

#[cfg(test)]
mod tests;
