//! The SHA-256 of a byte string, computed by the system's cryptography library ([`sha256`]):
//! the check that the plugin engine's precompiled module is the pinned one rests on it.
#[cfg(windows)]
mod windows;

/// The SHA-256 of `bytes`; `None` off Windows, for more than `u32::MAX` bytes, or when the
/// system fails to compute it.
pub fn sha256(bytes: &[u8]) -> Option<[u8; 32]> {
    #[cfg(windows)]
    {
        windows::sha256(bytes)
    }
    #[cfg(not(windows))]
    {
        let _ = bytes;
        None
    }
}

#[cfg(test)]
mod tests;
