//! Edit-mode UI state around `geppio_core::workbench::EditSession`. The GeppUI Board
//! component (`geppui::board_view`) owns the gesture state with its 5px lift threshold and
//! pickup lerp, drop flights and FLIP; this module adds GeppIO's data about a gesture (the
//! fixture, a catalog tile, a single-view move and the format slot under the pointer), the
//! catalog column and transaction toasts. The core owns geometry, transactions and history.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use geppio_core::layout::Region;
use geppio_core::workbench::WorkbenchStore;
use geppio_fs::{Disk, Expect, FsError, Profile, ProfileFile, RealDisk};
use geppui::board_view::{self, BoardMotion, Entering, ZoneHover};
use geppui::{AnchorHandle, Rect, TextField, Transition, motion};
use gpui::{Entity, ScrollHandle, SharedString};

use crate::catalog::{Area, CatalogState};
use crate::i18n::{Msg, Text};

/// How much of `workbench.json` is read. A document above the format's limit
/// (`geppio_fs::limits::WORKBENCH`) but within this cap is read and then refused by the codec:
/// it opens in recovery, where a preview can replace it.
const READ_CAP: usize = 512 * 1024;

/// The workbench document in the data folder ([`geppio_fs::Profile`]): read as itself (a
/// link is refused) and replaced atomically, only while it is still the file the last read
/// or write saw.
///
/// When a write finds the file changed, the file is read again: if its content is one this
/// store read or wrote (only its witness moved, such as an attribute another program set),
/// the store takes the new witness and writes once more; a content of anyone else's is
/// refused and nothing is taken from it, so the session's conflict path decides. A write
/// whose outcome could not be confirmed counts its own content as this store's, so the next
/// write is not refused for it.
#[derive(Clone, Debug)]
pub struct FileStore<D: Disk = RealDisk> {
    profile: Option<Profile<D>>,
    seen: Arc<Mutex<Seen>>,
}

/// What a [`FileStore`] last saw of its file.
#[derive(Clone, Debug, Default)]
struct Seen {
    /// What a write expects to replace; `None` before the first read.
    expect: Option<Expect>,
    /// SHA-256 of the contents that are this store's own: the last read or written, and the
    /// ones of writes whose outcome was not confirmed since.
    own: Vec<String>,
}

/// The most contents a store counts as its own at once.
const OWN_CONTENTS: usize = 3;

impl<D: Disk> FileStore<D> {
    pub fn new(profile: Option<Profile<D>>) -> Self {
        Self {
            profile,
            seen: Arc::default(),
        }
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes `raw` while the file is still `expect`; what it saw afterwards on success.
    fn write(&self, profile: &Profile<D>, raw: &str, expect: &Expect) -> Result<(), FsError> {
        let written = profile.write(ProfileFile::Workbench, raw.as_bytes(), expect, READ_CAP);
        let mut seen = self.seen();
        match written {
            Ok(witness) => {
                *seen = Seen {
                    expect: Some(Expect::Unchanged(witness)),
                    own: vec![digest(raw.as_bytes())],
                };
                Ok(())
            }
            Err(FsError::Unconfirmed) => {
                // The new content may be in place: it is this store's own too.
                seen.own.push(digest(raw.as_bytes()));
                let excess = seen.own.len().saturating_sub(OWN_CONTENTS);
                seen.own.drain(..excess);
                Err(FsError::Unconfirmed)
            }
            Err(error) => Err(error),
        }
    }
}

fn digest(bytes: &[u8]) -> String {
    geppio_core::digest::sha256_hex(bytes)
}

impl<D: Disk> WorkbenchStore for FileStore<D> {
    /// Only a missing file is "no document"; any other failure, an oversized file or invalid
    /// UTF-8 is an error, so the caller keeps the file instead of starting over it.
    fn get(&self) -> Result<Option<String>, String> {
        let Some(profile) = &self.profile else {
            return Ok(None);
        };
        // Internal reasons: the session keeps them as data and shows its own message.
        let read = match profile.read(ProfileFile::Workbench, READ_CAP) {
            Err(FsError::Missing) => None,
            other => other.map_err(|e| format!("layout document: {e}"))?,
        };
        *self.seen() = match &read {
            None => Seen {
                expect: Some(Expect::Absent),
                own: Vec::new(),
            },
            Some(contents) => Seen {
                expect: Some(Expect::Unchanged(contents.witness)),
                own: vec![digest(&contents.bytes)],
            },
        };
        read.map(|contents| String::from_utf8(contents.bytes))
            .transpose()
            .map_err(|_| "layout document is not valid UTF-8".into())
    }
    fn set(&mut self, raw: &str) -> Result<(), String> {
        let Some(profile) = &self.profile else {
            return Err("native profile unavailable".into());
        };
        let seen = self.seen().clone();
        let expect = seen.expect.unwrap_or(Expect::Any);
        let refused = |e: FsError| format!("layout document: {e}");
        match self.write(profile, raw, &expect) {
            Err(FsError::Changed) => {
                // Read again: only a content of this store's own lets the write go on.
                match profile.read(ProfileFile::Workbench, READ_CAP) {
                    Ok(Some(current)) if seen.own.contains(&digest(&current.bytes)) => self
                        .write(profile, raw, &Expect::Unchanged(current.witness))
                        .map_err(refused),
                    _ => Err(refused(FsError::Changed)),
                }
            }
            other => other.map_err(refused),
        }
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

/// The title of the catalog's button that places a widget in `area`: one message per region,
/// so that each language names it with its own article.
pub fn place_in(area: Area) -> Msg {
    match area {
        Area::Main => Msg::CatalogPlaceInMain,
        Area::Sidebar => Msg::CatalogPlaceInSidebar,
        Area::Bottom => Msg::CatalogPlaceInBottom,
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
    /// The transaction message and since when; `None` once it was cleared.
    pub toast: Option<(Option<Text>, f64)>,
    /// The drop zone under the pointer and each region's hover highlight.
    pub zones: ZoneHover<Region>,
    /// The motion of edit gestures (`geppui::motion`).
    pub motion: BoardMotion,
    /// Layout bounds of each catalog tile.
    pub tile_anchors: HashMap<SharedString, AnchorHandle>,
    pub grid_scroll: ScrollHandle,
    pub category_scroll: ScrollHandle,
    /// The filters the grid scroll was last reset for.
    pub filter_key: String,
    /// The tile shaking after a refused lift, and since when.
    pub shake: Option<(SharedString, f64)>,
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

    /// Shows a transaction message. The same message again does not restart it (the
    /// toast follows changes of the message).
    pub fn toast(&mut self, message: &Text, now: f64) {
        let shown = self.toast.as_ref().and_then(|(m, _)| m.as_ref());
        if shown != Some(message) {
            self.toast = Some((Some(message.clone()), now));
        }
    }
    /// Clears the transaction message (`tx.setMessage('')`): nothing shows, the session
    /// message no longer stands in for it, and the next message shows even if it repeats the
    /// last one.
    pub fn clear_toast(&mut self, now: f64) {
        self.toast = Some((None, now));
    }
    /// Shows `message` again from `now`: a gesture just ended (the toast stays hidden while
    /// one runs and the latest message appears when it ends).
    pub fn rearm(&mut self, message: &Text, now: f64) {
        self.toast = Some((Some(message.clone()), now));
    }
    /// Whether a pointer gesture or the rejection shake is running (`feedbackActive`).
    pub fn feedback_active(&self, now: f64) -> bool {
        self.gesture.is_some() || self.shake.as_ref().is_some_and(|(_, at)| now - at < 280.0)
    }
    pub fn toast_text(&self, now: f64) -> Option<&Text> {
        if self.feedback_active(now) {
            return None;
        }
        self.toast
            .as_ref()
            .filter(|(_, at)| now - at < Self::TOAST_MS)
            .and_then(|(m, _)| m.as_ref())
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
        if self.shake.as_ref().is_some_and(|(_, at)| now - at >= 280.0) {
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
                .is_some_and(|(m, at)| m.is_some() && now - at < Self::TOAST_MS)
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
        let (disk, profile) = crate::testkit::memory_profile("store");
        let file = profile
            .file_path(ProfileFile::Workbench)
            .unwrap()
            .as_str()
            .to_owned();
        let mut store = FileStore::new(Some(profile.clone()));
        assert_eq!(store.get().unwrap(), None);
        store.set("{\"a\":1}").unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("{\"a\":1}"));
        // Replacing an existing document leaves no temporary file behind.
        store.set("{\"a\":2}").unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("{\"a\":2}"));
        assert_eq!(disk.names(profile.path().as_str()), ["workbench.json"]);
        // Another writer since the last read: the write is refused and changes nothing.
        disk.write_file(&file, b"{\"b\":1}").unwrap();
        assert!(store.set("{\"a\":3}").is_err());
        assert_eq!(disk.file(&file).unwrap(), b"{\"b\":1}");
        // Unreadable documents are errors (kept by recovery), never "no document".
        disk.write_file(&file, &[0x7b, 0xff, 0x7d]).unwrap();
        assert!(store.get().is_err(), "invalid UTF-8");
        disk.write_file(&file, &vec![b' '; READ_CAP + 1]).unwrap();
        assert!(store.get().is_err(), "over the cap");
        disk.write_file(&file, &vec![b' '; READ_CAP]).unwrap();
        assert!(store.get().unwrap().is_some(), "exactly at the cap");
        // Without a profile nothing is read and a save is refused, not reported as done.
        let mut none = FileStore::<RealDisk>::new(None);
        assert_eq!(none.get().unwrap(), None);
        assert!(none.set("{}").is_err());
    }

    /// A store over a new in-memory data folder holding `workbench.json` with `"um"`, read
    /// once; and the file's path.
    fn read_store() -> (
        crate::testkit::MemoryDisk,
        FileStore<crate::testkit::MemoryDisk>,
        String,
    ) {
        let (disk, profile) = crate::testkit::memory_profile("store");
        let file = profile
            .file_path(ProfileFile::Workbench)
            .unwrap()
            .as_str()
            .to_owned();
        disk.add_file(&file, b"\"um\"").unwrap();
        let store = FileStore::new(Some(profile));
        assert_eq!(store.get().unwrap().as_deref(), Some("\"um\""));
        (disk, store, file)
    }

    #[test]
    fn a_change_of_the_witness_alone_does_not_refuse_a_save() {
        let (disk, mut store, file) = read_store();
        // Another program rewrites the same content (its change time moves).
        disk.write_file(&file, b"\"um\"").unwrap();
        store.set("\"dois\"").unwrap();
        assert_eq!(disk.file(&file).unwrap(), b"\"dois\"");
        // And again after a write of its own.
        disk.write_file(&file, b"\"dois\"").unwrap();
        store.set("\"tres\"").unwrap();
        assert_eq!(disk.file(&file).unwrap(), b"\"tres\"");
    }

    #[test]
    fn a_content_of_anyone_else_refuses_every_save_until_it_is_read() {
        let (disk, mut store, file) = read_store();
        disk.write_file(&file, b"\"outro\"").unwrap();
        assert!(store.set("\"dois\"").is_err());
        assert!(store.set("\"dois\"").is_err(), "nothing was taken from it");
        assert_eq!(disk.file(&file).unwrap(), b"\"outro\"");
        // A file that appeared where none was read is refused too.
        let (disk, profile) = crate::testkit::memory_profile("store");
        let mut empty = FileStore::new(Some(profile.clone()));
        assert_eq!(empty.get().unwrap(), None);
        let path = profile.file_path(ProfileFile::Workbench).unwrap();
        disk.add_file(path.as_str(), b"\"novo\"").unwrap();
        assert!(empty.set("\"dois\"").is_err());
        // The session reads it (its conflict path), then a save goes on.
        assert_eq!(store.get().unwrap().as_deref(), Some("\"outro\""));
        store.set("\"dois\"").unwrap();
    }

    #[test]
    fn a_save_whose_outcome_was_not_confirmed_does_not_block_the_next() {
        use geppio_fs::disk::memory::Step;
        let (disk, mut store, file) = read_store();
        // The read-back after the rename fails: the new content is in place, unconfirmed.
        disk.fail(Step::Read, disk.count(Step::Read) + 1);
        assert!(store.set("\"dois\"").is_err());
        assert_eq!(disk.file(&file).unwrap(), b"\"dois\"");
        store.set("\"tres\"").unwrap();
        assert_eq!(disk.file(&file).unwrap(), b"\"tres\"");
        // Not in place (the rename refused): the next save goes on too.
        disk.fail(Step::Replace, disk.count(Step::Replace) + 1);
        assert!(store.set("\"quatro\"").is_err());
        assert_eq!(disk.file(&file).unwrap(), b"\"tres\"");
        store.set("\"cinco\"").unwrap();
        assert_eq!(disk.file(&file).unwrap(), b"\"cinco\"");
    }
}
