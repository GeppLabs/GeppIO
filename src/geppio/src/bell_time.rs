//! When an entry of the bell came, in the words of the interface's language.
use gpui::SharedString;

/// An entry's time as local wall-clock time, `14:05` in Portuguese and `02:05 PM` in English.
/// Without a local conversion it falls back to UTC.
pub fn format_time(at_ms: f64, english: bool) -> SharedString {
    let (h, mi) = geppio_platform::local_hour_minute(at_ms).unwrap_or_else(|| {
        let minutes = (at_ms / 60_000.0).floor() as i64;
        (
            (minutes / 60).rem_euclid(24) as u16,
            minutes.rem_euclid(60) as u16,
        )
    });
    SharedString::from(clock_text(h, mi, english))
}

/// `HH:MM` (24-hour) or `hh:MM AM/PM` (12-hour, with a plain space).
fn clock_text(hour: u16, minute: u16, english: bool) -> String {
    if english {
        let h12 = if hour.is_multiple_of(12) {
            12
        } else {
            hour % 12
        };
        let half = if hour < 12 { "AM" } else { "PM" };
        format!("{h12:02}:{minute:02} {half}")
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::clock_text;

    #[test]
    fn times_follow_the_twelve_and_twenty_four_hour_formats() {
        assert_eq!(clock_text(17, 5, false), "17:05");
        assert_eq!(clock_text(17, 5, true), "05:05 PM");
        assert_eq!(clock_text(0, 0, true), "12:00 AM");
        assert_eq!(clock_text(12, 30, true), "12:30 PM");
        assert_eq!(clock_text(9, 7, false), "09:07");
    }
}
