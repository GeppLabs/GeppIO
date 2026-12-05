//! [`BoardView`]: the whole gesture lifecycle of a board over a [`BoardModel`], for consumers
//! without gestures of their own. It owns the transient state (the held widget, the flight,
//! FLIPs, drop-zone hover, the selected and the refused frame) and renders the frames and the
//! overlays; the document stays in the model.
use geppui_board::{Area, Arrangement, BlockReason, Gesture, Inset, Pointer, Refusal, ScrollAxis};
use gpui::{
    AnyElement, App, IntoElement, ParentElement, ScrollHandle, SharedString, Styled, Window,
};

use super::drag::{BoardMotion, Drag, DragKind, Flight, Flip, Landing, ZoneHover, flipped};
use super::geometry::{self, area_under, content_point, to_content, to_window, zone_at};
use super::render::{self, Chrome};
use super::scroll::{EdgeScroll, ScrollDirection, scroll_state, scroll_to};
use super::{BoardEvent, BoardModel, WidgetFrame, keyboard};
use crate::Labels;
use crate::metrics::{Metrics, Rect};
use crate::motion;
use crate::theme::Theme;

/// One area as laid out now: its port in window CSS px, its scroll handle and the edge
/// scroll it uses while a move holds a widget over it.
#[derive(Clone)]
pub struct AreaView<A> {
    /// The area.
    pub key: A,
    /// The window rectangle of its widget surface.
    pub port: Rect,
    /// The area's inset: the edge bands start at the container (the port grown by it).
    pub inset: Inset,
    /// The scroll handle of a scrolling area.
    pub handle: Option<ScrollHandle>,
    /// Edge scroll along x.
    pub edge_x: Option<EdgeScroll>,
    /// Edge scroll along y.
    pub edge_y: Option<EdgeScroll>,
}

impl<A: Copy> AreaView<A> {
    /// The view of `area` whose container is `(x, y, w, h)`: the port is the container
    /// inset by the area's inset. A scrolling axis of the area edge-scrolls the way its
    /// arrangement does ([`EdgeScroll::STACK`] for stacks, [`EdgeScroll::FREE`] for a free
    /// area) once a handle is attached.
    pub fn of<T>(key: A, area: &Area<T>, container: (f64, f64, f64, f64)) -> Self {
        let (x, y, w, h) = container;
        let edge = if area.arrangement == Arrangement::Free {
            EdgeScroll::FREE
        } else {
            EdgeScroll::STACK
        };
        let (sx, sy) = match area.scroll {
            ScrollAxis::None => (false, false),
            ScrollAxis::Horizontal => (true, false),
            ScrollAxis::Vertical => (false, true),
            ScrollAxis::Both => (true, true),
        };
        Self {
            key,
            port: geometry::port(x, y, w, h, area.inset),
            inset: area.inset,
            handle: None,
            edge_x: sx.then_some(edge),
            edge_y: sy.then_some(edge),
        }
    }
    /// This area scrolled by `handle`.
    pub fn scrolled_by(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }
    /// The scroll now (CSS px, positive when scrolled right or down).
    pub fn scroll(&self, m: Metrics) -> (f32, f32) {
        self.handle.as_ref().map_or((0.0, 0.0), |h| {
            (
                scroll_state(h, ScrollDirection::Horizontal, m).0,
                scroll_state(h, ScrollDirection::Vertical, m).0,
            )
        })
    }
    /// The window rectangle of the scrolling container (the port grown by the inset).
    pub fn container(&self) -> Rect {
        let (ix, iy) = (self.inset.x as f32, self.inset.y as f32);
        Rect::new(
            self.port.x - ix,
            self.port.y - iy,
            self.port.w + 2.0 * ix,
            self.port.h + 2.0 * iy,
        )
    }
}

/// The frame a gesture method runs in: the areas as laid out, the metrics and the time.
#[derive(Clone, Copy)]
pub struct Scene<'a, A> {
    /// Every area of the board.
    pub areas: &'a [AreaView<A>],
    /// The window metrics.
    pub m: Metrics,
    /// Frame time (ms).
    pub now: f64,
    /// Reduced motion.
    pub reduced: bool,
}

impl<A: Copy + PartialEq> Scene<'_, A> {
    fn area(&self, key: A) -> Option<&AreaView<A>> {
        self.areas.iter().find(|a| a.key == key)
    }
    fn port(&self, key: A) -> Rect {
        self.area(key).map_or(Rect::default(), |a| a.port)
    }
    fn scroll(&self, key: A) -> (f32, f32) {
        self.area(key).map_or((0.0, 0.0), |a| a.scroll(self.m))
    }
    /// The window rectangle of a model frame.
    pub fn window_rect(&self, f: &WidgetFrame<A>) -> Rect {
        to_window(self.port(f.area), self.scroll(f.area), f.rect)
    }
}

/// The transient state of a board's gestures.
pub struct BoardView<A> {
    /// The board's id: it prefixes its frames' hover groups and chrome ids, so two boards in
    /// one window never share an element id.
    id: SharedString,
    /// The held widget.
    pub drag: Option<Drag<A>>,
    /// A released picture flying to its landing.
    pub flight: Option<Flight>,
    /// Frames moving after an intention.
    pub flips: Vec<Flip>,
    /// Drop-zone highlights.
    pub zones: ZoneHover<A>,
    /// The frame pressed last.
    pub selected: Option<String>,
    /// The frame whose last preview or drop was refused.
    pub blocked: Option<String>,
    /// The motion of every gesture.
    pub motion: BoardMotion,
}

impl<A: Copy + PartialEq> BoardView<A> {
    /// The gestures of the board `id` with `areas`, at rest, with the default motion.
    pub fn new(id: impl Into<SharedString>, areas: impl IntoIterator<Item = A>) -> Self {
        Self {
            id: id.into(),
            drag: None,
            flight: None,
            flips: Vec::new(),
            zones: ZoneHover::new(areas),
            selected: None,
            blocked: None,
            motion: BoardMotion::default(),
        }
    }
    /// This view with other motion.
    pub fn with_motion(mut self, motion: BoardMotion) -> Self {
        self.motion = motion;
        self
    }
    /// The board's id.
    pub fn id(&self) -> &SharedString {
        &self.id
    }
    /// The hover group of the frame of `widget` (a [`super::Grip`] shows while it is
    /// hovered).
    pub fn group(&self, widget: &str) -> SharedString {
        SharedString::from(format!("{}-frame-{}", self.id, widget))
    }
    /// Whether a gesture or a flight is running (new gestures, undo and redo wait).
    pub fn busy(&self) -> bool {
        self.drag.is_some() || self.flight.is_some()
    }

    fn window_frames(&self, scene: &Scene<A>, model: &impl BoardModel<A>) -> Vec<(String, Rect)> {
        model
            .frames()
            .iter()
            .map(|f| (f.id.clone(), scene.window_rect(f)))
            .collect()
    }

    /// Runs `action` (an intention outside a gesture, such as undo) and plays the FLIP of
    /// every frame it moved. Returns what `action` returned.
    pub fn flip<M: BoardModel<A>, R>(
        &mut self,
        scene: &Scene<A>,
        model: &mut M,
        action: impl FnOnce(&mut M) -> R,
    ) -> R {
        let before = self.window_frames(scene, model);
        let result = action(model);
        let after = self.window_frames(scene, model);
        self.flips = super::flips_between(
            &before,
            &after,
            scene.now,
            scene.reduced,
            None,
            &self.motion,
        );
        result
    }

    /// A left-button press on a frame's chrome at `pos`. A resize picks up at once; a move
    /// waits for the lift distance.
    pub fn press(
        &mut self,
        press: &render::Press,
        pos: (f32, f32),
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        if self.busy() {
            return Vec::new();
        }
        let Some(f) = model.frames().into_iter().find(|f| f.id == press.id) else {
            return Vec::new();
        };
        let scroll = scene.scroll(f.area);
        let mut drag = Drag::press(
            press.kind.clone(),
            press.id.clone(),
            Some(f.area),
            pos,
            scene.window_rect(&f),
            scroll,
            (),
        )
        .on_handle(press.handle)
        .with_motion(self.motion);
        self.selected = Some(press.id.clone());
        let mut events = Vec::new();
        match press.kind {
            DragKind::Resize(d) => match model.pick_up(&press.id, f.area, Gesture::Resize(d)) {
                Ok(_) => {
                    drag.lift(Vec::new(), scene.now);
                    events.push(BoardEvent::Started {
                        id: press.id.clone(),
                        gesture: Gesture::Resize(d),
                    });
                }
                Err(refusal) => {
                    return vec![BoardEvent::Refused {
                        id: press.id.clone(),
                        refusal,
                    }];
                }
            },
            DragKind::Move => {}
            DragKind::External(_) => return Vec::new(),
        }
        self.drag = Some(drag);
        events
    }

    /// The pointer moved to `pos`; `pressed` is whether the left button is still down (a
    /// release the window never saw cancels).
    pub fn pointer_move(
        &mut self,
        pos: (f32, f32),
        pressed: bool,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        let Some(mut g) = self.drag.clone() else {
            return Vec::new();
        };
        if !pressed {
            return self.cancel(scene, model);
        }
        let mut events = Vec::new();
        if g.track(pos) && g.kind == DragKind::Move {
            let area = g.area.expect("a move has an area");
            match model.pick_up(&g.id, area, Gesture::Move) {
                Ok(zones) => {
                    g.lift(zones, scene.now);
                    events.push(BoardEvent::Started {
                        id: g.id.clone(),
                        gesture: Gesture::Move,
                    });
                }
                Err(refusal) => {
                    self.drag = None;
                    events.push(BoardEvent::Refused {
                        id: g.id.clone(),
                        refusal,
                    });
                    return events;
                }
            }
        }
        if g.lifted {
            let over = zone_at(pos, &g.zones, |a| scene.port(a));
            let d = motion::reduce(self.motion.zone_ms, scene.reduced);
            self.zones.hover(over, d, self.motion.zone_easing);
            if let Some(area) = g.area {
                let pointer = g.pointer_frame(scene.scroll(area), over);
                match model.preview(&g.id, area, g.kind.gesture(), pointer) {
                    Some(p) => {
                        self.blocked = p.blocked.then(|| g.id.clone());
                        events.push(BoardEvent::Preview {
                            id: g.id.clone(),
                            blocked: p.blocked,
                        });
                        g.guides = p.guides;
                    }
                    None => g.guides.clear(),
                }
            }
        }
        self.drag = Some(g);
        events
    }

    /// Per frame while a gesture holds a widget: scrolls the area under a move (or a
    /// resize's own area along its axis) near its edges, then solves the frame again.
    /// Returns the events and whether it scrolled (keep requesting frames while it does).
    pub fn tick(
        &mut self,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> (Vec<BoardEvent<A>>, bool) {
        let Some(g) = self.drag.clone().filter(|g| g.lifted) else {
            return (Vec::new(), false);
        };
        let target = if g.resizing() {
            g.area
        } else {
            self.zones.over()
        };
        let Some(area) = target.and_then(|k| scene.area(k)) else {
            return (Vec::new(), false);
        };
        let Some(handle) = &area.handle else {
            return (Vec::new(), false);
        };
        let (horizontal, vertical) = match &g.kind {
            DragKind::Resize(d) => (d.horizontal(), d.vertical()),
            _ => (true, true),
        };
        let r = area.container();
        let (x, y) = g.pointer;
        let mut scrolled = false;
        let mut unscrolled = 0.0;
        let axes = [
            (
                ScrollDirection::Horizontal,
                area.edge_x.filter(|_| horizontal),
            ),
            (ScrollDirection::Vertical, area.edge_y.filter(|_| vertical)),
        ];
        for (axis, edge) in axes {
            let Some(edge) = edge else { continue };
            let (at, start, end, across) = match axis {
                ScrollDirection::Horizontal => (x, r.x, r.right(), y >= r.y && y <= r.bottom()),
                ScrollDirection::Vertical => (y, r.y, r.bottom(), x >= r.x && x <= r.right()),
            };
            let proportional = matches!(edge, EdgeScroll::Proportional { .. });
            let delta = edge.delta(at, start, end);
            if delta == 0.0
                || (proportional && !across)
                || (proportional && axis == ScrollDirection::Horizontal && !g.toward(delta))
            {
                continue;
            }
            let (current, _) = scroll_state(handle, axis, scene.m);
            let next = scroll_to(handle, axis, current + delta, scene.m);
            if (next - current).abs() > 0.01 {
                scrolled = true;
            }
            if proportional && axis == ScrollDirection::Horizontal {
                unscrolled = delta - (next - current);
            }
        }
        if unscrolled != 0.0
            && let Some(live) = &mut self.drag
        {
            live.extend(unscrolled, geppui_board::policy::MAX_COORDINATE as f32);
        }
        if !scrolled && unscrolled == 0.0 {
            return (Vec::new(), false);
        }
        (self.pointer_move(g.pointer, true, scene, model), scrolled)
    }

    /// The left button came up at `pos`: a move lands in the area under it (another area
    /// transfers, its own area commits), a resize commits, a short click on a grip is a
    /// click; the picture flies to its landing or back.
    pub fn release(
        &mut self,
        pos: (f32, f32),
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        let Some(mut g) = self.drag.take() else {
            return Vec::new();
        };
        g.release_at(pos);
        self.zones.clear();
        if !g.lifted {
            return if g.handle && g.kind == DragKind::Move {
                vec![BoardEvent::Clicked { id: g.id }]
            } else {
                Vec::new()
            };
        }
        let Some(area) = g.area else {
            return Vec::new();
        };
        let before = self.window_frames(scene, model);
        let id = g.id.clone();
        let result = match &g.kind {
            DragKind::Resize(_) => model.commit().map(|()| None),
            DragKind::Move => {
                let keys: Vec<A> = scene.areas.iter().map(|a| a.key).collect();
                match area_under(g.pointer, keys, |a| scene.port(a)).filter(|a| *a != area) {
                    Some(to) => {
                        let at = content_point(scene.port(to), scene.scroll(to), g.pointer);
                        model.transfer(to, at).map(|()| Some(to))
                    }
                    None => model.commit().map(|()| None),
                }
            }
            DragKind::External(_) => return Vec::new(),
        };
        let after = self.window_frames(scene, model);
        if let Ok(Some(_)) = result {
            self.flips = super::flips_between(
                &before,
                &after,
                scene.now,
                scene.reduced,
                Some(&id),
                &self.motion,
            );
        }
        self.blocked = (result.is_err() && !g.resizing()).then(|| id.clone());
        let landing = match &result {
            Ok(_) => after
                .iter()
                .find(|(w, _)| *w == id)
                .map(|(w, rect)| Landing::Accepted {
                    widget: w.clone(),
                    rect: *rect,
                }),
            Err(_) => None,
        };
        if g.kind == DragKind::Move {
            self.fly(&g, landing, scene);
        }
        vec![match result {
            Ok(Some(to)) => BoardEvent::Transferred { id, to },
            Ok(None) => BoardEvent::Committed { id },
            Err(refusal) => BoardEvent::Refused { id, refusal },
        }]
    }

    /// Ends a gesture without a drop (Escape, a lost button, a change of the areas): the
    /// scene at pickup returns and a lifted move flies back.
    pub fn cancel(
        &mut self,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        let Some(g) = self.drag.take() else {
            return Vec::new();
        };
        self.zones.clear();
        if !g.lifted {
            return Vec::new();
        }
        model.cancel();
        self.blocked = None;
        if g.kind == DragKind::Move {
            self.fly(&g, None, scene);
        }
        vec![BoardEvent::Cancelled { id: g.id }]
    }

    fn fly(&mut self, g: &Drag<A>, landing: Option<Landing>, scene: &Scene<A>) {
        if scene.reduced {
            return;
        }
        let landing = landing.unwrap_or_else(|| Landing::Back {
            widget: Some(g.id.clone()),
            rect: g.origin,
        });
        self.flight = Some(Flight::fly(
            g.picture(scene.now, scene.reduced),
            landing,
            (),
            scene.now,
            &self.motion,
        ));
    }

    /// An arrow key on a focused grip (move) or resize zone: one step as one intention,
    /// without snapping; the area scrolls to reveal the widget. `None` when the key is not a
    /// step or a gesture is running.
    pub fn key(
        &mut self,
        press: &render::Press,
        key: &str,
        shift: bool,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Option<Vec<BoardEvent<A>>> {
        if self.busy() {
            return None;
        }
        let (dx, dy) = keyboard::step(key, shift)?;
        let gesture = match press.kind {
            DragKind::Move => Gesture::Move,
            DragKind::Resize(d) => Gesture::Resize(d),
            DragKind::External(_) => return None,
        };
        let f = model.frames().into_iter().find(|f| f.id == press.id)?;
        let id = press.id.clone();
        self.selected = Some(id.clone());
        if let Err(refusal) = model.pick_up(&id, f.area, gesture) {
            return Some(vec![BoardEvent::Refused { id, refusal }]);
        }
        let pointer = Pointer {
            dx,
            dy,
            over_origin: false,
        };
        let result = match model.preview(&id, f.area, gesture, pointer) {
            Some(p) if p.blocked => {
                model.cancel();
                Err(Refusal::Blocked(BlockReason::Space))
            }
            _ => model.commit(),
        };
        self.blocked = result.is_err().then(|| id.clone());
        if let (Some(area), Some(next)) = (
            scene.area(f.area),
            model.frames().into_iter().find(|g| g.id == id),
        ) && let Some(handle) = &area.handle
        {
            let scroll = area.scroll(scene.m);
            let (x, y) = keyboard::reveal(next.rect, scroll, (area.port.w, area.port.h));
            if area.edge_x.is_some() && x != scroll.0 {
                scroll_to(handle, ScrollDirection::Horizontal, x, scene.m);
            }
            if area.edge_y.is_some() && y != scroll.1 {
                scroll_to(handle, ScrollDirection::Vertical, y, scene.m);
            }
        }
        Some(vec![match result {
            Ok(()) => BoardEvent::Committed { id },
            Err(refusal) => BoardEvent::Refused { id, refusal },
        }])
    }

    /// Drops finished motion at frame time `now`.
    pub fn settle(&mut self, now: f64) {
        self.flips.retain(|f| !f.tween.done(now));
        if self.flight.as_ref().is_some_and(|f| f.done(now)) {
            self.flight = None;
        }
    }

    /// Whether anything is still moving at `now` (keep requesting frames).
    pub fn animating(&self, now: f64) -> bool {
        !self.flips.is_empty()
            || self.flight.is_some()
            || self.zones.animating(now)
            || self.drag.as_ref().is_some_and(|g| g.picking(now))
    }

    /// The box of one model frame inside its area's port element, with `content` (the
    /// widget frame, sized by the consumer to the returned rectangle's size) and, while
    /// editing, `chrome`. The frame follows a running FLIP and stays hidden while a picture
    /// or a flight holds it.
    pub fn frame(
        &self,
        f: &WidgetFrame<A>,
        scene: &Scene<A>,
        content: impl FnOnce(Rect) -> AnyElement,
        chrome: Option<Chrome>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let t = crate::theme(cx);
        let port = scene.port(f.area);
        let scroll = scene.scroll(f.area);
        let shown = flipped(
            &self.flips,
            &f.id,
            to_window(port, scroll, f.rect),
            scene.now,
        );
        let local = to_content(port, scroll, shown);
        let held = self
            .drag
            .as_ref()
            .is_some_and(|g| g.lifted && g.kind == DragKind::Move && g.id == f.id);
        let flying = self
            .flight
            .as_ref()
            .is_some_and(|fl| fl.widget.as_deref() == Some(f.id.as_str()));
        let mut el = render::frame_box(scene.m, local, self.group(&f.id), None, held || flying)
            .child(content(local));
        if let Some(c) = chrome {
            el = el.children(render::chrome_in(&self.id, c, scene.m, &t, window, cx));
        }
        el.into_any_element()
    }

    /// The overlays above the areas, in paint order: drop zones, guides, the origin
    /// placeholder, the picture with its label (`label` names the gesture) and the flight.
    /// A spacing guide reads its measure from `labels`; `picture` renders the held or
    /// flying widget at a size.
    pub fn overlays(
        &mut self,
        scene: &Scene<A>,
        viewport: (f32, f32),
        t: &Theme,
        labels: &Labels,
        label: Option<&str>,
        picture: impl Fn(&str, Rect) -> AnyElement,
    ) -> Vec<AnyElement> {
        let (m, now) = (scene.m, scene.now);
        let mut out = Vec::new();
        let Some(g) = self.drag.clone() else {
            if let Some(f) = &self.flight {
                out.push(self.flight_element(f, m, t, now, &picture));
            }
            return out;
        };
        if g.lifted && !g.resizing() {
            for a in &g.zones {
                let over = self.zones.sample(*a, now);
                out.push(render::drop_zone(m, t, scene.port(*a), over).into_any_element());
            }
        }
        if let Some(area) = g.area {
            for gd in render::guides_in(scene.port(area), &g.guides) {
                out.push(render::guide(m, t, labels, &gd).into_any_element());
            }
        }
        if g.lifted && g.kind == DragKind::Move {
            out.insert(0, render::origin(m, t, g.origin).into_any_element());
        }
        if g.lifted && !g.resizing() {
            let r = g.picture(now, scene.reduced);
            out.push(render::picture(m, t, r, picture(&g.id, r), false).into_any_element());
            if let Some(text) = label {
                out.push(render::label(m, t, g.pointer, viewport, text).into_any_element());
            }
        }
        if let Some(f) = &self.flight {
            out.push(self.flight_element(f, m, t, now, &picture));
        }
        out
    }

    fn flight_element(
        &self,
        f: &Flight,
        m: Metrics,
        t: &Theme,
        now: f64,
        picture: &impl Fn(&str, Rect) -> AnyElement,
    ) -> AnyElement {
        let r = f.rect(now);
        let content = picture(f.widget.as_deref().unwrap_or_default(), r);
        let mut el = render::picture(m, t, r, content, true);
        if let Some(o) = f.opacity(now) {
            el = el.opacity(o);
        }
        el.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board_view::{Preview, render::Press};

    /// A model of two areas that records its calls; `refuse` makes transfers fail.
    #[derive(Default)]
    struct Fake {
        frames: Vec<WidgetFrame<u8>>,
        calls: Vec<String>,
        refuse: bool,
    }

    impl BoardModel<u8> for Fake {
        fn frames(&self) -> Vec<WidgetFrame<u8>> {
            self.frames.clone()
        }
        fn pick_up(&mut self, id: &str, area: u8, gesture: Gesture) -> Result<Vec<u8>, Refusal> {
            self.calls
                .push(format!("pick_up {id} {area} {}", gesture.name()));
            Ok(vec![0, 1])
        }
        fn preview(&mut self, id: &str, _: u8, _: Gesture, p: Pointer) -> Option<Preview> {
            self.calls
                .push(format!("preview {id} {} {} {}", p.dx, p.dy, p.over_origin));
            Some(Preview::default())
        }
        fn commit(&mut self) -> Result<(), Refusal> {
            self.calls.push("commit".into());
            Ok(())
        }
        fn transfer(&mut self, to: u8, at: (f64, f64)) -> Result<(), Refusal> {
            self.calls.push(format!("transfer {to} {} {}", at.0, at.1));
            if self.refuse {
                return Err(Refusal::Rejected("no".into()));
            }
            self.frames[0].area = to;
            Ok(())
        }
        fn cancel(&mut self) {
            self.calls.push("cancel".into());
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

    #[test]
    fn a_move_lifts_previews_and_transfers() {
        let areas = areas();
        let scene = Scene {
            areas: &areas,
            m: Metrics::default(),
            now: 0.0,
            reduced: false,
        };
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
        assert_eq!(flight.tween.to, Rect::new(310.0, 10.0, 50.0, 40.0));
        assert!(view.busy());
        view.settle(240.0);
        assert!(!view.busy());
    }

    #[test]
    fn refusals_restore_and_clicks_stay_clicks() {
        let areas = areas();
        let scene = Scene {
            areas: &areas,
            m: Metrics::default(),
            now: 0.0,
            reduced: true,
        };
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
            &press(DragKind::Resize(geppui_board::Direction::Se), false),
            (60.0, 50.0),
            &scene,
            &mut model,
        );
        let cancelled = view.pointer_move((70.0, 60.0), false, &scene, &mut model);
        assert_eq!(cancelled, vec![BoardEvent::Cancelled { id: "a".into() }]);
        assert_eq!(model.calls, ["pick_up a 0 se", "cancel"]);
    }

    #[test]
    fn arrow_keys_step_one_intention_without_snapping() {
        let areas = areas();
        let scene = Scene {
            areas: &areas,
            m: Metrics::default(),
            now: 0.0,
            reduced: false,
        };
        let (mut view, mut model) = (BoardView::new("board", [0, 1]), fake());
        let events = view.key(
            &press(DragKind::Move, true),
            "right",
            true,
            &scene,
            &mut model,
        );
        assert_eq!(events, Some(vec![BoardEvent::Committed { id: "a".into() }]));
        assert_eq!(
            model.calls,
            ["pick_up a 0 move", "preview a 10 0 false", "commit"]
        );
        assert_eq!(view.selected.as_deref(), Some("a"));
        assert!(
            view.key(
                &press(DragKind::Move, true),
                "enter",
                false,
                &scene,
                &mut model
            )
            .is_none()
        );
    }
}
