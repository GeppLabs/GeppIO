//! The area API of the GeppUI Board: per-area parameters, acceptance and budget refusals,
//! transfers between areas, feature toggles, and edit transactions with gesture reversal.
use geppui_board::{
    Area, Arrangement, Board, Bounds, Document, Features, Gesture, Inset, Pickup, Placement,
    Pointer, Refusal, ScrollAxis, Size, Status, Transaction, TransactionError, Widget,
    settle_placements, valid_layout,
};

fn widget(id: &str) -> Widget {
    Widget::new(id, Size::new(20.0, 20.0), Size::new(400.0, 400.0))
}

fn widgets(ids: &[&str]) -> Vec<Widget> {
    ids.iter().map(|id| widget(id)).collect()
}

fn at(id: &str, x: f64, y: f64, w: f64, h: f64) -> Placement {
    Placement::new(id, Bounds::new(x, y, w, h))
}

#[test]
fn areas_carry_their_own_parameters() {
    let area: Area = Area::new("tray", Arrangement::HorizontalStack)
        .with_gap(20.0)
        .with_inset(Inset::new(12.0, 10.0))
        .with_scroll(ScrollAxis::Horizontal)
        .with_budget(3);
    assert_eq!(area.inset, Inset::new(12.0, 10.0));
    assert_eq!(area.scroll, ScrollAxis::Horizontal);
    let surface = area.surface(300.0, 50.0, false);
    assert_eq!((surface.rules.gap, surface.rules.budget), (20.0, 3));
    // Defaults of a new area: the board's gap and budget.
    let plain: Area = Area::new("free", Arrangement::Free);
    assert_eq!(
        (plain.gap, plain.budget, plain.inset),
        (10.0, 16, Inset::default())
    );
    assert_eq!(plain.scroll, ScrollAxis::Both);

    // The gap is the area's clearance: 15px apart is valid with 10, not with 20.
    let ws = widgets(&["a", "b"]);
    let pair = [
        at("a", 0.0, 0.0, 50.0, 50.0),
        at("b", 65.0, 0.0, 50.0, 50.0),
    ];
    let free: Area = Area::new("free", Arrangement::Free);
    let wide: Area = Area::new("wide", Arrangement::Free).with_gap(20.0);
    assert!(free.valid(&pair, &free.surface(300.0, 200.0, false), &ws));
    assert!(!wide.valid(&pair, &wide.surface(300.0, 200.0, false), &ws));

    // The budget bounds a valid layout.
    let small: Area = Area::new("small", Arrangement::Free).with_budget(1);
    assert!(!small.valid(&pair, &small.surface(300.0, 200.0, false), &ws));

    // A reflow on a wide-gap area pushes the neighbour one gap away.
    let surface = wide.surface(300.0, 200.0, false);
    let cs = wide.constraints(&ws, &surface);
    let source = [
        at("a", 0.0, 0.0, 50.0, 50.0),
        at("b", 70.0, 0.0, 50.0, 50.0),
    ];
    let result = geppui_board::reflow(
        &source,
        "a",
        Bounds::new(0.0, 0.0, 80.0, 50.0),
        &surface,
        &cs,
        Gesture::Resize(geppui_board::Direction::E),
        geppui_board::Budget::default(),
    );
    assert_eq!(result.status, Status::Valid);
    assert_eq!(
        result.placements[1].bounds(),
        Bounds::new(100.0, 0.0, 50.0, 50.0)
    );
}

#[test]
fn stacks_fit_their_widgets_across() {
    let column: Area = Area::new("column", Arrangement::VerticalStack);
    let surface = column.surface(120.0, 300.0, false);
    let cs = column.constraints(&widgets(&["a"]), &surface);
    let c = cs.get("a").unwrap();
    assert_eq!(
        (c.min.width, c.max.width, c.resize_x),
        (120.0, 120.0, false)
    );
    assert_eq!(
        (c.min.height, c.max.height, c.resize_y),
        (20.0, 400.0, true)
    );
    // A minimum wider than the column never fits.
    let wide = Widget::new("w", Size::new(200.0, 20.0), Size::new(400.0, 400.0));
    let fitted = wide.fitted(Arrangement::VerticalStack, surface.size());
    assert!(fitted.min.width > fitted.max.width);
}

#[test]
fn the_budget_refuses_another_widget() {
    let area: Area = Area::new("pair", Arrangement::Free).with_budget(2);
    assert_eq!(area.admits(1, &widget("c")), Ok(()));
    assert_eq!(area.admits(2, &widget("c")), Err(Refusal::Full));
    let peers = [
        at("a", 0.0, 0.0, 50.0, 50.0),
        at("b", 100.0, 0.0, 50.0, 50.0),
    ];
    let arriving = at("c", 0.0, 0.0, 50.0, 50.0);
    let refused = area.receive(
        &peers,
        &arriving,
        &widget("c"),
        &widgets(&["a", "b"]),
        Size::new(400.0, 300.0),
        false,
        Some((200.0, 0.0)),
    );
    assert_eq!(refused, Err(Refusal::Full));
}

#[test]
fn the_acceptance_rule_refuses_with_its_reason() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Kind {
        Panel,
        Chart,
    }
    let rail: Area<Kind> = Area::new("rail", Arrangement::VerticalStack).accepting(|w| {
        if w.data == Kind::Panel {
            Ok(())
        } else {
            Err(format!("{} is not a panel", w.id))
        }
    });
    let chart = Widget::with_data(
        "chart",
        Size::new(20.0, 20.0),
        Size::new(400.0, 400.0),
        Kind::Chart,
    );
    let panel = Widget::with_data(
        "panel",
        Size::new(20.0, 20.0),
        Size::new(400.0, 400.0),
        Kind::Panel,
    );
    assert_eq!(rail.accepts(&panel), Ok(()));
    let reason = Refusal::Rejected("chart is not a panel".to_owned());
    assert_eq!(rail.accepts(&chart), Err(reason.clone()));
    assert_eq!(rail.admits(0, &chart), Err(reason.clone()));
    assert_eq!(reason.to_string(), "chart is not a panel");
    // A refused widget is not allowed in the solve, so a layout holding it is invalid.
    let surface = rail.surface(100.0, 300.0, false);
    let cs = rail.constraints(&[chart.clone(), panel.clone()], &surface);
    assert!(!cs.get("chart").unwrap().allowed && cs.get("panel").unwrap().allowed);
    assert!(!valid_layout(
        &[at("chart", 0.0, 0.0, 100.0, 50.0)],
        &surface,
        &cs
    ));
    assert!(valid_layout(
        &[at("panel", 0.0, 0.0, 100.0, 50.0)],
        &surface,
        &cs
    ));
}

#[test]
fn transfers_move_widgets_or_say_why_not() {
    let board: Board = Board::new()
        .with(Area::new("main", Arrangement::Free))
        .with(
            Area::new("side", Arrangement::VerticalStack).accepting(|w| {
                if w.min.width <= 100.0 {
                    Ok(())
                } else {
                    Err("too wide for the side".to_owned())
                }
            }),
        );
    let ws = widgets(&["a", "b"]);
    let arriving = at("b", 200.0, 0.0, 60.0, 40.0);
    // Into a vertical stack: x pinned at 0 with the stack's width, at the requested y.
    let peers = [at("a", 0.0, 0.0, 100.0, 50.0)];
    let moved = board
        .transfer(
            "side",
            &peers,
            &arriving,
            &ws[1],
            &ws,
            Size::new(100.0, 300.0),
            false,
            Some((40.0, 200.0)),
        )
        .expect("the stack accepts b");
    let b = moved.iter().find(|p| p.id == "b").unwrap();
    assert_eq!(b.bounds(), Bounds::new(0.0, 200.0, 100.0, 40.0));
    assert!(b.in_area);
    // Onto the peer: the solver makes room and the stack stays valid.
    let onto = board
        .transfer(
            "side",
            &peers,
            &arriving,
            &ws[1],
            &ws,
            Size::new(100.0, 300.0),
            false,
            None,
        )
        .expect("room below or above the peer");
    let side = board.area("side").unwrap();
    assert!(side.valid(&onto, &side.surface(100.0, 300.0, false), &ws));
    assert!(onto.iter().all(|p| p.x == 0.0 && p.width == 100.0));
    // The acceptance rule's reason.
    let wide = Widget::new("b", Size::new(150.0, 20.0), Size::new(400.0, 400.0));
    assert_eq!(
        board.transfer(
            "side",
            &peers,
            &arriving,
            &wide,
            &ws,
            Size::new(100.0, 300.0),
            false,
            None
        ),
        Err(Refusal::Rejected("too wide for the side".to_owned()))
    );
    // A destination smaller than the widget's minimum.
    let tall = Widget::new("b", Size::new(20.0, 250.0), Size::new(400.0, 400.0));
    assert_eq!(
        board.transfer(
            "main",
            &[],
            &arriving,
            &tall,
            &ws,
            Size::new(300.0, 200.0),
            false,
            None
        ),
        Err(Refusal::TooSmall)
    );
    // No room for the minimum among fixed peers.
    let full = [at("a", 0.0, 0.0, 300.0, 200.0)];
    let fixed = vec![widget("a").resizing(false, false), widget("b")];
    assert!(matches!(
        board.transfer(
            "main",
            &full,
            &arriving,
            &fixed[1],
            &fixed,
            Size::new(300.0, 200.0),
            false,
            None
        ),
        Err(Refusal::Blocked(_))
    ));
    assert_eq!(
        board.transfer(
            "nowhere",
            &peers,
            &arriving,
            &ws[1],
            &ws,
            Size::new(1.0, 1.0),
            false,
            None
        ),
        Err(Refusal::UnknownArea)
    );
}

/// Drags `a` 3px from a left-edge alignment with `b` and returns the frame.
fn snap_frame(features: Features) -> geppui_board::FrameSolution {
    let area: Area = Area::new("free", Arrangement::Free).with_features(features);
    let surface = area.surface(400.0, 400.0, false);
    let ws = widgets(&["a", "b"]);
    let scene = [
        at("a", 0.0, 200.0, 50.0, 50.0),
        at("b", 100.0, 0.0, 50.0, 50.0),
    ];
    area.frame(
        &scene,
        &scene[0],
        Gesture::Move,
        Pointer::at(97.0, -60.0),
        None,
        &surface,
        &ws,
    )
    .expect("a finite frame")
}

#[test]
fn toggles_turn_features_off() {
    let all = Features::of(Arrangement::Free);
    let snapped = snap_frame(all);
    assert_eq!(snapped.result.placements[0].x, 100.0);
    assert_eq!(snapped.guides.len(), 1);
    assert!(snapped.held.as_ref().is_some_and(|l| l.x.is_some()));

    // Guides off: the snap stays, its guide lines are not reported.
    let quiet = snap_frame(Features {
        alignment_guides: false,
        ..all
    });
    assert_eq!(quiet.result.placements[0].x, 100.0);
    assert!(quiet.guides.is_empty());

    // Snapping off: the request is solved as is.
    let free = snap_frame(Features {
        snapping: false,
        ..all
    });
    assert_eq!(free.result.placements[0].x, 97.0);
    assert!(free.guides.is_empty() && free.locks.x.is_none());

    // Reflow off: a request onto a neighbour is blocked and the neighbour never moves.
    let ws = widgets(&["a", "b"]);
    let scene = [
        at("a", 0.0, 0.0, 50.0, 50.0),
        at("b", 60.0, 0.0, 50.0, 50.0),
    ];
    let solve = |reflow: bool| {
        let area: Area = Area::new("free", Arrangement::Free).with_features(Features {
            reflow,
            snapping: false,
            ..all
        });
        let surface = area.surface(400.0, 400.0, false);
        area.frame(
            &scene,
            &scene[0],
            Gesture::Move,
            Pointer::at(30.0, 0.0),
            None,
            &surface,
            &ws,
        )
        .unwrap()
        .result
    };
    let pushed = solve(true);
    assert_eq!(pushed.status, Status::Valid);
    assert!(pushed.placements[1].x > 60.0);
    let blocked = solve(false);
    assert_eq!(blocked.status, Status::Blocked);
    assert_eq!(blocked.placements, scene);
    // Without reflow a request into free space is still accepted.
    let area: Area = Area::new("free", Arrangement::Free).with_features(Features {
        reflow: false,
        snapping: false,
        ..all
    });
    let surface = area.surface(400.0, 400.0, false);
    let clear = area
        .frame(
            &scene,
            &scene[0],
            Gesture::Move,
            Pointer::at(0.0, 100.0),
            None,
            &surface,
            &ws,
        )
        .unwrap()
        .result;
    assert_eq!(clear.status, Status::Valid);
    assert_eq!(
        clear.placements[0].bounds(),
        Bounds::new(0.0, 100.0, 50.0, 50.0)
    );

    // Horizontal expansion off: an expanded surface stays bounded.
    let limit = |expansion: bool| {
        let area: Area = Area::new("free", Arrangement::Free).with_features(Features {
            horizontal_expansion: expansion,
            ..all
        });
        geppui_board::policy::surface_limit(&area.surface(300.0, 200.0, true))
    };
    assert_eq!(limit(true).width, geppui_board::policy::MAX_COORDINATE);
    assert_eq!(limit(false), Size::new(300.0, 200.0));
}

#[test]
fn projection_follows_the_arrangement() {
    let ws = widgets(&["a", "b"]);
    let stored = [
        at("a", 0.0, 0.0, 100.0, 50.0),
        at("b", 0.0, 60.0, 100.0, 50.0),
    ];
    let column: Area = Area::new("column", Arrangement::VerticalStack);
    let shown = column.project(
        &stored,
        Size::new(100.0, 110.0),
        Size::new(140.0, 80.0),
        false,
        &ws,
    );
    assert!(shown.feasible);
    // Every widget takes the column width; the vertical geometry is kept.
    assert_eq!(
        shown.placements[1].bounds(),
        Bounds::new(0.0, 60.0, 140.0, 50.0)
    );
    assert_eq!(shown.world, Size::new(140.0, 110.0));
    // A free area scales the stored source into a smaller width, keeping the gap; at its
    // reference size it shows the stored geometry.
    let free: Area = Area::new("free", Arrangement::Free);
    let side = [
        at("a", 0.0, 0.0, 100.0, 50.0),
        at("b", 110.0, 0.0, 100.0, 50.0),
    ];
    let narrow = free.project(
        &side,
        Size::new(210.0, 50.0),
        Size::new(150.0, 50.0),
        false,
        &ws,
    );
    assert!(narrow.feasible);
    assert_eq!(
        narrow.placements[0].bounds(),
        Bounds::new(0.0, 0.0, 70.0, 50.0)
    );
    assert_eq!(
        narrow.placements[1].bounds(),
        Bounds::new(80.0, 0.0, 70.0, 50.0)
    );
    let stored = free.project(
        &side,
        Size::new(210.0, 50.0),
        Size::new(210.0, 50.0),
        false,
        &ws,
    );
    assert_eq!(stored.placements, side);
    // An expanded free area keeps its horizontal geometry.
    let wide = free.project(
        &side,
        Size::new(210.0, 50.0),
        Size::new(150.0, 50.0),
        true,
        &ws,
    );
    assert_eq!(wide.placements, side);
    assert_eq!(wide.world.width, 210.0);
}

/// A consumer document: the placements of one free area.
#[derive(Clone, Debug, PartialEq)]
struct Scene(Vec<Placement>);

impl Document for Scene {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

#[test]
fn transactions_undo_whole_intentions_and_reverse_gestures() {
    let area: Area = Area::new("free", Arrangement::Free);
    let surface = area.surface(400.0, 200.0, false);
    let ws = widgets(&["a", "b"]);
    let cs = area.constraints(&ws, &surface);
    let start = Scene(vec![
        at("a", 0.0, 0.0, 50.0, 50.0),
        at("b", 60.0, 0.0, 50.0, 50.0),
    ]);
    let mut tx = Transaction::new(start.clone());
    assert_eq!(tx.act(start.clone()), Err(TransactionError::NotEditing));
    tx.begin();
    assert!(tx.editing() && !tx.has_pending());

    // One gesture: pickup, frames solved from the starting scene, reversal, release.
    tx.pick_up().unwrap();
    assert_eq!(tx.act(start.clone()), Err(TransactionError::GestureActive));
    let mut pickup = Pickup::new(tx.draft().0.clone(), "a", Gesture::Move).unwrap();
    let features = area.features;
    for dx in [10.0, 25.0, 40.0] {
        let frame = pickup
            .frame(Pointer::at(dx, 0.0), &surface, &cs, features)
            .unwrap();
        assert_eq!(frame.result.status, Status::Valid);
        tx.preview(Scene(frame.result.placements)).unwrap();
    }
    assert!(tx.draft().0[1].x > 60.0, "the neighbour gave way");
    // Back at the origin: the starting scene, exactly.
    let back = pickup
        .frame(Pointer::at(0.0, 0.0), &surface, &cs, features)
        .unwrap();
    assert_eq!(back.result.placements, start.0);
    let frame = pickup
        .frame(Pointer::at(40.0, 0.0), &surface, &cs, features)
        .unwrap();
    let mut released = frame.result.placements;
    settle_placements(&mut released);
    tx.preview(Scene(released.clone())).unwrap();
    tx.commit_gesture().unwrap();
    assert!(tx.has_pending() && tx.can_undo());
    assert_eq!(tx.history().undo_len(), 1, "one gesture is one intention");

    // A cancelled gesture restores the state at pickup and records nothing.
    tx.pick_up().unwrap();
    let mut again = Pickup::new(tx.draft().0.clone(), "b", Gesture::Move).unwrap();
    let frame = again
        .frame(Pointer::at(0.0, 100.0), &surface, &cs, features)
        .unwrap();
    tx.preview(Scene(frame.result.placements)).unwrap();
    assert!(!tx.can_undo(), "no undo during a gesture");
    tx.cancel_gesture().unwrap();
    assert_eq!(tx.draft().0, released);
    assert_eq!(tx.history().undo_len(), 1);

    // Undo and redo move between whole intentions.
    let moved = tx.draft().clone();
    assert!(tx.undo());
    assert_eq!(tx.draft(), &start);
    assert!(tx.redo());
    assert_eq!(tx.draft(), &moved);
    // An intention that changes nothing is not recorded.
    tx.act(moved.clone()).unwrap();
    assert_eq!(tx.history().undo_len(), 1);

    // Save advances the checkpoint and the committed document; Cancel restores the
    // checkpoint.
    tx.save().unwrap();
    assert_eq!(tx.committed(), &moved);
    assert!(!tx.has_pending());
    tx.act(start.clone()).unwrap();
    tx.cancel();
    assert!(!tx.editing());
    assert_eq!(tx.draft(), &moved);
    assert_eq!(tx.committed(), &moved);
    assert_eq!(tx.commit_gesture(), Err(TransactionError::NoGesture));
}
