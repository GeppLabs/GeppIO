//! Reads that never follow what the caller did not ask for: a file opened with an
//! identification-only security quality of service (a server behind the path can never
//! impersonate the application), and a grant-bound read that refuses a name surrogate before
//! anything behind it is opened. The caller checks the handle's identity before it reads.
use std::fs::File;

/// How [`open_read_granted`] refused.
#[derive(Debug)]
pub enum GrantedOpen {
    /// The object at the path is a name surrogate (a symbolic link, a junction or another
    /// mount point): it is never followed.
    Surrogate,
    /// The system refused the open.
    Io,
}

/// `SECURITY_IDENTIFICATION` (the standard library adds `SECURITY_SQOS_PRESENT`).
#[cfg(windows)]
const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
/// `FILE_FLAG_OPEN_REPARSE_POINT`.
#[cfg(windows)]
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
/// `FILE_FLAG_BACKUP_SEMANTICS`.
#[cfg(windows)]
const BACKUP_SEMANTICS: u32 = 0x0200_0000;

/// Opens the file at `path` for reading for an explicit open of a listed file: the object at
/// the path is opened as itself first; a name surrogate (a symbolic link, a junction or
/// another mount point, which could lead to a network share or outside the grant) is refused
/// before anything behind it is opened; any other reparse point (cloud files, for example) is
/// opened again through its filter; a plain file keeps the handle opened as itself. The
/// caller checks the handle's identity before it reads.
pub fn open_read_granted(path: &str) -> Result<File, GrantedOpen> {
    // As itself, with backup semantics so that a directory reparse point (a junction swapped
    // in at the leaf) opens too and is classified rather than refused by the system.
    let itself = {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            options.security_qos_flags(SECURITY_IDENTIFICATION);
            options.custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS);
        }
        options.open(path).map_err(|_| GrantedOpen::Io)?
    };
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle as _;
        let Some((attributes, tag)) = crate::identity::windows::attribute_tag(itself.as_handle())
        else {
            return Err(GrantedOpen::Io);
        };
        if attributes & crate::identity::REPARSE_POINT == 0 {
            return Ok(itself);
        }
        if crate::identity::name_surrogate(tag) {
            return Err(GrantedOpen::Surrogate);
        }
        drop(itself);
        open_read(path, false).map_err(|_| GrantedOpen::Io)
    }
    #[cfg(not(windows))]
    {
        Ok(itself)
    }
}

/// Opens the file at `path` for reading with an identification-only security quality of
/// service. With `as_itself` a reparse point at the path is opened as itself, never followed
/// (`FILE_FLAG_OPEN_REPARSE_POINT`); the caller checks the handle's identity before it reads.
pub fn open_read(path: &str, as_itself: bool) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        options.security_qos_flags(SECURITY_IDENTIFICATION);
        if as_itself {
            options.custom_flags(OPEN_REPARSE_POINT);
        }
    }
    #[cfg(not(windows))]
    let _ = as_itself;
    options.open(path)
}
