//! Invariants of the model that need no recorded result, checked over every layout case
//! input (`cases/layout.json`) and over generated inputs: a solved region keeps its widgets
//! apart by the gap, inside the region (or its documented expansion) and within their sizes,
//! and reflowing a settled region changes nothing. [`session`] checks undo and redo and
//! transfers between regions, [`codec`] the codec's round trips, [`contributors`] that what was
//! saved opens again whatever the contributors of its widgets say. Generated inputs come from
//! a seeded linear congruential generator, so every run checks the same ones.

mod codec;
mod contributors;
pub(crate) mod session;

use geppio_core::layout::policy::{GAP, surface_limit};
use geppio_core::layout::{
    Bounds, Budget, Constraint, Constraints, Direction, Gesture, PerRegion, Placement,
    ReflowResult, Region, Size, Status, Surface, aligned_gesture, candidate, reflow,
    settle_placements,
};

use crate::common::model::{bounds, gesture, placements};
use crate::common::{Cases, array, get, num, text};
use crate::layout::scene;

/// Generated scenes per test.
pub const SCENES: u64 = 300;
/// Tolerance of the checks (the layout's own validity tolerance).
const EPSILON: f64 = 1e-7;

/// A 64-bit linear congruential generator.
pub struct Lcg(u64);

impl Lcg {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491_4f6c_dd1d)
    }
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
    /// An integer in `lo..=hi`.
    pub fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
    pub fn number(&mut self, lo: i64, hi: i64) -> f64 {
        self.int(lo, hi) as f64
    }
    pub fn chance(&mut self, one_in: i64) -> bool {
        self.int(1, one_in) == 1
    }
    pub fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.int(0, items.len() as i64 - 1) as usize]
    }
}

fn overlaps(a0: f64, a1: f64, b0: f64, b1: f64) -> bool {
    a0 < b1 - EPSILON && b0 < a1 - EPSILON
}

/// The broken invariants of the placements of `surface`'s region: each inside the region's
/// usable limit and within its declared sizes, none overlapping, and the gap between two that
/// face each other across one axis.
pub fn violations(layout: &[Placement], surface: &Surface, cs: &Constraints) -> Vec<String> {
    let limit = surface_limit(surface);
    let mine: Vec<&Placement> = layout
        .iter()
        .filter(|p| p.region == surface.region)
        .collect();
    let mut found = Vec::new();
    for p in &mine {
        if p.x < -EPSILON
            || p.y < -EPSILON
            || p.x + p.width > limit.width + EPSILON
            || p.y + p.height > limit.height + EPSILON
        {
            found.push(format!(
                "{}: outside {} {:?}",
                p.id,
                surface.region.as_str(),
                p.bounds()
            ));
        }
        match cs.get(&p.id) {
            Some(c)
                if p.width < c.min.width - EPSILON
                    || p.height < c.min.height - EPSILON
                    || p.width > c.max.width + EPSILON
                    || p.height > c.max.height + EPSILON =>
            {
                found.push(format!("{}: size {:?} outside its limits", p.id, p.size()));
            }
            Some(_) => {}
            None => found.push(format!("{}: no constraint", p.id)),
        }
    }
    for (i, a) in mine.iter().enumerate() {
        for b in &mine[i + 1..] {
            let across_x = overlaps(a.x, a.x + a.width, b.x, b.x + b.width);
            let across_y = overlaps(a.y, a.y + a.height, b.y, b.y + b.height);
            let apart_x = (b.x - (a.x + a.width)).max(a.x - (b.x + b.width));
            let apart_y = (b.y - (a.y + a.height)).max(a.y - (b.y + b.height));
            if across_x && across_y {
                found.push(format!("{} and {} overlap", a.id, b.id));
            } else if (across_y && apart_x < GAP - EPSILON) || (across_x && apart_y < GAP - EPSILON)
            {
                found.push(format!("{} and {} closer than the gap", a.id, b.id));
            }
        }
    }
    found
}

fn same_geometry(a: &[Placement], b: &[Placement]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(p, q)| p.id == q.id && p.region == q.region && p.bounds() == q.bounds())
}

/// The broken invariants of a valid solve, and of reflowing each of its widgets in place
/// once it is settled.
fn solved(result: &ReflowResult, surface: &Surface, cs: &Constraints) -> Vec<String> {
    if result.status != Status::Valid {
        return Vec::new();
    }
    let mut found = violations(&result.placements, surface, cs);
    found.extend(settled_reflow(&result.placements, surface, cs));
    found
}

/// Reflowing each widget of the region in place, once settled, changes nothing.
fn settled_reflow(layout: &[Placement], surface: &Surface, cs: &Constraints) -> Vec<String> {
    let mut settled = layout.to_vec();
    settle_placements(&mut settled);
    let mut found = Vec::new();
    for p in settled.iter().filter(|p| p.region == surface.region) {
        let again = reflow(
            &settled,
            &p.id,
            p.bounds(),
            surface,
            cs,
            Gesture::Move,
            Budget::default(),
        );
        if again.status != Status::Valid || !same_geometry(&again.placements, &settled) {
            found.push(format!("reflowing {} in place changed the region", p.id));
        }
    }
    found
}

#[test]
fn every_layout_case_input_keeps_the_invariants() {
    let cases = Cases::load("layout");
    let mut found = Vec::new();
    let mut checked = 0;
    for s in cases.shared("scenes").as_array().expect("scenes") {
        let scene = scene(&cases, text(s, "name"));
        if geppio_core::layout::valid_layout(&scene.source, &scene.surface, &scene.constraints) {
            found.extend(settled_reflow(
                &scene.source,
                &scene.surface,
                &scene.constraints,
            ));
            checked += 1;
        }
    }
    for case in cases.section("reflow") {
        let scene = scene(&cases, text(&case, "scene"));
        let result = reflow(
            &placements(get(&case, "source")),
            text(&case, "id"),
            bounds(get(&case, "rect")),
            &scene.surface,
            &scene.constraints,
            gesture(get(&case, "gesture")),
            Budget::default(),
        );
        checked += usize::from(result.status == Status::Valid);
        let context = case.label();
        found.extend(
            solved(&result, &scene.surface, &scene.constraints)
                .into_iter()
                .map(|f| format!("reflow {context}: {f}")),
        );
    }
    for script in cases.section("scripts") {
        let scene = scene(&cases, text(&script, "scene"));
        let id = text(&script, "id");
        let kind = gesture(get(&script, "kind"));
        let original = scene
            .source
            .iter()
            .find(|p| p.id == id)
            .expect("gesture view");
        let c = scene.constraints.get(id).expect("constraint");
        for (n, frame) in array(&script, "frames").iter().enumerate() {
            let requested = candidate(
                original,
                num(frame, "dx"),
                num(frame, "dy"),
                kind,
                &scene.surface,
                c,
            )
            .expect("a candidate rectangle");
            let aligned = aligned_gesture(
                &scene.source,
                id,
                requested,
                &scene.surface,
                &scene.constraints,
                kind,
                &Default::default(),
                Budget::default(),
            );
            checked += usize::from(aligned.result.status == Status::Valid);
            let context = format!("script {} frame {n}", script.label());
            found.extend(
                solved(&aligned.result, &scene.surface, &scene.constraints)
                    .into_iter()
                    .map(|f| format!("{context}: {f}")),
            );
        }
    }
    assert!(
        found.is_empty(),
        "{} broken:\n{}",
        found.len(),
        found.join("\n")
    );
    assert!(checked >= 100, "{checked} solved inputs");
}

/// One generated region: its surface and the declared constraints of up to six widgets.
pub struct Scene {
    pub surface: Surface,
    pub cs: Constraints,
}

impl Scene {
    pub fn new(rng: &mut Lcg) -> Self {
        let region = rng.pick(&Region::ALL);
        let size = match region {
            Region::Main => Size::new(rng.number(300, 1600), rng.number(200, 900)),
            Region::Sidebar => Size::new(rng.number(200, 320), rng.number(300, 1000)),
            Region::Bottom => Size::new(rng.number(400, 1600), rng.number(100, 220)),
        };
        let expanded = region == Region::Main && rng.chance(3);
        let mut cs = Constraints::new();
        for i in 0..rng.int(1, 6) {
            let min = Size::new(rng.number(20, 240), rng.number(20, 120));
            let max = Size::new(
                min.width + rng.number(0, 900),
                min.height + rng.number(0, 600),
            );
            cs.insert(
                format!("w{i}"),
                Constraint {
                    min,
                    default: min,
                    max,
                    resize_x: !rng.chance(5),
                    resize_y: !rng.chance(5),
                    region_min: PerRegion::default(),
                    regions: Region::ALL.to_vec(),
                },
            );
        }
        Self {
            surface: Surface::new(region, size.width, size.height, expanded),
            cs,
        }
    }

    /// The widgets inserted one by one at a random size and point; a blocked insertion is
    /// skipped. Every valid solve is checked.
    pub fn fill(&self, rng: &mut Lcg, found: &mut Vec<String>) -> Vec<Placement> {
        let region = self.surface.region;
        let mut layout: Vec<Placement> = Vec::new();
        for (id, c) in self.cs.iter() {
            let width = c.max.width.min(c.min.width + rng.number(0, 300));
            let height = c.max.height.min(c.min.height + rng.number(0, 200));
            let x = if region == Region::Sidebar {
                0.0
            } else {
                rng.number(0, self.surface.width as i64)
            };
            let y = if region == Region::Bottom {
                0.0
            } else {
                rng.number(0, self.surface.height as i64)
            };
            let rect = Bounds::new(x, y, width, height);
            let mut trial = layout.clone();
            trial.push(Placement::new(id, region, rect));
            let result = reflow(
                &trial,
                id,
                rect,
                &self.surface,
                &self.cs,
                Gesture::Insert,
                Budget::default(),
            );
            if result.status == Status::Valid {
                found.extend(solved(&result, &self.surface, &self.cs));
                layout = result.placements;
            }
        }
        layout
    }
}

#[test]
fn generated_regions_keep_the_invariants() {
    let mut broken = Vec::new();
    let mut solves = 0;
    for seed in 0..SCENES {
        let mut rng = Lcg::new(seed);
        let scene = Scene::new(&mut rng);
        let mut found = Vec::new();
        let mut layout = scene.fill(&mut rng, &mut found);
        for _ in 0..8 {
            if layout.is_empty() {
                break;
            }
            let p = layout[rng.int(0, layout.len() as i64 - 1) as usize].clone();
            let kind = if rng.chance(2) {
                Gesture::Move
            } else {
                Gesture::Resize(rng.pick(&Direction::ALL))
            };
            let c = scene.cs.get(&p.id).expect("constraint");
            let (dx, dy) = (rng.number(-400, 400), rng.number(-300, 300));
            let Some(rect) = candidate(&p, dx, dy, kind, &scene.surface, c) else {
                continue;
            };
            let result = reflow(
                &layout,
                &p.id,
                rect,
                &scene.surface,
                &scene.cs,
                kind,
                Budget::default(),
            );
            if result.status == Status::Valid {
                solves += 1;
                found.extend(solved(&result, &scene.surface, &scene.cs));
                layout = result.placements;
            }
        }
        if !found.is_empty() {
            broken.push(format!("seed {seed}: {}", found.join("; ")));
        }
    }
    assert!(
        broken.is_empty(),
        "{} of {SCENES} scenes broke an invariant\n{}",
        broken.len(),
        broken.join("\n")
    );
    assert!(solves >= SCENES as usize, "{solves} solves");
}
