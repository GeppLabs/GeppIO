//! Invariants of the board, checked over generated inputs with no recorded result: a
//! solved layout keeps its widgets apart by the area's gap, inside the area (or its
//! documented expansion) and within their sizes; reflowing a settled layout changes
//! nothing; undo then redo returns to the same state; a transfer between areas conserves
//! the widgets. The inputs come from a seeded linear congruential generator, so every run
//! checks the same scenarios.
use geppui_board::policy::surface_limit;
use geppui_board::{
    Area, Arrangement, Board, Bounds, Budget, Constraints, Direction, Document, Gesture, Placement,
    Size, Status, Surface, Transaction, Widget, candidate, reflow, settle_placements,
};

/// Scenarios per test.
const SCENARIOS: u64 = 300;
/// Tolerance of the checks (the board's own validity tolerance).
const EPSILON: f64 = 1e-7;

/// A 64-bit linear congruential generator.
struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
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
    fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
    fn number(&mut self, lo: i64, hi: i64) -> f64 {
        self.int(lo, hi) as f64
    }
    fn chance(&mut self, one_in: i64) -> bool {
        self.int(1, one_in) == 1
    }
    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.int(0, items.len() as i64 - 1) as usize]
    }
}

/// One generated area with its widgets, measured at `size`.
struct Scenario {
    area: Area,
    widgets: Vec<Widget>,
    size: Size,
    expanded: bool,
}

impl Scenario {
    fn new(rng: &mut Lcg, id: &str, prefix: &str) -> Self {
        let arrangement = rng.pick(&[
            Arrangement::Free,
            Arrangement::Free,
            Arrangement::Free,
            Arrangement::VerticalStack,
            Arrangement::HorizontalStack,
        ]);
        let gap = rng.pick(&[0.0, 4.0, 10.0, 16.0]);
        let size = Size::new(rng.number(160, 1600), rng.number(120, 900));
        let widgets = (0..rng.int(1, 6))
            .map(|i| {
                let min = Size::new(rng.number(20, 240), rng.number(20, 160));
                let max = Size::new(
                    min.width + rng.number(0, 800),
                    min.height + rng.number(0, 500),
                );
                Widget::new(format!("{prefix}{i}"), min, max)
                    .resizing(!rng.chance(5), !rng.chance(5))
            })
            .collect();
        Self {
            area: Area::new(id, arrangement).with_gap(gap),
            widgets,
            size,
            expanded: arrangement == Arrangement::Free && rng.chance(3),
        }
    }
    fn surface(&self) -> Surface {
        self.area
            .surface(self.size.width, self.size.height, self.expanded)
    }
    fn constraints(&self) -> Constraints {
        self.area.constraints(&self.widgets, &self.surface())
    }
    /// The widgets received one by one, each at its own preferred size and a random point;
    /// a refused arrival is skipped.
    fn fill(&self, rng: &mut Lcg, failures: &mut Vec<String>) -> Vec<Placement> {
        let mut layout: Vec<Placement> = Vec::new();
        for widget in &self.widgets {
            let preferred = Size::new(
                widget.min.width + rng.number(0, 300),
                widget.min.height + rng.number(0, 200),
            );
            let arriving = Placement::new(
                widget.id.clone(),
                Bounds::new(0.0, 0.0, preferred.width, preferred.height),
            );
            let at = (!rng.chance(4)).then(|| {
                (
                    rng.number(0, self.size.width as i64),
                    rng.number(0, self.size.height as i64),
                )
            });
            let received = self.area.receive(
                &layout,
                &arriving,
                widget,
                &self.widgets,
                self.size,
                self.expanded,
                at,
            );
            if let Ok(next) = received {
                failures.extend(conserved(&layout, Some(&widget.id), &next));
                failures.extend(layout_violations(
                    &next,
                    &self.surface(),
                    &self.constraints(),
                ));
                layout = next;
            }
        }
        layout
    }
}

/// Whether the interiors of `[a0, a1]` and `[b0, b1]` overlap.
fn overlaps(a0: f64, a1: f64, b0: f64, b1: f64) -> bool {
    a0 < b1 - EPSILON && b0 < a1 - EPSILON
}

/// The broken invariants of a solved layout: each widget inside the area's usable limit and
/// within its sizes, no two widgets overlapping, and the gap between two widgets that face
/// each other across one axis.
fn layout_violations(layout: &[Placement], surface: &Surface, cs: &Constraints) -> Vec<String> {
    let limit = surface_limit(surface);
    let gap = surface.rules.gap;
    let mut found = Vec::new();
    for p in layout {
        let Some(c) = cs.get(&p.id) else {
            found.push(format!("{}: no constraint", p.id));
            continue;
        };
        if p.x < -EPSILON
            || p.y < -EPSILON
            || p.x + p.width > limit.width + EPSILON
            || p.y + p.height > limit.height + EPSILON
        {
            found.push(format!("{}: outside the area {:?}", p.id, p.bounds()));
        }
        if p.width < c.min.width - EPSILON
            || p.height < c.min.height - EPSILON
            || p.width > c.max.width + EPSILON
            || p.height > c.max.height + EPSILON
        {
            found.push(format!("{}: size {:?} outside its limits", p.id, p.size()));
        }
    }
    for (i, a) in layout.iter().enumerate() {
        for b in &layout[i + 1..] {
            let across_x = overlaps(a.x, a.x + a.width, b.x, b.x + b.width);
            let across_y = overlaps(a.y, a.y + a.height, b.y, b.y + b.height);
            let apart_x = (b.x - (a.x + a.width)).max(a.x - (b.x + b.width));
            let apart_y = (b.y - (a.y + a.height)).max(a.y - (b.y + b.height));
            if across_x && across_y {
                found.push(format!("{} and {} overlap", a.id, b.id));
            } else if (across_y && apart_x < gap - EPSILON) || (across_x && apart_y < gap - EPSILON)
            {
                found.push(format!("{} and {} closer than the gap {gap}", a.id, b.id));
            }
        }
    }
    found
}

fn ids(layout: &[Placement]) -> Vec<String> {
    let mut ids: Vec<String> = layout.iter().map(|p| p.id.clone()).collect();
    ids.sort();
    ids
}

/// The ids after an operation are the ids before, plus the arriving one.
fn conserved(
    before: &[Placement],
    arriving: Option<&String>,
    after: &[Placement],
) -> Option<String> {
    let mut expected = ids(before);
    expected.extend(arriving.cloned());
    expected.sort();
    (ids(after) != expected).then(|| format!("widgets {:?} became {:?}", expected, ids(after)))
}

/// One gesture of a random widget: a move or a resize by a random travel.
fn gesture(rng: &mut Lcg, layout: &[Placement]) -> (usize, Gesture, f64, f64) {
    let index = rng.int(0, layout.len() as i64 - 1) as usize;
    let kind = if rng.chance(2) {
        Gesture::Move
    } else {
        Gesture::Resize(rng.pick(&Direction::ALL))
    };
    (index, kind, rng.number(-400, 400), rng.number(-300, 300))
}

fn same_geometry(a: &[Placement], b: &[Placement]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(p, q)| p.id == q.id && p.bounds() == q.bounds())
}

/// Runs `steps` random gestures from `layout`; each valid solve is checked and committed.
/// Returns the layouts the gestures produced, in order.
fn gestures(
    rng: &mut Lcg,
    scenario: &Scenario,
    mut layout: Vec<Placement>,
    steps: i64,
    failures: &mut Vec<String>,
) -> Vec<Vec<Placement>> {
    let (surface, cs) = (scenario.surface(), scenario.constraints());
    let mut produced = Vec::new();
    for _ in 0..steps {
        if layout.is_empty() {
            break;
        }
        let (index, kind, dx, dy) = gesture(rng, &layout);
        let p = layout[index].clone();
        let Some(c) = cs.get(&p.id) else { continue };
        let Some(rect) = candidate(&p, dx, dy, kind, &surface, c) else {
            continue;
        };
        let result = reflow(&layout, &p.id, rect, &surface, &cs, kind, Budget::default());
        if result.status != Status::Valid {
            continue;
        }
        failures.extend(layout_violations(&result.placements, &surface, &cs));
        failures.extend(conserved(&layout, None, &result.placements));
        layout = result.placements;
        produced.push(layout.clone());
    }
    produced
}

/// Fails with the seeds whose scenarios broke an invariant.
fn report(name: &str, broken: Vec<(u64, Vec<String>)>) {
    let lines: Vec<String> = broken
        .iter()
        .take(10)
        .map(|(seed, failures)| format!("seed {seed}: {}", failures.join("; ")))
        .collect();
    assert!(
        broken.is_empty(),
        "{name}: {} of {SCENARIOS} scenarios broke it\n{}",
        broken.len(),
        lines.join("\n")
    );
}

#[test]
fn the_checks_find_each_broken_invariant() {
    let area: Area = Area::new("area", Arrangement::Free).with_gap(10.0);
    let widgets = [
        Widget::new("a", Size::new(20.0, 20.0), Size::new(100.0, 100.0)),
        Widget::new("b", Size::new(20.0, 20.0), Size::new(100.0, 100.0)),
    ];
    let surface = area.surface(300.0, 200.0, false);
    let cs = area.constraints(&widgets, &surface);
    let at = |id: &str, x: f64, y: f64, w: f64, h: f64| Placement::new(id, Bounds::new(x, y, w, h));
    let check = |layout: &[Placement]| layout_violations(layout, &surface, &cs);
    assert!(
        check(&[
            at("a", 0.0, 0.0, 50.0, 50.0),
            at("b", 60.0, 0.0, 50.0, 50.0)
        ])
        .is_empty()
    );
    // Diagonal neighbours need no gap.
    assert!(
        check(&[
            at("a", 0.0, 0.0, 50.0, 50.0),
            at("b", 51.0, 51.0, 50.0, 50.0)
        ])
        .is_empty()
    );
    for (layout, broken) in [
        (
            [
                at("a", 0.0, 0.0, 50.0, 50.0),
                at("b", 40.0, 10.0, 50.0, 50.0),
            ],
            "a and b overlap",
        ),
        (
            [
                at("a", 0.0, 0.0, 50.0, 50.0),
                at("b", 59.0, 0.0, 50.0, 50.0),
            ],
            "a and b closer than the gap 10",
        ),
        (
            [
                at("a", 0.0, 0.0, 50.0, 50.0),
                at("b", 260.0, 0.0, 50.0, 50.0),
            ],
            "b: outside the area",
        ),
        (
            [
                at("a", 0.0, 0.0, 10.0, 50.0),
                at("b", 60.0, 0.0, 50.0, 50.0),
            ],
            "a: size",
        ),
    ] {
        let found = check(&layout);
        assert!(
            found.iter().any(|f| f.starts_with(broken)),
            "{broken}: {found:?}"
        );
    }
    let one = [at("a", 0.0, 0.0, 50.0, 50.0)];
    assert!(conserved(&one, None, &one).is_none());
    assert!(conserved(&one, Some(&"b".to_owned()), &one).is_some());
}

#[test]
fn solved_layouts_keep_the_gap_the_bounds_and_the_sizes() {
    let mut broken = Vec::new();
    let mut solved = 0;
    for seed in 0..SCENARIOS {
        let mut rng = Lcg::new(seed);
        let scenario = Scenario::new(&mut rng, "area", "w");
        let mut failures = Vec::new();
        let layout = scenario.fill(&mut rng, &mut failures);
        solved += gestures(&mut rng, &scenario, layout, 8, &mut failures).len();
        if !failures.is_empty() {
            broken.push((seed, failures));
        }
    }
    report("clearance, bounds and sizes", broken);
    assert!(solved >= SCENARIOS as usize, "{solved} solved gestures");
}

#[test]
fn reflow_of_a_settled_layout_changes_nothing() {
    let mut broken = Vec::new();
    let mut checked = 0;
    for seed in 0..SCENARIOS {
        let mut rng = Lcg::new(seed);
        let scenario = Scenario::new(&mut rng, "area", "w");
        let (surface, cs) = (scenario.surface(), scenario.constraints());
        let mut failures = Vec::new();
        let layout = scenario.fill(&mut rng, &mut failures);
        let mut layouts = gestures(&mut rng, &scenario, layout.clone(), 4, &mut failures);
        layouts.push(layout);
        for mut settled in layouts {
            settle_placements(&mut settled);
            for p in &settled {
                let again = reflow(
                    &settled,
                    &p.id,
                    p.bounds(),
                    &surface,
                    &cs,
                    Gesture::Move,
                    Budget::default(),
                );
                checked += 1;
                if again.status != Status::Valid || !same_geometry(&again.placements, &settled) {
                    failures.push(format!("reflowing {} in place changed the layout", p.id));
                }
            }
        }
        if !failures.is_empty() {
            broken.push((seed, failures));
        }
    }
    report("settled reflow", broken);
    assert!(checked >= SCENARIOS as usize, "{checked} reflows");
}

/// A layout as an edit document.
#[derive(Clone, Debug)]
struct Layout(Vec<Placement>);

impl Document for Layout {
    fn same(&self, other: &Self) -> bool {
        same_geometry(&self.0, &other.0)
    }
}

#[test]
fn undo_then_redo_returns_the_same_state() {
    let mut broken = Vec::new();
    let mut steps = 0;
    for seed in 0..SCENARIOS {
        let mut rng = Lcg::new(seed);
        let scenario = Scenario::new(&mut rng, "area", "w");
        let mut failures = Vec::new();
        let layout = scenario.fill(&mut rng, &mut failures);
        let mut edit = Transaction::new(Layout(layout.clone()));
        edit.begin();
        let mut states = vec![Layout(layout.clone())];
        for next in gestures(&mut rng, &scenario, layout, 6, &mut failures) {
            let next = Layout(next);
            let changed = !next.same(edit.draft());
            edit.pick_up().expect("a gesture opens");
            edit.preview(next.clone()).expect("a frame shows");
            edit.commit_gesture().expect("the gesture commits");
            if changed {
                states.push(next);
            }
        }
        // Each undo then redo at every depth returns to the same state.
        let depth = rng.int(0, states.len() as i64 - 1) as usize;
        for _ in 0..depth {
            assert!(edit.undo(), "seed {seed}: undo");
        }
        let at = &states[states.len() - 1 - depth];
        if !edit.draft().same(at) {
            failures.push(format!("{depth} undos did not return to that state"));
        }
        let (could_undo, could_redo) = (edit.can_undo(), edit.can_redo());
        if edit.undo() {
            edit.redo();
            if !edit.draft().same(at)
                || (edit.can_undo(), edit.can_redo()) != (could_undo, could_redo)
            {
                failures.push(format!("undo then redo at depth {depth} changed the state"));
            }
        }
        for _ in 0..depth {
            assert!(edit.redo(), "seed {seed}: redo");
        }
        if !edit.draft().same(states.last().expect("a state")) {
            failures.push("redoing every undo did not return to the last state".to_owned());
        }
        steps += states.len();
        if !failures.is_empty() {
            broken.push((seed, failures));
        }
    }
    report("undo then redo", broken);
    assert!(steps >= SCENARIOS as usize, "{steps} states");
}

#[test]
fn a_transfer_between_areas_conserves_the_widgets() {
    let mut broken = Vec::new();
    let mut accepted = 0;
    for seed in 0..SCENARIOS {
        let mut rng = Lcg::new(seed);
        let from = Scenario::new(&mut rng, "from", "a");
        let to = Scenario::new(&mut rng, "to", "b");
        let mut failures = Vec::new();
        let source = from.fill(&mut rng, &mut failures);
        let destination = to.fill(&mut rng, &mut failures);
        let board = Board::new().with(from.area.clone()).with(to.area.clone());
        let widgets: Vec<Widget> = from.widgets.iter().chain(&to.widgets).cloned().collect();
        for moving in &source {
            let widget = from
                .widgets
                .iter()
                .find(|w| w.id == moving.id)
                .expect("a widget of the source");
            let at = rng
                .chance(2)
                .then(|| (rng.number(0, 800), rng.number(0, 600)));
            let moved = board.transfer(
                "to",
                &destination,
                moving,
                widget,
                &widgets,
                to.size,
                to.expanded,
                at,
            );
            let Ok(next) = moved else { continue };
            accepted += 1;
            failures.extend(conserved(&destination, Some(&moving.id), &next));
            let cs = to.area.constraints(&widgets, &to.surface());
            failures.extend(layout_violations(&next, &to.surface(), &cs));
        }
        if !failures.is_empty() {
            broken.push((seed, failures));
        }
    }
    report("transfer", broken);
    assert!(accepted >= SCENARIOS as usize / 4, "{accepted} transfers");
}
