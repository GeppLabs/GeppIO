//! The release executable's size against the size recorded in [`RECORD`], part of
//! `check release-binary <path>`.
//!
//! The record is the size of `target/release/geppio.exe` as the release job in CI builds it.
//! The comparison never fails a run: an executable larger than the record by more than
//! [`MARGIN`] prints a warning in the form CI shows as an annotation on the run, and one smaller
//! by more than the margin a notice that suggests lowering the record. The record changes only
//! on purpose, with `release-binary --record <bytes>`, in the delivery that explains the change.

use crate::report::{Violation, ascii};

/// The tracked file holding the recorded size.
pub const RECORD: &str = "xtask/release-size.txt";
/// How far the executable may be from the record before the check says so: 64 KiB, about a
/// quarter of a percent of the executable. It absorbs what differs between two machines
/// building the same source (the length of the dependency paths compiled into the panic
/// locations, the linker's version, the 512-byte alignment of each section), a few kilobytes,
/// and stays below what a typical delivery adds, so growth adds up across deliveries until one
/// crosses it.
pub const MARGIN: u64 = 64 * 1024;
/// The command that sets the record.
pub const RECORD_COMMAND: &str = "cargo run --locked -p xtask -- release-binary --record";

/// The record's value line while no size is recorded.
const NONE: &str = "none";
const HEADER: &str = "\
# The size in bytes of target/release/geppio.exe as the release job in CI builds it.
# `check release-binary` compares the executable with it and warns when it is larger than this
# by more than the margin. Set it on purpose, from the size the release job reports, with
# `cargo run --locked -p xtask -- release-binary --record <bytes>`.
";

/// The record's text: the header, then the size or `none`.
pub fn format_record(bytes: Option<u64>) -> String {
    let value = bytes.map_or_else(|| NONE.to_owned(), |bytes| bytes.to_string());
    format!("{HEADER}{value}\n")
}

/// The recorded size (`None`: not recorded yet). The record holds `#` comment lines and one
/// value line, a size in bytes above zero or `none`.
pub fn parse_record(text: &str) -> Result<Option<u64>, Violation> {
    let mut values = text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty() && !line.starts_with('#'));
    let Some((index, value)) = values.next() else {
        return Err(Violation::new(RECORD, "no size: expected bytes or `none`"));
    };
    if let Some((extra, _)) = values.next() {
        return Err(Violation::at(RECORD, extra + 1, "a second value line"));
    }
    let value = value.trim();
    if value == NONE {
        return Ok(None);
    }
    match parse_bytes(value) {
        Some(bytes) => Ok(Some(bytes)),
        None => Err(Violation::at(
            RECORD,
            index + 1,
            format!("`{}` is not a size in bytes or `none`", ascii(value)),
        )),
    }
}

/// A size in bytes written as plain digits, above zero.
pub fn parse_bytes(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|bytes| *bytes > 0)
}

/// Where the executable stands against the record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// No size is recorded yet.
    Unrecorded,
    /// Larger than the record by more than the margin.
    Grew { recorded: u64 },
    /// At most the margin away from the record, either way.
    Within { recorded: u64 },
    /// Smaller than the record by more than the margin.
    Shrank { recorded: u64 },
}

/// Where an executable of `size` bytes stands against `recorded`; exactly the margin away is
/// still within it.
pub fn compare(recorded: Option<u64>, size: u64) -> Outcome {
    match recorded {
        None => Outcome::Unrecorded,
        Some(recorded) if size > recorded.saturating_add(MARGIN) => Outcome::Grew { recorded },
        Some(recorded) if size.saturating_add(MARGIN) < recorded => Outcome::Shrank { recorded },
        Some(recorded) => Outcome::Within { recorded },
    }
}

/// What the check prints about the size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The line for the log: a CI workflow command (an annotation on the run) when there is
    /// something to act on, a plain line otherwise.
    pub log: String,
    /// The Markdown for the CI job's summary.
    pub summary: String,
}

/// The report for the executable at `path`, `size` bytes long.
pub fn report(path: &str, size: u64, outcome: Outcome) -> Report {
    let path = ascii(path);
    let shown = grouped(size);
    let record = format!("`{RECORD_COMMAND} {size}`");
    let (kind, title, text) = match outcome {
        Outcome::Unrecorded => (
            Some("notice"),
            "Release executable size not recorded",
            format!(
                "{path} is {shown} bytes. No size is recorded in {RECORD} yet; record the size \
                 the release job reports: {record}"
            ),
        ),
        Outcome::Grew { recorded } => (
            Some("warning"),
            "Release executable grew",
            format!(
                "{path} is {shown} bytes, {} bytes ({}) more than the recorded {} (margin {}). \
                 If the growth is intended, record the size the release job reports: {record}",
                grouped(size - recorded),
                percent(size - recorded, recorded),
                grouped(recorded),
                grouped(MARGIN),
            ),
        ),
        Outcome::Shrank { recorded } => (
            Some("notice"),
            "Release executable shrank",
            format!(
                "{path} is {shown} bytes, {} bytes ({}) less than the recorded {} (margin {}). \
                 Lower the record to the size the release job reports: {record}",
                grouped(recorded - size),
                percent(recorded - size, recorded),
                grouped(recorded),
                grouped(MARGIN),
            ),
        ),
        Outcome::Within { recorded } => (
            None,
            "Release executable size",
            format!(
                "{path} is {shown} bytes, {} bytes from the recorded {}, within the margin of {}",
                signed(size, recorded),
                grouped(recorded),
                grouped(MARGIN),
            ),
        ),
    };
    let log = match kind {
        Some(kind) => format!("::{kind} title={title}::{}", escape_data(&text)),
        None => format!("release-binary size: {text}"),
    };
    Report {
        log,
        summary: format!("### {title}\n\n{text}\n"),
    }
}

/// `bytes` with a comma between each group of three digits.
fn grouped(bytes: u64) -> String {
    let digits = bytes.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `part` as a percentage of `whole`, two decimals (executable sizes are far below 2^52, so
/// the conversion is exact).
fn percent(part: u64, whole: u64) -> String {
    let ratio = part as f64 * 100.0 / whole.max(1) as f64;
    format!("{ratio:.2}%")
}

/// `size - recorded` with its sign.
fn signed(size: u64, recorded: u64) -> String {
    if size >= recorded {
        format!("+{}", grouped(size - recorded))
    } else {
        format!("-{}", grouped(recorded - size))
    }
}

/// The message of a CI workflow command: `%`, carriage return and line feed escaped.
fn escape_data(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "target/release/geppio.exe";
    const RECORDED: u64 = 27_749_888;

    #[test]
    fn the_comparison_has_a_margin_on_both_sides() {
        assert_eq!(compare(None, RECORDED), Outcome::Unrecorded);
        let within = Outcome::Within { recorded: RECORDED };
        for size in [
            RECORDED,
            RECORDED + 512,
            RECORDED + MARGIN,
            RECORDED - 512,
            RECORDED - MARGIN,
        ] {
            assert_eq!(compare(Some(RECORDED), size), within, "{size}");
        }
        assert_eq!(
            compare(Some(RECORDED), RECORDED + MARGIN + 1),
            Outcome::Grew { recorded: RECORDED }
        );
        assert_eq!(
            compare(Some(RECORDED), RECORDED - MARGIN - 1),
            Outcome::Shrank { recorded: RECORDED }
        );
        // No overflow at either end.
        assert_eq!(
            compare(Some(u64::MAX), u64::MAX),
            Outcome::Within { recorded: u64::MAX }
        );
        assert_eq!(
            compare(Some(MARGIN + 1), 0),
            Outcome::Shrank {
                recorded: MARGIN + 1
            }
        );
    }

    #[test]
    fn a_larger_executable_is_a_warning_annotation() {
        let size = RECORDED + 373_568;
        let report = report(PATH, size, compare(Some(RECORDED), size));
        assert_eq!(
            report.log,
            "::warning title=Release executable grew::target/release/geppio.exe is 28,123,456 \
             bytes, 373,568 bytes (1.35%25) more than the recorded 27,749,888 (margin 65,536). \
             If the growth is intended, record the size the release job reports: \
             `cargo run --locked -p xtask -- release-binary --record 28123456`"
        );
        assert_eq!(
            report.summary,
            "### Release executable grew\n\ntarget/release/geppio.exe is 28,123,456 bytes, \
             373,568 bytes (1.35%) more than the recorded 27,749,888 (margin 65,536). If the \
             growth is intended, record the size the release job reports: \
             `cargo run --locked -p xtask -- release-binary --record 28123456`\n"
        );
    }

    #[test]
    fn a_size_within_the_margin_is_a_plain_line() {
        let size = RECORDED + 512;
        let report = report(PATH, size, compare(Some(RECORDED), size));
        assert_eq!(
            report.log,
            "release-binary size: target/release/geppio.exe is 27,750,400 bytes, +512 bytes \
             from the recorded 27,749,888, within the margin of 65,536"
        );
        assert!(
            report
                .summary
                .starts_with("### Release executable size\n\n")
        );
        let smaller = report_for(RECORDED - 1_000);
        assert!(
            smaller.log.contains("-1,000 bytes from the recorded"),
            "{}",
            smaller.log
        );
    }

    #[test]
    fn a_much_smaller_executable_suggests_lowering_the_record() {
        let report = report_for(27_000_000);
        assert_eq!(
            report.log,
            "::notice title=Release executable shrank::target/release/geppio.exe is 27,000,000 \
             bytes, 749,888 bytes (2.70%25) less than the recorded 27,749,888 (margin 65,536). \
             Lower the record to the size the release job reports: \
             `cargo run --locked -p xtask -- release-binary --record 27000000`"
        );
    }

    #[test]
    fn an_unrecorded_size_is_reported_for_recording() {
        let report = report(PATH, RECORDED, Outcome::Unrecorded);
        assert_eq!(
            report.log,
            "::notice title=Release executable size not recorded::target/release/geppio.exe is \
             27,749,888 bytes. No size is recorded in xtask/release-size.txt yet; record the \
             size the release job reports: \
             `cargo run --locked -p xtask -- release-binary --record 27749888`"
        );
    }

    #[test]
    fn a_workflow_message_stays_on_one_line() {
        assert_eq!(escape_data("a%b\r\nc"), "a%25b%0D%0Ac");
        let report = report("a\nb.exe", RECORDED, Outcome::Unrecorded);
        assert!(!report.log.contains('\n'));
    }

    #[test]
    fn numbers_are_grouped_by_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000), "1,000");
        assert_eq!(grouped(65_536), "65,536");
        assert_eq!(grouped(27_749_888), "27,749,888");
        assert_eq!(percent(1, 3), "33.33%");
    }

    #[test]
    fn the_record_round_trips_and_refuses_anything_else() {
        assert_eq!(parse_record(&format_record(None)), Ok(None));
        assert_eq!(
            parse_record(&format_record(Some(RECORDED))),
            Ok(Some(RECORDED))
        );
        assert_eq!(parse_record("27749888"), Ok(Some(RECORDED)));
        assert_eq!(parse_record("# comment\n\n 512 \n"), Ok(Some(512)));
        for text in [
            "",
            "# only a comment\n",
            "0",
            "-5",
            "27,749,888",
            "12 kB",
            "1\n2",
        ] {
            assert!(parse_record(text).is_err(), "{text:?}");
        }
        assert_eq!(parse_bytes("18446744073709551616"), None);
        assert_eq!(parse_bytes("+1"), None);
    }

    fn report_for(size: u64) -> Report {
        report(PATH, size, compare(Some(RECORDED), size))
    }
}
