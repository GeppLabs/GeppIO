//! The clocks the plugin host schedules and measures by:
//! - [`MonotonicClock`]: time since an origin, never going back and unmoved by changes to the
//!   time of day (the system's performance counter, through the standard library's `Instant`);
//! - [`thread_processor_us`]: the processor time the current thread has used, user and kernel,
//!   so the host can tell a turn that computed from one that waited for the processor.
use std::time::Instant;

#[cfg(windows)]
mod windows;

/// The monotonic clock, from the moment it was made.
#[derive(Clone, Copy, Debug)]
pub struct MonotonicClock {
    origin: Instant,
}

impl MonotonicClock {
    /// A clock whose origin is now.
    pub fn new() -> MonotonicClock {
        MonotonicClock {
            origin: Instant::now(),
        }
    }

    /// Microseconds since the origin; never less than an earlier reading.
    pub fn elapsed_us(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_micros()).unwrap_or(u64::MAX)
    }
}

impl Default for MonotonicClock {
    fn default() -> MonotonicClock {
        MonotonicClock::new()
    }
}

/// The processor time the current thread has used so far, user and kernel, in microseconds;
/// `None` off Windows or when the system refuses. The system counts it in steps of its clock
/// interrupt (about 15.6 ms by default).
pub fn thread_processor_us() -> Option<u64> {
    #[cfg(windows)]
    {
        windows::thread_processor_us()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests;
