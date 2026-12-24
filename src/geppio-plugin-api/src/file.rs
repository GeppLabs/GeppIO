//! The first steps of reading a file of a plugin, the same for each kind of file: its size, one
//! leading byte-order mark skipped, UTF-8, its syntax, its `kind` and its `version`.

use geppio_format::{FileDocument, Format, FormatError};

use crate::error::ManifestProblem;

/// The value of a file of `format`, checked up to its envelope. The caller reads the typed
/// record from it and says where the problem is.
pub(crate) fn value(bytes: &[u8], format: &Format) -> Result<FileDocument, ManifestProblem> {
    if bytes.len() > format.max_bytes {
        return Err(ManifestProblem::TooLarge);
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let text = core::str::from_utf8(bytes).map_err(|_| ManifestProblem::Malformed)?;
    geppio_format::read_value(text, format).map_err(|error| match error {
        FormatError::TooLarge => ManifestProblem::TooLarge,
        FormatError::DuplicateKey => ManifestProblem::DuplicateKey,
        FormatError::TooDeep => ManifestProblem::TooDeep,
        FormatError::WrongKind => ManifestProblem::WrongKind,
        FormatError::UnsupportedVersion => ManifestProblem::UnsupportedVersion,
        _ => ManifestProblem::Malformed,
    })
}
