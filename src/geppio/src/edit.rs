//! Edit-mode UI state around `geppio_core::workbench::EditSession`. The GeppUI Board
//! component (`geppui::board_view`) owns the gesture state with its 5px lift threshold and
//! pickup lerp, drop flights and FLIP; this module adds GeppIO's data about a gesture (the
//! fixture, a catalog tile, a single-view move and the format slot under the pointer), the
//! catalog column and transaction toasts. The core owns geometry, transactions and history.
use std::collections::HashMap;
use std::path::PathBuf;

use geppio_core::layout::Region;
use geppio_core::workbench::WorkbenchStore;
use geppui::board_view::{self, BoardMotion, Entering, ZoneHover};
use geppui::{AnchorHandle, Rect, TextField, Transition, motion};
use gpui::{Entity, ScrollHandle};

use crate::catalog::{Area, CatalogState};

/// The native profile file holding the `geppio:workbench:v1` envelope bytes.
const FILE: &str = "workbench.json";
/// The layout of `--geppio-demo-fixtures` sessions: kept apart from the owner's document, so
/// switching the flag never mixes demo widgets into it (no merge, no conflict, no loss).
const DEMO_FILE: &str = "workbench-demo.json";
const MAX_BYTES: u64 = 512 * 1024;

/// File-backed store in the native profile. Writes use a
/// fresh, uniquely named temporary file, `sync_all` and a rename.
#[derive(Clone, Debug)]
pub struct FileStore {
    pub dir: Option<PathBuf>,
    /// The demo-widget document (`workbench-demo.json`) instead of `workbench.json`.
    pub demo: bool,
}

impl FileStore {
    fn file(&self) -> &'static str {
        if self.demo { DEMO_FILE } else { FILE }
    }

    /// The demo document starts as a copy of the owner's document the first time the flag is
    /// used (then the archived demos return at open); afterwards the two evolve apart.
    pub fn seed_demo_from_main(&mut self) {
        if !self.demo || self.dir.is_none() || !matches!(self.get(), Ok(None)) {
            return;
        }
        let main = FileStore {
            dir: self.dir.clone(),
            demo: false,
        };
        if let Ok(Some(raw)) = main.get() {
            let _ = self.set(&raw);
        }
    }
}

impl WorkbenchStore for FileStore {
    /// Only a missing file is "no document"; any other failure, an oversized file or invalid
    /// UTF-8 is an error, so the caller keeps the file instead of starting over it.
    fn get(&self) -> Result<Option<String>, String> {
        use std::io::Read as _;
        let Some(dir) = &self.dir else {
            return Ok(None);
        };
        let file = match std::fs::File::open(dir.join(self.file())) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        // One handle, bounded read: a file that grows after the open cannot exceed the cap.
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("Documento de layout grande demais.".into());
        }
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| "Documento de layout com UTF-8 inválido.".into())
    }
    fn set(&mut self, raw: &str) -> Result<(), String> {
        use std::io::Write as _;
        let Some(dir) = &self.dir else {
            return Err("Perfil nativo indisponível.".into());
        };
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let temp = dir.join(format!(
            "{}.{}-{stamp}.tmp",
            self.file(),
            std::process::id()
        ));
        // `create_new` never opens an existing file; only a file this call created is removed.
        let mut file = std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| e.to_string())?;
        let result = (|| -> std::io::Result<()> {
            file.write_all(raw.as_bytes())?;
            file.sync_all()
        })();
        drop(file);
        let result = result.and_then(|()| std::fs::rename(&temp, dir.join(self.file())));
        if result.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        result.map_err(|e| e.to_string())
    }
}

pub fn area(region: Region) -> Area {
    match region {
        Region::Main => Area::Main,
        Region::Sidebar => Area::Sidebar,
        Region::Bottom => Area::Bottom,
    }
}

pub fn region(area: Area) -> Region {
    match area {
        Area::Main => Region::Main,
        Area::Sidebar => Region::Sidebar,
        Area::Bottom => Region::Bottom,
    }
}

/// A gesture's kind: a move, a resize, or a catalog tile (`External` with the type id).
pub use geppui::board_view::DragKind as GestureKind;
pub use geppui::board_view::Flip;

/// GeppIO's data about a gesture, beside the component's.
#[derive(Clone, Debug, Default)]
pub struct Pick {
    /// Widget fixture rendered in the picture.
    pub fixture: String,
    /// A catalog drag: the tile's rectangle (a refusal shrinks back into it).
    pub tile: Option<Rect>,
    /// A catalog drag of a single-view widget that is already placed: that view moves
    /// (its frame is ghosted and the label names its region).
    pub moving: Option<String>,
    /// The format slot under the pointer and whether it accepts the drag.
    pub hover_slot: Option<(String, bool)>,
}

/// An edit gesture: the component's held widget, by region, with GeppIO's data.
pub type UiGesture = board_view::Drag<Region, Pick>;

/// The drag label (`gestureLabel`).
pub fn gesture_label(g: &UiGesture) -> &'static str {
    match (&g.kind, g.area) {
        (GestureKind::External(_), _) if g.data.moving.is_none() => "Adicionando widget",
        (_, Some(Region::Sidebar)) => "Movendo da barra lateral",
        (_, Some(Region::Bottom)) => "Movendo da barra inferior",
        _ => "Movendo da área principal",
    }
}

/// What a flight shows: the widget fixture, compact in the Bottom tray.
#[derive(Clone, Debug)]
pub struct Shown {
    pub fixture: String,
    pub compact: bool,
}

/// The picture flying to its destination (accepted) or back (rejected).
pub type Flight = board_view::Flight<Shown>;

pub struct EditUi {
    pub catalog_open: bool,
    pub catalog_track: Transition,
    pub catalog: CatalogState,
    /// The catalog search (`input[type=search]`).
    pub search: Entity<TextField>,
    /// Whether the search field holds focus (read at render).
    pub search_focused: bool,
    pub gesture: Option<UiGesture>,
    pub flight: Option<Flight>,
    pub flips: Vec<Flip>,
    /// The last frame that received a pointer press while editing.
    pub selected: Option<String>,
    /// The frame whose last preview or drop was refused (`.widget-frame.invalid`).
    pub blocked: Option<String>,
    pub toast: Option<(String, f64)>,
    /// The drop zone under the pointer and each region's hover highlight.
    pub zones: ZoneHover<Region>,
    /// The motion of edit gestures (`geppui::motion`).
    pub motion: BoardMotion,
    /// The catalog's plugin filter button.
    pub filter_anchor: geppui::AnchorHandle,
    /// Layout bounds of each catalog tile.
    pub tile_anchors: HashMap<&'static str, AnchorHandle>,
    pub grid_scroll: ScrollHandle,
    pub category_scroll: ScrollHandle,
    /// The filters the grid scroll was last reset for.
    pub filter_key: String,
    /// The tile shaking after a refused lift, and since when.
    pub shake: Option<(&'static str, f64)>,
    /// When the chosen slot's entry motion started.
    pub slot_motion: Option<f64>,
    /// The rail bar hovered during a drag, and since when (`dwell`, 250ms).
    pub dwell: Option<(String, f64)>,
    /// The Sidebar insertion line (content y) while a drag is over the Sidebar.
    pub insertion: Option<f32>,
    /// Undo/redo pressed during a drop flight run when it lands (`visual.after`).
    pub queued: Vec<&'static str>,
    /// Focus requests applied at the next render.
    pub focus: Option<FocusRequest>,
    /// A catalog press that moved 5px is a drag: its click must not open the destination.
    pub suppress_click: bool,
    /// New frames of an applied composition fading in.
    pub entering: Option<Entering>,
    /// The current click landed on a tile or the destination box (read by the
    /// outside-click handler, which runs after it).
    pub keep_destination: bool,
    /// Docked and Floating panels.
    pub panel: crate::presentations_view::PanelUi,
    /// Pair dividers and the swap selection.
    pub pairs: crate::pairs_view::PairUi,
}

/// A focus move the edit UI asks for at the next render.
#[derive(Clone, Debug, PartialEq)]
pub enum FocusRequest {
    /// The catalog search (a slot was chosen).
    Search,
    /// Back to the workbench (the search was left with Escape).
    Workbench,
    /// The first enabled destination button.
    Destination,
    /// A catalog control by element id (a tile after a removal, a slot after a cancel).
    Control(String),
}

impl EditUi {
    pub fn new(search: Entity<TextField>) -> Self {
        Self {
            catalog_open: false,
            catalog_track: Transition::new(0.0),
            catalog: CatalogState::default(),
            search,
            search_focused: false,
            gesture: None,
            flight: None,
            flips: Vec::new(),
            selected: None,
            blocked: None,
            toast: None,
            zones: ZoneHover::new(Region::ALL),
            motion: BoardMotion::default(),
            filter_anchor: geppui::AnchorHandle::default(),
            tile_anchors: HashMap::new(),
            grid_scroll: ScrollHandle::new(),
            category_scroll: ScrollHandle::new(),
            filter_key: String::new(),
            shake: None,
            slot_motion: None,
            dwell: None,
            insertion: None,
            queued: Vec::new(),
            focus: None,
            suppress_click: false,
            entering: None,
            keep_destination: false,
            panel: Default::default(),
            pairs: Default::default(),
        }
    }
}

impl EditUi {
    /// Toast lifetime (3.2s).
    pub const TOAST_MS: f64 = 3200.0;

    /// Shows a transaction message. The same text again does not restart it (the
    /// toast follows changes of the message).
    pub fn toast(&mut self, message: &str, now: f64) {
        if message.is_empty() || self.toast.as_ref().is_some_and(|(m, _)| m == message) {
            return;
        }
        self.toast = Some((message.to_owned(), now));
    }
    /// Clears the transaction message (`tx.setMessage('')`): nothing shows, the session
    /// message no longer stands in for it, and the next message shows even if it repeats the
    /// last one.
    pub fn clear_toast(&mut self, now: f64) {
        self.toast = Some((String::new(), now));
    }
    /// Shows `message` again from `now`: a gesture just ended (the toast stays hidden while
    /// one runs and the latest message appears when it ends).
    pub fn rearm(&mut self, message: &str, now: f64) {
        if !message.is_empty() {
            self.toast = Some((message.to_owned(), now));
        }
    }
    /// Whether a pointer gesture or the rejection shake is running (`feedbackActive`).
    pub fn feedback_active(&self, now: f64) -> bool {
        self.gesture.is_some() || self.shake.is_some_and(|(_, at)| now - at < 280.0)
    }
    pub fn toast_text(&self, now: f64) -> Option<&str> {
        if self.feedback_active(now) {
            return None;
        }
        self.toast
            .as_ref()
            .filter(|(m, at)| !m.is_empty() && now - at < Self::TOAST_MS)
            .map(|(m, _)| m.as_str())
    }
    pub fn set_catalog(&mut self, open: bool, now: f64, reduced: bool) {
        self.catalog_open = open;
        // Reduced motion: `--catalog-track-motion: 0s`.
        let d = if reduced {
            0.0
        } else {
            motion::duration::REGION
        };
        self.catalog_track
            .set(now, if open { 480.0 } else { 0.0 }, d, motion::REGION);
    }
    /// Frame rectangle at `now`, following a running FLIP.
    pub fn flipped(&self, id: &str, rect: Rect, now: f64) -> Rect {
        board_view::flipped(&self.flips, id, rect, now)
    }
    pub fn settle(&mut self, now: f64) {
        self.flips.retain(|f| !f.tween.done(now));
        if self.shake.is_some_and(|(_, at)| now - at >= 280.0) {
            self.shake = None;
        }
        if self.slot_motion.is_some_and(|at| now - at >= 520.0) {
            self.slot_motion = None;
        }
        if self.entering.as_ref().is_some_and(|e| e.done(now)) {
            self.entering = None;
        }
        if self.flight.as_ref().is_some_and(|f| f.done(now)) {
            self.flight = None;
        }
    }
    pub fn animating(&self, now: f64) -> bool {
        !self.flips.is_empty()
            || self.flight.is_some()
            || self.catalog_track.animating(now)
            || self.shake.is_some()
            || self.slot_motion.is_some()
            || self.entering.is_some()
            || self.dwell.as_ref().is_some_and(|(_, at)| at.is_finite())
            || self.zones.animating(now)
            || self.gesture.as_ref().is_some_and(|g| g.picking(now))
            || self
                .toast
                .as_ref()
                .is_some_and(|(m, at)| !m.is_empty() && now - at < Self::TOAST_MS)
    }
}

/// Flips for every frame whose rectangle changed between two renders of the scene, with
/// the board motion (`geppui::board_view::flips_between`).
pub fn flips_between(
    before: &[(String, Rect)],
    after: &[(String, Rect)],
    now: f64,
    reduced: bool,
    skip: Option<&str>,
) -> Vec<Flip> {
    board_view::flips_between(before, after, now, reduced, skip, &BoardMotion::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_round_trips_in_the_native_profile() {
        let dir = std::env::temp_dir().join(format!("geppio-test-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = FileStore {
            dir: Some(dir.clone()),
            demo: false,
        };
        assert_eq!(store.get().unwrap(), None);
        store.set("{\"a\":1}").unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("{\"a\":1}"));
        // Replacing an existing document leaves no temporary file behind.
        store.set("{\"a\":2}").unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("{\"a\":2}"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // Unreadable documents are errors (kept by recovery), never "no document".
        std::fs::write(dir.join(FILE), [0x7b, 0xff, 0x7d]).unwrap();
        assert!(store.get().is_err(), "invalid UTF-8");
        std::fs::write(dir.join(FILE), vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert!(store.get().is_err(), "over the cap");
        std::fs::write(dir.join(FILE), vec![b' '; MAX_BYTES as usize]).unwrap();
        assert!(store.get().unwrap().is_some(), "exactly at the cap");
        std::fs::remove_dir_all(&dir).unwrap();
        // Without a profile nothing is read and a save is refused, not reported as done.
        let mut none = FileStore {
            dir: None,
            demo: false,
        };
        assert_eq!(none.get().unwrap(), None);
        assert!(none.set("{}").is_err());
    }

    #[test]
    fn demo_sessions_keep_their_own_document() {
        let dir =
            std::env::temp_dir().join(format!("geppio-test-demo-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut main = FileStore {
            dir: Some(dir.clone()),
            demo: false,
        };
        main.set("{\"owner\":1}").unwrap();
        let mut demo = FileStore {
            dir: Some(dir.clone()),
            demo: true,
        };
        // The first demo session starts from a copy of the owner's document.
        demo.seed_demo_from_main();
        assert_eq!(demo.get().unwrap().as_deref(), Some("{\"owner\":1}"));
        // Later saves stay apart in both directions; seeding never overwrites.
        demo.set("{\"demo\":2}").unwrap();
        demo.seed_demo_from_main();
        assert_eq!(demo.get().unwrap().as_deref(), Some("{\"demo\":2}"));
        assert_eq!(main.get().unwrap().as_deref(), Some("{\"owner\":1}"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
