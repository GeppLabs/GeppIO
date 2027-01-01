//! What the person decides about the projects: the folder looked at before they are asked and
//! again as they answer, and the file with the outcome. How each decision counts in the run is in
//! [`super::list`].
//!
//! - **Asked** ([`Projects::ask`]): the folder is inspected and held open, and has to be the one
//!   that the list has. What the question shows is what was found ([`Shown`]).
//! - **Answered** ([`Projects::allow`]), by a question of GeppIO's and in no other way
//!   ([`Allowed`]): who sees the project no more stops seeing it at once. Then the folder is
//!   inspected again. Unless it is the one that was shown, inside the same folders, at the same path
//!   and still held, and nothing was decided about the project since the question showed, nothing is
//!   given.
//! - **For good, or for this run** ([`Lasts`]): the file gets an answer only where a folder's
//!   number stays with it for good, and while "Remember project and saved tabs" is on. Any other
//!   answer lasts as long as this run, with the folder held open. *Limits:* meanwhile Windows does
//!   not eject the drive and renames no folder above the held one; the person is asked again about a
//!   folder that was given another name; and as no file has the answer, one that another running copy
//!   takes back there goes on here.
//! - **Taken away** ([`Projects::takes`]): no folder is looked at, and nothing is waited for before
//!   it counts. The file has it after ([`Projects::saves`]).
//!
//! Whoever gives or saves waits for a drive or for the writer: never on the interface's thread.

use std::fmt;
use std::sync::{Arc, Mutex};

use geppio_app_core::protected::{AboutFolder, Allowed, Choosable, Lasts};
use geppio_core::explorer::ExplorerError;
use geppio_core::explorer::store::ExplorerFs;
use geppio_core::projects::{Folder, Index, Inspected, ProjectId, Trust, Unlisted, Visibility};
use geppio_fs::{Disk, FsError, Profile, ProfileFile, limits};

use super::list::{Giving, List, Listed, Taking, same_place};
use super::{Failed, PAUSE, Projects, READINGS, lock, read, write};
use crate::workspace_fs::remembered;

/// A folder that is held open ([`geppio_platform::HeldFolder`]).
pub trait Held: Send + Sync {
    /// Whether the numbers of its drive tell its folders apart for good.
    fn numbers_last(&self) -> bool;
    /// Whether the path it was held at still leads to it. It asks the drive.
    fn leads_here(&self) -> bool;
}

impl Held for geppio_platform::HeldFolder {
    fn numbers_last(&self) -> bool {
        self.numbers_last()
    }

    fn leads_here(&self) -> bool {
        self.path_leads_here()
    }
}

/// The folder that a question is about and that an answer for this run holds. When nobody needs it
/// any more it is let go on a thread of its own, since that asks its drive: the interface may be the
/// last to have it, or whoever has the list.
pub struct Holding(Option<Box<dyn Held>>);

impl Holding {
    pub fn of(held: Box<dyn Held>) -> Arc<Self> {
        Arc::new(Self(Some(held)))
    }

    fn numbers_last(&self) -> bool {
        self.0.as_ref().is_some_and(|held| held.numbers_last())
    }

    /// [`Held::leads_here`].
    pub(super) fn leads_here(&self) -> bool {
        self.0.as_ref().is_some_and(|held| held.leads_here())
    }
}

impl Drop for Holding {
    fn drop(&mut self) {
        let held = self.0.take();
        let thread = std::thread::Builder::new().name("geppio-let-go".into());
        // Without a thread it is let go here all the same.
        let _ = thread.spawn(move || drop(held));
    }
}

/// Why nothing came of a decision, or not all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// There is no list, or it does not have the project any more.
    NotListed,
    /// The folder is not there, or its drive does not say.
    Unreachable,
    /// What is there is not the folder that the list has, or that the person was shown; or what they
    /// were asked about changed since then: its trust ended, something was decided about the project,
    /// or a plugin that they chose is gone.
    Changed,
    /// A window has the project open.
    Open,
    /// The file does not have it. What was to be given is not; what was taken away is, in this
    /// run.
    NotSaved,
    /// The file could not be read for a look at it, or for a new list ([`Projects::look`]).
    NotRead,
}

/// What a question shows of a project: its folder as it was found and is held since then.
#[derive(Clone)]
pub struct Shown {
    project: ProjectId,
    name: String,
    folder: Inspected,
    trusted: bool,
    who: Visibility,
    lasts: Lasts,
    held: Arc<Holding>,
    /// The project's number as the question was made ([`List::number`]).
    number: u64,
}

impl Shown {
    /// The question about it, for which there are `plugins` to choose from. The name and the path
    /// are personal data, as written.
    pub fn about(&self, plugins: Vec<Choosable>) -> AboutFolder {
        AboutFolder {
            name: self.name.clone(),
            path: self.folder.folder().path().to_owned(),
            trusted: self.trusted,
            who: self.who.clone(),
            plugins,
            lasts: self.lasts,
        }
    }
}

/// Without the name and the folder.
impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shown")
            .field("project", &self.project)
            .field("lasts", &self.lasts)
            .finish_non_exhaustive()
    }
}

/// What one round over the file is for.
#[derive(Clone)]
enum Deed {
    /// What this run knows and the file does not have yet.
    Look,
    /// Something was taken away from the project.
    Took(ProjectId),
    Gives(Giving),
}

impl Deed {
    fn giving(&self) -> Option<&Giving> {
        match self {
            Self::Gives(giving) => Some(giving),
            Self::Look | Self::Took(_) => None,
        }
    }

    /// The project that something was taken away from.
    fn taken(&self) -> Option<&ProjectId> {
        match self {
            Self::Took(id) => Some(id),
            Self::Gives(giving) => giving.fewer.then_some(&giving.project),
            Self::Look => None,
        }
    }

    /// What it comes to when the file was not read for it.
    fn unread(&self) -> Refused {
        match self {
            Self::Look => Refused::NotRead,
            Self::Took(_) | Self::Gives(_) => Refused::NotSaved,
        }
    }
}

/// The folder at `path` as it is now.
fn there(path: &str, fs: &mut impl ExplorerFs) -> Result<Inspected, Refused> {
    Inspected::inspect(path, fs).map_err(|problem| match problem {
        Unlisted::Inspection(ExplorerError::Unavailable) => Refused::Unreachable,
        Unlisted::Inspection(_) | Unlisted::Bounds(_) => Refused::Changed,
    })
}

impl<D: Disk> Projects<D> {
    /// The list for a window, as this run knows it. It reads nothing.
    pub fn listed(&self) -> Listed {
        lock(&self.list).listed()
    }

    /// Reads the file again for a window that shows the list: what another running copy changed is
    /// there then, and what the file does not have yet is tried once more. Whether it could be read:
    /// when not, the list is the one that was known before.
    pub fn look(&self) -> bool {
        self.renew(&Deed::Look) != Err(Refused::NotRead)
    }

    /// What the question about the project `id` shows: its folder as `fs` finds it now, which
    /// `hold` holds open. Nobody is asked about a folder that the list does not have like that.
    pub fn ask(
        &self,
        id: &ProjectId,
        fs: &mut impl ExplorerFs,
        hold: impl Fn(&Folder) -> Option<Box<dyn Held>>,
    ) -> Result<Shown, Refused> {
        let path = lock(&self.list)
            .project(id)
            .map(|project| project.folder().path().to_owned());
        let folder = there(&path.ok_or(Refused::NotListed)?, fs)?;
        let held = hold(folder.folder()).ok_or(Refused::Changed)?;
        let held = Holding::of(held);
        let lasts = if !held.numbers_last() {
            Lasts::OnThisDrive
        } else if self.profile.as_ref().is_some_and(remembered) {
            Lasts::ForGood
        } else {
            Lasts::NotRemembered
        };
        // A trust for this run ends here when the folder is not the one that was held for it.
        let _ = self.trust(&folder);
        // From here on whatever is decided about the project overtakes the question.
        let list = lock(&self.list);
        let entry = list.project(id).ok_or(Refused::NotListed)?;
        if !same_place(folder.folder(), entry.folder()) {
            return Err(Refused::Changed);
        }
        let trust = list.trust(&folder).map(|(trust, _)| trust);
        // What ends with this run becomes a trust for good only when the person is asked for that.
        let anew = lasts == Lasts::ForGood && list.trusted_for_now(id);
        Ok(Shown {
            project: id.clone(),
            name: entry.name().to_owned(),
            trusted: trust == Some(Trust::Trusted) && !anew,
            folder,
            who: entry.visibility().clone(),
            lasts,
            held,
            number: list.number(id),
        })
    }

    /// The person trusts the folder that was `shown`, and those of `answer` may see its project from
    /// here on.
    ///
    /// Whoever sees the project no more by the answer does not see it from here on, whatever comes
    /// of the rest.
    pub fn allow(
        &self,
        shown: &Shown,
        answer: Allowed,
        fs: &mut impl ExplorerFs,
    ) -> Result<(), Refused> {
        let given = self.gives(shown, answer, fs);
        if let Err(Refused::Changed | Refused::Unreachable) = given {
            let took = lock(&self.list).took(&shown.project);
            let deed = took.then(|| Deed::Took(shown.project.clone()));
            // The file has to say what was taken all the same, and the row what the file has now.
            let _ = self.renew(&deed.unwrap_or(Deed::Look));
        }
        given
    }

    fn gives(
        &self,
        shown: &Shown,
        answer: Allowed,
        fs: &mut impl ExplorerFs,
    ) -> Result<(), Refused> {
        let path = shown.folder.folder().path();
        let who = answer.to(path, shown.trusted).ok_or(Refused::Changed)?;
        let (project, number) = (shown.project.clone(), shown.number);
        let (number, fewer) = lock(&self.list).answers(&project, &who, number)?;
        let now = there(path, fs)?;
        if !same_place(now.folder(), shown.folder.folder()) || !shown.held.leads_here() {
            return Err(Refused::Changed);
        }
        self.renew(&Deed::Gives(Giving {
            project,
            number,
            folder: now,
            trusted: shown.trusted,
            who,
            fewer,
            held: Arc::clone(&shown.held),
            for_good: shown.lasts == Lasts::ForGood,
        }))
    }

    /// The person takes `what` away from the project `id`: it counts from here on, in the list of
    /// this run and for the plugins, whatever happens next. It asks no drive and waits for no
    /// file, so the interface's thread may call it. [`Self::saves`] comes next.
    ///
    /// [`Refused::Open`]: a project that a window has open keeps its place in the list.
    pub fn takes(&self, id: &ProjectId, what: Taking) -> Result<(), Refused> {
        lock(&self.list).take(id, what)
    }

    /// Has the file say what was taken away from the project `id`. [`Refused::NotSaved`]: it
    /// counts all the same, and the file does not say so.
    pub fn saves(&self, id: &ProjectId) -> Result<(), Refused> {
        self.renew(&Deed::Took(id.clone()))
    }

    /// Begins a new list where the file cannot be read: the file is kept, whole, under another
    /// name beside the new one ([`crate::writes::set_aside`]), and nothing is left of what the
    /// person gave for this run. A file that is read by now is the list.
    pub fn start_again(&self) -> Result<(), Refused> {
        let profile = self.profile.as_ref().ok_or(Refused::NotSaved)?;
        let (writer, list) = (self.writer.as_ref(), Arc::clone(&self.list));
        let job = move |profile: &Profile<D>| {
            let begins = put_aside(profile)?;
            if begins {
                lock(&list).begins_again();
            }
            Ok::<_, FsError>(())
        };
        let aside = crate::writes::run(profile, writer, ProfileFile::Projects, job);
        match aside {
            Ok(Ok(())) => self.renew(&Deed::Look),
            Ok(Err(_)) | Err(_) => Err(Refused::NotSaved),
        }
    }

    /// Reads the file, and writes it with what this run knows and with what `deed` gives, on the
    /// writer's thread; as often as one registration does when the file changes meanwhile.
    fn renew(&self, deed: &Deed) -> Result<(), Refused> {
        let mut reading = 0;
        loop {
            reading += 1;
            let (list, deed) = (Arc::clone(&self.list), deed.clone());
            let last = reading == READINGS;
            let done = match &self.profile {
                None => round::<D>(None, &list, &deed, last),
                Some(profile) => {
                    let (shared, for_job) = (Arc::clone(&list), deed.clone());
                    let job =
                        move |profile: &Profile<D>| round(Some(profile), &shared, &for_job, last);
                    let writer = self.writer.as_ref();
                    let done = crate::writes::run(profile, writer, ProfileFile::Projects, job);
                    done.unwrap_or_else(|_| {
                        lock(&list).not_told(deed.giving(), deed.taken());
                        Some(Err(deed.unread()))
                    })
                }
            };
            match done {
                Some(done) => return done,
                None => std::thread::sleep(PAUSE),
            }
        }
    }
}

/// One reading of the file for `deed`, and the write over it. `None`: another reading may end
/// better, which the `last` one never says.
fn round<D: Disk>(
    profile: Option<&Profile<D>>,
    shared: &Mutex<List>,
    deed: &Deed,
    last: bool,
) -> Option<Result<(), Refused>> {
    let giving = deed.giving();
    let (saved, expect) = match read(profile) {
        Ok(read) => read,
        Err(why) if why.may_pass() && !last => return None,
        Err(why) => {
            let damaged = why == Failed::ForGood;
            lock(shared).not_renewed(deed.taken(), damaged);
            return Some(Err(deed.unread()));
        }
    };
    // This copy changes the preference in jobs of the same thread: none is between this and the
    // write.
    let keep = profile.is_some_and(remembered);
    let mut list = lock(shared);
    let renewed = match list.renew(&saved, keep, giving) {
        Ok(renewed) => renewed,
        Err(refused) => return Some(Err(refused)),
    };
    let may_have = giving.filter(|_| renewed.to_file);
    let written = match profile {
        Some(profile) if renewed.file != saved => {
            // Whoever asks for the list does not wait for the disk.
            drop(list);
            let written = write(profile, &renewed.file, &expect);
            list = lock(shared);
            written
        }
        _ => Ok(()),
    };
    let done = match written {
        Err(why) if why.may_pass() && !last => None,
        written => Some(list.renewed(renewed, giving, written.is_ok())),
    };
    if let (Err(Failed::InDoubt), Some(giving)) = (written, may_have) {
        list.may_be_given(giving);
    }
    done
}

/// Moves a file that holds no list this build reads aside, and says whether it did: not when it
/// holds one, or is not there. A link, or a second name of another file, stays where it is.
fn put_aside<D: Disk>(profile: &Profile<D>) -> Result<bool, FsError> {
    let witness = match profile.read(ProfileFile::Projects, limits::PROJECTS) {
        Ok(None) => return Ok(false),
        Ok(Some(contents)) if Index::read(&contents.bytes).is_ok() => return Ok(false),
        Ok(Some(contents)) => contents.witness,
        Err(FsError::TooLarge) => match profile.entry(ProfileFile::Projects)? {
            Some(entry) => entry.witness,
            None => return Ok(false),
        },
        Err(error) => return Err(error),
    };
    crate::writes::set_aside(profile, ProfileFile::Projects, &witness).map(|()| true)
}
