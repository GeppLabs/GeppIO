//! Hearing that a program may have changed the file of an open document, what a folder of the
//! Explorer's tree holds, or what Git says of the project. [`Watching`] follows one folder
//! ([`geppio_platform::watch`]) on a thread of its own, which sleeps while nothing changes there.
//!
//! - The thread filters **before** it wakes the interface: only a change at an open file, or of
//!   a folder above one, matters ([`concerned`]), an entry that came or went in a folder whose
//!   entries show ([`folders`]), and the first change that a status may tell since the last one
//!   began ([`git`]). A build that writes thousands of files in a folder that Git ignores wakes
//!   nothing here.
//! - A change is a hint and nothing else: it says which documents' files and which folders are to
//!   be looked at ([`crate::document_follow`], [`crate::explorer_follow`]), and that Git is to be
//!   asked ([`crate::git_queue`]). The few names that go with a folder are forgotten once it was
//!   looked at; none is shown or logged.
//! - When the names are not known (too much at once), when the watch ends or has just started,
//!   every document and every folder is to be looked at, and Git asked: what happened before the
//!   watch, or without it, is found by looking.
//! - A watch that ended, or that this drive refused, is not tried again here: what it was for is
//!   looked at when the window becomes active, and the watch is started again then.
//! - A watch that is open, or was refused, says so: the first status of a project waits for that
//!   ([`crate::git_queue::following`]).
//! - Nothing waits for the thread's end. A drive that stopped answering would keep whoever
//!   waits, and the folder is released with the thread.
//!
//! While a folder is watched the system refuses to rename the folders above it (not the folder,
//! nor anything in it). So a file of the project is followed from the project's folder, and only
//! a file outside it from its own.
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use geppio_core::document::registry::DocumentId;
use geppio_core::explorer::{Names, NodeId};
use geppio_core::git::left_out::LeftOut;
use geppio_platform::watch::{Change, Reach, What};
use geppio_platform::{Identity, WatchStop, Watched, watch_folder};

use crate::document_follow;
use crate::host_fs::verbatim;
use crate::signal::Signal;

mod folders;
mod git;
mod paths;
use folders::Heard;
use git::Git;
pub(crate) use git::Told;
use paths::{Below, Reported};

/// The pause between two answers of a watch: many changes in the folder make few answers.
const APART: Duration = Duration::from_millis(50);

/// How many paths may be asked about for one answer: what the watch heard waits until they are.
const ASKED: usize = 1_000;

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
    at: Below,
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
    /// The folders of the Explorer's tree whose entries show.
    shown: Arc<[folders::Shown]>,
    /// The documents whose files may have changed, until the interface takes them.
    heard: BTreeSet<DocumentId>,
    /// The folders whose entries may have changed, until the interface takes them.
    changed: HashMap<NodeId, Names>,
    /// What is heard for Git, in the project's folder.
    git: Option<Git>,
    turn: Turn,
    stop: Option<WatchStop>,
}

/// What the thread and the interface share.
struct Shared {
    state: Mutex<State>,
    signal: Arc<Signal>,
    /// The path of the watched folder.
    root: String,
}

/// A folder followed for some open documents and for the Explorer's tree, until it is dropped.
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
            shown: Arc::default(),
            heard: BTreeSet::new(),
            changed: HashMap::new(),
            // The project's is the only one followed with all that is in it.
            git: (folder.reach == Reach::Subtree).then(Git::default),
            turn: Turn::Opening,
            stop: None,
        };
        let shared = Shared {
            state: Mutex::new(state),
            signal,
            root: folder.path.clone(),
        };
        Self {
            folder,
            shared: Arc::new(shared),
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
            let held = |place: &Place| (place.document, &place.at.path) == (file.0, &file.1);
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

    /// The watch follows the entries of `folders` from now on, each by its path below the watched
    /// one. Returns whether those that are new to it are to be looked at now, since entries may
    /// have come or gone there before this. While the watch opens they are not: every one is
    /// named once it is open.
    pub(crate) fn show(&self, folders: &HashMap<NodeId, String>) -> bool {
        let shown = folders::shown(folders);
        let mut state = self.shared.lock();
        state.shown = shown;
        state.turn != Turn::Opening
    }

    /// The folders where entries may have come or gone since the last call, with the names that
    /// are known.
    pub(crate) fn take_changed(&self) -> HashMap<NodeId, Names> {
        std::mem::take(&mut self.shared.lock().changed)
    }

    /// The documents whose files may have changed since the last call.
    pub(crate) fn take(&self) -> BTreeSet<DocumentId> {
        std::mem::take(&mut self.shared.lock().heard)
    }

    /// What was heard for Git since the last status of the whole project began.
    pub(crate) fn told(&self) -> Told {
        let state = self.shared.lock();
        state.git.as_ref().map(|git| git.told).unwrap_or_default()
    }

    /// A status of the whole project begins: it tells what was heard until now.
    pub(crate) fn status_begins(&self) {
        if let Some(git) = self.shared.lock().git.as_mut() {
            git.told = Told::Nothing;
        }
    }

    /// A status told that Git looks at nothing in `folders`: what happens there is not heard for
    /// it from now on. Returns the last ones, to be freed off the interface's thread: what happened
    /// in one that is not among the new ones was not heard.
    pub(crate) fn leave_out(&self, folders: Arc<LeftOut>) -> Arc<LeftOut> {
        match self.shared.lock().git.as_mut() {
            Some(git) => std::mem::replace(&mut git.left_out, folders),
            None => folders,
        }
    }

    /// Whether the thread is still opening the folder.
    pub(crate) fn is_opening(&self) -> bool {
        self.shared.lock().turn == Turn::Opening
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
            return self.refused();
        };
        if !self.opened(Some(stop)) {
            return;
        }
        while self.goes_on(watch.wait()) {}
    }

    /// Hears what the watch says. `false` at its end.
    fn goes_on(&self, watched: Watched) -> bool {
        match watched {
            Watched::Changes(changes) => self.hear(changes.iter()),
            Watched::Lost => self.name_all(self.lock(), Turn::Following),
            Watched::Ended => self.name_all(self.lock(), Turn::Over),
            Watched::Stopped => return false,
        }
        self.lock().turn != Turn::Over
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

    /// The folder cannot be followed: who waits for its watch goes on without one.
    fn refused(&self) {
        self.lock().turn = Turn::Over;
        self.signal.notify();
    }

    /// Names the documents and the folders that `changes` concern, and says whether Git's status
    /// may tell one of them.
    fn hear<'a>(&self, changes: impl Iterator<Item = Change<'a>>) {
        // Compared outside the lock: the interface never waits for a long answer.
        let (places, shown, left_out) = {
            let state = self.lock();
            let left_out = state.git.as_ref().map(|git| git.left_out.clone());
            (state.places.clone(), state.shown.clone(), left_out)
        };
        let (mut documents, mut entries) = (BTreeSet::new(), Heard::of(&shown));
        // These changes alone: a status that begins meanwhile tells what was told before them.
        let mut told = Told::Nothing;
        let left = Cell::new(ASKED);
        for change in changes {
            documents.extend(concerned(&change, &places));
            entries.hear(&change);
            if let Some(left_out) = &left_out {
                told = told.or(&change, left_out, |path| self.is_folder(path, &left));
            }
        }
        self.name(self.lock(), documents, entries.folders(), told);
    }

    /// Whether a folder is at `path`, below the watched one. The folders on the way are asked about
    /// first, from the drive down, for the watched one can have been moved and a link be at its old
    /// place. Of the paths that may be asked about it takes its own from `left`; without enough of
    /// them nothing is asked, and the change counts.
    fn is_folder(&self, path: &str, left: &Cell<usize>) -> bool {
        let path = format!(r"{}\{path}", self.root.trim_end_matches('\\'));
        let after = left.get().checked_sub(path.split('\\').count());
        left.set(after.unwrap_or_default());
        after.is_some() && document_follow::is_folder(&path)
    }

    /// Names every document and every folder that is followed, and Git; `turn` is where the thread
    /// is from now on.
    fn name_all(&self, mut state: MutexGuard<'_, State>, turn: Turn) {
        state.turn = turn;
        let documents = state.places.iter().map(|place| place.document).collect();
        let shown = state.shown.iter();
        let folders = shown.map(|one| (one.folder, Names::default())).collect();
        self.name(state, documents, folders, Told::Something);
    }

    /// Adds `documents`, `folders` and what was `told` for Git to what the interface takes, and
    /// wakes it only when one of them does not wait there already.
    fn name(
        &self,
        mut state: MutexGuard<'_, State>,
        documents: BTreeSet<DocumentId>,
        folders: HashMap<NodeId, Names>,
        told: Told,
    ) {
        let waiting = |state: &State| state.heard.len() + state.changed.len();
        let before = waiting(&state);
        state.heard.extend(documents);
        for (id, names) in folders {
            state.changed.entry(id).or_default().extend(names);
        }
        let mut more = waiting(&state) > before;
        if let Some(git) = state.git.as_mut().filter(|git| told > git.told) {
            git.told = told;
            more = true;
        }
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
        at: Below::new(path),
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
    let (what, reported) = (change.what, Reported::new(change.path));
    let at =
        move |place: &&'a Place| place.at.is(&reported) && !(place.above && what == What::Modified);
    places.iter().filter(at).map(|place| place.document)
}

#[cfg(test)]
impl Watching {
    /// The watch is open, as its thread says it once the folder is.
    pub(crate) fn opens(&self) {
        assert!(self.shared.opened(None));
    }

    /// The folder cannot be followed, as its thread says it.
    pub(crate) fn refuses(&self) {
        self.shared.refused();
    }

    /// The watch reports `changes`, as its thread hears them.
    pub(crate) fn hears(&self, changes: &[(What, &str)]) {
        let change = |&(what, path): &(What, _)| Change { what, path };
        self.shared.hear(changes.iter().map(change));
    }

    /// The watch lost what changed, or ended, as its thread hears it.
    pub(crate) fn loses(&self) {
        assert!(self.shared.goes_on(Watched::Lost));
    }

    pub(crate) fn ends(&self) {
        assert!(!self.shared.goes_on(Watched::Ended));
    }
}

#[cfg(all(test, windows))]
impl Watching {
    /// Follows the real folder at `path` with all that is in it, for `files`, on its thread.
    pub(crate) fn real(path: &str, files: &[File], signal: Arc<Signal>) -> Self {
        let folder = Folder {
            path: path.to_owned(),
            identity: geppio_platform::file_identity(path).expect("the folder"),
            reach: Reach::Subtree,
        };
        let watching = Self::new(folder, files, signal);
        watching.run();
        watching
    }

    /// Lets go of the folder and waits until its thread ended.
    pub(crate) fn lets_go(self) {
        let thread = Arc::downgrade(&self.shared);
        drop(self);
        tests::real::ends(&thread);
    }
}

#[cfg(test)]
mod tests;
