//! The crate's error: why the host refused a change of grants or modes, or could not read or
//! write the grants file. A refusal happens before any effect. No variant carries text a
//! plugin wrote, a path or a piece of a file: the strict reader describes a file it could not
//! read by quoting it, and [`HostError::Format`] of a grants file comes without that description
//! (`FormatError::Malformed` is empty). The interface shows a fixed message of its own.

use core::fmt;

use geppio_format::FormatError;
use geppio_fs::FsError;

/// Why the host refused an operation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostError {
    /// Not 32 lowercase hexadecimal digits.
    InstallationId,
    /// The manifest given is not the installation's plugin's.
    OtherPlugin,
    /// The plugin's manifest does not declare it (for an edge: one of the two sides).
    NotDeclared,
    /// A built-in capability: every plugin holds it, nothing grants it.
    Implicit,
    /// A scope given to a capability that has none.
    ScopeNotAllowed,
    /// A scope that is not within the declared one.
    ScopeOutside,
    /// A capability whose scope the person allows one by one, asked for as a whole; or a program or
    /// a folder to confirm, which only a new question allows again.
    OneByOne,
    /// An advanced capability while the plugin's advanced mode is off.
    AdvancedOff,
    /// A plugin's edge to itself.
    SelfEdge,
    /// No such grant.
    NoGrant,
    /// The grant waits for a confirmation: it cannot be used.
    Waiting,
    /// The grant expired: it cannot be used.
    Expired,
    /// The grant does not wait for a confirmation.
    NotWaiting,
    /// More grants than the grants file holds.
    TooMany,
    /// The hosting app's policy forbids it.
    Policy,
    /// No such plugin installation, or no such instance.
    Unknown,
    /// A plugin with this publisher and id, or this installation id, is installed already,
    /// or the installation id was given to another plugin.
    Installed,
    /// Every id of a kind was given (instance ids are never given twice).
    Exhausted,
    /// A plugin's code larger than a bundle may be.
    TooLarge,
    /// An update between two installations.
    OtherInstallation,
    /// The plugin's text tables were not given yet: no surface of it opens before them.
    NoTexts,
    /// The host closed the surface, and the interface has not answered yet that it is closed, or has
    /// not been told that the plugin it had it from was uninstalled.
    Closing,
    /// It belongs to an earlier edition of the plugin, which was updated since.
    Outdated,
    /// The grants file holds something its version does not allow.
    Invalid(Invalid),
    /// The grants file could not be read as its format; a `Malformed` one without its
    /// description.
    Format(FormatError),
    /// The disk refused or failed.
    Disk(FsError),
    /// The grants file was not read, or could not be: it is never written over.
    NotLoaded,
}

/// What the grants file holds that its version does not allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Invalid {
    /// More items than a list holds.
    TooMany,
    /// A publisher outside the grammar, the official one of a plugin that is not in GeppIO's own
    /// table, or any other one of a program or a folder.
    Publisher,
    /// A plugin id outside the grammar.
    PluginId,
    /// An installation id outside the grammar.
    InstallationId,
    /// A capability name that no grant may hold: built in, reserved, on the never-list, unknown,
    /// or allowed one by one.
    Capability,
    /// A program as no manifest could ask for it.
    Program,
    /// The files found for a program, or an allowed folder, outside their form.
    Found,
    /// A scope missing, not allowed or outside its grammar.
    Scope,
    /// A purpose outside the display rules.
    Purpose,
    /// A source of grants this version does not produce (the assembly is reserved).
    Source,
    /// An endpoint kind, name or version outside the vocabulary.
    Endpoint,
    /// A time beyond 2^53 - 1 ms.
    Time,
    /// The same grant or mode twice.
    Duplicate,
    /// An edge from a plugin to itself.
    SelfEdge,
    /// An advanced grant of a plugin whose advanced mode is off.
    AdvancedOff,
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            HostError::InstallationId => "not an installation id",
            HostError::OtherPlugin => "the manifest of another plugin",
            HostError::NotDeclared => "not declared",
            HostError::Implicit => "a built-in capability",
            HostError::ScopeNotAllowed => "a scope for a capability without one",
            HostError::ScopeOutside => "a scope outside the declared one",
            HostError::OneByOne => "allowed one by one, each with its own question",
            HostError::AdvancedOff => "advanced mode is off",
            HostError::SelfEdge => "an edge to itself",
            HostError::NoGrant => "no such grant",
            HostError::Waiting => "the grant waits for a confirmation",
            HostError::Expired => "the grant expired",
            HostError::NotWaiting => "the grant waits for nothing",
            HostError::TooMany => "too many grants",
            HostError::Policy => "the hosting app's policy forbids it",
            HostError::Unknown => "no such installation or instance",
            HostError::Installed => "installed already",
            HostError::Exhausted => "every id was given",
            HostError::TooLarge => "the code is larger than a bundle may be",
            HostError::OtherInstallation => "another installation",
            HostError::NoTexts => "the plugin's text tables were not given",
            HostError::Closing => "the interface has not answered that the surface closed",
            HostError::Outdated => "of an earlier edition of the plugin",
            HostError::Invalid(_) => "the grants file is invalid",
            HostError::Format(error) => return write!(f, "the grants file: {}", error.message()),
            HostError::Disk(error) => return write!(f, "the grants file: {error}"),
            HostError::NotLoaded => "the grants file was not read",
        };
        f.write_str(text)
    }
}

impl std::error::Error for HostError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strict reader's description quotes the file; the error's text never shows it.
    #[test]
    fn the_text_never_shows_a_fragment_of_the_file() {
        let quoted = FormatError::Malformed("unknown field `notes`".to_owned());
        let error = HostError::Format(quoted);
        assert_eq!(error.to_string(), "the grants file: Malformed file");
        assert!(!error.to_string().contains("notes"));
    }
}
