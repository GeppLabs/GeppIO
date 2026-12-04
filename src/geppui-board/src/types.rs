//! Layout value types. Geometry is in CSS pixels; fractional values are
//! intentional and there is no cell topology.
use crate::geometry::too_close;
use crate::policy::{DEFAULT_GAP, DEFAULT_WIDGET_BUDGET};

/// A width and height in CSS pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Size {
    /// A size.
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
    /// The extent along an axis (`width` for x, `height` for y).
    pub fn along(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.width,
            Axis::Y => self.height,
        }
    }
    /// Mutable extent along an axis.
    pub fn along_mut(&mut self, axis: Axis) -> &mut f64 {
        match axis {
            Axis::X => &mut self.width,
            Axis::Y => &mut self.height,
        }
    }
}

/// A rectangle in CSS pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Bounds {
    /// A rectangle.
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    /// The start coordinate along an axis.
    pub fn start(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.x,
            Axis::Y => self.y,
        }
    }
    /// The extent along an axis.
    pub fn extent(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.width,
            Axis::Y => self.height,
        }
    }
    /// Mutable start coordinate along an axis.
    pub fn start_mut(&mut self, axis: Axis) -> &mut f64 {
        match axis {
            Axis::X => &mut self.x,
            Axis::Y => &mut self.y,
        }
    }
    /// Mutable extent along an axis.
    pub fn extent_mut(&mut self, axis: Axis) -> &mut f64 {
        match axis {
            Axis::X => &mut self.width,
            Axis::Y => &mut self.height,
        }
    }
    /// The size of the rectangle.
    pub fn size(&self) -> Size {
        Size::new(self.width, self.height)
    }
}

/// A geometric axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    /// Horizontal.
    X,
    /// Vertical.
    Y,
}

impl Axis {
    /// `"x"` or `"y"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Axis::X => "x",
            Axis::Y => "y",
        }
    }
    /// The orthogonal axis.
    pub fn cross(self) -> Axis {
        match self {
            Axis::X => Axis::Y,
            Axis::Y => Axis::X,
        }
    }
    /// Parses `"x"` or `"y"`.
    pub fn parse(value: &str) -> Option<Axis> {
        match value {
            "x" => Some(Axis::X),
            "y" => Some(Axis::Y),
            _ => None,
        }
    }
}

/// How an area arranges its widgets. The arrangement alone decides which coordinate is
/// pinned, which extent is unbounded, and on which axes reflow searches and alignment snaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Arrangement {
    /// Widgets move on both axes. An expanded free area is horizontally unbounded; reflow
    /// searches the axes the gesture moves.
    Free,
    /// Widgets stack vertically: x is pinned at 0, the height is always unbounded, reflow
    /// searches y only and alignment never snaps on x.
    VerticalStack,
    /// Widgets stack horizontally: y is pinned at 0, reflow searches x only and alignment
    /// never snaps on y. The width stays bounded even when the surface is expanded.
    HorizontalStack,
}

/// A resize handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// North (top edge).
    N,
    /// East (right edge).
    E,
    /// South (bottom edge).
    S,
    /// West (left edge).
    W,
    /// North-east corner.
    Ne,
    /// North-west corner.
    Nw,
    /// South-east corner.
    Se,
    /// South-west corner.
    Sw,
}

impl Direction {
    /// Every direction, in a fixed order.
    pub const ALL: [Direction; 8] = [
        Direction::N,
        Direction::E,
        Direction::S,
        Direction::W,
        Direction::Ne,
        Direction::Nw,
        Direction::Se,
        Direction::Sw,
    ];
    /// The serialized name (`"n"`, `"ne"`, …).
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::N => "n",
            Direction::E => "e",
            Direction::S => "s",
            Direction::W => "w",
            Direction::Ne => "ne",
            Direction::Nw => "nw",
            Direction::Se => "se",
            Direction::Sw => "sw",
        }
    }
    /// Parses a serialized name.
    pub fn parse(value: &str) -> Option<Direction> {
        Direction::ALL.into_iter().find(|d| d.as_str() == value)
    }
    /// Whether the handle moves a horizontal edge (`/[ew]/`).
    pub fn horizontal(self) -> bool {
        self.as_str().contains(['e', 'w'])
    }
    /// Whether the handle moves a vertical edge (`/[ns]/`).
    pub fn vertical(self) -> bool {
        self.as_str().contains(['n', 's'])
    }
}

/// The kind of a geometry intention.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gesture {
    /// Move without resizing.
    Move,
    /// Insertion of a new active rectangle; the inserted placement is exempt from the
    /// entry validation of the snapshot.
    Insert,
    /// Resize from a handle; the opposite edges stay anchored.
    Resize(Direction),
}

impl Gesture {
    /// The string form (`'move' | 'insert' | Direction`). Several predicates test
    /// characters of this string.
    pub fn name(self) -> &'static str {
        match self {
            Gesture::Move => "move",
            Gesture::Insert => "insert",
            Gesture::Resize(d) => d.as_str(),
        }
    }
    /// `kind.includes(c)`.
    pub fn has(self, c: char) -> bool {
        self.name().contains(c)
    }
    /// Parses `'move'`, `'insert'` or a direction.
    pub fn parse(value: &str) -> Option<Gesture> {
        match value {
            "move" => Some(Gesture::Move),
            "insert" => Some(Gesture::Insert),
            other => Direction::parse(other).map(Gesture::Resize),
        }
    }
}

/// A placed widget frame: actual geometry plus the preferred (automatic baseline) size.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// View identity.
    pub id: String,
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
    /// Preferred size that recovery restores when space allows.
    pub preferred: Size,
    /// Whether this placement belongs to the area being solved. A layout that contains a
    /// placement of another area is never valid.
    pub in_area: bool,
}

impl Placement {
    /// A placement of the area being solved whose preferred size equals its actual size.
    pub fn new(id: impl Into<String>, bounds: Bounds) -> Self {
        Self {
            id: id.into(),
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            preferred: bounds.size(),
            in_area: true,
        }
    }
    /// The actual rectangle.
    pub fn bounds(&self) -> Bounds {
        Bounds::new(self.x, self.y, self.width, self.height)
    }
    /// Replaces the actual rectangle.
    pub fn set_bounds(&mut self, b: Bounds) {
        self.x = b.x;
        self.y = b.y;
        self.width = b.width;
        self.height = b.height;
    }
    /// This placement with another rectangle.
    pub fn with_bounds(&self, b: Bounds) -> Self {
        let mut next = self.clone();
        next.set_bounds(b);
        next
    }
    /// The actual size.
    pub fn size(&self) -> Size {
        Size::new(self.width, self.height)
    }
    /// Start coordinate along an axis.
    pub fn start(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.x,
            Axis::Y => self.y,
        }
    }
    /// Extent along an axis.
    pub fn extent(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.width,
            Axis::Y => self.height,
        }
    }
}

/// Sizing contract of a widget in the area being solved (`Constraint`).
#[derive(Clone, Debug, PartialEq)]
pub struct Constraint {
    /// Minimum size.
    pub min: Size,
    /// Maximum size.
    pub max: Size,
    /// Whether the width may change.
    pub resize_x: bool,
    /// Whether the height may change.
    pub resize_y: bool,
    /// Whether the widget may live in the area being solved. A layout that contains a
    /// placement whose widget is not allowed is never valid.
    pub allowed: bool,
}

/// Constraints keyed by view identity, in insertion order (`Constraints`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Constraints {
    entries: Vec<(String, Constraint)>,
}

impl Constraints {
    /// An empty map.
    pub fn new() -> Self {
        Self::default()
    }
    /// The constraint of an identity.
    pub fn get(&self, id: &str) -> Option<&Constraint> {
        self.entries.iter().find(|(k, _)| k == id).map(|(_, c)| c)
    }
    /// Inserts or replaces (keeping the first position, like `Object.fromEntries`).
    pub fn insert(&mut self, id: impl Into<String>, constraint: Constraint) {
        let id = id.into();
        match self.entries.iter_mut().find(|(k, _)| *k == id) {
            Some(slot) => slot.1 = constraint,
            None => self.entries.push((id, constraint)),
        }
    }
    /// Entries in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Constraint)> {
        self.entries.iter().map(|(k, c)| (k.as_str(), c))
    }
    /// Maps every constraint, keeping identities and order.
    pub fn map(&self, f: impl Fn(&Constraint) -> Constraint) -> Self {
        Self {
            entries: self
                .entries
                .iter()
                .map(|(k, c)| (k.clone(), f(c)))
                .collect(),
        }
    }
    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    /// Whether the map is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl FromIterator<(String, Constraint)> for Constraints {
    fn from_iter<I: IntoIterator<Item = (String, Constraint)>>(iter: I) -> Self {
        let mut out = Self::new();
        for (k, c) in iter {
            out.insert(k, c);
        }
        out
    }
}

/// The solving parameters an area gives its surface: the clearance between widgets, the
/// widget budget and whether horizontal expansion is honoured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    /// Clearance between widgets on a separating axis, also the spacing of spacing guides.
    pub gap: f64,
    /// The most widgets a valid layout of the area holds.
    pub budget: usize,
    /// Whether the surface honours [`Surface::expanded`].
    pub expandable: bool,
}

impl Rules {
    /// The default rules of an arrangement: [`DEFAULT_GAP`], [`DEFAULT_WIDGET_BUDGET`], and
    /// horizontal expansion honoured by a free area only.
    pub const fn of(arrangement: Arrangement) -> Self {
        Self {
            gap: DEFAULT_GAP,
            budget: DEFAULT_WIDGET_BUDGET,
            expandable: matches!(arrangement, Arrangement::Free),
        }
    }
}

/// A measured area surface: inner size, arrangement, the horizontal expansion option and
/// the area's solving [`Rules`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// How the area arranges its widgets.
    pub arrangement: Arrangement,
    /// Inner width.
    pub width: f64,
    /// Inner height.
    pub height: f64,
    /// Whether the area is horizontally expanded (honoured only when
    /// [`Rules::expandable`]).
    pub expanded: bool,
    /// The area's solving parameters.
    pub rules: Rules,
}

impl Surface {
    /// A surface with the default rules of its arrangement ([`Rules::of`]).
    pub const fn new(arrangement: Arrangement, width: f64, height: f64, expanded: bool) -> Self {
        Self {
            arrangement,
            width,
            height,
            expanded,
            rules: Rules::of(arrangement),
        }
    }
    /// This surface with other solving parameters.
    pub const fn with_rules(self, rules: Rules) -> Self {
        Self { rules, ..self }
    }
    /// The surface size.
    pub fn size(&self) -> Size {
        Size::new(self.width, self.height)
    }
    /// Whether two rectangles violate this surface's widget clearance ([`Rules::gap`]).
    pub fn collides(&self, a: &Bounds, b: &Bounds) -> bool {
        too_close(a, b, Size::new(self.rules.gap, self.rules.gap))
    }
}
