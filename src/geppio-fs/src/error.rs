//! The crate's error: why a file operation was refused or failed. A refusal happens before any
//! effect; only [`FsError::Unconfirmed`] leaves the outcome open. The application turns these
//! into its own messages; no variant carries a path or file content.
use crate::name::NameError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FsError {
    /// A file name the rules refuse ([`crate::name`]).
    Name(NameError),
    /// A path in a form this crate does not accept ([`crate::path`]).
    Path,
    /// Nothing exists where something must.
    Missing,
    /// A link, junction, mount point or other reparse point (such as a cloud placeholder)
    /// where authority is checked.
    Link,
    /// Another kind of object than the operation needs: a folder for a file, a file for a
    /// folder, or anything else.
    Kind,
    /// A file with more than one hard link: another name could reach it from elsewhere.
    HardLinked,
    /// Larger than the limit of its kind ([`crate::limits`]).
    TooLarge,
    /// The object is no longer the one observed: its witness changed, or the name now leads
    /// to another object.
    Changed,
    /// The name is taken.
    Exists,
    /// The system refused before anything changed: access denied, a read-only file, a file
    /// in use.
    Refused,
    /// The outcome cannot be confirmed: the change may have happened.
    Unconfirmed,
    /// Not an accepted data folder ([`crate::profile`]).
    Profile,
    /// Any other failure of the system.
    Io,
}

impl From<NameError> for FsError {
    fn from(error: NameError) -> Self {
        FsError::Name(error)
    }
}

impl std::fmt::Display for FsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            FsError::Name(_) => "a file name the rules refuse",
            FsError::Path => "a path form that is not accepted",
            FsError::Missing => "missing",
            FsError::Link => "a link, junction or reparse point",
            FsError::Kind => "another kind of object",
            FsError::HardLinked => "a hard-linked file",
            FsError::TooLarge => "larger than its limit",
            FsError::Changed => "changed since it was observed",
            FsError::Exists => "the name is taken",
            FsError::Refused => "refused by the system",
            FsError::Unconfirmed => "the outcome cannot be confirmed",
            FsError::Profile => "not an accepted data folder",
            FsError::Io => "a system failure",
        };
        f.write_str(text)
    }
}

impl std::error::Error for FsError {}
