//! Shell geometry of the workbench, derived each frame from the viewport and the animated
//! region tracks. Every value is in CSS pixels.
use crate::geometry::Rect;

/// The compact title bar.
pub const HEADER: f64 = 34.0;
/// The Sidebar heading ("FERRAMENTAS" and the pin) inside the Sidebar column only: docked,
/// peek and floating. Main, Bottom and the catalog start right below the title bar.
pub const SIDEBAR_HEADER: f64 = 40.0;
pub const STATUS: f64 = 25.0;
pub const RAIL: f64 = 48.0;
pub const SPACE_X: f64 = 11.0;
pub const SPACE_Y: f64 = 9.0;
pub const FLOATING_WIDTH: f64 = 238.0;
pub const FLOATING_GAP: f64 = 11.0;
pub const SIDEBAR_INSET: f64 = 15.0;
pub const WORKSPACE_RADIUS: f64 = 22.0;
pub const BOTTOM_RADIUS: f64 = 17.0;

/// Accepted region size limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub min: f64,
    pub max: f64,
    pub initial: f64,
}

pub const SIDEBAR_LIMITS: Limits = Limits {
    min: 180.0,
    max: 430.0,
    initial: 283.0,
};
pub const BOTTOM_LIMITS: Limits = Limits {
    min: 125.0,
    max: 250.0,
    initial: 167.0,
};

/// The Sidebar maximum also leaves 160px for Main.
pub fn sidebar_max(area_width: f64) -> f64 {
    SIDEBAR_LIMITS
        .max
        .min(area_width - RAIL - 160.0)
        .max(SIDEBAR_LIMITS.min)
}

/// Requested region sizes and the current animated tracks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tracks {
    /// `48 + sidebar width` when docked, `48` when hidden (animated).
    pub sidebar: f64,
    /// Bottom height when docked, `0` when hidden (animated).
    pub bottom: f64,
    /// Requested Sidebar content width (`--sidebar-width`), fixed while the track animates.
    pub sidebar_width: f64,
    /// Requested Bottom height (`--bottom-height`).
    pub bottom_height: f64,
    /// Widget catalog column (`--catalog-track`, 0↔480 while editing).
    pub catalog: f64,
}

impl Default for Tracks {
    fn default() -> Self {
        Self {
            sidebar: RAIL + SIDEBAR_LIMITS.initial,
            bottom: BOTTOM_LIMITS.initial,
            sidebar_width: SIDEBAR_LIMITS.initial,
            bottom_height: BOTTOM_LIMITS.initial,
            catalog: 0.0,
        }
    }
}

/// Every rectangle of the shell for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShellLayout {
    pub viewport: Rect,
    pub header: Rect,
    pub status: Rect,
    /// Window area between the title bar and the status bar (`.work-area`).
    pub work: Rect,
    pub rail: Rect,
    /// Clip box of the docked Sidebar (`.host-sidebar-content`), width follows the track.
    pub sidebar_clip: Rect,
    /// Fixed-width Sidebar viewport (content does not reflow while the track animates).
    pub sidebar_viewport: Rect,
    /// The docked Sidebar's widget list below its 40px heading (fixed width, like the
    /// viewport).
    pub sidebar_body: Rect,
    /// Workspace surface whose 22px top-left corner is the concave join.
    pub workspace: Rect,
    /// Main region and its port (inside 9/11px padding).
    pub main: Rect,
    pub main_port: Rect,
    /// Clip box of the Bottom region (height = track) and the fixed-height tray inside it.
    pub bottom_clip: Rect,
    pub bottom_surface: Rect,
    /// Floating Sidebar panel and the peek backdrop (1px inside the outline).
    pub floating: Rect,
    pub backdrop: Rect,
    /// The catalog column at the right of Main and Bottom (width = catalog track).
    pub catalog: Rect,
}

impl ShellLayout {
    pub fn compute(width: f64, height: f64, tracks: Tracks) -> Self {
        let track = tracks.sidebar.max(RAIL);
        let work_top = HEADER;
        let work_bottom = height - STATUS;
        let bottom_track = tracks.bottom.max(0.0);
        let catalog = tracks.catalog.clamp(0.0, width);
        let main = Rect::new(
            track,
            work_top,
            (width - track - catalog).max(0.0),
            (work_bottom - bottom_track - work_top).max(0.0),
        );
        let bottom_clip = Rect::new(
            track + SPACE_X,
            work_bottom - bottom_track,
            (width - track - catalog - 2.0 * SPACE_X).max(0.0),
            bottom_track,
        );
        let floating_top = HEADER + SPACE_Y;
        Self {
            viewport: Rect::new(0.0, 0.0, width, height),
            header: Rect::new(0.0, 0.0, width, HEADER),
            status: Rect::new(0.0, work_bottom, width, STATUS),
            work: Rect::new(0.0, HEADER, width, (work_bottom - HEADER).max(0.0)),
            rail: Rect::new(0.0, HEADER, RAIL, (work_bottom - HEADER).max(0.0)),
            sidebar_clip: Rect::new(
                RAIL,
                HEADER,
                (track - RAIL).max(0.0),
                (work_bottom - HEADER).max(0.0),
            ),
            sidebar_viewport: Rect::new(
                RAIL,
                HEADER,
                tracks.sidebar_width,
                (work_bottom - HEADER).max(0.0),
            ),
            sidebar_body: Rect::new(
                RAIL,
                HEADER + SIDEBAR_HEADER,
                tracks.sidebar_width,
                (work_bottom - HEADER - SIDEBAR_HEADER).max(0.0),
            ),
            workspace: Rect::new(
                track,
                HEADER,
                (width - track).max(0.0),
                (work_bottom - HEADER).max(0.0),
            ),
            main,
            main_port: main.inset(SPACE_X, SPACE_Y),
            bottom_clip,
            // The tray keeps its height and is anchored to the clip's top: it slides down.
            bottom_surface: Rect::new(
                bottom_clip.x,
                bottom_clip.y,
                bottom_clip.w,
                tracks.bottom_height,
            ),
            floating: Rect::new(
                RAIL + FLOATING_GAP,
                floating_top,
                FLOATING_WIDTH.min(width - RAIL - FLOATING_GAP),
                (work_bottom - SPACE_Y - floating_top).max(0.0),
            ),
            backdrop: Rect::new(
                track + 1.0,
                HEADER + 1.0,
                (width - track - 1.0).max(0.0),
                (work_bottom - HEADER - 1.0).max(0.0),
            ),
            catalog: Rect::new(
                width - catalog,
                work_top,
                catalog,
                (work_bottom - work_top).max(0.0),
            ),
        }
    }
}

/// Responsive rules at a given window width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Responsive {
    /// `max-width: 1100px`: the status bar's tighter gaps and no version.
    pub narrow: bool,
}

impl Responsive {
    pub fn at(width: f64) -> Self {
        Self {
            narrow: width <= 1100.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_window_starts_every_column_below_the_title_bar() {
        // At 1480×980, Sidebar 283, Bottom 167, with the 34px title bar and no
        // context row.
        let s = ShellLayout::compute(1480.0, 980.0, Tracks::default());
        assert_eq!(s.header, Rect::new(0.0, 0.0, 1480.0, 34.0));
        assert_eq!(s.main, Rect::new(331.0, 34.0, 1149.0, 754.0));
        assert_eq!(s.main.h - 692.0, 62.0);
        assert_eq!(s.bottom_clip.y, 788.0);
        assert_eq!(s.status, Rect::new(0.0, 955.0, 1480.0, 25.0));
        assert_eq!(s.sidebar_clip, Rect::new(48.0, 34.0, 283.0, 921.0));
        assert_eq!(s.rail, Rect::new(0.0, 34.0, 48.0, 921.0));
        // The Sidebar heading takes 40px inside the Sidebar column only.
        assert_eq!(s.sidebar_body, Rect::new(48.0, 74.0, 283.0, 881.0));
        // The workspace surface (and its 22px corner) starts at the title bar.
        assert_eq!(s.workspace, Rect::new(331.0, 34.0, 1149.0, 921.0));
        assert_eq!(s.work, Rect::new(0.0, 34.0, 1480.0, 921.0));
    }

    #[test]
    fn prototype_viewport_matches_its_measures() {
        // `medidas-prototipo-1600x900.json`: the main region at y 34, 674 high; the
        // Sidebar heading at y 34, 40 high; the status bar at y 875.
        let s = ShellLayout::compute(1600.0, 900.0, Tracks::default());
        assert_eq!(s.main, Rect::new(331.0, 34.0, 1269.0, 674.0));
        assert_eq!(s.sidebar_body.y - s.sidebar_clip.y, SIDEBAR_HEADER);
        assert_eq!(s.status.y, 875.0);
        // The minimum window.
        let s = ShellLayout::compute(1000.0, 720.0, Tracks::default());
        assert_eq!(s.main, Rect::new(331.0, 34.0, 669.0, 494.0));
        assert_eq!(s.sidebar_body, Rect::new(48.0, 74.0, 283.0, 621.0));
    }

    #[test]
    fn collapsed_track_moves_every_dependent() {
        let tracks = Tracks {
            sidebar: RAIL,
            bottom: 0.0,
            ..Tracks::default()
        };
        let s = ShellLayout::compute(1280.0, 800.0, tracks);
        assert_eq!(s.sidebar_clip.w, 0.0);
        assert_eq!(s.sidebar_viewport.w, 283.0);
        assert_eq!(s.main, Rect::new(48.0, 34.0, 1232.0, 741.0));
        assert_eq!(s.bottom_surface.h, 167.0);
        // The floating Sidebar keeps its 9px inset under the title bar.
        assert_eq!(s.floating, Rect::new(59.0, 43.0, 238.0, 723.0));
        assert_eq!(s.backdrop, Rect::new(49.0, 35.0, 1231.0, 740.0));
    }

    #[test]
    fn catalog_track_narrows_main_and_bottom() {
        let tracks = Tracks {
            catalog: 480.0,
            ..Tracks::default()
        };
        let s = ShellLayout::compute(1280.0, 800.0, tracks);
        assert_eq!(s.main, Rect::new(331.0, 34.0, 469.0, 574.0));
        assert_eq!(s.bottom_clip.w, 469.0 - 22.0);
        assert_eq!(s.catalog, Rect::new(800.0, 34.0, 480.0, 741.0));
    }

    #[test]
    fn limits_and_responsive_rules() {
        assert_eq!(sidebar_max(1280.0), 430.0);
        assert_eq!(sidebar_max(500.0), 292.0);
        assert_eq!(Responsive::at(1280.0), Responsive { narrow: false });
        assert!(Responsive::at(1100.0).narrow);
        assert!(Responsive::at(1000.0).narrow);
    }
}
