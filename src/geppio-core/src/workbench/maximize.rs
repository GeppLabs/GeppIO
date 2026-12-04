//! Maximize: the eligibility rule
//! and the presentation state. Presentation only: nothing here is saved, enters the edit
//! history or duplicates a surface.

use crate::layout::Region;

use super::model::{Registry, WorkbenchSnapshot, group_for};
use super::presentations::{Presentation, presentation_for};

/// Whether the surface `id` may be maximized: its type allows it, its
/// placement is in Main and it shows its Normal presentation. A tab group qualifies only
/// through its frame and only when every member's type allows it.
pub fn maximizable_surface(source: &WorkbenchSnapshot, registry: &Registry, id: &str) -> bool {
    let type_of = |view: &str| {
        source
            .organization
            .views
            .iter()
            .find(|v| v.id == view)
            .and_then(|v| registry.get(&v.type_id))
    };
    if let Some(group) = group_for(source, id)
        && (group.frame_id != id
            || group
                .members
                .iter()
                .any(|member| !type_of(member).is_some_and(|t| t.maximize)))
    {
        return false;
    }
    type_of(id).is_some_and(|t| t.maximize)
        && source
            .placements
            .iter()
            .find(|p| p.id == id)
            .is_some_and(|p| p.region == Region::Main)
        && presentation_for(source, id, registry)
            .is_some_and(|p| p.presentation == Presentation::Normal)
}

/// The motion phase of a maximized surface (`MaximizeState['phase']`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Moving to the full Main viewport.
    Expanding,
    /// Settled over Main.
    Expanded,
    /// Moving back to its placement; the state clears when it lands.
    Restoring,
}

impl Phase {
    /// The stable spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Expanding => "expanding",
            Phase::Expanded => "expanded",
            Phase::Restoring => "restoring",
        }
    }
}

/// One maximized surface (`MaximizeState`). `serial` changes with every toggle, so a motion
/// that settles late never finishes a newer request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaximizeState {
    /// The surface (a view, or a tab group's frame view).
    pub id: String,
    /// The toggle that produced this state.
    pub serial: u64,
    /// Where the motion is.
    pub phase: Phase,
}

impl MaximizeState {
    /// Whether the surface shows at the full Main size: every phase but
    /// restoring.
    pub fn expanded(&self) -> bool {
        self.phase != Phase::Restoring
    }
}

/// At most one maximized surface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Maximize {
    state: Option<MaximizeState>,
    sequence: u64,
}

impl Maximize {
    /// The current state.
    pub fn state(&self) -> Option<&MaximizeState> {
        self.state.as_ref()
    }
    /// The maximize/restore button: the shown surface restores, any other surface expands.
    pub fn toggle(&mut self, id: &str) {
        self.sequence += 1;
        let restoring = self
            .state
            .as_ref()
            .is_some_and(|s| s.id == id && s.phase != Phase::Restoring);
        self.state = Some(MaximizeState {
            id: id.to_owned(),
            serial: self.sequence,
            phase: if restoring {
                Phase::Restoring
            } else {
                Phase::Expanding
            },
        });
    }
    /// Drops the presentation at once (experience change, Edit, lost eligibility).
    pub fn clear(&mut self) {
        self.state = None;
    }
    /// The motion of `serial` landed: expanding settles, restoring clears; an older serial
    /// or a settled state changes nothing.
    pub fn finish(&mut self, serial: u64) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        if state.serial != serial || state.phase == Phase::Expanded {
            return;
        }
        if state.phase == Phase::Restoring {
            self.state = None;
        } else {
            state.phase = Phase::Expanded;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Surface;
    use crate::workbench::{add_widget, initial_workbench, widget_registry};

    #[test]
    fn toggling_expands_restores_and_ignores_stale_motion() {
        let mut m = Maximize::default();
        m.toggle("a");
        assert_eq!(
            m.state().map(|s| (s.serial, s.phase)),
            Some((1, Phase::Expanding))
        );
        m.finish(1);
        assert_eq!(m.state().map(|s| s.phase), Some(Phase::Expanded));
        m.toggle("a");
        assert_eq!(
            m.state().map(|s| (s.serial, s.phase)),
            Some((2, Phase::Restoring))
        );
        // The first motion settling late changes nothing.
        m.finish(1);
        assert_eq!(m.state().map(|s| s.phase), Some(Phase::Restoring));
        // Toggling while restoring expands again.
        m.toggle("a");
        assert_eq!(
            m.state().map(|s| (s.serial, s.phase)),
            Some((3, Phase::Expanding))
        );
        m.toggle("b");
        assert_eq!(
            m.state().map(|s| (s.id.as_str(), s.phase)),
            Some(("b", Phase::Expanding))
        );
        m.finish(4);
        m.toggle("b");
        m.finish(5);
        assert_eq!(m.state(), None);
        m.toggle("c");
        m.clear();
        assert_eq!(m.state(), None);
    }

    #[test]
    fn only_normal_main_surfaces_of_maximizable_types_qualify() {
        let registry = widget_registry(&[], false);
        let empty = initial_workbench(false);
        assert!(!maximizable_surface(&empty, &registry, "missing"));
        let main = Surface::new(Region::Main, 1200.0, 700.0, false);
        let mut snapshot = add_widget(
            &empty,
            &registry,
            "host:file-explorer",
            &main,
            None,
            &[],
            None,
        )
        .expect("the Explorer fits Main");
        let view = snapshot
            .organization
            .views
            .iter()
            .find(|v| v.type_id == "host:file-explorer")
            .map(|v| v.id.clone())
            .expect("explorer view");
        assert!(maximizable_surface(&snapshot, &registry, &view));
        if let Some(p) = snapshot.placements.iter_mut().find(|p| p.id == view) {
            p.region = Region::Sidebar;
        }
        assert!(!maximizable_surface(&snapshot, &registry, &view));
    }
}
