//! GeppUI: GeppIO's independent component library for upstream GPUI.
//!
//! It knows nothing about GeppIO, its widget types, bars or persistence. Hosts install an
//! [`Appearance`] (theme, zoom, reduced motion and the motion clock) as a GPUI global and
//! compose the primitives. Labels and open/close decisions always come from the caller. The
//! [`board_view`] component draws a consumer's widget board and runs its gestures over a
//! model the consumer supplies.
#![forbid(unsafe_code)]

pub mod actions;
pub mod anchor;
pub mod assets;
pub mod automation;
#[warn(missing_docs)]
pub mod board_view;
pub mod button;
pub mod controls;
pub mod dialog;
pub mod disclosure;
pub mod editor;
mod field_words;
pub mod icon;
pub mod metrics;
pub mod motion;
pub mod outline;
pub mod popover;
pub mod scroll;
pub mod segmented;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod text;
pub mod text_field;
pub mod theme;
pub mod toast;
pub mod validation;

use std::time::Instant;

use gpui::{App, Global, Window};

pub use actions::{DialogButton, DialogButtonKind, TextAction, dialog_button, text_action};
pub use anchor::{AnchorHandle, anchor_probe};
pub use assets::GeppuiAssets;
pub use automation::{Accessible, AutomationId};
pub use button::{Button, IconButton, Titled, button, icon_button, titled};
pub use controls::{Checkbox, Select, Switch, checkbox, select, switch};
pub use dialog::{Dialog, dialog};
pub use disclosure::{Disclosure, disclosure};
pub use editor::{CodeEditor, CodeEditorEvent, EditorColors, EditorLabels, EditorStyle};
pub use icon::{Icon, icon};
pub use metrics::{Metrics, Placed, Rect, UI_FONT, css_weight};
pub use motion::{CubicBezier, Transition, Tween};
pub use outline::{css_dashed_border, dashed_outline, outline_geometry};
pub use popover::{Placement, Popover, menu_item, popover, popover_heading};
pub use scroll::{ScrollArea, bars_needed, scroll_area};
pub use segmented::{Segment, SegmentedControl, segmented};
pub use text::{SpacedText, spaced_text};
pub use text_field::{TextField, TextFieldEvent};
pub use theme::{Shadow, Theme, ThemeName};
pub use toast::{Toast, toast};
pub use validation::{VALUE_MISSING, ValidationBubble, validation_bubble, validation_duration_ms};

pub use board_view::{BoardEvent, BoardModel, BoardView};
/// GeppUI Board: the pure layout calculation of widget boards (clearance, bounded reflow and
/// alignment for free and stacked areas), re-exported through the GeppUI facade. Its GPUI
/// component, which draws the areas and runs their gestures, is [`board_view`].
pub use geppui_board as board;

/// Milliseconds since the host started, or a frozen instant for deterministic captures.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    origin: Instant,
    frozen: Option<f64>,
    /// The time a view test sets ([`Clock::drive`]); `None` outside tests.
    driven: Option<f64>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
            frozen: None,
            driven: None,
        }
    }
}

impl Clock {
    pub fn now(&self) -> f64 {
        self.frozen
            .or(self.driven)
            .unwrap_or_else(|| self.origin.elapsed().as_secs_f64() * 1000.0)
    }
    pub fn freeze(&mut self, at_ms: Option<f64>) {
        self.frozen = at_ms;
    }
    pub fn frozen(&self) -> bool {
        self.frozen.is_some()
    }
    /// View tests: the clock reads `at_ms` until the next call. Unlike [`Clock::freeze`], a
    /// driven clock does not count as frozen, so views behave as they do in normal use.
    #[cfg(any(test, feature = "test-support"))]
    pub fn drive(&mut self, at_ms: f64) {
        self.driven = Some(at_ms);
    }
}

/// Host-wide presentation state read by every primitive.
#[derive(Clone, Debug)]
pub struct Appearance {
    pub theme: Theme,
    pub zoom: f32,
    pub reduced_motion: bool,
    pub clock: Clock,
}

impl Global for Appearance {}

impl Appearance {
    pub fn new(theme: ThemeName) -> Self {
        Self {
            theme: Theme::new(theme),
            zoom: 1.0,
            reduced_motion: false,
            clock: Clock::default(),
        }
    }
    pub fn set_theme(&mut self, name: ThemeName) {
        self.theme = Theme::new(name);
    }
    /// A CSS duration after the reduced-motion rule.
    pub fn duration(&self, ms: f64) -> f64 {
        motion::reduce(ms, self.reduced_motion)
    }
}

/// Installs the appearance once at startup.
pub fn init(cx: &mut App, appearance: Appearance) {
    cx.set_global(appearance);
}

pub fn appearance(cx: &App) -> &Appearance {
    cx.global::<Appearance>()
}

pub fn theme(cx: &App) -> Theme {
    cx.global::<Appearance>().theme
}

pub fn metrics(window: &Window, cx: &App) -> Metrics {
    Metrics::new(cx.global::<Appearance>().zoom, window.scale_factor())
}

pub fn now(cx: &App) -> f64 {
    cx.global::<Appearance>().clock.now()
}
