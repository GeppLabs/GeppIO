//! The memory of the own process ([`process_memory`]): its private bytes and its working set,
//! read from the system's counters for the calling process. Read-only: it takes no argument,
//! names no other process and changes nothing. The test-only automation channel reports it
//! (`stats`) and the Explorer's measurements, which are tests, read it; nothing else calls it.
#[cfg(windows)]
mod windows;

/// The memory the own process uses, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessMemory {
    /// Memory committed to the process alone (its commit charge), shared with no other.
    pub private_bytes: u64,
    /// The process's pages now in physical memory, shared ones included.
    pub working_set_bytes: u64,
}

/// Why the process's memory could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryError {
    /// This system has no such counters here (off Windows).
    Unsupported,
    /// The system refused the query, with its error code.
    Refused(u32),
}

/// The private bytes and the working set of the calling process, as the system counts them
/// now.
pub fn process_memory() -> Result<ProcessMemory, MemoryError> {
    #[cfg(windows)]
    {
        windows::process_memory()
    }
    #[cfg(not(windows))]
    {
        Err(MemoryError::Unsupported)
    }
}

#[cfg(test)]
mod tests;
