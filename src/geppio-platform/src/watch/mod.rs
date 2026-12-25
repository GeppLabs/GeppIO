//! Watching a folder for changes, whoever makes them. [`watch_folder`] opens the folder as
//! itself, checks that it is the expected one and starts recording; [`FolderWatch::wait`]
//! blocks the caller's thread until something changed below it. While nothing changes, nothing
//! runs: there is no timer and no repeated look.
//!
//! What is guaranteed: a change of a name, a size or content made after [`watch_folder`]
//! returned is in an answer, or an answer says that something is not known
//! ([`Watched::Lost`], [`Watched::Ended`]); then the caller reads again everything it shows.
//! So the order is: open the watch, then read the state. What the system does not report, and
//! the caller finds only by looking:
//!
//! - what a program wrote to a file that it keeps open, until it flushes or closes the file;
//! - what a program wrote to a file through another name of it (a hard link) that is outside the
//!   folder, or without changing the file's size and while keeping its last write time;
//! - a change of attributes alone;
//! - a rename or a move of the watched folder itself. The watch belongs to the folder, not to
//!   its path: it goes with the folder, never takes another one that appears at the old path,
//!   and ends when the folder is deleted.
//!
//! What a report leaves to the caller to know:
//!
//! - a folder that is renamed, moved in or moved out is reported alone, and nothing below it is
//!   named: its change is one of everything below it;
//! - a file or a folder can be reported by its short name (`LONGNA~1.TXT`): the system promises
//!   one of the two names, and not which.
//!
//! **A report is a hint, never an authority.** Its path is a name that any program may have
//! chosen, checked only to be a path below the folder, and it says what was, not what is. Do not
//! read it from here: read the object through the authority that already covers the folder. Even
//! to ask what is there, go from the drive down and stop at a link: the watched folder can have
//! been moved, and what a link leads to can be on another machine. It
//! can name something inside a subfolder that the person may not list, so a reported name that
//! was not read that way is neither shown nor logged.
//!
//! While a watch is open the system refuses to rename the folders above the watched one. The
//! folder itself, and everything inside it, can be renamed and deleted.
#[cfg_attr(not(windows), allow(dead_code))]
mod records;
#[cfg(windows)]
mod windows;

pub use records::{Change, Changes, What, same_path};

use std::time::Duration;

use crate::identity::Identity;
use crate::wide::WideString;

/// How deep a watch goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// What is directly inside the folder.
    Folder,
    /// Everything below the folder.
    Subtree,
}

impl Reach {
    /// The bytes the system may collect between two requests, held as long as the watch. Past
    /// them it gives up the names ([`Watched::Lost`]).
    fn buffer(self) -> usize {
        match self {
            Self::Folder => 64 * 1024,
            Self::Subtree => 1024 * 1024,
        }
    }
}

/// Why a folder is not watched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchRefusal {
    /// A file, or a link or junction, which is never followed: also the expected folder, once
    /// it was made one in its place.
    NotAFolder,
    /// Another folder than the expected one.
    Replaced,
    /// This drive, or this system, cannot report changes.
    Unsupported,
    /// Missing, denied or being deleted, or the system has no resources for it.
    Unavailable,
}

/// What [`FolderWatch::wait`] answers.
#[must_use = "after lost names or an ended watch, everything must be read again"]
pub enum Watched {
    /// These names changed.
    Changes(Changes),
    /// Something changed and the names are not known: too much at once, or an answer of the
    /// system that is not valid. Read everything again; the watch goes on.
    Lost,
    /// The folder was deleted, or the system does not report its changes any more. Read
    /// everything again and, if the folder is still there, open a new watch. Final.
    Ended,
    /// [`WatchStop::stop`] was called, or its value dropped. Final.
    Stopped,
}

/// A watched folder, held open until the last answer or until it is dropped.
pub struct FolderWatch {
    #[cfg(windows)]
    inner: windows::Watch,
}

impl FolderWatch {
    /// Waits, without a limit, until something changed or the watch is stopped. Between an
    /// answer and the next one this waits at least the pause given to [`watch_folder`], so that
    /// many changes make few answers; what changes during the pause is in the next one.
    ///
    /// Never call it on the interface's thread. [`Watched::Ended`] and [`Watched::Stopped`] are
    /// repeated by every later call, and the folder is already released when they are returned.
    ///
    /// A stop ends the wait as soon as the system confirms that it stopped writing to this
    /// watch's memory: on a drive whose driver never answers, that is never. So the thread that
    /// calls this is not one that the interface waits for.
    pub fn wait(&mut self) -> Watched {
        #[cfg(windows)]
        {
            self.inner.wait()
        }
        #[cfg(not(windows))]
        {
            Watched::Ended
        }
    }
}

/// Ends a watch from any thread. Dropping it does so too: a wait has no limit, and nothing else
/// could end it any more. So keep it as long as the watch is wanted, and not on the thread that
/// waits: whoever opens the watch there hands this over before the first wait.
pub struct WatchStop {
    #[cfg(windows)]
    inner: windows::Stop,
}

impl WatchStop {
    /// Makes the present or the next [`FolderWatch::wait`] answer [`Watched::Stopped`], also
    /// during its pause and also when changes are waiting. It never blocks, and calling it
    /// again, or after the watch ended, does nothing.
    pub fn stop(&self) {
        #[cfg(windows)]
        self.inner.set();
    }
}

impl Drop for WatchStop {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Opens the folder at `path` (a verbatim path) as itself, checks on that handle that it is the
/// folder `expected` (its number of links is not compared) and starts recording what changes
/// in it, as deep as `reach`. After each answer the watch rests for `pause` before it asks the
/// system again.
///
/// It returns after the recording started: read the state you care about after it, never before.
/// Never call it on the interface's thread: as [`FolderWatch::wait`] does, it waits for the
/// system without a limit. The thread that will wait is the one to open the watch.
pub fn watch_folder(
    path: &str,
    expected: Identity,
    reach: Reach,
    pause: Duration,
) -> Result<(FolderWatch, WatchStop), WatchRefusal> {
    watch_with(path, expected, reach, pause, reach.buffer())
}

/// [`watch_folder`] with a buffer of `size` bytes.
fn watch_with(
    path: &str,
    expected: Identity,
    reach: Reach,
    pause: Duration,
    size: usize,
) -> Result<(FolderWatch, WatchStop), WatchRefusal> {
    // A path with a NUL is refused before any call.
    let wide = WideString::path(path).ok_or(WatchRefusal::Unavailable)?;
    #[cfg(windows)]
    {
        let (watch, stop) = windows::open(&wide, expected, reach == Reach::Subtree, pause, size)?;
        Ok((FolderWatch { inner: watch }, WatchStop { inner: stop }))
    }
    #[cfg(not(windows))]
    {
        let _ = (wide, expected, reach, pause, size);
        Err(WatchRefusal::Unsupported)
    }
}

#[cfg(test)]
mod tests;
