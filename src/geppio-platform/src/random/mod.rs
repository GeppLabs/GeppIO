//! Random numbers from the system's cryptographic generator ([`random_u64`]): the plugin
//! engine seeds each instance's hash tables and `Math.random` with one, so no two instances
//! share their seeds and none can be predicted.
#[cfg(windows)]
mod windows;

/// 64 random bits from the system's generator; `None` off Windows or when the system fails.
pub fn random_u64() -> Option<u64> {
    #[cfg(windows)]
    {
        windows::random_u64()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests;
