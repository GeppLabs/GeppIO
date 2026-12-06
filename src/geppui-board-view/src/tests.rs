//! The component in a test window, driven by automation id: frames through the consumer's
//! content, edit mode, element ids, and pointer gestures whose results are the pure
//! engine's.
use std::{cell::RefCell, rc::Rc};

use geppui::Rect;
use geppui::testing::ViewTest;
use geppui_board::{
    Area, Arrangement, Bounds, Direction, Document, Gesture, Inset, Pickup, Placement, Pointer,
    Refusal, Size, Status, Surface, Transaction, Widget,
};
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    MouseUpEvent, ParentElement, Render, Styled, TestAppContext, WeakEntity, Window, div, px,
};

use crate::{
    AreaView, BoardIds, BoardModel, BoardView, Chrome, FrameState, Grip, KeyboardChrome, Preview,
    Scene, Shown, WidgetContent, WidgetFrame,
};

/// The same widget's edit chrome on two boards of one window.
struct TwoBoards;

impl Render for TwoBoards {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = geppui::metrics(window, cx);
        let t = geppui::theme(cx);
        let chrome = || Chrome {
            id: "notes".into(),
            heading: 30.0,
            zones: vec![Direction::E],
            grip: Some(crate::Grip {
                group: "notes-frame".into(),
                icon: "squares-2x2".into(),
            }),
            zone_title: Rc::new(|_| "Resize".into()),
            on_press: Rc::new(|_, _, _, _| {}),
            keyboard: None,
        };
        let mut root = div().size_full().flex();
        for board in ["left", "right"] {
            let chrome = crate::chrome_in(board, chrome(), m, &t, window, cx);
            root = root.child(div().relative().w(px(200.0)).h(px(120.0)).children(chrome));
        }
        root
    }
}

#[gpui::test]
fn two_boards_in_one_window_never_share_an_element_id(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (480.0, 200.0), |_, _| TwoBoards);
    let ids: Vec<String> = view.elements().iter().map(|e| e.id.to_string()).collect();
    for board in ["left", "right"] {
        for part in ["heading-notes", "resize-notes-e", "grip-notes"] {
            let id = format!("{board}-{part}");
            assert_eq!(ids.iter().filter(|i| **i == id).count(), 1, "{id} once");
        }
    }
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "no id twice: {ids:?}");
}

/// The edited document: the placements of one free area.
#[derive(Clone, Debug, PartialEq)]
struct Doc(Vec<Placement>);

impl Document for Doc {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

/// The free area's container (window CSS px) and inset.
const CONTAINER: (f64, f64, f64, f64) = (20.0, 20.0, 420.0, 320.0);
const INSET: Inset = Inset::new(10.0, 10.0);

fn area() -> Area {
    Area::new("free", Arrangement::Free)
        .with_gap(12.0)
        .with_inset(INSET)
}

fn widgets() -> Vec<Widget> {
    let w = |id: &str| Widget::new(id, Size::new(60.0, 40.0), Size::new(300.0, 200.0));
    vec![w("a"), w("b")]
}

fn start() -> Vec<Placement> {
    vec![
        Placement::new("a", Bounds::new(0.0, 0.0, 120.0, 80.0)),
        Placement::new("b", Bounds::new(200.0, 0.0, 120.0, 80.0)),
    ]
}

fn surface() -> Surface {
    let (_, _, w, h) = CONTAINER;
    area().surface(w - 2.0 * INSET.x, h - 2.0 * INSET.y, false)
}

/// The model seam over a `Transaction` of [`Doc`], solving every frame with the engine.
struct Engine {
    tx: Transaction<Doc>,
    held: Option<Pickup>,
}

impl Engine {
    fn new() -> Self {
        let mut tx = Transaction::new(Doc(start()));
        tx.begin();
        Self { tx, held: None }
    }
}

impl BoardModel<u8> for Engine {
    fn frames(&self) -> Vec<WidgetFrame<u8>> {
        self.tx
            .draft()
            .0
            .iter()
            .map(|p| WidgetFrame {
                id: p.id.clone(),
                area: 0,
                rect: Rect::new(p.x as f32, p.y as f32, p.width as f32, p.height as f32),
            })
            .collect()
    }
    fn pick_up(&mut self, id: &str, _: u8, gesture: Gesture) -> Result<Vec<u8>, Refusal> {
        let pickup = Pickup::new(self.tx.draft().0.clone(), id, gesture).ok_or(Refusal::Invalid)?;
        self.tx.pick_up().map_err(|_| Refusal::Invalid)?;
        self.held = Some(pickup);
        Ok(vec![0])
    }
    fn preview(&mut self, _: &str, _: u8, _: Gesture, pointer: Pointer) -> Option<Preview> {
        let (area, surface) = (area(), surface());
        let cs = area.constraints(&widgets(), &surface);
        let solved = self
            .held
            .as_mut()?
            .frame(pointer, &surface, &cs, area.features)?;
        let blocked = solved.result.status != Status::Valid;
        if !blocked {
            let _ = self.tx.preview(Doc(solved.result.placements));
        }
        Some(Preview {
            blocked,
            guides: solved.guides,
        })
    }
    fn commit(&mut self) -> Result<(), Refusal> {
        self.held = None;
        self.tx.commit_gesture().map_err(|_| Refusal::Invalid)
    }
    fn transfer(&mut self, _: u8, _: (f64, f64)) -> Result<(), Refusal> {
        self.cancel();
        Err(Refusal::UnknownArea)
    }
    fn cancel(&mut self) {
        self.held = None;
        let _ = self.tx.cancel_gesture();
    }
}

/// What the engine solves for `id`'s `gesture` over the pointer frames `path` (over its own
/// area, as a pointer drag is), on its own: the last valid frame's scene.
fn solved_by_the_engine(id: &str, gesture: Gesture, path: &[(f32, f32)]) -> Vec<Placement> {
    solved(id, gesture, path, true)
}

/// [`solved_by_the_engine`] for keyboard steps, which never snap.
fn solved_by_keys(id: &str, gesture: Gesture, path: &[(f32, f32)]) -> Vec<Placement> {
    solved(id, gesture, path, false)
}

fn solved(id: &str, gesture: Gesture, path: &[(f32, f32)], snap: bool) -> Vec<Placement> {
    let (area, surface) = (area(), surface());
    let cs = area.constraints(&widgets(), &surface);
    let mut pickup = Pickup::new(start(), id, gesture).expect("a placed widget");
    let mut scene = start();
    for (dx, dy) in path {
        let pointer = Pointer {
            dx: *dx as f64,
            dy: *dy as f64,
            over_origin: snap,
        };
        if let Some(solved) = pickup.frame(pointer, &surface, &cs, area.features)
            && solved.result.status == Status::Valid
        {
            scene = solved.result.placements;
        }
    }
    scene
}

/// A host drawing one board over [`Engine`]: frames through [`Content`], pointer moves and
/// releases anywhere in the window.
struct Host {
    view: BoardView<u8>,
    model: Engine,
    areas: Vec<AreaView<u8>>,
    /// The frame states the content was asked to frame, last render.
    states: Rc<RefCell<Vec<(String, FrameState)>>>,
    /// How many times the host was drawn.
    renders: usize,
}

impl Host {
    fn new() -> Self {
        Self {
            view: BoardView::new("board", [0]),
            model: Engine::new(),
            areas: vec![AreaView::of(0, &area(), CONTAINER)],
            states: Rc::default(),
            renders: 0,
        }
    }
    fn set_editing(&mut self, editing: bool, cx: &App) {
        let scene = scene_of(&self.areas, cx);
        self.view.set_editing(editing, &scene, &mut self.model);
    }
}

/// The frame the host's gestures run in, at the test window's metrics and reduced motion.
fn scene_of<'a>(areas: &'a [AreaView<u8>], cx: &App) -> Scene<'a, u8> {
    Scene {
        areas,
        m: geppui::Metrics::default(),
        now: geppui::now(cx),
        reduced: true,
    }
}

/// The consumer's content: a named box per widget inside a bordered frame, and as chrome a
/// heading, three resize zones and a grip that is the widget's keyboard handle.
struct Content {
    host: WeakEntity<Host>,
    states: Rc<RefCell<Vec<(String, FrameState)>>>,
    ids: BoardIds,
}

impl WidgetContent<u8> for Content {
    fn content(&mut self, shown: &Shown<u8>, _: &mut Window, _: &mut App) -> AnyElement {
        div()
            .id(format!("content-{}", shown.id))
            .size_full()
            .into_any_element()
    }
    fn frame(
        &mut self,
        shown: &Shown<u8>,
        content: AnyElement,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        self.states
            .borrow_mut()
            .push((shown.id.clone(), shown.state));
        div()
            .size_full()
            .border_1()
            .child(content)
            .into_any_element()
    }
    fn chrome(&mut self, shown: &Shown<u8>) -> Option<Chrome> {
        let (host, keys) = (self.host.clone(), self.host.clone());
        Some(Chrome {
            id: shown.id.clone(),
            heading: 30.0,
            zones: vec![Direction::E, Direction::S, Direction::Se],
            grip: Some(Grip {
                group: self.ids.group(&shown.id),
                icon: "squares-2x2".into(),
            }),
            zone_title: Rc::new(|_| "Resize".into()),
            on_press: Rc::new(move |press, e, _, cx| {
                let press = press.clone();
                let pos = (f32::from(e.position.x), f32::from(e.position.y));
                let _ = host.update(cx, |host, cx| {
                    let scene = scene_of(&host.areas, cx);
                    host.view.press(&press, pos, &scene, &mut host.model);
                    cx.notify();
                });
            }),
            keyboard: Some(KeyboardChrome {
                on_key: Rc::new(move |press, input, _, cx| {
                    keys.update(cx, |host, cx| {
                        let scene = scene_of(&host.areas, cx);
                        let taken = host.view.key(press, input, &scene, &mut host.model);
                        if taken.as_ref().is_some_and(|events| !events.is_empty()) {
                            cx.notify();
                        }
                        taken.is_some()
                    })
                    .unwrap_or(false)
                }),
                grip_label: format!("Move {}", shown.id).into(),
                description: None,
            }),
        })
    }
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        self.states.borrow_mut().clear();
        let mut content = Content {
            host: cx.entity().downgrade(),
            states: self.states.clone(),
            ids: self.view.ids().clone(),
        };
        let frames = self.model.frames();
        let port = self.areas[0].port;
        let scene = scene_of(&self.areas, cx);
        let shown = self
            .view
            .frames(0, &scene, &frames, &mut content, window, cx);
        let overlays = self
            .view
            .overlays(&scene, (640.0, 400.0), None, &mut content, window, cx);
        div()
            .id("root")
            .size_full()
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                let pos = (f32::from(e.position.x), f32::from(e.position.y));
                let pressed = e.pressed_button == Some(MouseButton::Left);
                let scene = scene_of(&this.areas, cx);
                this.view
                    .pointer_move(pos, pressed, &scene, &mut this.model);
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, cx| {
                    let pos = (f32::from(e.position.x), f32::from(e.position.y));
                    let scene = scene_of(&this.areas, cx);
                    this.view.release(pos, &scene, &mut this.model);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(port.x))
                    .top(px(port.y))
                    .w(px(port.w))
                    .h(px(port.h))
                    .children(shown),
            )
            .children(overlays.under)
            .children(overlays.over)
    }
}

#[gpui::test]
fn frames_show_the_consumers_content_and_chrome_only_in_edit_mode(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (640.0, 400.0), |_, _| Host::new());
    for id in [
        "board-frame-a",
        "board-heading-a",
        "board-resize-a-e",
        "board-resize-a-se",
        "board-frame-b",
    ] {
        assert!(view.exists(id), "{id}");
    }
    let states = view.read(|host, _| host.states.borrow().clone());
    assert_eq!(states.len(), 2);
    assert!(states.iter().all(|(_, s)| s.editing && !s.hidden));
    view.update(|host, _, cx| {
        host.set_editing(false, cx);
        cx.notify();
    });
    assert!(view.exists("board-frame-a") && view.exists("board-frame-b"));
    assert!(!view.exists("board-heading-a") && !view.exists("board-resize-a-se"));
    let states = view.read(|host, _| host.states.borrow().clone());
    assert!(states.iter().all(|(_, s)| !s.editing));
    // Outside edit mode the board takes no gesture.
    let before = view.read(|host, _| host.model.tx.draft().clone());
    view.drag("board-frame-a", &[(20.0, 10.0), (40.0, 20.0)]);
    assert_eq!(view.read(|host, _| host.model.tx.draft().clone()), before);
}

#[gpui::test]
fn a_pointer_move_lands_where_the_engine_solves_it(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (640.0, 400.0), |_, _| Host::new());
    let path = [(23.0, 11.0), (47.0, 33.0)];
    view.drag("board-heading-a", &path);
    let (placed, undo) =
        view.read(|host, _| (host.model.tx.draft().0.clone(), host.model.tx.can_undo()));
    assert_eq!(placed, solved_by_the_engine("a", Gesture::Move, &path));
    assert_ne!(placed, start(), "the move changed the scene");
    assert!(undo, "one intention in the history");
    // The selected frame is the one pressed.
    let states = view.read(|host, _| host.states.borrow().clone());
    assert!(states.iter().any(|(id, s)| id == "a" && s.selected));
}

#[gpui::test]
fn a_pointer_resize_lands_where_the_engine_solves_it(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (640.0, 400.0), |_, _| Host::new());
    let path = [(9.0, 7.0), (31.0, 26.0)];
    view.drag("board-resize-a-se", &path);
    let placed = view.read(|host, _| host.model.tx.draft().0.clone());
    assert_eq!(
        placed,
        solved_by_the_engine("a", Gesture::Resize(Direction::Se), &path)
    );
    assert_ne!(placed, start(), "the resize changed the scene");
}

#[gpui::test]
fn a_snapped_move_names_its_guides(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (640.0, 400.0), |_, _| Host::new());
    // `a` moves down a little: its top stays on `b`'s top, and the guide shows meanwhile.
    let start_at = view.bounds("board-heading-a").center();
    let held = gpui::point(start_at.x + px(30.0), start_at.y + px(3.0));
    let cx = view.cx();
    cx.simulate_mouse_down(start_at, MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(held, MouseButton::Left, gpui::Modifiers::none());
    view.settle();
    assert!(view.read(|host, _| host.view.drag.as_ref().is_some_and(|g| g.lifted)));
    assert!(view.exists("board-guide-1"), "ids: {:?}", view.ids());
    view.cx()
        .simulate_mouse_up(held, MouseButton::Left, gpui::Modifiers::none());
    view.settle();
    assert!(!view.exists("board-guide-1"));
    let placed = view.read(|host, _| host.model.tx.draft().0.clone());
    let a = placed.iter().find(|p| p.id == "a").expect("a");
    assert_eq!(a.y, 0.0, "snapped to b's top");
    assert!(view.read(|host, _| host.view.drag.is_none()));
    // The snapped move is announced where the engine put it.
    let announced = view.read(|host, _| host.view.announcement().cloned());
    assert!(matches!(
        announced,
        Some(crate::Announcement::Moved { rect, .. }) if rect.y == 0.0 && rect.x == a.x as f32
    ));
}

/// The draft's placements.
fn placed(view: &ViewTest<Host>) -> Vec<Placement> {
    view.read(|host, _| host.model.tx.draft().0.clone())
}

/// Gives the keyboard focus to `a`'s grip, as Tab would.
fn focus_grip(view: &mut ViewTest<Host>) {
    view.update(|_, window, cx| {
        let grip = geppui::focus::handle("board-grip-a", window, cx);
        window.focus(&grip, cx);
        cx.notify();
    });
}

#[gpui::test]
fn keys_move_and_resize_where_the_engine_solves_them(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (640.0, 400.0), |_, _| Host::new());
    let grip = view
        .elements()
        .into_iter()
        .find(|e| e.id.as_ref() == "board-grip-a")
        .expect("the grip");
    assert_eq!(grip.name.as_deref(), Some("Move a"));
    focus_grip(&mut view);
    assert_eq!(view.focused_control().as_deref(), Some("board-grip-a"));
    let states = view.read(|host, _| host.states.borrow().clone());
    assert!(states.iter().any(|(id, s)| id == "a" && s.focused));
    assert!(states.iter().any(|(id, s)| id == "b" && !s.focused));
    // A held arrow: the press and three repeats, one step (the area's gap, 12 px) each,
    // are one gesture solved from the scene at pickup.
    view.press_held("right", 3);
    let steps = [(12.0, 0.0), (24.0, 0.0), (36.0, 0.0), (48.0, 0.0)];
    assert_eq!(placed(&view), solved_by_keys("a", Gesture::Move, &steps));
    assert_ne!(placed(&view), start());
    // One intention: one undo restores the scene at pickup.
    view.update(|host, _, _| assert!(host.model.tx.undo()));
    assert_eq!(placed(&view), start());
    assert!(!view.read(|host, _| host.model.tx.can_undo()));
    // Ctrl with Down makes it one step taller by its bottom edge; Shift a long step (five).
    view.press("ctrl-down");
    let taller = solved_by_keys("a", Gesture::Resize(Direction::S), &[(0.0, 12.0)]);
    assert_eq!(placed(&view), taller);
    let announced = view.read(|host, _| host.view.announcement().cloned());
    assert!(matches!(
        announced,
        Some(crate::Announcement::Resized { rect, .. }) if rect.h == 92.0
    ));
    view.press("shift-down");
    let a = |placed: Vec<Placement>| placed.into_iter().find(|p| p.id == "a").expect("a");
    assert_eq!(a(placed(&view)).y, 60.0);
}

#[gpui::test]
fn escape_cancels_a_held_key_and_a_key_that_changes_nothing_draws_nothing(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (640.0, 400.0), |_, _| Host::new());
    // Focus events reach their listeners in an active window only.
    view.cx().update(|window, _| window.activate_window());
    view.settle();
    focus_grip(&mut view);
    let keystroke = |s: &'static str| gpui::Keystroke::parse(s).expect("a keystroke");
    // Right goes down and stays down; Escape restores the scene at pickup.
    view.cx()
        .update(|window, cx| window.dispatch_keystroke(keystroke("right"), cx));
    view.settle();
    assert_ne!(placed(&view), start());
    view.cx()
        .update(|window, cx| window.dispatch_keystroke(keystroke("escape"), cx));
    view.settle();
    assert_eq!(placed(&view), start());
    assert!(view.read(|host, _| host.view.busy()), "waiting for the key");
    view.cx().update(|window, cx| {
        let up = gpui::KeyUpEvent {
            keystroke: keystroke("right"),
        };
        window.dispatch_event(gpui::InputEvent::to_platform_input(up), cx)
    });
    view.settle();
    assert!(!view.read(|host, _| host.view.busy()));
    assert!(
        !view.read(|host, _| host.model.tx.can_undo()),
        "nothing recorded"
    );
    // A key the board does not use draws nothing.
    let renders = view.read(|host, _| host.renders);
    view.press("alt-left");
    assert_eq!(view.read(|host, _| host.renders), renders);
    // The grip losing the focus ends a held key's gesture as its release would.
    view.cx()
        .update(|window, cx| window.dispatch_keystroke(keystroke("down"), cx));
    view.settle();
    view.update(|_, window, cx| {
        window.blur(cx);
        cx.notify();
    });
    assert!(!view.read(|host, _| host.view.busy()));
    assert!(
        view.read(|host, _| host.model.tx.can_undo()),
        "the move was recorded"
    );
}
