//! The capability vocabulary: the capabilities this build implements, each with the minor that
//! introduced it, the names reserved for later minors, and the never-list. The vocabulary is
//! closed: a name outside it is refused, never mapped to a near one, and the interface shows
//! the host's text for a capability, never the name a manifest wrote.

use serde::{Serialize, Serializer};

use crate::id::is_capability_name;
use crate::messages;
use crate::scope::ScopeKind;

/// How a capability is granted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tier {
    /// 0: granted to every plugin, never declared.
    Builtin,
    /// 1: shown once when the person enables the plugin.
    Standard,
    /// 2: asked for, with a scope the person chooses.
    Sensitive,
    /// 3: grantable only while advanced mode is on for that plugin, one by one.
    Advanced,
}

impl Tier {
    /// The tier's number, 0 to 3.
    pub fn number(self) -> u8 {
        match self {
            Tier::Builtin => 0,
            Tier::Standard => 1,
            Tier::Sensitive => 2,
            Tier::Advanced => 3,
        }
    }
}

/// A capability this build implements. Not `#[non_exhaustive]`: every place that decides on
/// a capability handles each one, so a new one does not compile until they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// `storage`: its own key/value data within its quota.
    Storage,
    /// `log`: lines in its own log.
    Log,
    /// `timer`: named timers, at least 1 s apart.
    Timer,
    /// `background.persistent`: staying alive while idle.
    BackgroundPersistent,
    /// `budget.memory`: a larger memory cap.
    BudgetMemory,
    /// `budget.time`: a longer computation per turn.
    BudgetTime,
    /// `ui.surface`: its own content in the widgets and panels it adds. Built in, so it says
    /// nothing about a grant: each surface also needs the capability of its kind
    /// ([`crate::contribute`]).
    Surface,
    /// `ui.widget`: widgets in the catalog.
    Widget,
    /// `ui.panel`: its own panels.
    Panel,
    /// `status.item`: an item in the status bar.
    StatusItem,
    /// `projects.read`: the names of the projects the person shares with it, and whether they
    /// trust each. Never where one is, and nothing of a project that is not shared.
    ProjectsRead,
    /// `programs.run`: starting the programs its scope names, each one allowed by itself, in a
    /// project the person trusts. Only for a plugin of GeppIO's own table
    /// ([`Capability::pinned_only`]).
    ProgramsRun,
}

impl Capability {
    /// Every capability, in the order of the vocabulary's table.
    pub const ALL: &[Capability] = &[
        Capability::Storage,
        Capability::Log,
        Capability::Timer,
        Capability::BackgroundPersistent,
        Capability::BudgetMemory,
        Capability::BudgetTime,
        Capability::Surface,
        Capability::Widget,
        Capability::Panel,
        Capability::StatusItem,
        Capability::ProjectsRead,
        Capability::ProgramsRun,
    ];

    /// Its name in a manifest.
    pub fn name(self) -> &'static str {
        match self {
            Capability::Storage => "storage",
            Capability::Log => "log",
            Capability::Timer => "timer",
            Capability::BackgroundPersistent => "background.persistent",
            Capability::BudgetMemory => "budget.memory",
            Capability::BudgetTime => "budget.time",
            Capability::Surface => "ui.surface",
            Capability::Widget => "ui.widget",
            Capability::Panel => "ui.panel",
            Capability::StatusItem => "status.item",
            Capability::ProjectsRead => "projects.read",
            Capability::ProgramsRun => "programs.run",
        }
    }

    /// How it is granted.
    pub fn tier(self) -> Tier {
        match self {
            Capability::Storage | Capability::Log | Capability::Timer | Capability::Surface => {
                Tier::Builtin
            }
            Capability::Widget
            | Capability::Panel
            | Capability::StatusItem
            | Capability::ProjectsRead => Tier::Standard,
            Capability::BackgroundPersistent
            | Capability::BudgetMemory
            | Capability::BudgetTime
            | Capability::ProgramsRun => Tier::Advanced,
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        match self {
            Capability::Storage
            | Capability::Log
            | Capability::Timer
            | Capability::BackgroundPersistent
            | Capability::BudgetMemory
            | Capability::BudgetTime => 0,
            Capability::Surface
            | Capability::Widget
            | Capability::Panel
            | Capability::StatusItem
            | Capability::ProjectsRead
            | Capability::ProgramsRun => 1,
        }
    }

    /// Whether its name was reserved before the minor that introduced it. A manifest of an
    /// earlier minor that declares it is then refused as reserved, as a host of that minor
    /// refuses it: such a name gets one answer from every host.
    pub fn once_reserved(self) -> bool {
        match self {
            Capability::Surface
            | Capability::Widget
            | Capability::Panel
            | Capability::StatusItem => true,
            Capability::Storage
            | Capability::Log
            | Capability::Timer
            | Capability::BackgroundPersistent
            | Capability::BudgetMemory
            | Capability::BudgetTime
            | Capability::ProjectsRead
            | Capability::ProgramsRun => false,
        }
    }

    /// Whether every plugin holds it without declaring it (tier 0).
    pub fn implicit(self) -> bool {
        self.tier() == Tier::Builtin
    }

    /// Whether only a plugin of GeppIO's own table ([`Pinned`](crate::Pinned)) may declare it.
    /// The manifest of any other one that does is refused as `Reserved`, whatever its level.
    pub fn pinned_only(self) -> bool {
        self == Capability::ProgramsRun
    }

    /// Whether the person allows what its scope names one by one, each with its own question. No
    /// grant is for the whole of it.
    pub fn one_by_one(self) -> bool {
        self.scope_kind() == ScopeKind::Programs
    }

    /// The grammar of its scope.
    pub fn scope_kind(self) -> ScopeKind {
        match self {
            Capability::ProgramsRun => ScopeKind::Programs,
            Capability::BudgetMemory => ScopeKind::Memory,
            Capability::BudgetTime => ScopeKind::Time,
            Capability::Storage
            | Capability::Log
            | Capability::Timer
            | Capability::BackgroundPersistent
            | Capability::Surface
            | Capability::Widget
            | Capability::Panel
            | Capability::StatusItem
            | Capability::ProjectsRead => ScopeKind::None,
        }
    }

    /// The id of its display name in the interface's catalogs.
    pub fn display_message(self) -> &'static str {
        match self {
            Capability::Storage => messages::STORAGE,
            Capability::Log => messages::LOG,
            Capability::Timer => messages::TIMER,
            Capability::BackgroundPersistent => messages::BACKGROUND,
            Capability::BudgetMemory => messages::MEMORY,
            Capability::BudgetTime => messages::TIME,
            Capability::Surface => messages::SURFACE,
            Capability::Widget => messages::WIDGET,
            Capability::Panel => messages::PANEL,
            Capability::StatusItem => messages::STATUS_ITEM,
            Capability::ProjectsRead => messages::PROJECTS,
            Capability::ProgramsRun => messages::PROGRAMS,
        }
    }

    /// The id of the sentence that tells the person what a grant allows.
    pub fn grant_message(self) -> &'static str {
        match self {
            Capability::Storage => messages::STORAGE_GRANT,
            Capability::Log => messages::LOG_GRANT,
            Capability::Timer => messages::TIMER_GRANT,
            Capability::BackgroundPersistent => messages::BACKGROUND_GRANT,
            Capability::BudgetMemory => messages::MEMORY_GRANT,
            Capability::BudgetTime => messages::TIME_GRANT,
            Capability::Surface => messages::SURFACE_GRANT,
            Capability::Widget => messages::WIDGET_GRANT,
            Capability::Panel => messages::PANEL_GRANT,
            Capability::StatusItem => messages::STATUS_ITEM_GRANT,
            Capability::ProjectsRead => messages::PROJECTS_GRANT,
            Capability::ProgramsRun => messages::PROGRAMS_GRANT,
        }
    }
}

impl Serialize for Capability {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// What a capability name is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// A capability this build implements.
    Known(Capability),
    /// A name a later minor will define; refused until then.
    Reserved,
    /// A name on the never-list: refused at every level, in every mode.
    Never,
    /// Anything else, a name outside the grammar included.
    Unknown,
}

/// Names reserved for later minors, refused as reserved until one implements them. Each row's
/// intent is fixed by the design: the tier a plugin will meet, in parentheses.
pub const RESERVED: &[&str] = &[
    // Raised budgets and interface contributions.
    "budget.storage",  // (3) more own data, `{"storageMiB": 2..=64}`
    "notifications",   // (1) attributed, one-way notifications
    "clipboard.write", // (1) write text to the clipboard
    "theme.read",      // (1) read light or dark
    "ui.command",      // (1) contribute a command, menus and key bindings
    "ui.template",     // (1) contribute a template
    "ui.app",          // an App of its own
    // Files, project, network, secrets.
    "files.pick",         // (2) a file or folder the person picks, `{"access": ...}`
    "project.files.read", // (2) read project files below prefixes, `{"paths": [...]}`
    "project.write",      // (2) change them; never `.git`, never a link
    "project.open",       // (2) the host's folder picker: the pick is the grant
    "project.files.list", // (2) the Explorer tree: expand, refresh, reveal
    "net.fetch",          // (2) HTTPS to listed origins, `{"origins": [...]}`
    "net.fetch.unlisted", // (3) HTTPS to origins the person adds
    "secrets.own",        // (2) its own secrets, used without being revealed
    "folders.read",       // (3) a folder outside the project the person picks, kept
    "folders.write",      // (3) the same, to change it
    // The engines offered to plugins: documents and the editor surface, Git, the terminal,
    // search, project reports, viewers.
    "documents.view",   // (2) open, close, activate and reveal documents
    "documents.read",   // (2) read their text, selections and version
    "documents.write",  // (3) edit and save through the save rules
    "git.read",         // (3) status, comparisons and history as fixed operations
    "git.write",        // (3) stage and unstage
    "terminal.session", // (3) open a session on a gesture; never its input or output
    "search.project",   // (2) a project search
    "search.replace",   // (3) a replacement through the engine's rules
    "reports.read",     // the project's reports (shipped plugins only)
    "viewer.open",      // (2) a file the person opened with that viewer
];

/// Names refused in every manifest, at every level and in every mode. No method exists for
/// them and the stability policy forbids adding one.
pub const NEVER: &[&str] = &[
    "clipboard.read",
    "process.run",
    "shell.run",
    "files.raw",
    "net.socket",
    "native.load",
    "input.synthesize",
    "ui.overlay",
    "plugins.list",
    "plugins.data",
    "grants.change",
    "mode.change",
    "profile.read",
    "self.update",
];

/// What `name` is in the vocabulary, compared byte for byte. The never-list is consulted
/// first, so a name on it is never anything else.
pub fn lookup(name: &str) -> Lookup {
    if NEVER.contains(&name) {
        return Lookup::Never;
    }
    if !is_capability_name(name) {
        return Lookup::Unknown;
    }
    if let Some(capability) = Capability::ALL.iter().copied().find(|c| c.name() == name) {
        return Lookup::Known(capability);
    }
    if RESERVED.contains(&name) {
        return Lookup::Reserved;
    }
    Lookup::Unknown
}

#[cfg(test)]
mod tests;
