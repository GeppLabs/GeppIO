//! GeppUI Board: the pure Rust layout calculation of a board of widgets in CSS pixels.
//!
//! A consumer defines a [`Board`] of [`Area`]s. Each area has a consumer identity, an
//! [`Arrangement`] (free placement on both axes, a vertical stack or a horizontal stack) and
//! its own parameters: gap, inset, scroll axis, widget budget, an acceptance rule and the
//! [`Features`] it turns on (alignment guides, reflow, snapping, horizontal expansion).
//! [`Widget`]s declare their minimum and maximum size and the edges that may resize. The
//! board computes, for one area at a time, clearance, validity, candidate rectangles,
//! bounded reflow, alignment guides, viewport projection and transfers between areas, and it
//! keeps widget-level edit transactions over a document the consumer supplies. It knows
//! nothing about the consumer's persistence or presentation.
//!
//! Every operation uses f64 arithmetic in a fixed order, so outputs are deterministic.
//!
//! Every number the board receives is finite: rectangles that are not are refused
//! ([`valid_rect`]), so is a pointer delta ([`candidate`]), and a consumer validates the sizes
//! and stored geometry it supplies where they enter (its document readers, its measurements).
//! The calculation relies on it: it compares with [`f64::total_cmp`], takes extremes with
//! [`f64::max`] and [`f64::min`], and keys visited states and alignment locks by bit patterns
//! and identities. Ties between equal numbers fall to the identities in [`str`] order.
//!
//! - [`area`]: [`Board`], [`Area`], [`Widget`], [`Features`], [`Inset`], [`ScrollAxis`] and
//!   [`Refusal`].
//! - [`types`]: sizes, rectangles, axes, gestures, placements, surfaces, rules and
//!   constraints.
//! - [`geometry`]: clearance, validity, candidate rectangles and settlement.
//! - [`reflow`](mod@reflow): the bounded continuous reflow, and [`place`] without reflow.
//! - [`alignment`]: edge, center and spacing alignment with hysteresis.
//! - [`projection`]: stable viewport projection of an area's stored placements.
//! - [`transfer`](mod@transfer): a widget arriving in another area.
//! - [`pickup`]: a picked-up widget and the frames of its gesture.
//! - [`history`] and [`transaction`]: whole-intention undo/redo and the edit transaction
//!   (committed, draft, checkpoint, gestures) over a consumer [`Document`].
//! - [`policy`]: shared limits and the defaults of per-area parameters.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod alignment;
pub mod area;
pub mod geometry;
pub mod history;
pub mod pickup;
pub mod policy;
pub mod projection;
pub mod reflow;
pub mod transaction;
pub mod transfer;
pub mod types;

pub use alignment::{
    ALIGNMENT_ENTER, ALIGNMENT_EXIT, AlignedGesture, AlignmentCandidate, AlignmentGuide,
    AlignmentKey, AlignmentLocks, Anchor, GuideKind, aligned_gesture, aligned_move,
    alignment_candidates, alignment_candidates_with_gap, resolve_alignment,
    resolve_alignment_with_gap,
};
pub use area::{
    Acceptance, Area, Board, Features, Inset, Refusal, ScrollAxis, Sizing, Widget, fit,
};
pub use geometry::{
    EPSILON, allows_resize, candidate, clamp, collides, distance, same, settle_placements,
    too_close, valid_layout, valid_rect,
};
pub use history::{Document, History};
pub use pickup::{FrameSolution, Pickup, Pointer, solve_frame};
pub use projection::{Projection, project};
pub use reflow::{BlockReason, Budget, ReflowResult, Status, place, reflow};
pub use transaction::{Transaction, TransactionError};
pub use transfer::transfer;
pub use types::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn constraint(min: Size, max: Size) -> Constraint {
        Constraint {
            min,
            max,
            resize_x: true,
            resize_y: true,
            allowed: true,
        }
    }

    fn constraints(ids: &[&str], c: &Constraint) -> Constraints {
        ids.iter().map(|id| ((*id).to_owned(), c.clone())).collect()
    }

    #[test]
    fn surface_limit_follows_the_arrangement() {
        let limit = |arrangement, expanded| {
            policy::surface_limit(&Surface::new(arrangement, 300.0, 200.0, expanded))
        };
        let unbounded = policy::MAX_COORDINATE;
        assert_eq!(limit(Arrangement::Free, false), Size::new(300.0, 200.0));
        assert_eq!(limit(Arrangement::Free, true), Size::new(unbounded, 200.0));
        assert_eq!(
            limit(Arrangement::VerticalStack, false),
            Size::new(300.0, unbounded)
        );
        assert_eq!(
            limit(Arrangement::VerticalStack, true),
            Size::new(300.0, unbounded)
        );
        // A horizontal stack stays bounded even when expanded.
        assert_eq!(
            limit(Arrangement::HorizontalStack, true),
            Size::new(300.0, 200.0)
        );
    }

    #[test]
    fn stacks_pin_their_cross_coordinate() {
        let c = constraint(Size::new(20.0, 20.0), Size::new(400.0, 400.0));
        let p = Placement::new("a", Bounds::new(40.0, 30.0, 50.0, 50.0));
        let moved = |arrangement| {
            let s = Surface::new(arrangement, 300.0, 200.0, false);
            candidate(&p, 15.0, 25.0, Gesture::Move, &s, &c).expect("finite delta")
        };
        assert_eq!(
            moved(Arrangement::Free),
            Bounds::new(55.0, 55.0, 50.0, 50.0)
        );
        assert_eq!(
            moved(Arrangement::VerticalStack),
            Bounds::new(0.0, 55.0, 50.0, 50.0)
        );
        assert_eq!(
            moved(Arrangement::HorizontalStack),
            Bounds::new(55.0, 0.0, 50.0, 50.0)
        );
    }

    #[test]
    fn membership_and_eligibility_gate_validity() {
        let c = constraint(Size::new(20.0, 20.0), Size::new(400.0, 400.0));
        let s = Surface::new(Arrangement::Free, 300.0, 200.0, false);
        let a = Placement::new("a", Bounds::new(0.0, 0.0, 50.0, 50.0));
        let b = Placement::new("b", Bounds::new(60.0, 0.0, 50.0, 50.0));
        let cs = constraints(&["a", "b"], &c);
        assert!(valid_layout(&[a.clone(), b.clone()], &s, &cs));
        // Closer than the gap.
        let near = Placement::new("b", Bounds::new(55.0, 0.0, 50.0, 50.0));
        assert!(!valid_layout(&[a.clone(), near], &s, &cs));
        // A placement outside the area being solved.
        let outside = Placement {
            in_area: false,
            ..b.clone()
        };
        assert!(!valid_layout(&[a.clone(), outside], &s, &cs));
        // A widget that may not live in the area.
        let denied = cs.map(|c| Constraint {
            allowed: false,
            ..c.clone()
        });
        assert!(!valid_layout(&[a, b], &s, &denied));
    }

    #[test]
    fn stacks_push_along_their_own_axis() {
        let c = constraint(Size::new(20.0, 20.0), Size::new(400.0, 400.0));
        let cs = constraints(&["a", "b"], &c);
        // Vertical stack: growing `a` downwards pushes `b` down; x stays 0.
        let vertical = Surface::new(Arrangement::VerticalStack, 100.0, 200.0, false);
        let source = [
            Placement::new("a", Bounds::new(0.0, 0.0, 100.0, 50.0)),
            Placement::new("b", Bounds::new(0.0, 60.0, 100.0, 50.0)),
        ];
        let rect = Bounds::new(0.0, 0.0, 100.0, 80.0);
        let result = reflow(
            &source,
            "a",
            rect,
            &vertical,
            &cs,
            Gesture::Resize(Direction::S),
            Budget::default(),
        );
        assert_eq!(result.status, Status::Valid);
        assert_eq!(result.placements[0].bounds(), rect);
        assert_eq!(
            result.placements[1].bounds(),
            Bounds::new(0.0, 90.0, 100.0, 50.0)
        );
        // Horizontal stack: growing `a` rightwards pushes `b` right; y stays 0.
        let horizontal = Surface::new(Arrangement::HorizontalStack, 300.0, 50.0, false);
        let source = [
            Placement::new("a", Bounds::new(0.0, 0.0, 50.0, 50.0)),
            Placement::new("b", Bounds::new(60.0, 0.0, 50.0, 50.0)),
        ];
        let rect = Bounds::new(0.0, 0.0, 80.0, 50.0);
        let result = reflow(
            &source,
            "a",
            rect,
            &horizontal,
            &cs,
            Gesture::Resize(Direction::E),
            Budget::default(),
        );
        assert_eq!(result.status, Status::Valid);
        assert_eq!(result.placements[0].bounds(), rect);
        assert_eq!(
            result.placements[1].bounds(),
            Bounds::new(90.0, 0.0, 50.0, 50.0)
        );
    }

    #[test]
    fn stacks_never_align_across_their_axis() {
        let c = constraint(Size::new(20.0, 20.0), Size::new(400.0, 400.0));
        let cs = constraints(&["a", "b"], &c);
        // `a` moves to 3px from a left-edge alignment with `b` and 3px from gap spacing
        // below it.
        let source = [
            Placement::new("a", Bounds::new(0.0, 100.0, 50.0, 50.0)),
            Placement::new("b", Bounds::new(100.0, 0.0, 50.0, 50.0)),
        ];
        let requested = Bounds::new(97.0, 63.0, 50.0, 50.0);
        let guides = |arrangement| {
            let s = Surface::new(arrangement, 400.0, 400.0, false);
            let aligned = aligned_move(
                &source,
                "a",
                requested,
                &s,
                &cs,
                &AlignmentLocks::default(),
                Budget::default(),
            );
            aligned.guides.iter().map(|g| g.axis).collect::<Vec<Axis>>()
        };
        assert_eq!(guides(Arrangement::Free), [Axis::X, Axis::Y]);
        assert_eq!(guides(Arrangement::VerticalStack), [Axis::Y]);
        assert_eq!(guides(Arrangement::HorizontalStack), [Axis::X]);
    }
}
