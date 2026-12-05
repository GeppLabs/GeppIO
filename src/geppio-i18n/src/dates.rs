//! Dates and times as the user reads them, per language.
//!
//! pt-BR writes `29/11/2026, 21:15:21` and `21:15`; English writes the unambiguous
//! `2026-11-29 21:15:21` and `21:15`. Both use the 24-hour clock.

use crate::Locale;

/// A local wall-clock date and time, already converted from the system clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DateTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// The date and the time to the second.
pub fn date_time(locale: Locale, t: DateTime) -> String {
    match locale {
        Locale::PtBr => format!(
            "{:02}/{:02}/{:04}, {:02}:{:02}:{:02}",
            t.day, t.month, t.year, t.hour, t.minute, t.second
        ),
        Locale::En => format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        ),
    }
}

/// The time of day to the minute, the same in both languages: `09:07`, `21:15`.
pub fn clock(hour: u16, minute: u16) -> String {
    format!("{hour:02}:{minute:02}")
}
