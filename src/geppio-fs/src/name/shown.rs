//! The rules for names the application does not create itself (see the module documentation
//! of [`super`]): [`shown`] and [`recorded`]; the rule for the names it does create
//! ([`created`]); and the version-control folder's name ([`is_git`]).
use super::{FileName, NameError, Reach, reaches, whole};

/// Whether `name`, which already exists in a folder the person opened, is listed and opened
/// as it is: a [`FileName`] whose device rule is the narrower listed one, so that a name the
/// system lets exist (`conin$`, `com0`, `con .txt`) stays shown.
pub fn shown(name: &str) -> Result<(), NameError> {
    whole(name, Reach::Listed)
}

/// Whether `name` is a name a stored format records (a draft's name, a report's id): a
/// [`shown`] name that is not `.git` and whose device rule also takes `CONIN$`, `CONOUT$` and
/// spaces before the dot or the end. The formats keep the rule they were published with.
pub fn recorded(name: &str) -> Result<(), NameError> {
    shown(name)?;
    if is_git(name) {
        return Err(NameError::VersionControl);
    }
    if reaches(name, Reach::Recorded) {
        return Err(NameError::Device);
    }
    Ok(())
}

/// `name` when a person may give it to a file or folder the application creates or renames:
/// a [`FileName`] that is neither `.git` ([`is_git`]) nor a look-alike whose uppercase
/// mapping is `.GIT` (a dotless `ı`, which a file system might fold to `I`; refusing it costs
/// nothing).
pub fn created(name: &str) -> Result<FileName, NameError> {
    let name = FileName::new(name)?;
    if is_git(name.as_str()) || name.as_str().to_uppercase() == ".GIT" {
        return Err(NameError::VersionControl);
    }
    Ok(name)
}

/// Whether `name`, which exists, is `.git` in any letter case (each character's lowercase
/// mapping): the version-control folder, never navigated or listed. A look-alike such as
/// `.gıt` is a different name on disk and stays shown.
pub fn is_git(name: &str) -> bool {
    name.to_lowercase() == ".git"
}
