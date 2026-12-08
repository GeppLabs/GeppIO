//! System settings and local time:
//! - the "Animation effects" setting ([`reduced_motion`]), which maps to reduced motion;
//! - the user's display language ([`portuguese_ui`]), which stands in for the language of
//!   the "system language" choice;
//! - the local wall-clock date and time of an instant ([`local_time`], [`local_hour_minute`])
//!   under the current time-zone rules, for the notification and report times;
//! - the lowest address the current thread's stack may reach ([`stack_limit`]), so the plugin
//!   engine runs code only on a thread with stack enough for it.
#[cfg(windows)]
mod windows;

/// A local wall-clock date and time (`SYSTEMTIME` without the weekday and milliseconds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    /// 1 to 12.
    pub month: u16,
    /// 1 to 31.
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// True when the system's display language is Portuguese.
pub fn portuguese_ui() -> bool {
    #[cfg(windows)]
    {
        windows::portuguese_ui()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// True when the system asks applications to reduce motion.
pub fn reduced_motion() -> bool {
    #[cfg(windows)]
    {
        windows::reduced_motion()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// The local wall-clock date and time of an instant (milliseconds since 1970 UTC), under the
/// current time-zone rules; `None` off Windows or when the instant cannot be converted.
pub fn local_time(epoch_ms: f64) -> Option<LocalTime> {
    #[cfg(windows)]
    {
        windows::local_time(epoch_ms)
    }
    #[cfg(not(windows))]
    {
        let _ = epoch_ms;
        None
    }
}

/// The local wall-clock hour and minute of an instant (milliseconds since 1970 UTC), under
/// the current time-zone rules; `None` off Windows or when the instant cannot be converted.
pub fn local_hour_minute(epoch_ms: f64) -> Option<(u16, u16)> {
    local_time(epoch_ms).map(|t| (t.hour, t.minute))
}

/// The lowest address the current thread's stack may grow down to, so a caller can tell how
/// much stack is left below a local of its own; `None` off Windows.
pub fn stack_limit() -> Option<usize> {
    #[cfg(windows)]
    {
        Some(windows::stack_limit())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests;
