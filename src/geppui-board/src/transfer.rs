//! Transfers between areas: a widget arriving in an area takes its
//! preferred size within the destination's limits, then a vacant seed or a bounded
//! insertion through the same solver makes room. A failed transfer is atomic and says why.
use crate::area::Refusal;
use crate::geometry::{clamp, valid_layout};
use crate::js;
use crate::policy::surface_limit;
use crate::reflow::{BlockReason, Budget, Status, reflow};
use crate::types::{Arrangement, Constraint, Constraints, Gesture, Placement, Surface};

/// Moves `arriving` into the area of `surface` at `at` (default origin), displacing `peers`
/// through the solver. `declared` is the arriving widget's own sizing contract (before any
/// fitting to the arrangement), `cs` the solver constraints of the peers and the arriving
/// widget on `surface`.
///
/// A vertical stack places the widget at x 0 with the surface width, a horizontal stack at
/// y 0 with the surface height; elsewhere the preferred size is clamped to the contract and
/// the surface limit. The seeds are the requested position, then the positions right of and
/// below each peer (one gap away); the first valid seed that the solver settles wins, else a
/// bounded insertion. Returns the solved placements of the destination (peers first, then
/// the arrival), or why it refused.
pub fn transfer(
    peers: &[Placement],
    arriving: &Placement,
    declared: &Constraint,
    cs: &Constraints,
    surface: &Surface,
    at: Option<(f64, f64)>,
) -> Result<Vec<Placement>, Refusal> {
    let c = declared;
    let id = arriving.id.as_str();
    let vertical = surface.arrangement == Arrangement::VerticalStack;
    let horizontal = surface.arrangement == Arrangement::HorizontalStack;
    let limit = surface_limit(surface);
    if surface.width < c.min.width || (!vertical && surface.height < c.min.height) {
        return Err(Refusal::TooSmall);
    }
    let width = if vertical {
        surface.width
    } else {
        clamp(
            arriving.preferred.width,
            c.min.width,
            js::min(c.max.width, limit.width),
        )
    };
    let height = if horizontal {
        surface.height
    } else {
        clamp(
            arriving.preferred.height,
            c.min.height,
            js::min(c.max.height, limit.height),
        )
    };
    let (ax, ay) = at.unwrap_or((0.0, 0.0));
    let mut moved = arriving.clone();
    moved.in_area = true;
    moved.width = width;
    moved.height = height;
    moved.x = if vertical {
        0.0
    } else {
        clamp(ax, 0.0, limit.width - width)
    };
    moved.y = if horizontal {
        0.0
    } else {
        clamp(ay, 0.0, limit.height - height)
    };
    let peers: Vec<Placement> = peers.iter().filter(|q| q.id != id).cloned().collect();
    if !valid_layout(&peers, surface, cs) {
        return Err(Refusal::Invalid);
    }
    if peers.len() >= surface.rules.budget {
        return Err(Refusal::Full);
    }
    let gap = surface.rules.gap;
    // Insert an initially unoccupied seed, then use the same contact solver for displacement.
    let mut seeds = vec![moved.clone()];
    for q in &peers {
        let mut right = moved.clone();
        right.x = if vertical { 0.0 } else { q.x + q.width + gap };
        let mut below = moved.clone();
        below.y = if horizontal {
            0.0
        } else {
            q.y + q.height + gap
        };
        seeds.push(right);
        seeds.push(below);
    }
    let mut budget = Budget::default();
    let rect = moved.bounds();
    for seed in seeds {
        let mut trial = peers.clone();
        trial.push(seed);
        if !valid_layout(&trial, surface, cs) {
            continue;
        }
        if budget.probes <= 0 || budget.states <= 0 {
            return Err(Refusal::Blocked(BlockReason::Budget));
        }
        let result = reflow(&trial, id, rect, surface, cs, Gesture::Move, budget);
        budget.probes -= result.probes;
        budget.states -= result.states;
        if result.status != Status::Valid {
            continue;
        }
        return Ok(result.placements);
    }
    if budget.probes <= 0 || budget.states <= 0 {
        return Err(Refusal::Blocked(BlockReason::Budget));
    }
    let mut trial = peers;
    trial.push(moved);
    let insertion = reflow(&trial, id, rect, surface, cs, Gesture::Insert, budget);
    if insertion.status == Status::Valid {
        Ok(insertion.placements)
    } else {
        Err(Refusal::Blocked(
            insertion.reason.unwrap_or(BlockReason::Space),
        ))
    }
}
