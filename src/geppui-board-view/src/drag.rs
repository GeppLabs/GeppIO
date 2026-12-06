//! Gesture state and motion of a board: the held widget ([`Drag`]) with its 5 px lift and
//! pickup picture, drop-zone hover ([`ZoneHover`]), the flight of a released picture
//! ([`Flight`]), the FLIP of frames an intention moved ([`Flip`]) and frames entering after a
//! change ([`Entering`]). Durations and curves come from a [`BoardMotion`] the consumer
//! chooses; its default is GeppUI's motion (`geppui::motion`).
use geppui_board::{AlignmentGuide, Direction, Gesture, Pointer};

use geppui::Rect;
use geppui::motion::{self, CubicBezier, Transition, Tween};

/// The pointer travel that lifts a pressed move (CSS px): shorter presses are clicks.
pub const LIFT_DISTANCE: f32 = 5.0;
/// The picture rests this far up and left of the pointer (CSS px).
pub const PICTURE_OFFSET: f32 = 4.0;
/// Frames entering after a change rise this far while they fade in (CSS px).
pub const ENTER_RISE: f32 = 8.0;
/// A refused insertion's picture fades by this much while it shrinks into its source.
pub const SHRINK_FADE: f32 = 0.85;

/// Durations (ms) and curves of a board's motion. Reduced motion is the consumer's call: it
/// passes `reduced` where it matters, and drop-zone hover takes a duration already reduced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardMotion {
    /// The picture's travel from the frame to the pointer after the lift.
    pub pickup_ms: f64,
    /// Curve of the pickup travel.
    pub pickup_easing: CubicBezier,
    /// A released picture flying to its landing or back.
    pub flight_ms: f64,
    /// Curve of flights and of a refused insertion shrinking into its source.
    pub flight_easing: CubicBezier,
    /// A refused insertion shrinking into its source.
    pub shrink_ms: f64,
    /// Frames moving to their new rectangles after an intention (FLIP).
    pub flip_ms: f64,
    /// Curve of FLIP and of entering frames.
    pub flip_easing: CubicBezier,
    /// A drop zone's hover highlight.
    pub zone_ms: f64,
    /// Curve of the drop-zone highlight.
    pub zone_easing: CubicBezier,
}

impl Default for BoardMotion {
    /// The default motion (`geppui::motion`): 220 ms pickup, 240 ms flights and FLIP,
    /// a 220 ms shrink and the 140 ms drop-zone highlight.
    fn default() -> Self {
        Self {
            pickup_ms: motion::duration::PICKUP,
            pickup_easing: motion::FLIGHT,
            flight_ms: motion::duration::FLIGHT,
            flight_easing: motion::FLIGHT,
            shrink_ms: 220.0,
            flip_ms: motion::duration::FLIGHT,
            flip_easing: motion::FLIGHT,
            zone_ms: motion::duration::DROP_ZONE,
            zone_easing: motion::EASE,
        }
    }
}

/// What a pointer gesture does with the widget it holds.
#[derive(Clone, Debug, PartialEq)]
pub enum DragKind {
    /// Moves a placed widget (its heading or grip was pressed).
    Move,
    /// Resizes a placed widget by one of its eight zones.
    Resize(Direction),
    /// Brings in something from outside the board, by a consumer key (for example a catalog
    /// entry). The consumer decides its drop zones and what a drop does.
    External(String),
}

impl DragKind {
    /// The solver gesture of this kind (an external drag inserts).
    pub fn gesture(&self) -> Gesture {
        match self {
            DragKind::Move => Gesture::Move,
            DragKind::Resize(d) => Gesture::Resize(*d),
            DragKind::External(_) => Gesture::Insert,
        }
    }
    /// Whether the held frame travels horizontally in its area: a move, or a resize by an
    /// east or west edge or corner.
    pub fn horizontal(&self) -> bool {
        match self {
            DragKind::Move => true,
            DragKind::Resize(d) => d.as_str().contains(['e', 'w']),
            DragKind::External(_) => false,
        }
    }
}

/// A pressed widget and its gesture, in window CSS pixels. `A` identifies areas; `P` is the
/// consumer's own data about the gesture.
#[derive(Clone, Debug)]
pub struct Drag<A, P = ()> {
    /// What the gesture does.
    pub kind: DragKind,
    /// The held widget (or the external key).
    pub id: String,
    /// The area the widget was picked up in (`None` for an external drag).
    pub area: Option<A>,
    /// The press position.
    pub down: (f32, f32),
    /// The latest pointer position.
    pub pointer: (f32, f32),
    /// Whether the gesture is live: a move past [`LIFT_DISTANCE`], or a resize from its press.
    pub lifted: bool,
    /// When it lifted (the pickup picture starts there).
    pub lifted_at: f64,
    /// The frame's window rectangle at the press (the picture starts there).
    pub origin: Rect,
    /// The areas a lifted move or external drag may be dropped into.
    pub zones: Vec<A>,
    /// The guide lines of the latest accepted snap, in area content coordinates.
    pub guides: Vec<AlignmentGuide>,
    /// The consumer's drop target under the pointer and whether it takes the held widget
    /// ([`crate::targets`]).
    pub target: Option<(String, bool)>,
    /// Pressed on the frame's grip: a short click there is a click, not a gesture.
    pub handle: bool,
    /// An external drag's source on screen (a catalog tile): a refused drop shrinks back
    /// into it.
    pub source: Option<Rect>,
    /// The placed widget an external drag stands for (a widget the board shows once, brought
    /// again from a catalog, moves): its frame stays hidden meanwhile and a refused drop flies
    /// back to it.
    pub stands_for: Option<String>,
    /// The origin area's scroll at the press (scrolling during the gesture moves the frame).
    pub scroll0: (f32, f32),
    /// Pointer travel an edge-scrolling area could not scroll (the occupied extent grows).
    pub extension: f32,
    /// The pointer's latest horizontal direction (−1, 0 or 1).
    pub dir_x: f32,
    /// The motion of this gesture.
    pub motion: BoardMotion,
    /// The consumer's data.
    pub data: P,
}

impl<A: Copy + PartialEq, P> Drag<A, P> {
    /// A press at `pos` on a widget whose frame is at `origin`, in `area` scrolled by `scroll`.
    pub fn press(
        kind: DragKind,
        id: impl Into<String>,
        area: Option<A>,
        pos: (f32, f32),
        origin: Rect,
        scroll: (f32, f32),
        data: P,
    ) -> Self {
        Self {
            kind,
            id: id.into(),
            area,
            down: pos,
            pointer: pos,
            lifted: false,
            lifted_at: 0.0,
            origin,
            zones: Vec::new(),
            guides: Vec::new(),
            target: None,
            handle: false,
            source: None,
            stands_for: None,
            scroll0: scroll,
            extension: 0.0,
            dir_x: 0.0,
            motion: BoardMotion::default(),
            data,
        }
    }
    /// This press made on the frame's grip.
    pub fn on_handle(mut self, handle: bool) -> Self {
        self.handle = handle;
        self
    }
    /// This external drag coming from `source` (window CSS px) and standing for the placed
    /// widget `stands_for`, if any.
    pub fn from_source(mut self, source: Option<Rect>, stands_for: Option<String>) -> Self {
        self.source = source;
        self.stands_for = stands_for;
        self
    }
    /// Whether this is an external drag.
    pub fn external(&self) -> bool {
        matches!(self.kind, DragKind::External(_))
    }
    /// This gesture with other motion.
    pub fn with_motion(mut self, motion: BoardMotion) -> Self {
        self.motion = motion;
        self
    }
    /// Pointer travel since the press.
    pub fn distance(&self) -> f32 {
        ((self.pointer.0 - self.down.0).powi(2) + (self.pointer.1 - self.down.1).powi(2)).sqrt()
    }
    /// Follows the pointer to `pos`; returns whether a gesture that has not lifted yet has
    /// now travelled [`LIFT_DISTANCE`] (the consumer lifts it, or drops it on a refusal).
    pub fn track(&mut self, pos: (f32, f32)) -> bool {
        if pos.0 != self.pointer.0 {
            self.dir_x = (pos.0 - self.pointer.0).signum();
        }
        self.pointer = pos;
        !self.lifted && self.distance() >= LIFT_DISTANCE
    }
    /// Lifts the gesture at `now` with the areas it may be dropped into.
    pub fn lift(&mut self, zones: Vec<A>, now: f64) {
        self.zones = zones;
        self.lifted = true;
        self.lifted_at = now;
    }
    /// The pointer at release: a lifted gesture ends where the button came up.
    pub fn release_at(&mut self, pos: (f32, f32)) {
        if self.lifted {
            self.pointer = pos;
        }
    }
    /// Whether this is a resize.
    pub fn resizing(&self) -> bool {
        matches!(self.kind, DragKind::Resize(_))
    }
    /// The solver frame of the pointer: the travel since the press plus the origin area's
    /// scroll change (`scroll` is its scroll now) and the unscrolled extension, and whether
    /// the pointer is over the origin area (`over` is the drop zone under it).
    pub fn pointer_frame(&self, scroll: (f32, f32), over: Option<A>) -> Pointer {
        Pointer {
            dx: (self.pointer.0 - self.down.0 + scroll.0 - self.scroll0.0 + self.extension) as f64,
            dy: (self.pointer.1 - self.down.1 + scroll.1 - self.scroll0.1) as f64,
            over_origin: over.is_none() || over == self.area,
        }
    }
    /// Whether an edge scroll of `delta` goes the way the pointer last went.
    pub fn toward(&self, delta: f32) -> bool {
        delta.signum() == self.dir_x
    }
    /// Adds pointer travel an edge-scrolling area could not scroll, within `±limit`.
    pub fn extend(&mut self, unscrolled: f32, limit: f32) {
        self.extension = (self.extension + unscrolled).clamp(-limit, limit);
    }
    /// The picture at `now`: from the frame to the pointer minus [`PICTURE_OFFSET`] over the
    /// pickup duration (at once with reduced motion), at the frame's size.
    pub fn picture(&self, now: f64, reduced: bool) -> Rect {
        let rest = Rect::new(
            self.pointer.0 - PICTURE_OFFSET,
            self.pointer.1 - PICTURE_OFFSET,
            self.origin.w,
            self.origin.h,
        );
        let elapsed = if reduced {
            1.0
        } else {
            ((now - self.lifted_at) / self.motion.pickup_ms).clamp(0.0, 1.0)
        };
        Rect::lerp(
            self.origin,
            rest,
            self.motion.pickup_easing.ease(elapsed) as f32,
        )
    }
    /// Whether the pickup travel is still running at `now`.
    pub fn picking(&self, now: f64) -> bool {
        self.lifted && now - self.lifted_at < self.motion.pickup_ms
    }
}

/// The hover highlight of each drop zone and the zone under the pointer.
#[derive(Clone, Debug)]
pub struct ZoneHover<A> {
    zones: Vec<(A, Transition)>,
    over: Option<A>,
}

impl<A: Copy + PartialEq> ZoneHover<A> {
    /// The highlights of `areas`, all at rest.
    pub fn new(areas: impl IntoIterator<Item = A>) -> Self {
        Self {
            zones: areas
                .into_iter()
                .map(|a| (a, Transition::new(0.0)))
                .collect(),
            over: None,
        }
    }
    /// The pointer is over `over` (or no zone): its highlight eases in over `duration_ms`
    /// and every other one eases out.
    pub fn hover(&mut self, over: Option<A>, duration_ms: f64, easing: CubicBezier) {
        for (area, t) in &mut self.zones {
            let target = if over == Some(*area) { 1.0 } else { 0.0 };
            t.request(target, duration_ms, easing);
        }
        self.over = over;
    }
    /// The gesture ended: every highlight is off at once.
    pub fn clear(&mut self) {
        self.over = None;
        for (_, t) in &mut self.zones {
            t.jump(0.0);
        }
    }
    /// The zone under the pointer.
    pub fn over(&self) -> Option<A> {
        self.over
    }
    /// The eased 0→1 highlight of `area` at frame time `now`.
    pub fn sample(&mut self, area: A, now: f64) -> f32 {
        self.zones
            .iter_mut()
            .find(|(a, _)| *a == area)
            .map_or(0.0, |(_, t)| t.sample(now) as f32)
    }
    /// Whether a highlight is still easing.
    pub fn animating(&self, now: f64) -> bool {
        self.zones.iter().any(|(_, t)| t.animating(now))
    }
}

/// Where a released picture flies.
#[derive(Clone, Debug, PartialEq)]
pub enum Landing {
    /// The drop was accepted: to the widget's new window rectangle.
    Accepted {
        /// The widget revealed when the flight ends.
        widget: String,
        /// Its window rectangle.
        rect: Rect,
    },
    /// The drop was refused or cancelled: back to where the frame was.
    Back {
        /// The widget revealed when the flight ends (none for an insertion).
        widget: Option<String>,
        /// The frame's window rectangle at the press.
        rect: Rect,
    },
    /// A refused insertion shrinks and fades into its source (the picture's centre when
    /// there is none).
    Shrink {
        /// The window rectangle of the source (for example a catalog tile).
        into: Option<Rect>,
    },
}

impl Landing {
    /// The widget the flight reveals.
    pub fn widget(&self) -> Option<&str> {
        match self {
            Landing::Accepted { widget, .. } => Some(widget),
            Landing::Back { widget, .. } => widget.as_deref(),
            Landing::Shrink { .. } => None,
        }
    }
}

/// A released picture flying to its landing. `D` is the consumer's data about what it shows.
#[derive(Clone, Debug)]
pub struct Flight<D = ()> {
    /// The widget the picture stands for: its frame stays hidden until the flight ends.
    pub widget: Option<String>,
    /// The consumer's data.
    pub data: D,
    /// The rectangle over time.
    pub tween: Tween,
    /// A refused insertion: the picture shrinks and fades instead of resizing.
    pub shrink: bool,
}

impl<D> Flight<D> {
    /// The flight of a picture shown at `from` to `landing`, from `now`.
    pub fn fly(from: Rect, landing: Landing, data: D, now: f64, motion: &BoardMotion) -> Self {
        let (widget, to, shrink) = match landing {
            Landing::Accepted { widget, rect } => (Some(widget), rect, false),
            Landing::Back { widget, rect } => (widget, rect, false),
            Landing::Shrink { into } => {
                let tile = into.unwrap_or(Rect::new(
                    from.x + from.w / 2.0,
                    from.y + from.h / 2.0,
                    1.0,
                    1.0,
                ));
                let k = (tile.w / from.w).min(tile.h / from.h).max(0.01);
                (
                    None,
                    Rect::new(tile.x, tile.y, from.w * k, from.h * k),
                    true,
                )
            }
        };
        Self {
            widget,
            data,
            tween: Tween {
                from,
                to,
                start_ms: now,
                duration_ms: if shrink {
                    motion.shrink_ms
                } else {
                    motion.flight_ms
                },
                easing: motion.flight_easing,
            },
            shrink,
        }
    }
    /// The picture's rectangle at `now`.
    pub fn rect(&self, now: f64) -> Rect {
        self.tween.at(now)
    }
    /// The picture's opacity at `now` (a shrinking insertion fades).
    pub fn opacity(&self, now: f64) -> Option<f32> {
        self.shrink
            .then(|| 1.0 - SHRINK_FADE * self.tween.progress(now))
    }
    /// Whether the flight has landed.
    pub fn done(&self, now: f64) -> bool {
        self.tween.done(now)
    }
}

/// A frame moving from its previous rectangle to its new one after an intention (FLIP).
#[derive(Clone, Debug)]
pub struct Flip {
    /// The frame's widget.
    pub id: String,
    /// The motion; its end follows the frame's live rectangle (see [`flipped`]).
    pub tween: Tween,
}

/// FLIPs for every frame whose window rectangle changed between `before` and `after`
/// (none with reduced motion); `skip` is left out (for example the widget a flight lands).
pub fn flips_between(
    before: &[(String, Rect)],
    after: &[(String, Rect)],
    now: f64,
    reduced: bool,
    skip: Option<&str>,
    motion: &BoardMotion,
) -> Vec<Flip> {
    if reduced {
        return Vec::new();
    }
    after
        .iter()
        .filter(|(id, _)| Some(id.as_str()) != skip)
        .filter_map(|(id, to)| {
            let (_, from) = before.iter().find(|(b, _)| b == id)?;
            (from != to).then(|| Flip {
                id: id.clone(),
                tween: Tween {
                    from: *from,
                    to: *to,
                    start_ms: now,
                    duration_ms: motion.flip_ms,
                    easing: motion.flip_easing,
                },
            })
        })
        .collect()
}

/// The rectangle at `now` of a frame whose live window rectangle is `rect`, following a
/// running FLIP of `id` (its end tracks `rect`, so a scroll during the FLIP stays exact).
pub fn flipped(flips: &[Flip], id: &str, rect: Rect, now: f64) -> Rect {
    match flips.iter().find(|f| f.id == id) {
        Some(f) if !f.tween.done(now) => {
            let mut tween = f.tween;
            tween.to = rect;
            tween.at(now)
        }
        _ => rect,
    }
}

/// Frames that appeared after a change, fading in while they rise [`ENTER_RISE`].
#[derive(Clone, Debug, PartialEq)]
pub struct Entering {
    /// When they started.
    pub at: f64,
    /// How long they take.
    pub duration: f64,
    /// Their widgets.
    pub widgets: Vec<String>,
    /// The curve.
    pub easing: CubicBezier,
}

impl Entering {
    /// `widgets` entering from `at` over `duration` ms.
    pub fn new(at: f64, duration: f64, widgets: Vec<String>, easing: CubicBezier) -> Self {
        Self {
            at,
            duration,
            widgets,
            easing,
        }
    }
    /// The opacity and downward offset of `id` at `now`, while it enters.
    pub fn offset(&self, id: &str, now: f64) -> Option<(f32, f32)> {
        self.widgets.iter().any(|w| w == id).then(|| {
            let k = self
                .easing
                .ease(((now - self.at) / self.duration).clamp(0.0, 1.0)) as f32;
            (k, ENTER_RISE * (1.0 - k))
        })
    }
    /// Whether every frame has entered.
    pub fn done(&self, now: f64) -> bool {
        now - self.at >= self.duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drag(kind: DragKind) -> Drag<&'static str> {
        Drag::press(
            kind,
            "v",
            Some("main"),
            (0.0, 0.0),
            Rect::new(10.0, 10.0, 50.0, 40.0),
            (0.0, 0.0),
            (),
        )
    }

    #[test]
    fn pickup_rests_at_pointer_minus_four_and_flips_only_changed_frames() {
        let mut g = drag(DragKind::Move);
        g.pointer = (100.0, 60.0);
        g.lifted = true;
        g.lifted_at = 0.0;
        assert_eq!(g.picture(1000.0, false), Rect::new(96.0, 56.0, 50.0, 40.0));
        assert_eq!(g.picture(0.0, false), g.origin);
        let before = vec![
            ("a".to_string(), Rect::new(0.0, 0.0, 1.0, 1.0)),
            ("b".to_string(), Rect::new(5.0, 5.0, 1.0, 1.0)),
        ];
        let after = vec![
            ("a".to_string(), Rect::new(0.0, 0.0, 1.0, 1.0)),
            ("b".to_string(), Rect::new(9.0, 5.0, 1.0, 1.0)),
        ];
        let m = BoardMotion::default();
        let flips = flips_between(&before, &after, 0.0, false, None, &m);
        assert_eq!(flips.len(), 1);
        assert_eq!(flips[0].id, "b");
        assert!(flips_between(&before, &after, 0.0, true, None, &m).is_empty());
    }

    #[test]
    fn a_move_lifts_after_five_pixels_and_tracks_its_direction() {
        let mut g = drag(DragKind::Move);
        assert!(!g.track((3.0, 3.0)));
        assert_eq!(g.dir_x, 1.0);
        assert!(g.track((3.0, 4.0)), "5px from the press");
        g.lift(vec!["main", "side"], 10.0);
        assert!(!g.track((-2.0, 4.0)), "a lifted gesture never lifts again");
        assert_eq!(g.dir_x, -1.0);
        // A vertical-only move keeps the last horizontal direction.
        g.track((-2.0, 9.0));
        assert_eq!(g.dir_x, -1.0);
        assert!(g.picking(100.0) && !g.picking(230.0));
    }

    #[test]
    fn the_pointer_frame_adds_scroll_and_extension() {
        let mut g = drag(DragKind::Move);
        g.scroll0 = (10.0, 20.0);
        g.track((30.0, 40.0));
        g.extend(5.0, 100.0);
        let p = g.pointer_frame((25.0, 20.0), Some("main"));
        assert_eq!((p.dx, p.dy, p.over_origin), (50.0, 40.0, true));
        assert!(!g.pointer_frame((10.0, 20.0), Some("side")).over_origin);
        assert!(g.pointer_frame((10.0, 20.0), None).over_origin);
        g.extend(1000.0, 100.0);
        assert_eq!(g.extension, 100.0);
        assert!(g.toward(3.0) && !g.toward(-3.0));
    }

    #[test]
    fn kinds_map_to_solver_gestures() {
        assert_eq!(DragKind::Move.gesture(), Gesture::Move);
        assert_eq!(
            DragKind::Resize(Direction::Se).gesture(),
            Gesture::Resize(Direction::Se)
        );
        assert_eq!(DragKind::External("t".into()).gesture(), Gesture::Insert);
        assert!(DragKind::Resize(Direction::Ne).horizontal());
        assert!(!DragKind::Resize(Direction::S).horizontal());
    }

    #[test]
    fn flights_land_return_or_shrink() {
        let m = BoardMotion::default();
        let from = Rect::new(100.0, 100.0, 200.0, 100.0);
        let landed = Flight::fly(
            from,
            Landing::Accepted {
                widget: "a".into(),
                rect: Rect::new(0.0, 0.0, 200.0, 100.0),
            },
            (),
            0.0,
            &m,
        );
        assert_eq!(landed.widget.as_deref(), Some("a"));
        assert_eq!(landed.tween.duration_ms, 240.0);
        assert_eq!(landed.rect(240.0), Rect::new(0.0, 0.0, 200.0, 100.0));
        assert_eq!(landed.opacity(0.0), None);
        let shrunk = Flight::fly(
            from,
            Landing::Shrink {
                into: Some(Rect::new(10.0, 10.0, 40.0, 40.0)),
            },
            (),
            0.0,
            &m,
        );
        // Scaled to fit the tile, keeping the picture's proportions.
        assert_eq!(shrunk.tween.to, Rect::new(10.0, 10.0, 40.0, 20.0));
        assert_eq!(shrunk.tween.duration_ms, 220.0);
        assert!((shrunk.opacity(220.0).unwrap() - 0.15).abs() < 1e-6);
        assert!(shrunk.done(220.0) && !shrunk.done(219.0));
    }

    #[test]
    fn flips_track_the_live_rectangle_and_entering_frames_rise() {
        let flips = vec![Flip {
            id: "a".into(),
            tween: Tween {
                from: Rect::new(0.0, 0.0, 10.0, 10.0),
                to: Rect::new(100.0, 0.0, 10.0, 10.0),
                start_ms: 0.0,
                duration_ms: 240.0,
                easing: motion::FLIGHT,
            },
        }];
        let live = Rect::new(120.0, 0.0, 10.0, 10.0);
        assert_eq!(flipped(&flips, "a", live, 0.0), flips[0].tween.from);
        assert_eq!(flipped(&flips, "a", live, 240.0), live);
        assert_eq!(flipped(&flips, "b", live, 0.0), live);
        let e = Entering::new(0.0, 380.0, vec!["n".into()], motion::FLIGHT);
        assert_eq!(e.offset("n", 0.0), Some((0.0, 8.0)));
        assert_eq!(e.offset("n", 380.0), Some((1.0, 0.0)));
        assert_eq!(e.offset("x", 0.0), None);
        assert!(e.done(380.0));
    }

    #[test]
    fn zone_highlights_follow_the_pointer() {
        let mut z = ZoneHover::new(["main", "side"]);
        z.hover(Some("side"), 140.0, motion::EASE);
        assert_eq!(z.over(), Some("side"));
        assert!(z.animating(0.0));
        assert_eq!(z.sample("side", 0.0), 0.0);
        assert_eq!(z.sample("side", 140.0), 1.0);
        assert_eq!(z.sample("main", 140.0), 0.0);
        z.clear();
        assert_eq!((z.over(), z.sample("side", 141.0)), (None, 0.0));
        assert_eq!(z.sample("other", 0.0), 0.0);
    }
}
