//! Pieces the Windows modules share.

/// This thread's last system error code (`GetLastError`), read through the standard library.
/// Call it right after the failed call, before anything else can change it.
pub(crate) fn last_error() -> u32 {
    std::io::Error::last_os_error()
        .raw_os_error()
        .map_or(0, |code| code as u32)
}
