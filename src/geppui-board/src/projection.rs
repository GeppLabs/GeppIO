//! Stable viewport projection. Stable source separations become
//! a DAG, never a packing order; binary fitting replaces integer decrement loops. There is
//! no viewport history, gravity, coordinate rounding or implicit persistence.
//!
//! An area's stored placements were recorded at a reference size; a projection derives the
//! presentation at the size available now. A free area fits both axes (only the vertical
//! axis when expanded); a vertical stack keeps the stored vertical geometry and gives every
//! widget the surface width; a horizontal stack fits the horizontal axis and gives every
//! widget the surface height.
use crate::geometry::{EPSILON, clamp};
use crate::policy::MAX_COORDINATE;
use crate::types::{Arrangement, Axis, Constraints, Placement, Size, Surface};

/// One fitted interval per identity: `(id, start, size)`.
type Fit = Vec<(String, f64, f64)>;

fn lookup(fit: &Fit, id: &str) -> (f64, f64) {
    // `new Map(entries)`: the last duplicate wins.
    fit.iter()
        .rev()
        .find(|(k, _, _)| k == id)
        .map(|(_, start, size)| (*start, *size))
        .expect("every projected placement has an interval")
}

fn axis_fit(
    ps: &[&Placement],
    axis: Axis,
    reference: f64,
    limit: f64,
    constraints: &Constraints,
    gap: f64,
) -> Option<Fit> {
    let mut intervals: Vec<&Placement> = ps.to_vec();
    intervals.sort_by(|a, b| {
        a.start(axis)
            .total_cmp(&b.start(axis))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut cs = Vec::with_capacity(intervals.len());
    for p in &intervals {
        // A missing constraint reports infeasible.
        cs.push(constraints.get(&p.id)?);
    }
    let n = intervals.len();
    let predecessors: Vec<Vec<usize>> = intervals
        .iter()
        .map(|b| {
            intervals
                .iter()
                .enumerate()
                .filter(|(_, a)| {
                    a.id != b.id && a.start(axis) + a.extent(axis) <= b.start(axis) + EPSILON
                })
                .map(|(index, _)| index)
                .collect()
        })
        .collect();
    if reference == limit
        && intervals.iter().zip(&cs).all(|(p, c)| {
            p.extent(axis) >= c.min.along(axis) && p.start(axis) + p.extent(axis) <= limit + EPSILON
        })
    {
        // A validated direct composition already satisfies two-dimensional clearance;
        // re-imposing the projection DAG here would move anchored previews.
        return Some(
            intervals
                .iter()
                .map(|p| (p.id.clone(), p.start(axis), p.extent(axis)))
                .collect(),
        );
    }
    let resizable: Vec<bool> = cs
        .iter()
        .map(|c| match axis {
            Axis::X => c.resize_x,
            Axis::Y => c.resize_y,
        })
        .collect();
    let minima: Vec<f64> = (0..n)
        .map(|i| {
            if resizable[i] {
                cs[i].min.along(axis)
            } else {
                intervals[i].extent(axis)
            }
        })
        .collect();
    let mut depth = vec![0.0_f64; n];
    for i in 0..n {
        for &predecessor in &predecessors[i] {
            depth[i] = depth[i].max(depth[predecessor] + 1.0);
        }
    }
    let fixed_gaps = depth.iter().fold(0.0_f64, |deepest, d| deepest.max(*d)) * gap;
    let ratio = if reference > fixed_gaps {
        (limit - fixed_gaps).max(0.0) / (reference - fixed_gaps)
    } else {
        limit / reference
    };
    // Viewport fitting may grow beyond a gesture's saved preference; only this
    // source-derived presentation changes, stored/preferred rectangles do not.
    let ideals: Vec<f64> = (0..n)
        .map(|i| {
            if resizable[i] {
                clamp(
                    intervals[i].extent(axis) * ratio,
                    minima[i],
                    cs[i].max.along(axis),
                )
            } else {
                intervals[i].extent(axis)
            }
        })
        .collect();
    let earliest = |sizes: &[f64]| -> Vec<f64> {
        let mut starts = vec![0.0_f64; n];
        for j in 0..n {
            for &i in &predecessors[j] {
                starts[j] = starts[j].max(starts[i] + sizes[i] + gap);
            }
        }
        starts
    };
    let required = |sizes: &[f64]| -> f64 {
        let starts = earliest(sizes);
        starts
            .iter()
            .enumerate()
            .fold(0.0_f64, |end, (i, start)| end.max(start + sizes[i]))
    };
    if required(&minima) > limit + EPSILON {
        return None;
    }
    let mut sizes = ideals.clone();
    if required(&ideals) > limit {
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        for _ in 0..48 {
            let factor = (lo + hi) / 2.0;
            let next: Vec<f64> = minima
                .iter()
                .enumerate()
                .map(|(j, min)| min + (ideals[j] - min) * factor)
                .collect();
            if required(&next) <= limit {
                lo = factor;
            } else {
                hi = factor;
            }
        }
        sizes = minima
            .iter()
            .enumerate()
            .map(|(j, min)| min + (ideals[j] - min) * lo)
            .collect();
    }
    let lower = earliest(&sizes);
    let mut upper: Vec<f64> = sizes.iter().map(|size| limit - size).collect();
    for i in (0..n).rev() {
        for j in i + 1..n {
            if predecessors[j].contains(&i) {
                upper[i] = upper[i].min(upper[j] - sizes[i] - gap);
            }
        }
    }
    let mut starts = lower;
    for i in 0..n {
        let p = intervals[i];
        for &predecessor in &predecessors[i] {
            starts[i] = starts[i].max(starts[predecessor] + sizes[predecessor] + gap);
        }
        // A widget as long as the reference keeps its start's proportion of 1.
        let travel = reference - p.extent(axis);
        let travel = if travel == 0.0 { 1.0 } else { travel };
        let ideal = p.start(axis) / travel * (limit - sizes[i]);
        starts[i] = clamp(ideal, starts[i], starts[i].max(upper[i]));
    }
    Some(
        intervals
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.clone(), starts[i].max(0.0), sizes[i]))
            .collect(),
    )
}

/// An area presentation derived from a stable source.
#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    /// The area's placements (source rectangles when infeasible).
    pub placements: Vec<Placement>,
    /// Whether relationships and minima fit the available size.
    pub feasible: bool,
    /// Scroll world size of the area.
    pub world: Size,
}

/// Projects an area's stored `placements`, recorded at `reference`, into the size of
/// `surface`. Equal inputs give equal results; A→B→A never accumulates
/// drift. The surface's arrangement decides which axes are fitted, its expansion (when its
/// rules honour it) keeps the horizontal geometry, and its gap separates fitted intervals.
/// `constraints` hold the widgets' own sizing contracts (only minima, maxima and resizable
/// axes are read).
pub fn project(
    placements: &[Placement],
    reference: Size,
    surface: &Surface,
    constraints: &Constraints,
) -> Projection {
    let free = surface.arrangement == Arrangement::Free;
    let vertical = surface.arrangement == Arrangement::VerticalStack;
    let horizontal = surface.arrangement == Arrangement::HorizontalStack;
    let expanded = surface.expanded && surface.rules.expandable;
    let gap = surface.rules.gap;
    let ps: Vec<&Placement> = placements.iter().collect();
    let width = clamp(surface.width, 0.0, MAX_COORDINATE);
    let height = clamp(surface.height, 0.0, MAX_COORDINATE);
    let x = if vertical || expanded {
        None
    } else {
        axis_fit(&ps, Axis::X, reference.width, width, constraints, gap)
    };
    let y = if !free {
        None
    } else {
        axis_fit(&ps, Axis::Y, reference.height, height, constraints, gap)
    };
    let fits_width = |p: &&Placement| {
        constraints
            .get(&p.id)
            .is_some_and(|c| width >= c.min.width && width <= c.max.width)
    };
    let fits_height = |p: &&Placement| {
        constraints
            .get(&p.id)
            .is_some_and(|c| height >= c.min.height && height <= c.max.height)
    };
    let feasible = (if vertical {
        ps.iter().all(fits_width)
    } else {
        expanded || x.is_some()
    }) && (if horizontal {
        ps.iter().all(fits_height)
    } else {
        vertical || y.is_some()
    });
    if !feasible {
        let world = if free {
            Size::new(
                ps.iter()
                    .fold(width.max(reference.width), |w, p| w.max(p.x + p.width)),
                height.max(reference.height),
            )
        } else {
            Size::new(
                width,
                if vertical {
                    ps.iter().fold(0.0_f64, |h, p| h.max(p.y + p.height))
                } else {
                    height
                },
            )
        };
        return Projection {
            placements: ps.into_iter().cloned().collect(),
            feasible: false,
            world,
        };
    }
    let projected: Vec<Placement> = ps
        .iter()
        .map(|p| {
            let fx = x.as_ref().map(|fit| lookup(fit, &p.id));
            let fy = y.as_ref().map(|fit| lookup(fit, &p.id));
            let mut next = (*p).clone();
            next.x = if vertical {
                0.0
            } else if expanded {
                p.x
            } else {
                fx.expect("x fit").0
            };
            next.y = if horizontal {
                0.0
            } else if vertical {
                p.y
            } else {
                fy.expect("y fit").0
            };
            next.width = if vertical {
                width
            } else if expanded {
                p.width
            } else {
                fx.expect("x fit").1
            };
            next.height = if horizontal {
                height
            } else if vertical {
                p.height
            } else {
                fy.expect("y fit").1
            };
            next
        })
        .collect();
    let world = Size::new(
        if free {
            projected.iter().fold(width, |w, p| w.max(p.x + p.width))
        } else {
            width
        },
        if vertical {
            projected.iter().fold(0.0_f64, |h, p| h.max(p.y + p.height))
        } else {
            height
        },
    );
    Projection {
        placements: projected,
        feasible: true,
        world,
    }
}
