//! The projects GeppIO knows, in one list the core keeps ([`Index`]): which folder each one
//! is, who created it, who may see it and whether the person trusts it. Its stored form is
//! `projects.json` in the data folder ([`codec`], `docs/architecture/data.md`). The
//! application registers in it the folders that the person opens, and makes of it what each plugin
//! may see (its `projects_fs`). Nothing shows the list or gives trust yet.
//!
//! **A record, never a permission.** An entry holds what was seen when its folder was last
//! registered. Whoever acts on one (gives a plugin its path, starts a program in it) inspects
//! the folder first and asks with what that found, an [`Inspected`], which no entry and no file
//! can give. Trust is answered only so, by the whole chain ([`Project::trusted_at`]). Nothing in
//! this module reaches a folder except that inspection, through the file system it is given, and
//! nothing here allows anything by itself.
//!
//! **What a project is.** A project is a folder, known by the folder's own identity ([`FileId`],
//! the first of its chain) and never by its path:
//! - a folder of the list that is registered again is the same project wherever on its drive it
//!   was moved or renamed to: its path and chain are updated, and its id and who may see it
//!   stay ([`Index::register`]). Its trust stays while the folders above it are the same ones,
//!   whatever their names; inside others it is restricted again, since a program started there
//!   may read settings of the folders above;
//! - a folder that is not in the list is a new project, restricted, also at the path of a listed
//!   one, whatever the person decided about that one. A listed folder found at the path of
//!   another keeps what the person decided about itself;
//! - one folder is never two entries.
//!
//! A project's id is random, given by the caller, and says nothing about the folder. A project
//! that leaves the list takes its id with it: its folder, opened again, enters under a new one.
//!
//! **Limits of an identity.** It is the volume's serial number, the folder's index there and
//! its creation time, as the drive gives them.
//! - A copy of a whole disk repeats them, so a folder and its copy there are one project, trust
//!   included.
//! - Some file systems do not keep an index for one folder: FAT and exFAT make it from the
//!   folder's place, and that of ReFS is not promised to be unique. There a folder may come back
//!   as a new, restricted project, and a new folder may, rarely, have the identity of a deleted
//!   one, trust included.
//! - A folder whose chain cannot tell it from another is not listed ([`Unlisted::Bounds`]): on a
//!   volume without a serial number, or when it or a folder above it has no index, the drive
//!   above it aside. It opens and works as any other, and only its project is missing from the
//!   list.
//!
//! Paths are compared without regard to letter case. Where a folder tells letter cases apart,
//! opening its `Proj` can take the undecided `proj` out of the list: no decision is lost, only
//! the id.
//!
//! **What whoever uses the list has to add**, since this module cannot (the application's
//! `projects_fs` does the parts on a registration, on a copied drive and on a trust that ended,
//! for the folders that the person opens, and on an installation that is gone, as it reads the
//! list for the plugins):
//! - *to register a folder,* only the one that is open is registered: its path is inspected
//!   again, and nothing is when another folder has taken it meanwhile;
//! - *to give trust,* whoever asked the person keeps the [`Inspected`] that the question showed,
//!   inspects the path again when the person answers, and gives nothing when the two differ;
//!   [`Index::allow`] refuses one that is not the entry's: while the question waits the folder can
//!   move, and somebody else register it. It counts once the file has it;
//! - *before each decision on trust,* the file is read again, since another running copy of the
//!   application writes it too; when it cannot be read, nothing is trusted;
//! - *to start a program that needs trust,* which takes two moments, the check and the start:
//!   hold the folder open as itself (`geppio_platform::pin_folder`), check its chain while it is
//!   held, then start;
//! - *a copied drive:* each registration that gives [`Registration::previous`] while the entry is
//!   still trusted has the path it had looked at before the list is saved; the same identity
//!   still there is a copy, and the trust ends. It is given once: later the paths are equal, and
//!   nothing tells the copy any more. Until then nothing starts in a folder that is trusted at
//!   another path than its entry's: [`Project::trusted_at`] does not compare the paths;
//! - *where the file system does not keep its indexes unique,* which the host has to find out,
//!   trust lasts while the host holds that folder open, or the person is asked again: another
//!   drive put in during the run can have the same serial number and give a folder the same
//!   index and creation time;
//! - *a restriction* (a trust that ended or was taken back, a sharing that was taken back) that
//!   could not be saved outlives every new reading of the file, and the person is told. *Nobody
//!   does it for a sharing yet:* until then one that was taken back, and could not be saved, is
//!   there again at the next reading. With
//!   "Remember project" off it is still written to an entry that exists, though neither the path
//!   nor the moment is;
//! - *an installation the host does not have* is taken out at its uninstall and when the list is
//!   loaded ([`PluginInstallation`], [`Index::keep_installations`]): nothing is shared with it any
//!   more. *Once plugins create projects,* those that it created also count no more among the
//!   [`PLUGIN_PROJECTS`], and one that the person never opened and decided nothing about may
//!   leave;
//! - *a plugin* is not told whether a folder is listed ([`IndexError::Full`]).
//!
//! **Paths are personal data.** A path and a project's name stay in this list and in its file:
//! no error of this module holds a piece of either ([`IndexError`], [`Unlisted`]) and the
//! `Debug` form of its types leaves them out.
//!
//! Pure: the id and the moment are passed in, and the file is read and written by the caller.

pub mod codec;
mod decided;
mod folder;
mod installation;

use std::fmt;

use geppio_fs::name::units;

use crate::explorer::FileId;
use crate::stored::{FormatError, uuid_v4};

pub use decided::Undecided;
pub use folder::{CHAIN, Folder, Inspected, PATH_UNITS, Unlisted};
pub use installation::{CHOSEN, Chosen, PluginInstallation};

/// The most projects of the list.
pub const PROJECTS: usize = 256;
/// The most projects of the list that plugins may create, of all installations together: half of
/// it, so that the other half is always for the folders the person opens.
pub const PLUGIN_PROJECTS: usize = PROJECTS / 2;
/// The longest name of a project, in UTF-16 units: a folder's.
pub const NAME_UNITS: usize = geppio_fs::name::MAX_UNITS;
/// The latest moment recorded, in milliseconds since 1970-01-01 UTC: 2^53 - 1.
pub const LATEST_MS: u64 = (1 << 53) - 1;

/// A project's id: a random UUID (version 4, in lowercase), made by the caller when the project
/// enters the list and never changed.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProjectId(String);

impl ProjectId {
    /// The id `text` is, in its one spelling.
    pub fn parse(text: &str) -> Result<Self, Invalid> {
        if uuid_v4(text) {
            Ok(Self(text.to_owned()))
        } else {
            Err(Invalid::Id)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A name the person gave a project: 1 to [`NAME_UNITS`] units, without the characters U+0000 to
/// U+001F and U+007F. Every other is kept as written, those a folder's name cannot hold, the
/// controls from U+0080 to U+009F and the marks of a text's direction included: a view makes the
/// name safe to display ([`crate::workspace::display_safe`]).
#[derive(Clone, PartialEq, Eq)]
pub struct Name(String);

impl Name {
    /// The name `text` is, as written.
    pub fn new(text: &str) -> Result<Self, Invalid> {
        let control = |c: char| u32::from(c) < 0x20 || c == '\u{7f}';
        if (1..=NAME_UNITS).contains(&units(text)) && !text.contains(control) {
            Ok(Self(text.to_owned()))
        } else {
            Err(Invalid::Name)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Without the name.
impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Name").finish_non_exhaustive()
    }
}

/// Who created a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Creator {
    /// GeppIO Code: a folder the person opened there.
    GeppioCode,
    /// An installation of a plugin, which registered it through the host.
    Plugin(PluginInstallation),
}

/// Who may see a project besides the core, which sees every one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Visibility {
    /// Nobody else.
    Core,
    /// The plugin installation that created it. Only of a project a plugin created.
    Creator,
    /// Every plugin.
    All,
    /// These installations and no other: the creator sees the project only when it is one of
    /// them.
    Chosen(Chosen),
}

/// Whether the person trusts a project's folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    Restricted,
    Trusted,
}

/// A project of the list.
#[derive(Clone, PartialEq, Eq)]
pub struct Project {
    id: ProjectId,
    given_name: Option<Name>,
    folder: Folder,
    creator: Creator,
    visibility: Visibility,
    trust: Trust,
    created_ms: u64,
    opened_ms: Option<u64>,
}

/// What seeing the folder of a listed project again did to its entry.
struct Seen {
    /// Whether the entry is no longer what it was.
    changed: bool,
    /// The folder the entry had, when its path is another now.
    previous: Option<Folder>,
    trust_ended: bool,
}

impl Project {
    /// The project of a folder that enters the list: restricted, called by its folder's name,
    /// seen by the core alone or, when a plugin created it, by that installation too.
    fn new(id: ProjectId, folder: Folder, creator: Creator, now_ms: u64) -> Self {
        let (visibility, opened_ms) = match &creator {
            Creator::GeppioCode => (Visibility::Core, Some(now_ms)),
            Creator::Plugin(_) => (Visibility::Creator, None),
        };
        Self {
            id,
            given_name: None,
            folder,
            creator,
            visibility,
            trust: Trust::Restricted,
            created_ms: now_ms,
            opened_ms,
        }
    }

    pub fn id(&self) -> &ProjectId {
        &self.id
    }

    /// The name the person gave it, or its folder's until they do, as written: a view makes it
    /// safe to display ([`crate::workspace::display_safe`]).
    pub fn name(&self) -> &str {
        match &self.given_name {
            Some(name) => name.as_str(),
            None => self.folder.name(),
        }
    }

    /// The folder as it was last seen.
    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    pub fn creator(&self) -> &Creator {
        &self.creator
    }

    pub fn visibility(&self) -> &Visibility {
        &self.visibility
    }

    /// Whether the person trusts `now`: the project is recorded as trusted, and `now` is its
    /// folder inside the same folders, each compared by its identity, whatever their names. A
    /// folder that was moved is not trusted, before it is registered again as after.
    pub fn trusted_at(&self, now: &Inspected) -> bool {
        self.trust == Trust::Trusted && self.folder.chain() == now.folder().chain()
    }

    /// The trust the list records, to show it and for nothing else: it never decides, since the
    /// folder may be another one by now ([`Self::trusted_at`]).
    pub fn recorded_trust(&self) -> Trust {
        self.trust
    }

    /// When it entered the list, in milliseconds since 1970-01-01 UTC.
    pub fn created_ms(&self) -> u64 {
        self.created_ms
    }

    /// When the person last opened its folder, in milliseconds since 1970-01-01 UTC; `None`
    /// while they never did, as for a project a plugin created.
    pub fn opened_ms(&self) -> Option<u64> {
        self.opened_ms
    }

    /// The plugin installations the entry names: its creator and those it is shared with.
    pub fn installations(&self) -> impl Iterator<Item = &PluginInstallation> {
        let creator = match &self.creator {
            Creator::GeppioCode => None,
            Creator::Plugin(plugin) => Some(plugin),
        };
        let chosen = match &self.visibility {
            Visibility::Chosen(chosen) => chosen.installations(),
            _ => &[],
        };
        creator.into_iter().chain(chosen)
    }

    /// Whether the person decided nothing about a folder they opened in GeppIO Code.
    fn undecided(&self) -> bool {
        self.creator == Creator::GeppioCode
            && self.visibility == Visibility::Core
            && self.trust == Trust::Restricted
            && self.given_name.is_none()
    }

    /// Whether the entry may leave the list for another folder: nothing decided by the person is
    /// lost with it, and no window has the project `open`.
    fn may_leave(&self, open: &[ProjectId]) -> bool {
        self.undecided() && !open.contains(&self.id)
    }

    /// Records the folder as it is seen now, the same one by its identity, and the moment the
    /// person opens it, when they do. A folder inside other folders is no longer trusted, and a
    /// moment before the last opening changes nothing.
    fn seen_at(&mut self, folder: Folder, opened_ms: Option<u64>) -> Seen {
        let moved = !self.folder.same_path(&folder);
        let inside_others = self.folder.above() != folder.above();
        let trust_ended = self.trust == Trust::Trusted && inside_others;
        if trust_ended {
            self.trust = Trust::Restricted;
        }
        let opened = opened_ms > self.opened_ms;
        if opened {
            self.opened_ms = opened_ms;
        }
        let changed = opened || self.folder != folder;
        let before = std::mem::replace(&mut self.folder, folder);
        Seen {
            changed,
            previous: moved.then_some(before),
            trust_ended,
        }
    }
}

/// Without the name and the folder (see the module documentation).
impl fmt::Debug for Project {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Project")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Every project GeppIO knows, in the order they were added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    projects: Vec<Project>,
}

/// What [`Index::register`] did. It is the host's: a plugin that names a folder of the list
/// learns nothing from it, not even that the folder is there.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "it says what has to be saved, and whether the person has to be asked again"]
pub struct Registration {
    /// The folder's project.
    pub id: ProjectId,
    /// Whether it entered the list now.
    pub added: bool,
    /// Whether the list is no longer what it was, and so has to be written. An opening by the
    /// person always is a change, unless the clock did not advance.
    pub changed: bool,
    /// The folder as the list had it, when it is a folder of the list found at another path (a
    /// path in another letter case is the same): it was moved, it or a folder above it was
    /// renamed, its drive has another letter, or its drive was copied. The entry no longer has
    /// it, and only a look at the path it had tells a copy (see the module documentation).
    pub previous: Option<Folder>,
    /// Whether the person trusted it and does no longer: it is inside other folders.
    pub trust_ended: bool,
    /// The projects that left the list.
    pub dropped: Vec<ProjectId>,
}

impl Index {
    /// The projects, in the order they were added.
    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    /// The project with this id.
    pub fn get(&self, id: &ProjectId) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == *id)
    }

    /// The project of the folder with this identity.
    pub fn find(&self, identity: FileId) -> Option<&Project> {
        self.position(identity).map(|at| &self.projects[at])
    }

    fn position(&self, identity: FileId) -> Option<usize> {
        self.projects
            .iter()
            .position(|project| project.folder.identity() == identity)
    }

    /// Registers `folder`: `by` is [`Creator::GeppioCode`] when the person opens it, and the
    /// installation when a plugin asks for it. `open` has the projects a window has open, and
    /// `id` is the new project's, should the folder become one.
    ///
    /// A folder of the list keeps its project, its id, its creator and when it entered, whoever
    /// registers it now. Its path and its chain are brought up to date, and its trust ends when
    /// it is inside other folders than before. Any other folder is added as `by`'s: restricted,
    /// called by its folder's name, and seen by the core alone or, for a plugin's, by that
    /// installation too. The last opening moves forward when the person opens the folder.
    ///
    /// **What leaves.** Only a folder the person opened, decided nothing about and does not have
    /// open now, and only when the person opens another one:
    /// - at its path, since another folder is there now;
    /// - or, with [`PROJECTS`] listed, to give its place: the one opened longest ago.
    ///
    /// Everything else stays: what the person trusts, shared or named, and what a plugin
    /// created. A plugin's registration takes nothing out, and plugins create at most
    /// [`PLUGIN_PROJECTS`]. Without a place the folder is not listed ([`IndexError::Full`]).
    ///
    /// For a folder that would enter, an `id` of the list, or an installation id that the list has
    /// with another plugin, is refused ([`Invalid::DuplicateId`],
    /// [`Invalid::DuplicateInstallation`]). A folder of the list uses neither, so neither is
    /// looked at. A refusal changes nothing.
    pub fn register(
        &mut self,
        folder: Inspected,
        by: Creator,
        open: &[ProjectId],
        id: ProjectId,
        now_ms: u64,
    ) -> Result<Registration, IndexError> {
        let folder = folder.into_folder();
        let now_ms = now_ms.min(LATEST_MS);
        let person = by == Creator::GeppioCode;
        if let Some(at) = self.position(folder.identity()) {
            let project = &mut self.projects[at];
            let id = project.id.clone();
            let seen = project.seen_at(folder.clone(), person.then_some(now_ms));
            let mut dropped = Vec::new();
            if person {
                self.drop_replaced(&folder, open, &mut dropped);
            }
            return Ok(Registration {
                id,
                added: false,
                changed: seen.changed || !dropped.is_empty(),
                previous: seen.previous,
                trust_ended: seen.trust_ended,
                dropped,
            });
        }
        if self.projects.iter().any(|project| project.id == id) {
            return Err(IndexError::Invalid(Invalid::DuplicateId));
        }
        let mut dropped = Vec::new();
        match &by {
            Creator::Plugin(plugin) => self.admit(plugin)?,
            Creator::GeppioCode => {
                self.drop_replaced(&folder, open, &mut dropped);
                if self.projects.len() >= PROJECTS {
                    let at = self.first_to_leave(open).ok_or(IndexError::Full)?;
                    dropped.push(self.projects.remove(at).id);
                }
            }
        }
        self.projects
            .push(Project::new(id.clone(), folder, by, now_ms));
        Ok(Registration {
            id,
            added: true,
            changed: true,
            previous: None,
            trust_ended: false,
            dropped,
        })
    }

    /// Ends the trust of the project `id`, if the list has it, and changes nothing else of it.
    pub fn restrict(&mut self, id: &ProjectId) {
        if let Some(project) = self.projects.iter_mut().find(|project| project.id == *id) {
            project.trust = Trust::Restricted;
        }
    }

    /// Whether `plugin` may create one more project, without anything leaving for it.
    fn admit(&self, plugin: &PluginInstallation) -> Result<(), IndexError> {
        let mut named = self.projects.iter().flat_map(Project::installations);
        if named.any(|known| known.clashes(plugin)) {
            return Err(IndexError::Invalid(Invalid::DuplicateInstallation));
        }
        let by_plugins = |project: &&Project| project.creator != Creator::GeppioCode;
        let created = self.projects.iter().filter(by_plugins).count();
        if created >= PLUGIN_PROJECTS || self.projects.len() >= PROJECTS {
            return Err(IndexError::Full);
        }
        Ok(())
    }

    /// The entry that gives its place in a full list: of those that may leave, the one opened
    /// longest ago, and the first of them in the list when two were opened at one moment.
    fn first_to_leave(&self, open: &[ProjectId]) -> Option<usize> {
        let leaving = self.projects.iter().enumerate();
        leaving
            .filter(|(_, project)| project.may_leave(open))
            .min_by_key(|(_, project)| project.opened_ms)
            .map(|(at, _)| at)
    }

    /// Drops the entries of other folders at the path of `folder`, which is there now, of those
    /// that may leave. Paths compare without regard to case ([`Folder::same_path`]).
    fn drop_replaced(&mut self, folder: &Folder, open: &[ProjectId], dropped: &mut Vec<ProjectId>) {
        self.projects.retain(|project| {
            let replaced = project.may_leave(open)
                && project.folder.identity() != folder.identity()
                && project.folder.same_path(folder);
            if replaced {
                dropped.push(project.id.clone());
            }
            !replaced
        });
    }
}

/// Why the list was not read, or a folder not listed. It never holds a piece of the file, which
/// could be a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexError {
    /// Not a file of this format. The description of a malformed one is left out.
    Format(FormatError),
    /// A file or a value that breaks a rule of the list.
    Invalid(Invalid),
    /// The list has no place for the folder. For one the person opens: [`PROJECTS`] are listed,
    /// and each was created by a plugin, has a decision of the person or is open now. For a
    /// plugin's: [`PROJECTS`] are listed, or [`PLUGIN_PROJECTS`] that plugins created.
    ///
    /// A folder that is listed is never refused so, and this would tell a plugin that its folder
    /// is not: the host answers the plugin as it answers a question the person cancelled.
    Full,
}

/// The rule of the list a file or a value breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Invalid {
    /// More than [`PROJECTS`] projects.
    TooMany,
    /// An id that is not a UUID of version 4 in lowercase.
    Id,
    /// Two projects with one id, or an id that is already a project's.
    DuplicateId,
    /// A name that is empty, longer than [`NAME_UNITS`] or holds a control character.
    Name,
    /// Not exactly one folder.
    Folders,
    /// A path that is not a normalized drive path of at most [`PATH_UNITS`], or with a name the
    /// Explorer does not show.
    Path,
    /// A chain that is not one identity for each folder of the path, at most [`CHAIN`], or that
    /// may not tell one folder from another (see the module documentation).
    Chain,
    /// Two projects with one folder.
    DuplicateFolder,
    /// A plugin installation out of its form.
    Installation,
    /// One installation id with two plugins.
    DuplicateInstallation,
    /// Seen by its creator alone, when no plugin created it.
    Visibility,
    /// Shared with no installation, with more than [`CHOSEN`] or with one twice.
    Chosen,
    /// Entered the list after [`LATEST_MS`].
    Created,
    /// Last opened after [`LATEST_MS`].
    Opened,
}

#[cfg(test)]
mod tests;
