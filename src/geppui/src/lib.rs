//! GeppUI: an independent component library for upstream GPUI.
//!
//! It knows nothing about the programs that use it. A host installs an [`Appearance`] (the
//! chosen theme among the built-in and its own custom themes, the font families, zoom,
//! reduced motion and the motion clock) and the [`Labels`] in its language, then composes
//! the primitives; without either, primitives draw with the defaults (the built-in dark
//! theme, English labels). Element ids, labels and open/close decisions come from the
//! caller. The [`board_view`] component draws a consumer's widget board and runs its
//! gestures over a model the consumer supplies.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod actions;
pub mod anchor;
mod appearance;
pub mod assets;
pub mod automation;
pub mod board_view;
pub mod button;
pub mod controls;
pub mod dialog;
pub mod disclosure;
pub mod editor;
pub mod empty_state;
mod field_words;
pub mod focus;
pub mod icon;
pub mod input_frame;
pub mod keymap;
mod labels;
pub mod list;
pub mod metrics;
pub mod motion;
pub mod outline;
pub mod popover;
pub mod pressable;
pub mod scroll;
pub mod scrollbar;
pub mod segmented;
pub mod splitter;
pub mod tab_strip;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod text;
pub mod text_field;
pub mod theme;
pub mod toast;
pub mod tree;
pub mod validation;

pub use actions::{DialogButton, DialogButtonKind, TextAction, dialog_button, text_action};
pub use anchor::{AnchorHandle, anchor_probe};
pub use appearance::{
    Appearance, Clock, FontFamily, Fonts, appearance, appearance_mut, fonts, init, metrics, now,
    theme,
};
pub use assets::GeppuiAssets;
pub use automation::{Accessible, AutomationId};
pub use button::{Button, IconButton, Titled, button, icon_button, titled};
pub use controls::{Checkbox, Select, Switch, checkbox, select, switch};
pub use dialog::{Dialog, dialog};
pub use disclosure::{Disclosure, disclosure};
pub use editor::{CodeEditor, CodeEditorEvent, EditorColors, EditorLabels, EditorStyle};
pub use empty_state::{EmptyState, empty_state};
pub use icon::{Icon, icon};
pub use input_frame::{InputFrame, input_frame};
pub use keymap::{Binding, Keymap, KeymapError};
pub use labels::{Labels, labels};
pub use list::{
    List, ListRows, ListState, RowAccessibility, RowHeights, RowKey, RowState, ScrollTo,
    SelectionMode, list,
};
pub use metrics::{Metrics, Placed, Rect, css_weight};
pub use motion::{CubicBezier, Transition, Tween};
pub use outline::{css_dashed_border, dashed_outline, outline_geometry};
pub use popover::{Placement, Popover, menu_item, popover, popover_heading};
pub use pressable::{FocusRing, PressState, Pressable, pressable};
pub use scroll::{ScrollArea, bars_needed, scroll_area};
pub use scrollbar::{ScrollTarget, Scrollbar, ScrollbarStyle, scrollbar};
pub use segmented::{Segment, SegmentedControl, segmented};
pub use splitter::{SplitSide, SplitSize, Splitter, SplitterState, splitter};
pub use tab_strip::{TabItems, TabKey, TabState, TabStrip, TabStripState, tab_strip};
pub use text::{SpacedText, spaced_text};
pub use text_field::{TextField, TextFieldEvent};
pub use theme::{Brightness, Shadow, Theme, ThemeName};
pub use toast::{Toast, toast};
pub use tree::{Tree, TreeNodes, TreeRow, TreeState, tree};
pub use validation::{ValidationBubble, validation_bubble, validation_duration_ms};

pub use board_view::{BoardEvent, BoardModel, BoardView};
/// GeppUI Board: the pure layout calculation of widget boards (clearance, bounded reflow and
/// alignment for free and stacked areas), re-exported through the GeppUI facade. Its GPUI
/// component, which draws the areas and runs their gestures, is [`board_view`].
pub use geppui_board as board;
