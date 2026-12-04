//! Widget gestures: a picked-up widget and the preview frames of its gesture. Every frame is
//! solved from the gesture's starting scene, never from the previous frame, so a pointer
//! that returns to its origin restores the starting scene exactly.
use crate::alignment::{AlignedGesture, AlignmentGuide, AlignmentLocks, Solver, aligned_with};
use crate::area::Features;
use crate::geometry::candidate;
use crate::reflow::{Budget, ReflowResult, Status, place, reflow};
use crate::types::{Bounds, Constraints, Gesture, Placement, Surface};

/// One pointer frame of a gesture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    /// Horizontal CSS-pixel delta from pickup (including scroll changes).
    pub dx: f64,
    /// Vertical CSS-pixel delta from pickup.
    pub dy: f64,
    /// Whether the pointer is over the gesture's own area: snapping applies only there.
    pub over_origin: bool,
}

impl Pointer {
    /// A frame over the gesture's own area.
    pub const fn at(dx: f64, dy: f64) -> Self {
        Self {
            dx,
            dy,
            over_origin: true,
        }
    }
}

/// The solution of one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameSolution {
    /// The rectangle the pointer requests (opposite edges anchored, deltas unrounded).
    pub requested: Bounds,
    /// The accepted solve: valid (the scene to show) or blocked (keep the last valid
    /// preview). Counters include every attempted solve.
    pub result: ReflowResult,
    /// Guide lines of an accepted snap (empty without alignment guides or off the origin).
    pub guides: Vec<AlignmentGuide>,
    /// The locks of this solve.
    pub locks: AlignmentLocks,
    /// The locks to carry into the next frame: kept only by a valid frame over the origin.
    pub held: Option<AlignmentLocks>,
}

fn place_solver(
    snapshot: &[Placement],
    id: &str,
    rect: Bounds,
    surface: &Surface,
    cs: &Constraints,
    gesture: Gesture,
    _budget: Budget,
) -> ReflowResult {
    place(snapshot, id, rect, surface, cs, gesture)
}

/// Solves one frame of a gesture on `original` from the starting `scene`: the pointer's
/// requested rectangle, then, over the origin with snapping on, the aligned solve that
/// carries `held` locks; otherwise the plain solve. Reflow off solves with
/// [`crate::reflow::place`]. Returns `None` when `original` has no constraint or the
/// delta is not finite.
#[allow(clippy::too_many_arguments)] // The frame, its scene and the area's surface.
pub fn solve_frame(
    scene: &[Placement],
    original: &Placement,
    kind: Gesture,
    pointer: Pointer,
    held: Option<&AlignmentLocks>,
    surface: &Surface,
    cs: &Constraints,
    features: Features,
) -> Option<FrameSolution> {
    let constraint = cs.get(&original.id)?;
    let requested = candidate(original, pointer.dx, pointer.dy, kind, surface, constraint)?;
    let solve: Solver = if features.reflow {
        reflow
    } else {
        place_solver
    };
    let aligned = if pointer.over_origin && features.snapping {
        aligned_with(
            scene,
            &original.id,
            requested,
            surface,
            cs,
            kind,
            held.unwrap_or(&AlignmentLocks::default()),
            Budget::default(),
            solve,
        )
    } else {
        AlignedGesture {
            result: solve(
                scene,
                &original.id,
                requested,
                surface,
                cs,
                kind,
                Budget::default(),
            ),
            locks: AlignmentLocks::default(),
            guides: Vec::new(),
        }
    };
    let valid = aligned.result.status == Status::Valid;
    Some(FrameSolution {
        requested,
        held: (valid && pointer.over_origin).then(|| aligned.locks.clone()),
        guides: if pointer.over_origin && features.alignment_guides {
            aligned.guides
        } else {
            Vec::new()
        },
        locks: aligned.locks,
        result: aligned.result,
    })
}

/// A picked-up widget: the gesture's kind, the widget's placement at pickup, the starting
/// scene of its area and the alignment locks carried between frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Pickup {
    kind: Gesture,
    original: Placement,
    scene: Vec<Placement>,
    held: Option<AlignmentLocks>,
}

impl Pickup {
    /// Picks up `id` in `scene` (the placements of its area) for a move or a resize.
    /// Returns `None` when the widget is not in the scene or `kind` is an insertion.
    pub fn new(scene: Vec<Placement>, id: &str, kind: Gesture) -> Option<Self> {
        if kind == Gesture::Insert {
            return None;
        }
        let original = scene.iter().find(|p| p.id == id)?.clone();
        Some(Self {
            kind,
            original,
            scene,
            held: None,
        })
    }
    /// The picked-up widget's identity.
    pub fn id(&self) -> &str {
        &self.original.id
    }
    /// The kind of the gesture.
    pub fn kind(&self) -> Gesture {
        self.kind
    }
    /// The widget's placement at pickup.
    pub fn original(&self) -> &Placement {
        &self.original
    }
    /// The starting scene every frame is solved from (and a cancel restores).
    pub fn scene(&self) -> &[Placement] {
        &self.scene
    }
    /// The locks the next frame carries.
    pub fn locks(&self) -> Option<&AlignmentLocks> {
        self.held.as_ref()
    }
    /// Forgets the carried locks (for example when the area's size changes under the
    /// gesture).
    pub fn release_locks(&mut self) {
        self.held = None;
    }
    /// Solves one frame from the starting scene (see [`solve_frame`]) and carries its locks.
    pub fn frame(
        &mut self,
        pointer: Pointer,
        surface: &Surface,
        cs: &Constraints,
        features: Features,
    ) -> Option<FrameSolution> {
        let solved = solve_frame(
            &self.scene,
            &self.original,
            self.kind,
            pointer,
            self.held.as_ref(),
            surface,
            cs,
            features,
        )?;
        self.held = solved.held.clone();
        Some(solved)
    }
}
