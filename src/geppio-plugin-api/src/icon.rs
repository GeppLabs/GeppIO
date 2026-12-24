//! The icons a plugin may name: a closed set, each named by its meaning and never by a glyph,
//! so the interface's icon font can change without a plugin noticing. Which glyph each one gets
//! is the host's to decide; a name outside the set is refused, never replaced by a near one.

use serde::{Serialize, Serializer};

/// An icon, by its meaning. Not `#[non_exhaustive]`, so a host that matches every one does not
/// compile with a new one until it has a glyph for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Icon {
    /// `add`: something new.
    Add,
    /// `archive`: something put away.
    Archive,
    /// `bell`: something to notice.
    Bell,
    /// `chart`: figures.
    Chart,
    /// `check`: done, or chosen.
    Check,
    /// `chevron-down`: open, or opens below.
    ChevronDown,
    /// `chevron-right`: closed, or leads on.
    ChevronRight,
    /// `clipboard`: the clipboard, notes.
    Clipboard,
    /// `close`: closes or removes from view.
    Close,
    /// `code`: source code.
    Code,
    /// `copy`: copies.
    Copy,
    /// `download`: brings something in, or saves it out.
    Download,
    /// `edit`: changes something.
    Edit,
    /// `file`: a file.
    File,
    /// `folder`: a folder.
    Folder,
    /// `folder-open`: an open folder.
    FolderOpen,
    /// `git`: a repository.
    Git,
    /// `grid`: items side by side.
    Grid,
    /// `info`: information.
    Info,
    /// `list`: items in rows.
    List,
    /// `more`: more actions.
    More,
    /// `move`: moves.
    Move,
    /// `pin`: kept in place.
    Pin,
    /// `refresh`: again.
    Refresh,
    /// `search`: search.
    Search,
    /// `settings`: settings.
    Settings,
    /// `terminal`: a terminal.
    Terminal,
}

/// Names a later minor will define, refused as reserved until then. One that is defined stays
/// here: a manifest of an earlier minor that uses it is still refused as reserved.
pub const RESERVED_ICONS: &[&str] = &["attach", "chat", "error", "play", "send", "stop", "warning"];

impl Icon {
    /// Every icon, in the bytes' order of the names.
    pub const ALL: &[Icon] = &[
        Icon::Add,
        Icon::Archive,
        Icon::Bell,
        Icon::Chart,
        Icon::Check,
        Icon::ChevronDown,
        Icon::ChevronRight,
        Icon::Clipboard,
        Icon::Close,
        Icon::Code,
        Icon::Copy,
        Icon::Download,
        Icon::Edit,
        Icon::File,
        Icon::Folder,
        Icon::FolderOpen,
        Icon::Git,
        Icon::Grid,
        Icon::Info,
        Icon::List,
        Icon::More,
        Icon::Move,
        Icon::Pin,
        Icon::Refresh,
        Icon::Search,
        Icon::Settings,
        Icon::Terminal,
    ];

    /// Its name in a manifest.
    pub fn name(self) -> &'static str {
        match self {
            Icon::Add => "add",
            Icon::Archive => "archive",
            Icon::Bell => "bell",
            Icon::Chart => "chart",
            Icon::Check => "check",
            Icon::ChevronDown => "chevron-down",
            Icon::ChevronRight => "chevron-right",
            Icon::Clipboard => "clipboard",
            Icon::Close => "close",
            Icon::Code => "code",
            Icon::Copy => "copy",
            Icon::Download => "download",
            Icon::Edit => "edit",
            Icon::File => "file",
            Icon::Folder => "folder",
            Icon::FolderOpen => "folder-open",
            Icon::Git => "git",
            Icon::Grid => "grid",
            Icon::Info => "info",
            Icon::List => "list",
            Icon::More => "more",
            Icon::Move => "move",
            Icon::Pin => "pin",
            Icon::Refresh => "refresh",
            Icon::Search => "search",
            Icon::Settings => "settings",
            Icon::Terminal => "terminal",
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        match self {
            Icon::Add
            | Icon::Archive
            | Icon::Bell
            | Icon::Chart
            | Icon::Check
            | Icon::ChevronDown
            | Icon::ChevronRight
            | Icon::Clipboard
            | Icon::Close
            | Icon::Code
            | Icon::Copy
            | Icon::Download
            | Icon::Edit
            | Icon::File
            | Icon::Folder
            | Icon::FolderOpen
            | Icon::Git
            | Icon::Grid
            | Icon::Info
            | Icon::List
            | Icon::More
            | Icon::Move
            | Icon::Pin
            | Icon::Refresh
            | Icon::Search
            | Icon::Settings
            | Icon::Terminal => 1,
        }
    }

    /// The icon named `name`.
    pub fn parse(name: &str) -> Option<Icon> {
        Icon::ALL.iter().copied().find(|icon| icon.name() == name)
    }
}

impl Serialize for Icon {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

#[cfg(test)]
mod tests;
