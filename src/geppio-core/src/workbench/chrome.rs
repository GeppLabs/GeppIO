//! Confirmed region chrome: the visibility and size of the Sidebar and the Bottom panel.
use serde::{Deserialize, Serialize};

use crate::freeform::CodecError;
use crate::freeform::schema::reject;
use crate::shell::{BOTTOM_LIMITS, Limits, SIDEBAR_LIMITS};
use crate::stored;

/// A region with chrome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeRegion {
    /// The docked Sidebar.
    Sidebar,
    /// The Bottom tray.
    Bottom,
}

impl ChromeRegion {
    /// Both regions, in order.
    pub const ALL: [ChromeRegion; 2] = [ChromeRegion::Sidebar, ChromeRegion::Bottom];
    /// `'sidebar' | 'bottom'`.
    pub fn as_str(self) -> &'static str {
        match self {
            ChromeRegion::Sidebar => "sidebar",
            ChromeRegion::Bottom => "bottom",
        }
    }
    /// Accepted size limits (`CHROME_LIMITS`).
    pub fn limits(self) -> Limits {
        match self {
            ChromeRegion::Sidebar => SIDEBAR_LIMITS,
            ChromeRegion::Bottom => BOTTOM_LIMITS,
        }
    }
}

/// Visibility and size of one region.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionChrome {
    /// Whether the region is shown.
    pub visible: bool,
    /// Requested size in CSS pixels.
    pub size: f64,
}

/// Chrome of both regions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkbenchChrome {
    /// Sidebar.
    pub sidebar: RegionChrome,
    /// Bottom.
    pub bottom: RegionChrome,
}

impl WorkbenchChrome {
    /// The chrome of a region.
    pub fn get(&self, region: ChromeRegion) -> &RegionChrome {
        match region {
            ChromeRegion::Sidebar => &self.sidebar,
            ChromeRegion::Bottom => &self.bottom,
        }
    }
}

/// A partial chrome record (saved compositions).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChromePatchEntry {
    /// Size, when recorded.
    pub size: Option<f64>,
    /// Visibility, when recorded.
    pub visible: Option<bool>,
}

/// Partial chrome of both regions (`ChromePatch`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChromePatch {
    /// Sidebar part.
    pub sidebar: Option<ChromePatchEntry>,
    /// Bottom part.
    pub bottom: Option<ChromePatchEntry>,
}

/// The default chrome: both regions visible at their initial sizes.
pub fn default_chrome() -> WorkbenchChrome {
    WorkbenchChrome {
        sidebar: RegionChrome {
            visible: true,
            size: 283.0,
        },
        bottom: RegionChrome {
            visible: true,
            size: 167.0,
        },
    }
}

/// The chrome of a stored document: both regions, each with its visibility and size.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChromeV1 {
    sidebar: RegionChromeV1,
    bottom: RegionChromeV1,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegionChromeV1 {
    visible: bool,
    size: f64,
}

/// The chrome a saved composition remembers: either region, each with either field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChromePatchV1 {
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    sidebar: Option<PatchEntryV1>,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    bottom: Option<PatchEntryV1>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchEntryV1 {
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    visible: Option<bool>,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    size: Option<f64>,
}

fn within(region: ChromeRegion, size: f64) -> Result<f64, CodecError> {
    let limits = region.limits();
    if size < limits.min || size > limits.max {
        return reject("Invalid chrome size/visibility");
    }
    Ok(size)
}

/// The confirmed chrome of a stored document: sizes within each region's limits.
pub(crate) fn check_chrome(stored: &ChromeV1) -> Result<WorkbenchChrome, CodecError> {
    let region = |part: ChromeRegion, value: &RegionChromeV1| -> Result<_, CodecError> {
        Ok(RegionChrome {
            visible: value.visible,
            size: within(part, value.size)?,
        })
    };
    Ok(WorkbenchChrome {
        sidebar: region(ChromeRegion::Sidebar, &stored.sidebar)?,
        bottom: region(ChromeRegion::Bottom, &stored.bottom)?,
    })
}

/// A remembered chrome: a region it names holds at least one field, sizes within limits.
pub(crate) fn check_patch(stored: &ChromePatchV1) -> Result<ChromePatch, CodecError> {
    let entry = |part: ChromeRegion, value: Option<PatchEntryV1>| match value {
        None => Ok(None),
        Some(PatchEntryV1 {
            visible: None,
            size: None,
        }) => reject("Invalid chrome size/visibility"),
        Some(e) => Ok(Some(ChromePatchEntry {
            size: e.size.map(|size| within(part, size)).transpose()?,
            visible: e.visible,
        })),
    };
    Ok(ChromePatch {
        sidebar: entry(ChromeRegion::Sidebar, stored.sidebar)?,
        bottom: entry(ChromeRegion::Bottom, stored.bottom)?,
    })
}

/// Applies a patch over a chrome.
pub fn apply_chrome(source: &WorkbenchChrome, patch: &ChromePatch) -> WorkbenchChrome {
    let merge = |base: RegionChrome, entry: Option<ChromePatchEntry>| match entry {
        Some(e) => RegionChrome {
            visible: e.visible.unwrap_or(base.visible),
            size: e.size.unwrap_or(base.size),
        },
        None => base,
    };
    WorkbenchChrome {
        sidebar: merge(source.sidebar, patch.sidebar),
        bottom: merge(source.bottom, patch.bottom),
    }
}

/// The stored form of a chrome.
pub(crate) fn chrome_record(chrome: &WorkbenchChrome) -> ChromeV1 {
    let region = |r: &RegionChrome| RegionChromeV1 {
        visible: r.visible,
        size: r.size,
    };
    ChromeV1 {
        sidebar: region(&chrome.sidebar),
        bottom: region(&chrome.bottom),
    }
}

/// The stored form of a remembered chrome.
pub(crate) fn patch_record(patch: &ChromePatch) -> ChromePatchV1 {
    let entry = |e: Option<ChromePatchEntry>| {
        e.map(|e| PatchEntryV1 {
            visible: e.visible,
            size: e.size,
        })
    };
    ChromePatchV1 {
        sidebar: entry(patch.sidebar),
        bottom: entry(patch.bottom),
    }
}
