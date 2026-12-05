//! What the model's features share about the host's file system, outside any one feature:
//! the kind an inspected path must name ([`Expect`]) and the byte cost of a text inside a
//! JSON reply ([`quoted`]). The Explorer, search and the documents each inject their own file
//! system; these two pieces are the vocabulary they have in common.

/// What an inspected path must name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    Directory,
    /// A regular file with exactly one link.
    File,
}

/// `text` written as a JSON string, quotes and escapes included: what a reply's byte budget
/// charges for it.
pub fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}
