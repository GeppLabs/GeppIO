//! Pieces the Windows modules share.

/// This thread's last system error code (`GetLastError`), read through the standard library.
/// Call it right after the failed call, before anything else can change it.
pub(crate) fn last_error() -> u32 {
    std::io::Error::last_os_error()
        .raw_os_error()
        .map_or(0, |code| code as u32)
}

const ERROR_INVALID_FUNCTION: u32 = 1;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_LEVEL: u32 = 124;

/// Whether the system's error `code` for a question about an open folder says that the folder's
/// file system does not know the question.
pub(crate) fn not_known(code: u32) -> bool {
    matches!(
        code,
        ERROR_INVALID_FUNCTION
            | ERROR_NOT_SUPPORTED
            | ERROR_INVALID_PARAMETER
            | ERROR_INVALID_LEVEL
    )
}
