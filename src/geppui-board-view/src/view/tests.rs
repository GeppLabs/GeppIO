use geppui::{Metrics, Rect};
use geppui_board::{Direction, Gesture, Inset, Pointer, Refusal};

use super::*;
use crate::render::Press;
use crate::targets::{DropTarget, Held};
use crate::{DragKind, Preview};

/// A model of two areas that records its calls and applies a committed step's travel to its
/// frame. `refuse` makes transfers fail; area 1 holds the target `slot`, which takes the
/// widget when `takes` is set.
#[derive(Default)]
struct Fake {
    frames: Vec<WidgetFrame<u8>>,
    calls: Vec<String>,
    refuse: bool,
    takes: bool,
    /// The open gesture and its last preview's travel.
    open: Option<(Gesture, f64, f64)>,
}

impl BoardModel<u8> for Fake {
    fn frames(&self) -> Vec<WidgetFrame<u8>> {
        self.frames.clone()
    }
    fn pick_up(&mut self, id: &str, area: u8, gesture: Gesture) -> Result<Vec<u8>, Refusal> {
        self.calls
            .push(format!("pick_up {id} {area} {}", gesture.name()));
        self.open = Some((gesture, 0.0, 0.0));
        Ok(vec![0, 1])
    }
    fn preview(&mut self, id: &str, _: u8, g: Gesture, p: Pointer) -> Option<Preview> {
        self.calls
            .push(format!("preview {id} {} {} {}", p.dx, p.dy, p.over_origin));
        self.open = Some((g, p.dx, p.dy));
        Some(Preview::default())
    }
    fn commit(&mut self) -> Result<(), Refusal> {
        self.calls.push("commit".into());
        if let Some((g, dx, dy)) = self.open.take() {
            let r = &mut self.frames[0].rect;
            match g {
                Gesture::Resize(_) => (r.w, r.h) = (r.w + dx as f32, r.h + dy as f32),
                _ => (r.x, r.y) = (r.x + dx as f32, r.y + dy as f32),
            }
        }
        Ok(())
    }
    fn transfer(&mut self, to: u8, at: (f64, f64)) -> Result<(), Refusal> {
        self.calls.push(format!("transfer {to} {} {}", at.0, at.1));
        self.open = None;
        if self.refuse {
            return Err(Refusal::Rejected("no".into()));
        }
        self.frames[0].area = to;
        Ok(())
    }
    fn cancel(&mut self) {
        self.calls.push("cancel".into());
        self.open = None;
    }
    fn targets(&self, area: u8) -> Vec<DropTarget> {
        if area != 1 {
            return Vec::new();
        }
        vec![DropTarget {
            id: "slot".into(),
            rect: Rect::new(100.0, 100.0, 80.0, 60.0),
        }]
    }
    fn accepts(&mut self, target: &str, held: &Held<'_, u8>) -> bool {
        self.calls.push(format!("accepts {target} {}", held.id));
        self.takes
    }
    fn drop_on(&mut self, target: &str, held: &Held<'_, u8>) -> Result<(), Refusal> {
        self.calls.push(format!("drop_on {target} {}", held.id));
        if !self.takes {
            return Err(Refusal::Rejected("not here".into()));
        }
        self.frames[0].area = 1;
        self.frames[0].rect = Rect::new(100.0, 100.0, 80.0, 60.0);
        Ok(())
    }
}

fn areas() -> Vec<AreaView<u8>> {
    let area = |key, x| AreaView {
        key,
        port: Rect::new(x, 0.0, 200.0, 200.0),
        inset: Inset::default(),
        handle: None,
        edge_x: None,
        edge_y: None,
    };
    vec![area(0, 0.0), area(1, 300.0)]
}

fn fake() -> Fake {
    Fake {
        frames: vec![WidgetFrame {
            id: "a".into(),
            area: 0,
            rect: Rect::new(10.0, 10.0, 50.0, 40.0),
        }],
        ..Default::default()
    }
}

fn press(kind: DragKind, handle: bool) -> Press {
    Press {
        id: "a".into(),
        kind,
        handle,
    }
}

fn scene(areas: &[AreaView<u8>], reduced: bool) -> Scene<'_, u8> {
    Scene {
        areas,
        m: Metrics::default(),
        now: 0.0,
        reduced,
    }
}

#[test]
fn a_move_lifts_previews_and_transfers() {
    let areas = areas();
    let scene = scene(&areas, false);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    assert!(
        view.press(
            &press(DragKind::Move, false),
            (20.0, 15.0),
            &scene,
            &mut model
        )
        .is_empty()
    );
    assert!(
        view.pointer_move((22.0, 15.0), true, &scene, &mut model)
            .is_empty()
    );
    let lifted = view.pointer_move((25.0, 15.0), true, &scene, &mut model);
    assert_eq!(
        lifted[0],
        BoardEvent::Started {
            id: "a".into(),
            gesture: Gesture::Move
        }
    );
    // Over the other area: no snapping (the pointer is not over its origin).
    view.pointer_move((320.0, 30.0), true, &scene, &mut model);
    assert_eq!(view.zones.over(), Some(1));
    let released = view.release((320.0, 30.0), &scene, &mut model);
    assert_eq!(
        released,
        vec![BoardEvent::Transferred {
            id: "a".into(),
            to: 1
        }]
    );
    assert_eq!(
        model.calls,
        [
            "pick_up a 0 move",
            "preview a 5 0 true",
            "preview a 300 15 false",
            "transfer 1 20 30",
        ]
    );
    // The picture flies to the frame's new window rectangle, which stays hidden meanwhile.
    let flight = view.flight.as_ref().expect("a flight");
    assert_eq!(flight.widget.as_deref(), Some("a"));
    assert_eq!(flight.data, Some(1));
    assert_eq!(flight.tween.to, Rect::new(310.0, 10.0, 50.0, 40.0));
    assert!(view.busy());
    assert_eq!(
        view.announcement(),
        Some(&Announcement::Transferred {
            widget: "a".into(),
            area: 1,
            rect: Rect::new(10.0, 10.0, 50.0, 40.0)
        })
    );
    view.settle(240.0);
    assert!(!view.busy());
}

#[test]
fn refusals_restore_and_clicks_stay_clicks() {
    let areas = areas();
    let scene = scene(&areas, true);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    model.refuse = true;
    view.press(
        &press(DragKind::Move, false),
        (20.0, 15.0),
        &scene,
        &mut model,
    );
    view.pointer_move((320.0, 30.0), true, &scene, &mut model);
    let released = view.release((320.0, 30.0), &scene, &mut model);
    assert_eq!(
        released,
        vec![BoardEvent::Refused {
            id: "a".into(),
            refusal: Refusal::Rejected("no".into())
        }]
    );
    assert_eq!(view.blocked.as_deref(), Some("a"));
    assert!(matches!(
        view.announcement(),
        Some(Announcement::Refused { .. })
    ));
    // Reduced motion: no flight.
    assert!(view.flight.is_none());
    // A short press on the grip is a click; no gesture reaches the model.
    model.calls.clear();
    view.press(
        &press(DragKind::Move, true),
        (20.0, 15.0),
        &scene,
        &mut model,
    );
    view.pointer_move((21.0, 16.0), true, &scene, &mut model);
    let clicked = view.release((21.0, 16.0), &scene, &mut model);
    assert_eq!(clicked, vec![BoardEvent::Clicked { id: "a".into() }]);
    assert!(model.calls.is_empty());
    // A button released outside the window cancels a live gesture.
    view.press(
        &press(DragKind::Resize(Direction::Se), false),
        (60.0, 50.0),
        &scene,
        &mut model,
    );
    let cancelled = view.pointer_move((70.0, 60.0), false, &scene, &mut model);
    assert_eq!(cancelled, vec![BoardEvent::Cancelled { id: "a".into() }]);
    assert_eq!(model.calls, ["pick_up a 0 se", "cancel"]);
    assert_eq!(
        view.announcement(),
        Some(&Announcement::Cancelled { widget: "a".into() })
    );
}

#[test]
fn arrow_keys_step_one_intention_without_snapping() {
    let areas = areas();
    let scene = scene(&areas, false);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    let events = view.step(
        &press(DragKind::Move, true),
        (10.0, 0.0),
        &scene,
        &mut model,
    );
    assert_eq!(events, Some(vec![BoardEvent::Committed { id: "a".into() }]));
    assert_eq!(
        model.calls,
        ["pick_up a 0 move", "preview a 10 0 false", "commit"]
    );
    assert_eq!(view.selected.as_deref(), Some("a"));
    // The announcement carries the rectangle the model settled on.
    assert_eq!(
        view.announcement(),
        Some(&Announcement::Moved {
            widget: "a".into(),
            area: 0,
            rect: Rect::new(20.0, 10.0, 50.0, 40.0)
        })
    );
    view.step(
        &press(DragKind::Resize(Direction::Se), false),
        (0.0, 5.0),
        &scene,
        &mut model,
    );
    assert_eq!(
        view.announcement(),
        Some(&Announcement::Resized {
            widget: "a".into(),
            area: 0,
            rect: Rect::new(20.0, 10.0, 50.0, 45.0)
        })
    );
}

#[test]
fn edit_mode_gates_gestures_and_leaving_it_cancels_one() {
    let areas = areas();
    let scene = scene(&areas, true);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    assert!(view.editing());
    assert!(view.set_editing(false, &scene, &mut model).is_empty());
    let resize = press(DragKind::Resize(Direction::Se), false);
    assert!(
        view.press(&resize, (60.0, 50.0), &scene, &mut model)
            .is_empty()
    );
    assert!(view.drag.is_none());
    assert_eq!(view.step(&resize, (1.0, 0.0), &scene, &mut model), None);
    assert!(model.calls.is_empty(), "nothing reached the model");
    view.set_editing(true, &scene, &mut model);
    let started = view.press(&resize, (60.0, 50.0), &scene, &mut model);
    assert!(matches!(started[..], [BoardEvent::Started { .. }]));
    view.pointer_move((70.0, 50.0), true, &scene, &mut model);
    // Leaving edit mode cancels the resize through the model and forgets the frame states.
    let left = view.set_editing(false, &scene, &mut model);
    assert_eq!(left, vec![BoardEvent::Cancelled { id: "a".into() }]);
    assert_eq!(model.calls.last().map(String::as_str), Some("cancel"));
    assert!(view.drag.is_none() && view.selected.is_none() && view.announcement().is_none());
    assert_eq!(model.frames[0].rect, Rect::new(10.0, 10.0, 50.0, 40.0));
}

#[test]
fn a_move_released_over_a_target_drops_there() {
    let areas = areas();
    let scene = scene(&areas, false);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    model.takes = true;
    view.press(
        &press(DragKind::Move, false),
        (20.0, 15.0),
        &scene,
        &mut model,
    );
    view.pointer_move((30.0, 15.0), true, &scene, &mut model);
    assert_eq!(view.target(), None);
    // Into the slot of area 1 (window 400..480 x 100..160): the model is asked once.
    view.pointer_move((410.0, 110.0), true, &scene, &mut model);
    view.pointer_move((420.0, 120.0), true, &scene, &mut model);
    assert_eq!(view.target(), Some(("slot", true)));
    let asked = model
        .calls
        .iter()
        .filter(|c| c.starts_with("accepts"))
        .count();
    assert_eq!(asked, 1);
    let released = view.release((420.0, 120.0), &scene, &mut model);
    assert_eq!(
        released,
        vec![BoardEvent::Dropped {
            id: "a".into(),
            target: "slot".into()
        }]
    );
    // The move is closed without a change first, then the widget is dropped.
    assert_eq!(
        model.calls[model.calls.len() - 2..],
        ["cancel".to_owned(), "drop_on slot a".to_owned()]
    );
    assert_eq!(
        view.announcement(),
        Some(&Announcement::Dropped {
            widget: "a".into(),
            target: "slot".into()
        })
    );
    let flight = view.flight.as_ref().expect("a flight");
    assert_eq!(flight.tween.to, Rect::new(400.0, 100.0, 80.0, 60.0));
    // Leaving the target forgets it.
    view.settle(1000.0);
    view.press(
        &press(DragKind::Move, false),
        (410.0, 110.0),
        &scene,
        &mut model,
    );
    view.pointer_move((420.0, 120.0), true, &scene, &mut model);
    assert_eq!(view.target(), Some(("slot", true)));
    view.pointer_move((310.0, 10.0), true, &scene, &mut model);
    assert_eq!(view.target(), None);
}

#[test]
fn a_target_that_refuses_sends_the_widget_back() {
    let areas = areas();
    let scene = scene(&areas, false);
    let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
    view.press(
        &press(DragKind::Move, false),
        (20.0, 15.0),
        &scene,
        &mut model,
    );
    view.pointer_move((420.0, 120.0), true, &scene, &mut model);
    assert_eq!(view.target(), Some(("slot", false)));
    let released = view.release((420.0, 120.0), &scene, &mut model);
    assert_eq!(
        released,
        vec![BoardEvent::Refused {
            id: "a".into(),
            refusal: Refusal::Rejected("not here".into())
        }]
    );
    assert_eq!(model.frames[0].area, 0);
    // Back to where the frame was.
    let flight = view.flight.as_ref().expect("a flight");
    assert_eq!(flight.tween.to, Rect::new(10.0, 10.0, 50.0, 40.0));
    assert_eq!(flight.data, Some(0));
    // A resize never looks for targets.
    view.settle(1000.0);
    model.calls.clear();
    view.press(
        &press(DragKind::Resize(Direction::Se), false),
        (60.0, 50.0),
        &scene,
        &mut model,
    );
    view.pointer_move((420.0, 120.0), true, &scene, &mut model);
    assert_eq!(view.target(), None);
    assert!(!model.calls.iter().any(|c| c.starts_with("accepts")));
}
