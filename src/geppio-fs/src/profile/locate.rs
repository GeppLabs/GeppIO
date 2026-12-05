//! Where the data folder may be: the owner's `%APPDATA%\GeppLabs\GeppIO`, or a disposable
//! test folder `geppio-test-*` directly under the system temp folder.
use std::path::Path;

use crate::disk::Disk;
use crate::error::FsError;
use crate::name::FileName;
use crate::path::AbsPath;

/// The vendor folder under `%APPDATA%`.
pub const VENDOR: &str = "GeppLabs";
/// The application's folder inside the vendor folder.
pub const APPLICATION: &str = "GeppIO";
/// Folders of other programs under `%APPDATA%`. They are never opened, listed or queried:
/// the data folder is refused if its own folders are links or junctions, which is the only way
/// it could lead into one of them.
pub const FOREIGN: [&str; 2] = ["geppio", "geppio-native"];
/// The name every disposable test folder starts with.
pub const TEST_PREFIX: &str = "geppio-test-";
/// The most characters after [`TEST_PREFIX`].
const TEST_TAIL: usize = 64;

/// Which data folder a location is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProfileKind {
    /// The owner's data folder.
    Owner,
    /// A disposable test folder.
    Test,
}

/// A validated data folder location: a folder the system gives (`%APPDATA%`, the temp folder)
/// and the folders below it that belong to the application. Built only by [`owner`] and
/// [`test`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub(super) base: AbsPath,
    pub(super) parts: Vec<FileName>,
    pub(super) kind: ProfileKind,
}

impl Location {
    /// The data folder's path as written.
    pub fn path(&self) -> Result<AbsPath, FsError> {
        self.parts
            .iter()
            .try_fold(self.base.clone(), |path, part| path.join(part))
    }

    pub fn kind(&self) -> ProfileKind {
        self.kind
    }
}

fn names(parts: &[&str]) -> Result<Vec<FileName>, FsError> {
    parts
        .iter()
        .map(|part| FileName::new(part).map_err(FsError::from))
        .collect()
}

/// The owner's data folder under `app_data` (`%APPDATA%`, an absolute path). The vendor and
/// application folders, where they exist, must be plain folders: a link, junction or other
/// reparse point there is refused. Nothing else under `app_data` is reached. Missing folders
/// are created by the first write.
pub fn owner<D: Disk>(disk: &D, app_data: Option<&str>) -> Result<Location, FsError> {
    let base = AbsPath::parse(app_data.ok_or(FsError::Profile)?).map_err(|_| FsError::Profile)?;
    let parts = names(&[VENDOR, APPLICATION])?;
    let mut path = base.clone();
    for part in &parts {
        path = path.join(part)?;
        match disk.status(&path)? {
            None => break,
            Some(entry) => entry.plain_folder()?,
        }
    }
    Ok(Location {
        base,
        parts,
        kind: ProfileKind::Owner,
    })
}

/// Whether `value` is exactly `<temp>\geppio-test-<tail>`, comparing `temp`'s components
/// without regard to ASCII case, the tail 1 to 64 of `A-Z`, `a-z`, `0-9`, `-` and `_`.
fn disposable_name(value: &AbsPath, temp: &AbsPath) -> bool {
    let under_temp = value
        .parent()
        .is_some_and(|parent| parent.within(temp) && temp.within(&parent));
    let tail = value.name().and_then(|name| {
        name.get(..TEST_PREFIX.len())
            .filter(|prefix| prefix.eq_ignore_ascii_case(TEST_PREFIX))
            .and_then(|_| name.get(TEST_PREFIX.len()..))
    });
    under_temp
        && tail.is_some_and(|tail| {
            !tail.is_empty()
                && tail.len() <= TEST_TAIL
                && tail
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
}

/// A disposable folder: `requested` is `<temp>\geppio-test-<tail>` ([`disposable_name`]), an
/// existing plain folder (not a link), and its resolved spelling follows the same rule under
/// the resolved temp folder (a redirected temp folder or component makes them disagree); once
/// resolved it does not lie inside `app_data`, which must be given and resolve (without it
/// that cannot be checked, and the folder is refused). The requested path as given.
pub fn disposable<D: Disk>(
    disk: &D,
    requested: &str,
    temp: &Path,
    app_data: Option<&str>,
) -> Result<AbsPath, FsError> {
    let value = AbsPath::parse(requested).map_err(|_| FsError::Profile)?;
    let temp = AbsPath::from_path(temp).map_err(|_| FsError::Profile)?;
    if !disposable_name(&value, &temp) {
        return Err(FsError::Profile);
    }
    let entry = disk.status(&value)?.ok_or(FsError::Profile)?;
    entry.plain_folder().map_err(|_| FsError::Profile)?;
    let resolved = disk.canonical(&value)?;
    if !disposable_name(&resolved, &disk.canonical(&temp)?) {
        return Err(FsError::Profile);
    }
    // Fail closed: a roaming folder that is not given or does not resolve cannot be checked.
    let app_data = app_data
        .and_then(|text| AbsPath::parse(text).ok())
        .and_then(|path| disk.canonical(&path).ok())
        .ok_or(FsError::Profile)?;
    if resolved.within(&app_data) {
        return Err(FsError::Profile);
    }
    Ok(value)
}

/// A disposable test data folder ([`disposable`]). A test folder is never created: it must
/// exist.
pub fn test<D: Disk>(
    disk: &D,
    requested: &str,
    temp: &Path,
    app_data: Option<&str>,
) -> Result<Location, FsError> {
    let value = disposable(disk, requested, temp, app_data)?;
    let base = value.parent().ok_or(FsError::Profile)?;
    let part = FileName::new(value.name().ok_or(FsError::Profile)?)?;
    Ok(Location {
        base,
        parts: vec![part],
        kind: ProfileKind::Test,
    })
}
