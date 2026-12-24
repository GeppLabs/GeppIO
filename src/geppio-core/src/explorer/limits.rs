//! The Explorer's limits and the refusal kinds with their fixed, path-free messages. A name's
//! and a path's length are the path authority's (`geppio_fs::name::MAX_UNITS`,
//! `geppio_fs::path::MAX_UNITS`). A folder may hold any number of entries: what is bounded is
//! the total of held nodes ([`TOTAL`]), the bytes they hold ([`HELD_BYTES`]) and the depth
//! ([`DEPTH`]).

use geppio_i18n::{Msg, Text, TextArg};

/// Listing depth: a folder at this depth (the root is 0) is not listed.
pub const DEPTH: usize = 32;
/// Held metadata nodes in one grant, the root and the entries that nothing can be done with
/// included: the Explorer's ceiling. A listing that would pass it is refused at the page where
/// it would, and a creation that would pass it is refused before anything is written.
///
/// With names of about ten characters a node takes about 120 bytes of the process, its row in
/// the tree included, and a full grant about 36 MB (`t-explorer-ceiling` in
/// `tests/perf/baselines.json`). What sets the ceiling is the interface's thread, which reads
/// every row of a folder when its listing arrives, when it unfolds and when two or more of them
/// changed: that scenario times it at this ceiling, on the optimised build.
pub const TOTAL: usize = 300_000;
/// Bytes one grant holds: each node's name and its fixed part ([`NODE_BYTES`]), and the root's
/// path and identity chain, which are kept once. A listing, a creation or a rename that would
/// pass it is refused with [`ExplorerError::Size`]. [`TOTAL`] nodes with the longest names of
/// one-byte characters hold less, so the ceiling is met first by any ordinary project; what a
/// project made of names of longer characters takes is bounded here.
pub const HELD_BYTES: usize = 96 * 1024 * 1024;
/// The bytes a held node takes besides its name's: its entry in the shared listing (32), its
/// position there by id (4), its identity (24) and the two counts beside its shared name (16).
/// A folder's own bookkeeping, the runs of its children's ids (40 bytes each, one for most
/// folders) and the allocator's rounding are not counted.
pub const NODE_BYTES: usize = 76;
/// Admitted entries between two calls of the host's page hook while a folder lists
/// ([`super::store::ExplorerFs::page`]): a stop is heard, and the ceiling checked, within one
/// page.
pub const PAGE: usize = 512;

/// Why an Explorer operation was refused (`ExplorerError`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExplorerError {
    /// A malformed request.
    Invalid,
    /// The grant, node or its identity changed.
    Stale,
    /// Another file operation is in progress.
    Busy,
    /// A link, special path or unsupported name.
    Unsupported,
    /// The held nodes would pass the ceiling ([`TOTAL`]).
    Limit,
    /// The bytes the held nodes keep would pass [`HELD_BYTES`].
    Size,
    /// The folder lies [`DEPTH`] levels below the root or deeper.
    Depth,
    /// The operating system could not read the folder or item.
    Unavailable,
    /// The host stopped a listing ([`super::store::Flow::Stop`], or a host call refused
    /// as stopped): a person's Stop, the window's close or a superseding operation. It
    /// changes no held node or id.
    Canceled,
}

impl ExplorerError {
    /// Every kind, in declaration order.
    pub const ALL: [ExplorerError; 9] = [
        ExplorerError::Invalid,
        ExplorerError::Stale,
        ExplorerError::Busy,
        ExplorerError::Unsupported,
        ExplorerError::Limit,
        ExplorerError::Size,
        ExplorerError::Depth,
        ExplorerError::Unavailable,
        ExplorerError::Canceled,
    ];
    /// The stable code (`'invalid' | 'stale' | ...`).
    pub fn code(self) -> &'static str {
        match self {
            ExplorerError::Invalid => "invalid",
            ExplorerError::Stale => "stale",
            ExplorerError::Busy => "busy",
            ExplorerError::Unsupported => "unsupported",
            ExplorerError::Limit => "limit",
            ExplorerError::Size => "size",
            ExplorerError::Depth => "depth",
            ExplorerError::Unavailable => "unavailable",
            ExplorerError::Canceled => "canceled",
        }
    }
    /// The kind whose code is `code`, if any.
    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }
    /// The fixed user-facing message, without its number ([`Self::text`] fills it).
    pub fn message(self) -> Msg {
        match self {
            ExplorerError::Invalid => Msg::ExplorerErrorInvalid,
            ExplorerError::Stale => Msg::ExplorerErrorStale,
            // The same refusal as a document's file operation in progress.
            ExplorerError::Busy => Msg::DocumentsErrorBusy,
            ExplorerError::Unsupported => Msg::ExplorerErrorUnsupported,
            ExplorerError::Limit => Msg::ExplorerErrorLimit,
            ExplorerError::Size => Msg::ExplorerErrorSize,
            ExplorerError::Depth => Msg::ExplorerErrorDepth,
            ExplorerError::Unavailable => Msg::ExplorerErrorUnavailable,
            ExplorerError::Canceled => Msg::ExplorerListingStopped,
        }
    }
    /// The user-facing message with the number it names: the ceiling ([`TOTAL`]), or the
    /// deepest level listed (`DEPTH - 1`: the folder at [`DEPTH`] is the one refused), written
    /// with the language's digit grouping.
    pub fn text(self) -> Text {
        let text = Text::new(self.message());
        match self {
            ExplorerError::Limit => text.arg(TextArg::grouped(TOTAL)),
            ExplorerError::Depth => text.arg(TextArg::grouped(DEPTH - 1)),
            _ => text,
        }
    }
}

/// The stable code; the view shows [`ExplorerError::text`].
impl std::fmt::Display for ExplorerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for ExplorerError {}

#[cfg(test)]
mod tests {
    use geppio_i18n::Locale;

    use super::*;

    #[test]
    fn the_ceiling_and_the_depth_name_their_number() {
        assert_eq!(ExplorerError::parse("limit"), Some(ExplorerError::Limit));
        assert_eq!(ExplorerError::parse("depth"), Some(ExplorerError::Depth));
        assert_eq!(ExplorerError::parse("size"), Some(ExplorerError::Size));
        assert_eq!(
            ExplorerError::Size.text().render(Locale::En),
            "This folder is too large for the Explorer. Open a smaller folder."
        );
        assert_eq!(
            ExplorerError::Size.text().render(Locale::PtBr),
            "Esta pasta é grande demais para o Explorador. Abra uma pasta menor."
        );
        assert_eq!(ExplorerError::parse("other"), None);
        assert_eq!(
            ExplorerError::Limit.text().render(Locale::En),
            "The Explorer shows at most 300,000 items. Open a smaller folder."
        );
        assert_eq!(
            ExplorerError::Limit.text().render(Locale::PtBr),
            "O Explorador mostra no máximo 300.000 itens. Abra uma pasta menor."
        );
        assert_eq!(
            ExplorerError::Depth.text().render(Locale::En),
            "The Explorer lists folders up to 31 levels below the project folder."
        );
        assert_eq!(
            ExplorerError::Depth.text().render(Locale::PtBr),
            "O Explorador lista pastas até 31 níveis abaixo da pasta do projeto."
        );
        assert_eq!(
            ExplorerError::Stale.text(),
            ExplorerError::Stale.message().into()
        );
    }
}
