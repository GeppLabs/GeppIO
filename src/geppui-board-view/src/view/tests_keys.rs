//! Keyboard gestures over the recording model of `tests`.
use geppui::Rect;
use geppui_board::Direction;

use super::tests::{areas, fake, press, scene};
use super::*;
use crate::{DragKind, KeyInput};

fn step(x: f64, y: f64) -> KeyInput {
    KeyInput::Step { x, y, far: false }
}

#[test]
fn a_held_key_is_one_gesture_committed_when_it_comes_up() {
    let areas = areas();
    let scene = scene(&areas, true);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    let moving = press(DragKind::Move, true);
    // Three steps of the area's step (10 px), each one more frame from the scene at pickup.
    for _ in 0..3 {
        let events = view.key(&moving, step(1.0, 0.0), &scene, &mut model);
        assert_eq!(
            events,
            Some(vec![BoardEvent::Preview {
                id: "a".into(),
                blocked: false
            }])
        );
        assert!(view.busy());
    }
    assert_eq!(view.keys_on(), Some("a"));
    assert_eq!(
        model.calls,
        [
            "pick_up a 0 move",
            "preview a 10 0 false",
            "preview a 20 0 false",
            "preview a 30 0 false"
        ]
    );
    let ended = view.key(&moving, KeyInput::End, &scene, &mut model);
    assert_eq!(ended, Some(vec![BoardEvent::Committed { id: "a".into() }]));
    assert_eq!(model.calls.last().map(String::as_str), Some("commit"));
    assert!(!view.busy());
    assert_eq!(
        view.announcement(),
        Some(&Announcement::Moved {
            widget: "a".into(),
            area: 0,
            rect: Rect::new(40.0, 10.0, 50.0, 40.0)
        })
    );
    // A long step is five steps; a resize moves the edge the frame offers.
    let far = KeyInput::Step {
        x: 0.0,
        y: 1.0,
        far: true,
    };
    view.key(&moving, far, &scene, &mut model);
    view.key(&moving, KeyInput::End, &scene, &mut model);
    assert_eq!(model.frames[0].rect, Rect::new(40.0, 60.0, 50.0, 40.0));
    let wider = press(DragKind::Resize(Direction::E), false);
    view.key(&wider, step(1.0, 0.0), &scene, &mut model);
    view.key(&wider, KeyInput::End, &scene, &mut model);
    assert_eq!(model.frames[0].rect, Rect::new(40.0, 60.0, 60.0, 40.0));
    assert!(matches!(
        view.announcement(),
        Some(Announcement::Resized { .. })
    ));
}

#[test]
fn a_key_that_changes_nothing_emits_nothing_and_commits_nothing() {
    let areas = areas();
    let scene = scene(&areas, true);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    let moving = press(DragKind::Move, true);
    // Past the neighbour 40 px to the right: the solve is blocked and nothing changes.
    let blocked = KeyInput::Step {
        x: 1.0,
        y: 0.0,
        far: true,
    };
    assert_eq!(
        view.key(&moving, blocked, &scene, &mut model),
        Some(Vec::new())
    );
    // The model's gesture closed again at once: nothing stays picked up.
    assert_eq!(
        model.calls,
        ["pick_up a 0 move", "preview a 50 0 false", "cancel"]
    );
    assert_eq!(
        view.key(&moving, KeyInput::End, &scene, &mut model),
        Some(Vec::new())
    );
    assert_eq!(model.calls.len(), 3, "no commit");
    // A step along no axis asks nothing.
    assert_eq!(
        view.key(&moving, step(0.0, 0.0), &scene, &mut model),
        Some(Vec::new())
    );
    view.key(&moving, KeyInput::End, &scene, &mut model);
    assert_eq!(model.calls.len(), 3);
    // An Escape with no keyboard gesture is not the board's.
    assert_eq!(
        view.key(&moving, KeyInput::Cancel, &scene, &mut model),
        None
    );
}

#[test]
fn escape_restores_the_scene_and_the_held_key_waits_to_come_up() {
    let areas = areas();
    let scene = scene(&areas, true);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    let moving = press(DragKind::Move, true);
    view.key(&moving, step(1.0, 0.0), &scene, &mut model);
    assert_eq!(model.frames[0].rect.x, 20.0);
    let cancelled = view.key(&moving, KeyInput::Cancel, &scene, &mut model);
    assert_eq!(
        cancelled,
        Some(vec![BoardEvent::Cancelled { id: "a".into() }])
    );
    assert_eq!(model.frames[0].rect.x, 10.0);
    assert_eq!(
        view.announcement(),
        Some(&Announcement::Cancelled { widget: "a".into() })
    );
    // The held key repeats: nothing happens until it comes up.
    let calls = model.calls.len();
    assert_eq!(
        view.key(&moving, step(1.0, 0.0), &scene, &mut model),
        Some(Vec::new())
    );
    assert_eq!(
        view.key(&moving, KeyInput::Cancel, &scene, &mut model),
        Some(Vec::new())
    );
    assert_eq!(
        view.key(&moving, KeyInput::End, &scene, &mut model),
        Some(Vec::new())
    );
    assert_eq!(model.calls.len(), calls);
    // The next press is a new gesture.
    view.key(&moving, step(1.0, 0.0), &scene, &mut model);
    assert_eq!(model.frames[0].rect.x, 20.0);
}

#[test]
fn another_gesture_ends_the_keyboard_one_first() {
    let areas = areas();
    let scene = scene(&areas, true);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    let moving = press(DragKind::Move, true);
    view.key(&moving, step(0.0, 1.0), &scene, &mut model);
    // Another kind of key: the move is committed, then the resize starts.
    let taller = press(DragKind::Resize(Direction::S), false);
    let events = view.key(&taller, step(0.0, 1.0), &scene, &mut model);
    assert_eq!(
        events,
        Some(vec![
            BoardEvent::Committed { id: "a".into() },
            BoardEvent::Preview {
                id: "a".into(),
                blocked: false
            }
        ])
    );
    // A pointer press ends it too.
    let events = view.press(&moving, (30.0, 30.0), &scene, &mut model);
    assert_eq!(events, vec![BoardEvent::Committed { id: "a".into() }]);
    assert_eq!(model.frames[0].rect, Rect::new(10.0, 20.0, 50.0, 50.0));
    view.release((30.0, 30.0), &scene, &mut model);
    // A cancel from outside the keys (a window blur) forgets the gesture.
    view.key(&moving, step(1.0, 0.0), &scene, &mut model);
    let events = view.cancel(&scene, &mut model);
    assert_eq!(events, vec![BoardEvent::Cancelled { id: "a".into() }]);
    assert!(!view.busy() && view.keys_on().is_none());
    assert_eq!(model.frames[0].rect, Rect::new(10.0, 20.0, 50.0, 50.0));
}

#[test]
fn in_a_stack_placed_at_release_a_move_goes_place_by_place() {
    let areas = areas();
    let scene = scene(&areas, true);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    model.stack = true;
    let frame = |id: &str, y| WidgetFrame {
        id: id.into(),
        area: 1,
        rect: Rect::new(0.0, y, 100.0, 50.0),
    };
    model.frames = vec![frame("a", 60.0), frame("b", 0.0), frame("c", 120.0)];
    let moving = press(DragKind::Move, true);
    // Left and right do not go along a vertical stack.
    assert_eq!(
        view.key(&moving, step(1.0, 0.0), &scene, &mut model),
        Some(Vec::new())
    );
    // Down: after `c`, at the end of the stack; the insertion line shows there.
    let down = view.key(&moving, step(0.0, 1.0), &scene, &mut model);
    assert_eq!(down.map(|e| e.len()), Some(1));
    assert_eq!(view.insertion, Some((1, 170.0)));
    // Already at the end: nothing changes.
    assert_eq!(
        view.key(&moving, step(0.0, 1.0), &scene, &mut model),
        Some(Vec::new())
    );
    let ended = view.key(&moving, KeyInput::End, &scene, &mut model);
    assert_eq!(
        ended,
        Some(vec![BoardEvent::Transferred {
            id: "a".into(),
            to: 1
        }])
    );
    assert_eq!(view.insertion, None);
    assert_eq!(
        model.calls.last().map(String::as_str),
        Some("transfer 1 0 170")
    );
    assert_eq!(model.frames[0].rect.y, 170.0);
    // Up then down again: back at its own place, nothing is placed.
    model.calls.clear();
    view.key(&moving, step(0.0, -1.0), &scene, &mut model);
    view.key(&moving, step(0.0, 1.0), &scene, &mut model);
    assert_eq!(
        view.key(&moving, KeyInput::End, &scene, &mut model),
        Some(Vec::new())
    );
    assert_eq!(model.calls, ["pick_up a 1 move", "cancel"]);
}
