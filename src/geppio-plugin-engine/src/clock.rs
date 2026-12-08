//! [`SystemClock`]: the clocks of the machine, as the plugin host takes them
//! (`geppio_plugin_host::Clock`): the platform's monotonic clock, the system's time of day and
//! the current thread's processor time. The application injects it into the host it runs on
//! the plugins' thread; the host itself reads no clock.

use std::time::{SystemTime, UNIX_EPOCH};

use geppio_platform::clock::{MonotonicClock, thread_processor_us};
use geppio_plugin_host::Clock;

/// The clocks of the machine (see the module documentation).
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock {
    monotonic: MonotonicClock,
}

impl SystemClock {
    /// The clocks, the monotonic one counting from now.
    pub fn new() -> SystemClock {
        SystemClock {
            monotonic: MonotonicClock::new(),
        }
    }
}

impl Clock for SystemClock {
    fn monotonic_us(&self) -> u64 {
        self.monotonic.elapsed_us()
    }

    /// Before 1970 (a clock set very wrong) reads as 1970.
    fn wall_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            })
    }

    fn thread_us(&self) -> Option<u64> {
        thread_processor_us()
    }
}
