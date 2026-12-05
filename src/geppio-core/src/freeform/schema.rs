//! The geometry of stored layouts: the records of reference sizes and placements, and their
//! checks against host-owned constraints. Stored data cannot change executable widget
//! minima, permissions or registry membership.
use geppio_i18n::Msg;
use serde::{Deserialize, Serialize};

use super::policy::constraint_in_region;
use crate::layout::policy::{MAX_COORDINATE, MAX_SIZE, MAX_WIDGETS};
use crate::layout::{
    Constraints, EPSILON, PerRegion, Placement, References, Region, Size, collides,
};
use crate::stored::FormatError;

/// A validated layout: reference sizes and placements.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// Recorded inner reference size per region.
    pub reference: References,
    /// Placements in document order.
    pub placements: Vec<Placement>,
}

/// Why a document was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodecError {
    /// The file is not a readable file of its format and version ([`crate::stored`]).
    Format(FormatError),
    /// The internal diagnostic of a rejected document.
    Rejected(&'static str),
    /// A rejection the user reads (a composition file imported or exported).
    Refused(Msg),
}

impl CodecError {
    /// The diagnostic (the reading rule a file broke, or the message id of a refusal).
    pub fn message(&self) -> &str {
        match self {
            CodecError::Format(error) => error.message(),
            CodecError::Rejected(message) => message,
            CodecError::Refused(msg) => msg.id(),
        }
    }

    /// The message shown to the user, for a refusal.
    pub fn notice(&self) -> Option<Msg> {
        match self {
            CodecError::Refused(msg) => Some(*msg),
            _ => None,
        }
    }
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CodecError::Format(error) => error.fmt(f),
            CodecError::Rejected(message) => f.write_str(message),
            CodecError::Refused(msg) => f.write_str(msg.id()),
        }
    }
}
impl std::error::Error for CodecError {}

impl From<FormatError> for CodecError {
    fn from(error: FormatError) -> Self {
        CodecError::Format(error)
    }
}

/// Shorthand for a rejection.
pub(crate) fn reject<T>(message: &'static str) -> Result<T, CodecError> {
    Err(CodecError::Rejected(message))
}

/// Shorthand for a refusal the user reads.
pub(crate) fn refuse<T>(msg: Msg) -> Result<T, CodecError> {
    Err(CodecError::Refused(msg))
}

/// A width and height in a stored file, in CSS pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeV1 {
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl From<Size> for SizeV1 {
    fn from(size: Size) -> Self {
        Self {
            width: size.width,
            height: size.height,
        }
    }
}

impl From<SizeV1> for Size {
    fn from(size: SizeV1) -> Self {
        Size::new(size.width, size.height)
    }
}

/// The reference size of every region in a stored file.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferencesV1 {
    /// Main.
    pub main: SizeV1,
    /// The Sidebar.
    pub sidebar: SizeV1,
    /// The Bottom panel.
    pub bottom: SizeV1,
}

impl From<&References> for ReferencesV1 {
    fn from(reference: &References) -> Self {
        Self {
            main: reference.main.into(),
            sidebar: reference.sidebar.into(),
            bottom: reference.bottom.into(),
        }
    }
}

/// A placement in a stored file: the view it places, its region, its rectangle and its
/// preferred size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementV1 {
    /// The view it places.
    pub id: String,
    /// Its region.
    pub region: Region,
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
    /// Preferred size.
    pub preferred: SizeV1,
}

impl From<&Placement> for PlacementV1 {
    fn from(p: &Placement) -> Self {
        Self {
            id: p.id.clone(),
            region: p.region,
            x: p.x,
            y: p.y,
            width: p.width,
            height: p.height,
            preferred: p.preferred.into(),
        }
    }
}

/// A positive size of at most `max` on each axis.
fn size(value: SizeV1, max: f64) -> Result<Size, CodecError> {
    let (w, h) = (value.width, value.height);
    if w > 0.0 && h > 0.0 && w <= max && h <= max {
        Ok(Size::new(w, h))
    } else {
        reject("Invalid pixel size")
    }
}

/// The reference sizes: positive and within the coordinate limit.
pub fn check_references(reference: &ReferencesV1) -> Result<References, CodecError> {
    Ok(PerRegion {
        main: size(reference.main, MAX_COORDINATE)?,
        sidebar: size(reference.sidebar, MAX_COORDINATE)?,
        bottom: size(reference.bottom, MAX_COORDINATE)?,
    })
}

/// Checks stored placements against host-owned constraints at `reference`: at most
/// [`MAX_WIDGETS`], each view at most once and declared, within its region's limits and the
/// reference size (the Sidebar's width and the Bottom's height exactly), and clear of its
/// neighbours where `coexist` says they share the region.
pub fn check_layout(
    reference: &ReferencesV1,
    placements: &[PlacementV1],
    constraints: &Constraints,
    coexist: impl Fn(&Placement, &Placement) -> bool,
) -> Result<Layout, CodecError> {
    if placements.len() > MAX_WIDGETS {
        return reject("Unsupported freeform layout");
    }
    let reference = check_references(reference)?;
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::with_capacity(placements.len());
    for p in placements {
        let Some(declared) = constraints.get(&p.id) else {
            return reject("Invalid widget identity/region/position");
        };
        if seen.contains(&p.id.as_str()) || p.x < 0.0 || p.y < 0.0 {
            return reject("Invalid widget identity/region/position");
        }
        seen.push(&p.id);
        let region = p.region;
        let c = constraint_in_region(declared, region);
        let dimensions = size(
            SizeV1 {
                width: p.width,
                height: p.height,
            },
            MAX_SIZE,
        )?;
        let preferred = size(p.preferred, MAX_SIZE)?;
        if !c.allows(region)
            || dimensions.width < c.min.width
            || dimensions.height < c.min.height
            || preferred.width < c.min.width
            || preferred.height < c.min.height
            || dimensions.width > c.max.width
            || dimensions.height > c.max.height
            || p.x + dimensions.width > MAX_COORDINATE
            || p.y + dimensions.height > reference.get(region).height + EPSILON
            || (region == Region::Sidebar
                && (p.x != 0.0 || dimensions.width != reference.sidebar.width))
            || (region == Region::Bottom
                && (p.y != 0.0 || dimensions.height != reference.bottom.height))
        {
            return reject("Invalid widget constraints");
        }
        out.push(Placement {
            id: p.id.clone(),
            region,
            x: p.x,
            y: p.y,
            width: dimensions.width,
            height: dimensions.height,
            preferred,
        });
    }
    for (i, p) in out.iter().enumerate() {
        if out[i + 1..]
            .iter()
            .any(|q| p.region == q.region && coexist(p, q) && collides(&p.bounds(), &q.bounds()))
        {
            return reject("Invalid widget clearance");
        }
    }
    Ok(Layout {
        reference,
        placements: out,
    })
}
