//! The area API: a consumer's [`Board`] of [`Area`]s, each with an [`Arrangement`] and its
//! own parameters (gap, inset, scroll axis, widget budget and acceptance rule), the
//! [`Widget`]s placed in them and the [`Features`] an area turns on.
//!
//! An area turns its parameters into the inputs of the calculation: [`Area::surface`]
//! measures a [`Surface`] with the area's [`Rules`], and [`Area::constraints`] fits each
//! widget to the arrangement and asks the acceptance rule whether it may live there. The
//! board knows nothing about the consumer: area and widget identities are the consumer's
//! own, and a widget carries consumer data (`T`) that the acceptance rule may read.
use std::fmt;
use std::sync::Arc;

use crate::geometry::{allows_resize, valid_layout};
use crate::pickup::{FrameSolution, Pointer, solve_frame};
use crate::policy::{DEFAULT_GAP, DEFAULT_WIDGET_BUDGET};
use crate::projection::{Projection, project};
use crate::reflow::BlockReason;
use crate::transfer::transfer;
use crate::types::{
    Arrangement, Constraint, Constraints, Direction, Gesture, Placement, Rules, Size, Surface,
};

/// The space between an area's edge and its widget surface, in CSS pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inset {
    /// Left and right inset.
    pub x: f64,
    /// Top and bottom inset.
    pub y: f64,
}

impl Inset {
    /// An inset.
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    /// The same inset on every side.
    pub const fn uniform(value: f64) -> Self {
        Self { x: value, y: value }
    }
}

/// The axes on which an area scrolls when its content outgrows its viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScrollAxis {
    /// The area never scrolls.
    None,
    /// The area scrolls horizontally.
    Horizontal,
    /// The area scrolls vertically.
    Vertical,
    /// The area scrolls on both axes.
    Both,
}

impl ScrollAxis {
    /// The default of an arrangement: a free area scrolls on both axes, a vertical stack
    /// (vertically unbounded) vertically and a horizontal stack (bounded) never.
    pub const fn of(arrangement: Arrangement) -> Self {
        match arrangement {
            Arrangement::Free => ScrollAxis::Both,
            Arrangement::VerticalStack => ScrollAxis::Vertical,
            Arrangement::HorizontalStack => ScrollAxis::None,
        }
    }
}

/// The optional behaviours of an area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Features {
    /// A snapped frame reports the guide lines of its alignment.
    pub alignment_guides: bool,
    /// Neighbours give way to a request (bounded reflow). Off, a request is accepted only
    /// when it fits among neighbours that never move.
    pub reflow: bool,
    /// A request snaps to the edges, centres and gap spacing of its peers, with hysteresis.
    pub snapping: bool,
    /// The area may be expanded horizontally: an expanded surface is horizontally
    /// unbounded and its projection keeps the stored horizontal geometry.
    pub horizontal_expansion: bool,
}

impl Features {
    /// The default of an arrangement: guides, reflow and snapping on; horizontal expansion
    /// available to a free area only.
    pub const fn of(arrangement: Arrangement) -> Self {
        Self {
            alignment_guides: true,
            reflow: true,
            snapping: true,
            horizontal_expansion: matches!(arrangement, Arrangement::Free),
        }
    }
}

/// A widget as the board sees it: a consumer identity, its sizing contract and consumer data
/// the acceptance rules may read.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget<T = ()> {
    /// Consumer identity, unique within a board.
    pub id: String,
    /// Minimum size.
    pub min: Size,
    /// Maximum size.
    pub max: Size,
    /// Whether the left and right edges may resize (the width may change).
    pub resize_x: bool,
    /// Whether the top and bottom edges may resize (the height may change).
    pub resize_y: bool,
    /// Consumer data (for example the areas a widget is meant for).
    pub data: T,
}

impl Widget<()> {
    /// A widget resizable on both axes, without consumer data.
    pub fn new(id: impl Into<String>, min: Size, max: Size) -> Self {
        Self::with_data(id, min, max, ())
    }
}

impl<T> Widget<T> {
    /// A widget resizable on both axes, carrying consumer data.
    pub fn with_data(id: impl Into<String>, min: Size, max: Size, data: T) -> Self {
        Self {
            id: id.into(),
            min,
            max,
            resize_x: true,
            resize_y: true,
            data,
        }
    }
    /// This widget with the given resizable axes.
    pub fn resizing(mut self, x: bool, y: bool) -> Self {
        self.resize_x = x;
        self.resize_y = y;
        self
    }
    /// Whether a resize handle may move under this widget's edges.
    pub fn allows(&self, direction: Direction) -> bool {
        allows_resize(direction, &self.constraint(true))
    }
    /// The solver constraint of this widget; `allowed` says whether it may live in the area
    /// being solved.
    pub fn constraint(&self, allowed: bool) -> Constraint {
        Constraint {
            min: self.min,
            max: self.max,
            resize_x: self.resize_x,
            resize_y: self.resize_y,
            allowed,
        }
    }
}

impl<T: Clone> Widget<T> {
    /// This widget fitted to an arrangement measured at `size`: a vertical stack's widgets
    /// take the surface width and a horizontal stack's widgets the surface height, and
    /// neither may resize on that axis. A free area keeps the widget as is.
    pub fn fitted(&self, arrangement: Arrangement, size: Size) -> Self {
        let mut fitted = self.clone();
        let (min, max, resize) = fit(
            arrangement,
            size,
            (self.min, self.max, (self.resize_x, self.resize_y)),
        );
        fitted.min = min;
        fitted.max = max;
        (fitted.resize_x, fitted.resize_y) = resize;
        fitted
    }
}

/// A sizing contract (`min`, `max`, `(resize_x, resize_y)`).
pub type Sizing = (Size, Size, (bool, bool));

/// Fits a sizing contract to an arrangement measured at `size` (see [`Widget::fitted`]). A
/// minimum larger than the surface stays larger, so the widget never fits.
pub fn fit(arrangement: Arrangement, size: Size, (min, max, resize): Sizing) -> Sizing {
    let vertical = arrangement == Arrangement::VerticalStack;
    let horizontal = arrangement == Arrangement::HorizontalStack;
    (
        Size::new(
            if vertical {
                crate::js::max(min.width, size.width)
            } else {
                min.width
            },
            if horizontal {
                crate::js::max(min.height, size.height)
            } else {
                min.height
            },
        ),
        Size::new(
            if vertical { size.width } else { max.width },
            if horizontal { size.height } else { max.height },
        ),
        (resize.0 && !vertical, resize.1 && !horizontal),
    )
}

/// Why an area refused a widget or a transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The area's acceptance rule refused the widget, with the consumer's reason.
    Rejected(String),
    /// The area already holds its widget budget.
    Full,
    /// The area's surface is smaller than the widget's minimum size.
    TooSmall,
    /// The area's current layout, or the request, violates the contract.
    Invalid,
    /// The bounded search found no layout ([`BlockReason::Space`]) or ran out of operations
    /// ([`BlockReason::Budget`]).
    Blocked(BlockReason),
    /// The board has no area with that identity.
    UnknownArea,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Rejected(reason) => f.write_str(reason),
            Refusal::Full => f.write_str("the area holds its widget budget"),
            Refusal::TooSmall => f.write_str("the area is smaller than the widget minimum"),
            Refusal::Invalid => f.write_str("the layout violates the contract"),
            Refusal::Blocked(reason) => write!(f, "no layout ({})", reason.as_str()),
            Refusal::UnknownArea => f.write_str("unknown area"),
        }
    }
}

impl std::error::Error for Refusal {}

/// A consumer predicate that decides whether a widget may live in an area: `Err` carries
/// the reason of a refusal.
pub type Acceptance<T> = Arc<dyn Fn(&Widget<T>) -> Result<(), String> + Send + Sync>;

/// One area of a board: a consumer identity, an [`Arrangement`] and its parameters.
pub struct Area<T = ()> {
    /// Consumer identity, unique within a board.
    pub id: String,
    /// How the area arranges its widgets.
    pub arrangement: Arrangement,
    /// Clearance between widgets on a separating axis.
    pub gap: f64,
    /// The space between the area's edge and its widget surface.
    pub inset: Inset,
    /// The axes on which the area scrolls.
    pub scroll: ScrollAxis,
    /// The most widgets the area holds.
    pub budget: usize,
    /// The behaviours the area turns on.
    pub features: Features,
    acceptance: Option<Acceptance<T>>,
}

impl<T> Clone for Area<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            arrangement: self.arrangement,
            gap: self.gap,
            inset: self.inset,
            scroll: self.scroll,
            budget: self.budget,
            features: self.features,
            acceptance: self.acceptance.clone(),
        }
    }
}

impl<T> fmt::Debug for Area<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Area")
            .field("id", &self.id)
            .field("arrangement", &self.arrangement)
            .field("gap", &self.gap)
            .field("inset", &self.inset)
            .field("scroll", &self.scroll)
            .field("budget", &self.budget)
            .field("features", &self.features)
            .field("acceptance", &self.acceptance.as_ref().map(|_| "rule"))
            .finish()
    }
}

impl<T> Area<T> {
    /// An area with the defaults of its arrangement: [`DEFAULT_GAP`], no inset,
    /// [`ScrollAxis::of`], [`DEFAULT_WIDGET_BUDGET`], [`Features::of`] and no acceptance
    /// rule (every widget is accepted).
    pub fn new(id: impl Into<String>, arrangement: Arrangement) -> Self {
        Self {
            id: id.into(),
            arrangement,
            gap: DEFAULT_GAP,
            inset: Inset::default(),
            scroll: ScrollAxis::of(arrangement),
            budget: DEFAULT_WIDGET_BUDGET,
            features: Features::of(arrangement),
            acceptance: None,
        }
    }
    /// This area with another gap.
    pub fn with_gap(mut self, gap: f64) -> Self {
        self.gap = gap;
        self
    }
    /// This area with another inset.
    pub fn with_inset(mut self, inset: Inset) -> Self {
        self.inset = inset;
        self
    }
    /// This area with another scroll axis.
    pub fn with_scroll(mut self, scroll: ScrollAxis) -> Self {
        self.scroll = scroll;
        self
    }
    /// This area with another widget budget.
    pub fn with_budget(mut self, budget: usize) -> Self {
        self.budget = budget;
        self
    }
    /// This area with other features.
    pub fn with_features(mut self, features: Features) -> Self {
        self.features = features;
        self
    }
    /// This area with an acceptance rule: `rule` returns `Err(reason)` for a widget that may
    /// not live here.
    pub fn accepting(
        mut self,
        rule: impl Fn(&Widget<T>) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        self.acceptance = Some(Arc::new(rule));
        self
    }

    /// The solving parameters this area gives its surfaces.
    pub fn rules(&self) -> Rules {
        Rules {
            gap: self.gap,
            budget: self.budget,
            expandable: self.features.horizontal_expansion,
        }
    }
    /// The surface of this area measured at an inner size; `expanded` is honoured only when
    /// the area has [`Features::horizontal_expansion`].
    pub fn surface(&self, width: f64, height: f64, expanded: bool) -> Surface {
        Surface::new(self.arrangement, width, height, expanded).with_rules(self.rules())
    }
    /// Whether the acceptance rule lets `widget` live in this area.
    pub fn accepts(&self, widget: &Widget<T>) -> Result<(), Refusal> {
        match &self.acceptance {
            Some(rule) => rule(widget).map_err(Refusal::Rejected),
            None => Ok(()),
        }
    }
    /// Whether `widget` may join this area while it holds `held` other widgets: the
    /// acceptance rule first, then the widget budget.
    pub fn admits(&self, held: usize, widget: &Widget<T>) -> Result<(), Refusal> {
        self.accepts(widget)?;
        if held >= self.budget {
            return Err(Refusal::Full);
        }
        Ok(())
    }
    /// The solver constraint of a widget declared as is (no fitting); `allowed` comes from
    /// the acceptance rule.
    pub fn constraint(&self, widget: &Widget<T>) -> Constraint {
        widget.constraint(self.accepts(widget).is_ok())
    }
}

impl<T: Clone> Area<T> {
    /// The solver constraints of `widgets` on `surface`: each widget fitted to the
    /// arrangement ([`Widget::fitted`]) and allowed when the acceptance rule accepts it as
    /// declared.
    pub fn constraints(&self, widgets: &[Widget<T>], surface: &Surface) -> Constraints {
        widgets
            .iter()
            .map(|w| {
                let allowed = self.accepts(w).is_ok();
                let fitted = w.fitted(self.arrangement, surface.size());
                (w.id.clone(), fitted.constraint(allowed))
            })
            .collect()
    }
    /// Whether `placements` are a valid layout of this area on `surface`.
    pub fn valid(
        &self,
        placements: &[Placement],
        surface: &Surface,
        widgets: &[Widget<T>],
    ) -> bool {
        valid_layout(placements, surface, &self.constraints(widgets, surface))
    }
    /// One pointer frame of a gesture picked up in this area (see [`solve_frame`]), with
    /// this area's features.
    #[allow(clippy::too_many_arguments)] // The frame, its scene and the area's surface.
    pub fn frame(
        &self,
        scene: &[Placement],
        original: &Placement,
        kind: Gesture,
        pointer: Pointer,
        held: Option<&crate::alignment::AlignmentLocks>,
        surface: &Surface,
        widgets: &[Widget<T>],
    ) -> Option<FrameSolution> {
        solve_frame(
            scene,
            original,
            kind,
            pointer,
            held,
            surface,
            &self.constraints(widgets, surface),
            self.features,
        )
    }
    /// Receives `widget` into this area (see [`transfer`]): the acceptance rule and the
    /// budget first, then a vacant seed or a bounded insertion. `peers` are the area's
    /// current placements, `arriving` the widget's placement wherever it is now.
    #[allow(clippy::too_many_arguments)] // The arrival, the destination and its measure.
    pub fn receive(
        &self,
        peers: &[Placement],
        arriving: &Placement,
        widget: &Widget<T>,
        widgets: &[Widget<T>],
        size: Size,
        expanded: bool,
        at: Option<(f64, f64)>,
    ) -> Result<Vec<Placement>, Refusal> {
        self.accepts(widget)?;
        let surface = self.surface(size.width, size.height, expanded);
        let mut all = widgets.to_vec();
        if !all.iter().any(|w| w.id == widget.id) {
            all.push(widget.clone());
        }
        transfer(
            peers,
            arriving,
            &widget.constraint(true),
            &self.constraints(&all, &surface),
            &surface,
            at,
        )
    }
    /// Projects this area's stored placements, recorded at `reference`, into `available`
    /// (see [`project`]).
    pub fn project(
        &self,
        placements: &[Placement],
        reference: Size,
        available: Size,
        expanded: bool,
        widgets: &[Widget<T>],
    ) -> Projection {
        let cs = widgets
            .iter()
            .map(|w| (w.id.clone(), w.constraint(true)))
            .collect();
        project(
            placements,
            reference,
            &self.surface(available.width, available.height, expanded),
            &cs,
        )
    }
}

/// A consumer's set of areas.
pub struct Board<T = ()> {
    areas: Vec<Area<T>>,
}

impl<T> Clone for Board<T> {
    fn clone(&self) -> Self {
        Self {
            areas: self.areas.clone(),
        }
    }
}

impl<T> fmt::Debug for Board<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Board").field("areas", &self.areas).finish()
    }
}

impl<T> Default for Board<T> {
    fn default() -> Self {
        Self { areas: Vec::new() }
    }
}

impl<T> Board<T> {
    /// An empty board.
    pub fn new() -> Self {
        Self::default()
    }
    /// This board with one more area (an area with the same identity is replaced in place).
    pub fn with(mut self, area: Area<T>) -> Self {
        self.insert(area);
        self
    }
    /// Adds an area, replacing one with the same identity in place.
    pub fn insert(&mut self, area: Area<T>) {
        match self.areas.iter_mut().find(|a| a.id == area.id) {
            Some(slot) => *slot = area,
            None => self.areas.push(area),
        }
    }
    /// The area with an identity.
    pub fn area(&self, id: &str) -> Option<&Area<T>> {
        self.areas.iter().find(|a| a.id == id)
    }
    /// The mutable area with an identity (to change its parameters or toggles).
    pub fn area_mut(&mut self, id: &str) -> Option<&mut Area<T>> {
        self.areas.iter_mut().find(|a| a.id == id)
    }
    /// The areas in insertion order.
    pub fn areas(&self) -> &[Area<T>] {
        &self.areas
    }
}

impl<T: Clone> Board<T> {
    /// Transfers `widget` into the area `to` (see [`Area::receive`]), or the reason the
    /// destination refuses it. The source area keeps no say: the consumer removes the
    /// widget from it when the transfer succeeds.
    #[allow(clippy::too_many_arguments)] // The arrival, the destination and its measure.
    pub fn transfer(
        &self,
        to: &str,
        peers: &[Placement],
        arriving: &Placement,
        widget: &Widget<T>,
        widgets: &[Widget<T>],
        size: Size,
        expanded: bool,
        at: Option<(f64, f64)>,
    ) -> Result<Vec<Placement>, Refusal> {
        self.area(to)
            .ok_or(Refusal::UnknownArea)?
            .receive(peers, arriving, widget, widgets, size, expanded, at)
    }
}
