//! The list of projects and its file, `projects.json` in the data folder: a folder that a window
//! opened is registered here ([`Registering`]). The module stays beside
//! [`crate::workspace_fs`] for now: both go to the planned `geppio-project` crate together
//! (`docs/architecture/crates.md`, step 3 of Issue #19).
//!
//! - **One registration** inspects the folder's path again, off the interface's thread, and goes
//!   on only when the folder there is still the one the window opened. Then one job on the
//!   writer's thread reads the file, makes the change ([`list`]), and writes the result, which
//!   this build read back first, only over the file it read. So two registrations never cross,
//!   and another running copy of the application loses nothing: when the file changed
//!   meanwhile, or could not be read or written for another reason that may pass, all of it is
//!   done again. The file is read [`READINGS`] times at most, and once more after each look at an
//!   old path. *Limit:* what another copy writes between the last check of the file and its
//!   replacement is replaced without notice, so two copies can undo each other's last write.
//! - **"Remember project and saved tabs"** is asked in each job that may write a path
//!   ([`remembered`]): the person may turn it off after the folder opened, here or in another
//!   running copy. *Limit:* what another copy turns off between that reading and the write comes
//!   too late.
//! - **Nobody waits for a drive.** The lock of the list never leaves this module and covers work
//!   in memory only; the writer is not used while a drive is asked. What waits for the job on the
//!   writer is what comes after it: the session's save as the next folder opens, a layout's save,
//!   the copies of drafts, and the flush as the application closes. Nothing is read before the
//!   first folder is opened, the first plugin is to run or the person looks at the list.
//! - **Each plugin has its own part of the list** ([`Projects::show_to`]): the projects that the
//!   person shared with it, each as a key, a name and whether it is trusted. It is made anew when
//!   the list changes, and it is all that leaves this module for them. A trust that ended is gone
//!   from it at once, whether or not the file could be written, and so is one that is not decided
//!   where the folder was found. Without a list there are no views, which a plugin is told apart
//!   from an empty one. What the list shares with a plugin that is not installed any more goes
//!   out of the file as the list is read for the plugins, and with each registration.
//!   *Limit:* what another running copy takes back is seen until this one reads the file again.
//! - **What the person decides** is in [`decisions`]: what gives counts once the file has it, or
//!   for this run alone; what takes away counts at once, whatever becomes of the file.
//! - **A copied drive** repeats the identities of its folders. So a project found at another path
//!   and still trusted has the path it had looked at before anything is saved ([`copied`]). Until
//!   that was done its trust is not decided ([`Projects::trust`]).
//! - **A file that is damaged, too large, a link, a second name of another file or of a newer
//!   version** is kept and never written over. There is no list then: nothing can be shared, and
//!   nothing is trusted, until the person begins a new one ([`Projects::start_again`]).
//!
//! The file holds absolute paths. Nothing else in the application names it
//! (`xtask check policy`), and no `Debug` form and no error here holds a piece of it.

mod decisions;
mod list;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use geppio_app_core::plugins::{Plugins, Viewers};
use geppio_core::explorer::ExplorerError;
use geppio_core::explorer::listing::{Stat, StatKind};
use geppio_core::explorer::store::ExplorerFs;
use geppio_core::projects::{Folder, Index, Inspected, PluginInstallation, ProjectId, Trust};
use geppio_fs::{Disk, Expect, FsError, Profile, ProfileFile, RealDisk, Writer, limits};

use crate::host_fs::{self, InTheWay};
use crate::workspace_fs::remembered;
use list::{List, Moved, Opening, Seat};

pub use decisions::{Held, Refused, Shown};
pub use list::{Listed, Problem, Row, Taking, Trusts};

/// How many times one registration reads the file, at most, when it could not be read or
/// written, or changed meanwhile. The reading that follows a look is not among them. So many
/// times at most is it also read for the plugins.
const READINGS: u32 = 4;
/// How many old paths one registration looks at, at most: a second one when the list has the
/// project at yet another path by then.
const LOOKS: u32 = 2;
/// The pause before the file is read again.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 50 });
/// How long the look at the path that a trusted project had may take. A drive that has not
/// answered by then ends the trust, as one that answers with a failure.
pub const LOOK: Duration = Duration::from_secs(15);

/// The folder a window has just opened, as its grant holds it.
#[derive(Clone, PartialEq, Eq)]
pub struct OpenedFolder {
    pub path: String,
    /// The identities of the folder and of those above it.
    pub chain: String,
    /// "Remember project and saved tabs", as this copy of the application had it when the folder
    /// opened.
    pub remember: bool,
}

/// Without the path and the chain.
impl fmt::Debug for OpenedFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenedFolder")
            .field("remember", &self.remember)
            .finish_non_exhaustive()
    }
}

/// The list of projects of a data folder, one for all its windows: clones share it.
#[derive(Clone)]
pub struct Projects<D: Disk = RealDisk> {
    profile: Option<Profile<D>>,
    /// The writer the file is read and written on (a test's profile without one does it at
    /// once).
    writer: Option<Writer<D>>,
    list: Arc<Mutex<List>>,
    /// Whether a drive is asked about an old path ([`Looking`]).
    looking: Arc<AtomicBool>,
}

/// The counts alone.
impl<D: Disk> fmt::Debug for Projects<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        lock(&self.list).fmt(f)
    }
}

impl<D: Disk> Projects<D> {
    /// The list of the data folder `profile`, which nothing reads yet. Without one it lasts for
    /// the run and no file is read or written.
    pub fn new(profile: Option<Profile<D>>, writer: Option<Writer<D>>) -> Self {
        Self {
            profile,
            writer,
            list: Arc::default(),
            looking: Arc::default(),
        }
    }

    /// Whether this is the list of `profile`.
    pub fn is_of(&self, profile: Option<&Profile<D>>) -> bool
    where
        Profile<D>: PartialEq,
    {
        self.profile.as_ref() == profile
    }

    /// The place of one more window.
    pub fn window(&self) -> Window<D> {
        let seat = lock(&self.list).sit();
        Window {
            projects: self.clone(),
            seat,
        }
    }

    /// The projects as this run knows them: `None` until the list was read, and while the file
    /// cannot be read. What it says of trust is no answer: that is [`Self::trust`].
    #[cfg(test)]
    pub fn readable(&self) -> Option<Index> {
        lock(&self.list).index().cloned()
    }

    /// Has the plugins of `plugins` see of the list what the person shared with each of `viewers`,
    /// from here on and as it changes: there are no views until the list was read
    /// ([`Self::load`]). They are made here, once for each plugin and project: never on the
    /// interface's thread.
    pub fn show_to(&self, plugins: Plugins, viewers: Viewers) {
        lock(&self.list).show_to(plugins, viewers);
    }

    /// Reads the list for the plugins, which may run before any folder is opened. It waits for the
    /// writer: never on the interface's thread. A list that was read since stays, and the file is
    /// written only to take out of it what it shares with a plugin that is not installed any more,
    /// by a record of them that was read, whatever the person chose to remember: a file that still
    /// cannot be written then is cleaned at the next start. One that cannot be read shows nobody
    /// anything, and the person is told as the next folder opens, or the window "Projects".
    ///
    /// Once the file is as it should be, a plugin that is new can be chosen as well
    /// ([`Self::may_share_with`]): what the file had of its id was another's.
    pub fn load(&self) {
        let Some(profile) = &self.profile else {
            return lock(&self.list).cleaned();
        };
        for reading in 1..=READINGS {
            let list = Arc::clone(&self.list);
            let job = move |profile: &Profile<D>| {
                let done = read(Some(profile)).and_then(|(saved, expect)| {
                    let instead = lock(&list).loaded(&saved);
                    instead.map_or(Ok(()), |file| write(profile, &file, &expect))
                });
                if done.is_ok() {
                    lock(&list).cleaned();
                }
                !done.is_err_and(Failed::may_pass)
            };
            let done =
                crate::writes::run(profile, self.writer.as_ref(), ProfileFile::Projects, job);
            if done.unwrap_or(true) || reading == READINGS {
                return;
            }
            std::thread::sleep(PAUSE);
        }
    }

    /// Whether the person may share a project with `one` by name: not before the plugins that run
    /// are known and the file has nothing of one that is gone.
    pub fn may_share_with(&self, one: &PluginInstallation) -> bool {
        lock(&self.list).may_share_with(one)
    }

    /// Whether the person trusts the folder `now`. `None` is "not decided", and counts as no:
    /// there is no list, the folder is not in it, or it was trusted at another path and nobody
    /// has looked yet whether its drive was copied.
    ///
    /// It asks the drive of a folder that is trusted for this run alone, whether it still is the
    /// one that is held: never on the interface's thread. One that is not is trusted no more.
    pub fn trust(&self, now: &Inspected) -> Option<Trust> {
        let decided = lock(&self.list).trust(now);
        let (trust, held) = decided?;
        if held.is_some_and(|held| !held.leads_here()) {
            lock(&self.list).let_go(now);
            return Some(Trust::Restricted);
        }
        Some(trust)
    }

    /// The projects that windows have open.
    #[cfg(test)]
    pub fn open(&self) -> Vec<ProjectId> {
        lock(&self.list).open()
    }

    /// What the person has to be told, each once until it is solved.
    pub fn take_problem(&self) -> Option<Problem> {
        lock(&self.list).take_problem()
    }

    /// Something begins to be done with the list off the interface's thread, until what this gives
    /// is dropped: nothing of it is for the file.
    pub fn works(&self) -> Working<D> {
        self.begins(false)
    }

    /// The same for what the file has to get, such as a registration or what was taken away: a window
    /// does not close before it is over ([`Self::writing`]).
    pub fn writes(&self) -> Working<D> {
        self.begins(true)
    }

    fn begins(&self, writes: bool) -> Working<D> {
        let mut list = lock(&self.list);
        list.working += 1;
        list.writing += usize::from(writes);
        let projects = self.clone();
        Working { projects, writes }
    }

    /// Whether something is being done with the list ([`Self::works`], [`Self::writes`]).
    pub fn working(&self) -> bool {
        lock(&self.list).working > 0
    }

    /// Whether something of it is for the file.
    pub fn writing(&self) -> bool {
        lock(&self.list).writing > 0
    }

    /// Whether the file has all that was taken away in this run, as it was last read or written: not
    /// yet while that is on its way. A folder that is being registered takes nothing away by that.
    pub fn is_saved(&self) -> bool {
        lock(&self.list).is_saved()
    }
}

/// Something that is being done with the list ([`Projects::works`]).
#[must_use = "it is over when this is dropped"]
pub struct Working<D: Disk = RealDisk> {
    projects: Projects<D>,
    writes: bool,
}

impl<D: Disk> Drop for Working<D> {
    fn drop(&mut self) {
        let mut list = lock(&self.projects.list);
        list.working -= 1;
        list.writing -= usize::from(self.writes);
    }
}

/// A window's place in the list. The project that the window has open never leaves the list, and
/// the place is given back when this is dropped.
pub struct Window<D: Disk = RealDisk> {
    projects: Projects<D>,
    seat: u64,
}

impl<D: Disk> Window<D> {
    pub fn projects(&self) -> &Projects<D> {
        &self.projects
    }

    /// The window opened a folder, at `at_ms` (milliseconds since 1970-01-01 UTC): what registers
    /// it, off the interface's thread.
    pub fn opens(&self, opened: OpenedFolder, at_ms: u64) -> Registering<D> {
        let seat = lock(&self.projects.list).turn(self.seat);
        Registering {
            projects: self.projects.clone(),
            _working: self.projects.writes(),
            seat,
            opened,
            at_ms,
        }
    }

    /// The project of the folder that the window opened last, once it is registered.
    pub fn id(&self) -> Option<ProjectId> {
        lock(&self.projects.list).open_in(self.seat)
    }

    /// The window has no folder any more.
    pub fn closes(&self) {
        lock(&self.projects.list).turn(self.seat);
    }
}

impl<D: Disk> Drop for Window<D> {
    fn drop(&mut self) {
        lock(&self.projects.list).leave(self.seat);
    }
}

/// A folder on its way to the list.
#[must_use = "the folder is registered when this runs"]
pub struct Registering<D: Disk = RealDisk> {
    projects: Projects<D>,
    _working: Working<D>,
    seat: Seat,
    opened: OpenedFolder,
    at_ms: u64,
}

/// What one reading of the file came to.
enum Step {
    /// The folder is registered, or is not to be.
    Done,
    /// The file changed meanwhile, or may be read or written a moment later.
    Again,
    /// The path that the trusted project had has to be looked at first.
    Look(Moved),
    /// The writer ended without telling what came of it.
    Untold,
}

/// The one look at an old path that is under way: a drive without an answer keeps one thread,
/// however many folders are opened meanwhile.
struct Looking(Arc<AtomicBool>);

impl Looking {
    /// `None` while another one is.
    fn begin(looking: &Arc<AtomicBool>) -> Option<Self> {
        let under_way = looking.swap(true, Ordering::AcqRel);
        (!under_way).then(|| Self(Arc::clone(looking)))
    }
}

impl Drop for Looking {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl<D: Disk> Registering<D> {
    /// Registers the folder, and waits for its drive, for the writer and, for at most `bound`
    /// each time, for what `status` says of the path that a trusted project had. Nothing is
    /// registered when the path has another folder by now, or one past the bounds of the list.
    /// Nor is it while a look of another folder's is under way, or when the list still has the
    /// project at another path after [`LOOKS`] of them: the entry keeps its path and its trust,
    /// and the next opening looks.
    ///
    /// Says whether the list is what the file says by now, be it that nobody can read that: not when
    /// nothing was registered for one of these reasons.
    pub fn run<S>(&self, fs: &mut impl ExplorerFs, status: S, bound: Duration) -> bool
    where
        S: Fn(&str) -> Result<Option<Stat>, ExplorerError> + Clone + Send + 'static,
    {
        let Some(opening) = self.inspected(fs) else {
            return false;
        };
        let (mut failed, mut looks) = (0, 0);
        // The path that was looked at last, when the folder is there no more.
        let mut looked = None;
        loop {
            match self.read_and_write(&opening, looked.as_deref(), failed + 1 == READINGS) {
                Step::Done => return true,
                Step::Untold => return false,
                Step::Again => {
                    failed += 1;
                    std::thread::sleep(PAUSE);
                }
                Step::Look(_) if looks == LOOKS => return false,
                Step::Look(moved) => {
                    looks += 1;
                    let Some(looking) = Looking::begin(&self.projects.looking) else {
                        return false;
                    };
                    if copied(&moved.had, looking, status.clone(), bound) {
                        lock(&self.projects.list).copied(moved.project);
                    } else {
                        looked = Some(moved.had.path().to_owned());
                    }
                }
            }
        }
    }

    /// The folder at the path now, when it is the one that the window opened, inside the same
    /// folders.
    fn inspected(&self, fs: &mut impl ExplorerFs) -> Option<Opening> {
        let folder = Inspected::inspect(&self.opened.path, fs).ok()?;
        (folder.folder().chain() == self.opened.chain).then_some(())?;
        // A folder that took the place of one that is trusted for this run is found out here.
        let _ = self.projects.trust(&folder);
        // Without a data folder no file gets it.
        let keep = self.opened.remember && self.projects.profile.is_some();
        Some(Opening::new(folder, new_id()?, self.at_ms, keep))
    }

    /// One reading of the file and the change, on the writer's thread. Without a writer nothing
    /// is read, so there is no list.
    fn read_and_write(&self, opening: &Opening, looked: Option<&str>, last: bool) -> Step {
        let Projects {
            profile,
            writer,
            list,
            ..
        } = &self.projects;
        let Some(profile) = profile else {
            return step::<D>(None, list, (opening, looked), self.seat, last);
        };
        let (list, seat) = (Arc::clone(list), self.seat);
        let (opening, looked) = (opening.clone(), looked.map(str::to_owned));
        let job = move |profile: &Profile<D>| {
            // This copy changes the preference in jobs of the same thread: none is between this
            // and the write.
            let opening = opening.kept(|| remembered(profile));
            step(
                Some(profile),
                &list,
                (&opening, looked.as_deref()),
                seat,
                last,
            )
        };
        crate::writes::run(profile, writer.as_ref(), ProfileFile::Projects, job)
            .unwrap_or(Step::Untold)
    }
}

/// Reads the file, makes the change and writes the result over the file that was read. The
/// `last` reading settles with what it came to.
fn step<D: Disk>(
    profile: Option<&Profile<D>>,
    shared: &Mutex<List>,
    (opening, looked): (&Opening, Option<&str>),
    seat: Seat,
    last: bool,
) -> Step {
    let (saved, expect) = match read(profile) {
        Ok(read) => read,
        Err(why) if why.may_pass() && !last => return Step::Again,
        Err(_) => {
            lock(shared).unreadable(opening, seat);
            return Step::Done;
        }
    };
    let mut list = lock(shared);
    let plan = match list.plan(&saved, opening, looked) {
        Ok(plan) => plan,
        Err(moved) => return Step::Look(moved),
    };
    let written = match profile {
        Some(profile) if plan.file != saved => {
            // Whoever asks for the list does not wait for the disk.
            drop(list);
            let written = match write(profile, &plan.file, &expect) {
                Err(why) if why.may_pass() && !last => return Step::Again,
                written => written.is_ok(),
            };
            list = lock(shared);
            written
        }
        _ => true,
    };
    list.settle(plan, written, seat);
    Step::Done
}

/// Why the file was not read, or not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failed {
    /// It is not one that this build reads, or the list is not one that it writes: the file stays
    /// as it is, and one more try would end the same.
    ForGood,
    /// It changed meanwhile, or the system refused: a moment later it may work.
    ForNow,
    /// It may have been written all the same, and could not be read since.
    InDoubt,
}

impl Failed {
    /// Whether one more try may end better.
    fn may_pass(self) -> bool {
        self != Self::ForGood
    }
}

impl From<FsError> for Failed {
    fn from(error: FsError) -> Self {
        match error {
            FsError::Link | FsError::Kind | FsError::HardLinked | FsError::TooLarge => {
                Self::ForGood
            }
            _ => Self::ForNow,
        }
    }
}

/// The list the file holds, and what the file has to be still for a write to replace it.
fn read<D: Disk>(profile: Option<&Profile<D>>) -> Result<(Index, Expect), Failed> {
    let nothing = || (Index::default(), Expect::Absent);
    let Some(profile) = profile else {
        return Ok(nothing());
    };
    let contents = profile.read(ProfileFile::Projects, limits::PROJECTS)?;
    let Some(contents) = contents else {
        return Ok(nothing());
    };
    let index = Index::read(&contents.bytes).map_err(|_| Failed::ForGood)?;
    Ok((index, Expect::Unchanged(contents.witness)))
}

/// Writes `index`, once this build read back what it is about to write, while the file is still
/// what `expect` says.
fn write<D: Disk>(profile: &Profile<D>, index: &Index, expect: &Expect) -> Result<(), Failed> {
    let text = index.serialize().map_err(|_| Failed::ForGood)?;
    if Index::read(text.as_bytes()).as_ref() != Ok(index) {
        return Err(Failed::ForGood);
    }
    let bytes = text.as_bytes();
    match profile.write(ProfileFile::Projects, bytes, expect, limits::PROJECTS) {
        // What is in the file now says whether it was written.
        Err(FsError::Unconfirmed) => match read(Some(profile)) {
            Ok((now, _)) if now == *index => Ok(()),
            Ok((_, now)) if now == *expect => Err(Failed::ForNow),
            _ => Err(Failed::InDoubt),
        },
        written => written.map(|_| ()).map_err(Failed::from),
    }
}

/// Whether the folder `had` is at the path that a project had, so that its drive was copied.
/// Nothing there, a drive's letter that is no more included, or another folder is no
/// copy. A drive that is there and fails, or gives no answer within `bound`, counts as one, and
/// so does a link at the path or above it, which nobody follows: what it leads to may be the
/// folder, or on another machine. The person is asked again rather than trusted for. The drive
/// is asked on a thread of its own, which one without an answer keeps until the system gives up.
fn copied<S>(had: &Folder, looking: Looking, status: S, bound: Duration) -> bool
where
    S: Fn(&str) -> Result<Option<Stat>, ExplorerError> + Send + 'static,
{
    let (sender, receiver) = mpsc::sync_channel(1);
    let folder = had.clone();
    #[cfg(test)]
    let record = host_fs::asked::record();
    let ask = move || {
        #[cfg(test)]
        host_fs::asked::note_in(record);
        let answer = may_be_there(&folder, status);
        // Whoever has the answer may begin another look.
        drop(looking);
        let _ = sender.send(answer);
    };
    let thread = std::thread::Builder::new().name("geppio-old-path".into());
    let asking = thread.spawn(ask).is_ok();
    let answer = asking.then(|| receiver.recv_timeout(bound).ok()).flatten();
    answer.unwrap_or(true)
}

/// Whether the folder `had` may be at its path still.
fn may_be_there(
    had: &Folder,
    status: impl Fn(&str) -> Result<Option<Stat>, ExplorerError>,
) -> bool {
    match host_fs::in_the_way(had.path(), &status) {
        Some(InTheWay::Nothing) => false,
        Some(InTheWay::Link | InTheWay::Unknown) => true,
        None => match status(had.path()) {
            Ok(Some(there)) => there.kind == StatKind::Link || there.identity == had.identity(),
            Ok(None) => false,
            Err(_) => true,
        },
    }
}

/// A new project's id, from the system's generator; `None` when the system gives none.
fn new_id() -> Option<ProjectId> {
    use geppio_platform::random::random_u64;
    let (high, low) = (random_u64()?, random_u64()?);
    // The version, 4, and the variant in their places.
    let high = (high & !0xf000) | 0x4000;
    let low = (low & !(0b11 << 62)) | (0b10 << 62);
    let id = format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        high >> 32,
        (high >> 16) & 0xffff,
        high & 0xffff,
        low >> 48,
        low & 0xffff_ffff_ffff
    );
    ProjectId::parse(&id).ok()
}

/// Locks the list (a panic in an earlier holder leaves it as it was).
fn lock(list: &Mutex<List>) -> MutexGuard<'_, List> {
    list.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The name of the list's file, for the tests that put another one there.
#[cfg(test)]
pub const FILE: &str = "projects.json";

#[cfg(test)]
pub(crate) mod tests;
