//! Hearing that a program may have changed the file of an open document. [`Watching`] follows
//! one folder ([`geppio_platform::watch`]) on a thread of its own, which sleeps while nothing
//! changes there.
//!
//! - The thread filters **before** it wakes the interface: only a change at an open file, or of
//!   a folder above one, matters ([`concerned`]). A build that writes thousands of files
//!   elsewhere in the project wakes nothing here.
//! - A change is a hint and nothing else: it names documents whose files are to be looked at
//!   ([`crate::document_follow`]), and no name from it is kept, shown or logged.
//! - When the names are not known (too much at once), the watch ends or it has just started,
//!   every document of the folder is named: what happened before the watch, or without it, is
//!   found by looking.
//! - A watch that ended, or that this drive refused, is not tried again here: the documents are
//!   looked at when the window becomes active, and the watch is started again then.
//! - Nothing waits for the thread's end. A drive that stopped answering would keep whoever
//!   waits, and the folder is released with the thread.
//!
//! While a folder is watched the system refuses to rename the folders above it (not the folder,
//! nor anything in it). So a file of the project is followed from the project's folder, and only
//! a file outside it from its own.
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use geppio_core::document::registry::DocumentId;
use geppio_platform::watch::{Change, Reach, What, same_path};
use geppio_platform::{Identity, WatchStop, Watched, watch_folder};

use crate::host_fs::verbatim;
use crate::signal::Signal;

/// The pause between two answers of a watch: many changes in the folder make few answers.
const APART: Duration = Duration::from_millis(50);
/// The longest name the system gives a file besides its own (`EXAMPL~1.TXT`).
const SHORT_NAME: usize = 12;

/// A folder to follow: where it is, which folder it is, and how deep.
#[derive(Clone, PartialEq)]
pub(crate) struct Folder {
    pub path: String,
    pub identity: Identity,
    pub reach: Reach,
}

/// An open document's file, by its path below the watched folder.
pub(crate) type File = (DocumentId, String);

/// A path below the folder that matters to a document: its file, or a folder above it.
#[derive(Clone, PartialEq)]
struct Place {
    document: DocumentId,
    path: String,
    /// The length of `path` in the system's units: letter case never changes it, so most
    /// changes are told apart by it alone.
    units: usize,
    above: bool,
}

/// Where the thread is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    Opening,
    Following,
    /// The watch ended, was refused, or nobody wants it any more.
    Over,
}

struct State {
    places: Arc<[Place]>,
    /// The documents whose files may have changed, until the interface takes them.
    heard: BTreeSet<DocumentId>,
    turn: Turn,
    stop: Option<WatchStop>,
}

/// What the thread and the interface share.
struct Shared {
    state: Mutex<State>,
    signal: Arc<Signal>,
}

/// A folder followed for some open documents, until it is dropped.
pub(crate) struct Watching {
    folder: Folder,
    shared: Arc<Shared>,
}

impl Watching {
    /// Follows `folder` for `files`; `signal` is marked when there is something to take. The
    /// folder is opened on the watch's thread.
    pub(crate) fn start(folder: Folder, files: Vec<File>, signal: Arc<Signal>) -> Self {
        let watching = Self::new(folder, &files, signal);
        // The interface's test scheduler refuses a wake-up from another thread: a view test
        // says itself what a watch hears, and this module's tests run the thread.
        if cfg!(not(test)) {
            watching.run();
        }
        watching
    }

    fn new(folder: Folder, files: &[File], signal: Arc<Signal>) -> Self {
        let state = State {
            places: places(files),
            heard: BTreeSet::new(),
            turn: Turn::Opening,
            stop: None,
        };
        let state = Mutex::new(state);
        Self {
            folder,
            shared: Arc::new(Shared { state, signal }),
        }
    }

    fn run(&self) {
        let (shared, folder) = (self.shared.clone(), self.folder.clone());
        let thread = std::thread::Builder::new().name("geppio-disk-watch".into());
        if thread.spawn(move || shared.follow(&folder)).is_err() {
            self.shared.lock().turn = Turn::Over;
        }
    }

    pub(crate) fn folder(&self) -> &Folder {
        &self.folder
    }

    /// The watch now follows `files`. Returns the documents to look at now: those that were not
    /// named before, whose files may have changed between their reading and this. While the
    /// watch opens there is none, since every document is named once it is open.
    pub(crate) fn follow(&self, files: Vec<File>) -> Vec<DocumentId> {
        let places = places(&files);
        let mut state = self.shared.lock();
        if state.places == places {
            return Vec::new();
        }
        let named = |file: &File| {
            let held = |place: &Place| (place.document, &place.path) == (file.0, &file.1);
            state.places.iter().any(held)
        };
        let new = files.iter().filter(|file| !named(file)).map(|file| file.0);
        let new = match state.turn {
            Turn::Opening => Vec::new(),
            Turn::Following | Turn::Over => new.collect(),
        };
        state.places = places;
        new
    }

    /// The documents whose files may have changed since the last call.
    pub(crate) fn take(&self) -> BTreeSet<DocumentId> {
        std::mem::take(&mut self.shared.lock().heard)
    }

    /// Whether nothing is heard from this folder any more.
    pub(crate) fn is_over(&self) -> bool {
        self.shared.lock().turn == Turn::Over
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.turn = Turn::Over;
        if let Some(stop) = state.stop.take() {
            stop.stop();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The thread: opens the watch and hears it to its end.
    fn follow(&self, folder: &Folder) {
        let open = |path: String| watch_folder(&path, folder.identity, folder.reach, APART).ok();
        let opened = verbatim(&folder.path).ok().and_then(open);
        let Some((mut watch, stop)) = opened else {
            self.lock().turn = Turn::Over;
            return;
        };
        if !self.opened(Some(stop)) {
            return;
        }
        loop {
            match watch.wait() {
                Watched::Changes(changes) => self.hear(changes.iter()),
                Watched::Lost => self.name_all(self.lock(), Turn::Following),
                Watched::Ended => return self.name_all(self.lock(), Turn::Over),
                Watched::Stopped => return,
            }
        }
    }

    /// The watch is open: what changed before that is found by looking. `false` when nobody
    /// wants it any more.
    fn opened(&self, stop: Option<WatchStop>) -> bool {
        let mut state = self.lock();
        if state.turn == Turn::Over {
            return false;
        }
        state.stop = stop;
        self.name_all(state, Turn::Following);
        true
    }

    /// Names the documents that `changes` concern.
    fn hear<'a>(&self, changes: impl Iterator<Item = Change<'a>>) {
        // Compared outside the lock: the interface never waits for a long answer.
        let places = self.lock().places.clone();
        let mut heard = BTreeSet::new();
        for change in changes {
            heard.extend(concerned(&change, &places));
        }
        self.name(self.lock(), heard);
    }

    /// Names every document of the folder; `turn` is where the thread is from now on.
    fn name_all(&self, mut state: MutexGuard<'_, State>, turn: Turn) {
        state.turn = turn;
        let all = state.places.iter().map(|place| place.document).collect();
        self.name(state, all);
    }

    /// Adds `documents` to what the interface takes, and wakes it only when one of them does
    /// not wait there already.
    fn name(&self, mut state: MutexGuard<'_, State>, documents: BTreeSet<DocumentId>) {
        let before = state.heard.len();
        state.heard.extend(documents);
        let more = state.heard.len() > before;
        drop(state);
        if more {
            self.signal.notify();
        }
    }
}

/// The paths that matter to `files`: each file, and each folder above it up to the watched one.
fn places(files: &[File]) -> Arc<[Place]> {
    let place = |document, path: &str, above| Place {
        document,
        path: path.to_owned(),
        units: path.encode_utf16().count(),
        above,
    };
    let of_file = |(document, path): &File| {
        let above = path.match_indices('\\');
        let above = above.map(|(end, _)| place(*document, &path[..end], true));
        let mut places: Vec<Place> = above.collect();
        places.push(place(*document, path, false));
        places
    };
    files.iter().flat_map(of_file).collect()
}

/// The documents that `change` concerns: of the file it names, and of every file below the
/// folder it names, whose own changes the system does not report when that folder is renamed or
/// moved. Something changed inside a folder says nothing of the files below it: they are named
/// themselves.
fn concerned<'a>(change: &Change<'_>, places: &'a [Place]) -> impl Iterator<Item = DocumentId> {
    let units = change.path.encode_utf16().count();
    let short = change.path.split('\\').any(is_short);
    let (what, path) = (change.what, change.path);
    let at = move |place: &&'a Place| {
        let named = if short {
            by_short_names(path, &place.path)
        } else {
            place.units == units && same_path(path, &place.path)
        };
        named && !(place.above && what == What::Modified)
    };
    places.iter().filter(at).map(|place| place.document)
}

/// Whether `part` can be the short name of another one.
fn is_short(part: &str) -> bool {
    let number = |(_, after): (&str, &str)| after.starts_with(|c: char| c.is_ascii_digit());
    part.chars().count() <= SHORT_NAME && part.rsplit_once('~').is_some_and(number)
}

/// Whether the reported `path`, which has short names, can be `place`: a program that opens a
/// file by its short names has them reported. Only the files' own names are known here, so a
/// short name may be any of them, and a wrong guess costs one look.
fn by_short_names(path: &str, place: &str) -> bool {
    let mut parts = place.split('\\');
    let fits = path.split('\\').all(|path| {
        let own = parts.next();
        own.is_some_and(|own| is_short(path) || same_path(path, own))
    });
    fits && parts.next().is_none()
}

#[cfg(test)]
impl Watching {
    /// The watch is open, as its thread says it once the folder is.
    pub(crate) fn opens(&self) {
        assert!(self.shared.opened(None));
    }

    /// The watch reports `changes`, as its thread hears them.
    pub(crate) fn hears(&self, changes: &[(What, &str)]) {
        let changes = changes.iter().map(|&(what, path)| Change { what, path });
        self.shared.hear(changes);
    }

    /// The watch ended, as its thread says it.
    pub(crate) fn ends(&self) {
        self.shared.name_all(self.shared.lock(), Turn::Over);
    }
}

#[cfg(test)]
mod tests;
