//! The crate's one error, [`ApiError`], its problem enums and [`Pointer`].
//!
//! A problem is a fixed name, numbers are the contract's limits, and a pointer names only the
//! contract's own members, positions, in a text table a key that passed its grammar
//! ([`TextKey`](crate::table::TextKey): lowercase ASCII letters, digits, `_` and `.`, at most
//! 64 bytes), so an author learns which text is wrong, and in `ui.values` a field that passed
//! its own ([`FieldName`](crate::bind::FieldName): one segment). Those grammars leave nothing
//! that could hide, forge a line or inject. No other text a plugin wrote reaches a log or a report
//! through an error: a key outside the grammar is reported at the table and an unknown field
//! of a tree at its node, without being quoted; a node is named by its position, never by its
//! key.

use alloc::string::String;
use core::fmt::{self, Write as _};

use crate::level::WordProblem;
use crate::text::Locale;

/// A JSON pointer (RFC 6901) into a document: `""` is the whole document, `/capabilities/0`
/// the first item of the member `capabilities`. Built only from the contract's own member
/// names, from positions, and from text keys and names of values that passed their grammar
/// (`/texts/agents.title`, `/values/count`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Pointer(String);

impl Pointer {
    /// The whole document.
    pub fn root() -> Pointer {
        Pointer(String::new())
    }

    /// The member `key` of the value this pointer names (`~` written `~0`, `/` written `~1`).
    pub fn key(&self, key: &str) -> Pointer {
        let mut out = self.0.clone();
        out.push('/');
        for character in key.chars() {
            match character {
                '~' => out.push_str("~0"),
                '/' => out.push_str("~1"),
                other => out.push(other),
            }
        }
        Pointer(out)
    }

    /// The item at `index` of the array this pointer names.
    pub fn index(&self, index: usize) -> Pointer {
        let mut out = self.0.clone();
        // Writing to a `String` cannot fail.
        let _ = write!(out, "/{index}");
        Pointer(out)
    }

    /// The pointer's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// A pointer the host wrote, read back (`""` or starting with `/`).
    pub(crate) fn from_text(text: &str) -> Pointer {
        Pointer(String::from(text))
    }

    /// This pointer with `relative` (a pointer from the value this one names) appended.
    pub fn join(&self, relative: &Pointer) -> Pointer {
        let mut out = self.0.clone();
        out.push_str(&relative.0);
        Pointer(out)
    }
}

impl fmt::Display for Pointer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why something a plugin wrote was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ApiError {
    /// A manifest, or a scope read alone (its pointer then relative to the scope), with the
    /// first problem found and where.
    Manifest {
        /// Where, in the document read.
        path: Pointer,
        /// What.
        problem: ManifestProblem,
    },
    /// A plugin's text table, with the first problem found and where.
    Texts {
        /// Whose table.
        locale: Locale,
        /// Where, in that table.
        path: Pointer,
        /// What.
        problem: ManifestProblem,
    },
    /// A tree of an area of the plugin, in a view file or in a request, with the first problem
    /// found and where.
    View {
        /// Where, in the file or in the request's params.
        path: Pointer,
        /// What.
        problem: ViewProblem,
    },
    /// A frame from a plugin instance that the shipped prelude would never send: the instance
    /// ends and nothing in the frame takes effect.
    Frame(FrameProblem),
    /// An identifier, version, name or value outside its grammar, read alone.
    Grammar(GrammarProblem),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Manifest { path, problem } => {
                write!(f, "manifest: {} at \"{path}\"", problem.name())
            }
            ApiError::Texts {
                locale,
                path,
                problem,
            } => write!(
                f,
                "texts {}: {} at \"{path}\"",
                locale.name(),
                problem.name()
            ),
            ApiError::View { path, problem } => {
                write!(f, "view: {} at \"{path}\"", problem.name())
            }
            ApiError::Frame(problem) => write!(f, "frame: {}", problem.name()),
            ApiError::Grammar(problem) => write!(f, "grammar: {}", problem.name()),
        }
    }
}

impl core::error::Error for ApiError {}

/// Why a manifest or a text table was refused, or a view file before its tree
/// (`docs/architecture/plugin-api.md`, "Manifest", "Contributions and texts" and "Trees").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ManifestProblem {
    /// Larger than its limit: a file, or the variables of a program.
    TooLarge,
    /// An object repeats a key (after its escapes are decoded).
    DuplicateKey,
    /// Nested deeper than the limit.
    TooDeep,
    /// `kind` is not the file's: `geppio-plugin`, `geppio-plugin-texts`, `geppio-plugin-view`.
    WrongKind,
    /// A `version`, or the major of `api`, this build does not read.
    UnsupportedVersion,
    /// Not UTF-8, not JSON, not the record of its version (a field missing, unknown or of
    /// another type, `null` where none is allowed), or not a scope's object.
    Malformed,
    /// `api` needs a newer minor than this build's.
    ApiTooNew {
        /// The minor the manifest declares.
        required: u16,
        /// This build's highest minor.
        supported: u16,
    },
    /// An item introduced in a later minor than the one the manifest declares.
    NotInApi {
        /// The minor that introduced it.
        since: u16,
    },
    /// A name, field or value reserved for the host or for a later minor; a plugin's name, or
    /// a title or a status text the host shows, that names the host.
    Reserved,
    /// A capability on the never-list, or a field no plugin manifest may ever hold (a
    /// distribution level, which belongs to the assembly).
    Never,
    /// A name or value the vocabulary does not have.
    Unknown,
    /// A built-in capability, granted to every plugin, which is never declared.
    Implicit,
    /// Outside its grammar.
    Grammar,
    /// A number outside its range, or a list shorter than its minimum.
    Range,
    /// A display text breaks its rules.
    Text(TextProblem),
    /// A list longer than its limit.
    TooMany {
        /// The limit.
        max: usize,
    },
    /// The same item twice.
    Duplicate,
    /// One endpoint name with two kinds.
    Conflict,
    /// A capability with a scope grammar declared without its scope.
    ScopeMissing,
    /// A scope on a capability that has none.
    ScopeNotAllowed,
    /// A plugin consuming one of its own endpoints.
    SelfReference,
    /// A contribution without the declaration of its capability.
    CapabilityMissing,
    /// No text tables for a contribution, a key it names that no table has, or any key one
    /// language has and the other lacks.
    TextMissing,
    /// A text without a placeholder that the other language's text has.
    PlaceholderMissing,
}

impl ManifestProblem {
    /// The problem's name, as the recorded results write it.
    pub fn name(&self) -> &'static str {
        match self {
            ManifestProblem::TooLarge => "TooLarge",
            ManifestProblem::DuplicateKey => "DuplicateKey",
            ManifestProblem::TooDeep => "TooDeep",
            ManifestProblem::WrongKind => "WrongKind",
            ManifestProblem::UnsupportedVersion => "UnsupportedVersion",
            ManifestProblem::Malformed => "Malformed",
            ManifestProblem::ApiTooNew { .. } => "ApiTooNew",
            ManifestProblem::NotInApi { .. } => "NotInApi",
            ManifestProblem::Reserved => "Reserved",
            ManifestProblem::Never => "Never",
            ManifestProblem::Unknown => "Unknown",
            ManifestProblem::Implicit => "Implicit",
            ManifestProblem::Grammar => "Grammar",
            ManifestProblem::Range => "Range",
            ManifestProblem::Text(_) => "Text",
            ManifestProblem::TooMany { .. } => "TooMany",
            ManifestProblem::Duplicate => "Duplicate",
            ManifestProblem::Conflict => "Conflict",
            ManifestProblem::ScopeMissing => "ScopeMissing",
            ManifestProblem::ScopeNotAllowed => "ScopeNotAllowed",
            ManifestProblem::SelfReference => "SelfReference",
            ManifestProblem::CapabilityMissing => "CapabilityMissing",
            ManifestProblem::TextMissing => "TextMissing",
            ManifestProblem::PlaceholderMissing => "PlaceholderMissing",
        }
    }
}

/// Why a tree was refused (`docs/architecture/plugin-api.md`, "Trees").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ViewProblem {
    /// The view file, before its tree.
    File(ManifestProblem),
    /// A field that is missing or of another type.
    Malformed,
    /// A kind, a field or a word outside the vocabulary; a choice that is none of the options,
    /// rows or tabs. An unknown field is reported at its node.
    Unknown,
    /// A kind, a field, an icon or a spelling a later minor will define; a value of the host's.
    Reserved,
    /// A kind, a field or a word newer than the plugin's level.
    NotInApi {
        /// The minor that introduced it.
        since: u16,
    },
    /// Outside its grammar: a key, a text key, a binding, a colour.
    Grammar,
    /// A number outside its range.
    Range,
    /// A key a sibling has, or, for a node that events name, another node of the tree or of
    /// the row.
    Duplicate,
    /// A node where its kind may not be: a row outside a list, a list inside a row.
    Place,
    /// More UTF-16 units than a text may hold.
    TooLong {
        /// The limit.
        max: usize,
    },
    /// More nodes, or more arguments of a text, than allowed.
    TooMany {
        /// The limit.
        max: usize,
    },
    /// Nodes nested deeper than allowed.
    TooDeep {
        /// The limit.
        max: usize,
    },
}

impl ViewProblem {
    /// The problem's name, the same in every report (its numbers aside).
    pub fn name(&self) -> &'static str {
        match self {
            ViewProblem::File(problem) => problem.name(),
            ViewProblem::Malformed => "Malformed",
            ViewProblem::Unknown => "Unknown",
            ViewProblem::Reserved => "Reserved",
            ViewProblem::NotInApi { .. } => "NotInApi",
            ViewProblem::Grammar => "Grammar",
            ViewProblem::Range => "Range",
            ViewProblem::Duplicate => "Duplicate",
            ViewProblem::Place => "Place",
            ViewProblem::TooLong { .. } => "TooLong",
            ViewProblem::TooMany { .. } => "TooMany",
            ViewProblem::TooDeep { .. } => "TooDeep",
        }
    }
}

impl From<GrammarProblem> for ViewProblem {
    fn from(problem: GrammarProblem) -> ViewProblem {
        match problem {
            GrammarProblem::Reserved => ViewProblem::Reserved,
            GrammarProblem::Range => ViewProblem::Range,
            GrammarProblem::Form | GrammarProblem::TooDeep => ViewProblem::Grammar,
        }
    }
}

impl From<WordProblem> for ViewProblem {
    fn from(problem: WordProblem) -> ViewProblem {
        match problem {
            WordProblem::Reserved => ViewProblem::Reserved,
            WordProblem::NotInApi { since } => ViewProblem::NotInApi { since },
            WordProblem::Unknown => ViewProblem::Unknown,
        }
    }
}

impl From<WordProblem> for ManifestProblem {
    fn from(problem: WordProblem) -> ManifestProblem {
        match problem {
            WordProblem::Reserved => ManifestProblem::Reserved,
            WordProblem::NotInApi { since } => ManifestProblem::NotInApi { since },
            WordProblem::Unknown => ManifestProblem::Unknown,
        }
    }
}

impl From<GrammarProblem> for ManifestProblem {
    fn from(problem: GrammarProblem) -> ManifestProblem {
        match problem {
            GrammarProblem::Reserved => ManifestProblem::Reserved,
            GrammarProblem::Range => ManifestProblem::Range,
            GrammarProblem::TooDeep => ManifestProblem::TooDeep,
            GrammarProblem::Form => ManifestProblem::Grammar,
        }
    }
}

/// Why a display text was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextProblem {
    /// No text, or, in a plugin's own area, nothing visible.
    Empty,
    /// More UTF-16 units than the field allows.
    TooLong,
    /// A space character at its start or end.
    Edge,
    /// A refused character: a control, separator, direction mark, format, invisible,
    /// private-use or replacement character, a noncharacter, or a quotation mark of the host's
    /// templates.
    Character,
    /// More combining marks in a row than a text may hold.
    Marks,
}

impl TextProblem {
    /// The problem's name.
    pub fn name(&self) -> &'static str {
        match self {
            TextProblem::Empty => "Empty",
            TextProblem::TooLong => "TooLong",
            TextProblem::Edge => "Edge",
            TextProblem::Character => "Character",
            TextProblem::Marks => "Marks",
        }
    }
}

/// Why a frame from a plugin instance ends the instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FrameProblem {
    /// Larger than the frame limit (it should not have been admitted).
    TooLarge,
    /// Not UTF-8.
    NotUtf8,
    /// Not one JSON value (a byte-order mark, a lone surrogate, a number out of range,
    /// something after the value).
    Syntax,
    /// An object repeats a key.
    DuplicateKey,
    /// Nested deeper than the frame's limit, or a plugin value deeper than its own.
    TooDeep,
    /// More values than the frame's limit.
    TooManyValues,
    /// Not a JSON object.
    NotObject,
    /// A `type` this side does not send.
    UnknownType,
    /// Not exactly the fields of its type, with their types: an identity, chain or handle
    /// field, a missing field, an id that is not an integer from 1 to 2^53 - 1, an error a
    /// provider may not send.
    Shape,
    /// An id out of sequence: a request id that does not follow the last, a reply to a call
    /// never issued, a cancel of a request never sent; a held delivery's that is neither open nor
    /// the next one, or one more than may be open.
    Sequence,
    /// A text longer than its limit.
    Text,
    /// A frame its instance may not send now: `started` or `startFailed` a second time, a
    /// reply before `started`, anything after `startFailed`.
    Order,
}

impl FrameProblem {
    /// The problem's name.
    pub fn name(&self) -> &'static str {
        match self {
            FrameProblem::TooLarge => "TooLarge",
            FrameProblem::NotUtf8 => "NotUtf8",
            FrameProblem::Syntax => "Syntax",
            FrameProblem::DuplicateKey => "DuplicateKey",
            FrameProblem::TooDeep => "TooDeep",
            FrameProblem::TooManyValues => "TooManyValues",
            FrameProblem::NotObject => "NotObject",
            FrameProblem::UnknownType => "UnknownType",
            FrameProblem::Shape => "Shape",
            FrameProblem::Sequence => "Sequence",
            FrameProblem::Text => "Text",
            FrameProblem::Order => "Order",
        }
    }
}

/// Why an identifier, version or value read alone was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GrammarProblem {
    /// Not the form its grammar allows (a character, a separator, a length).
    Form,
    /// A form the grammar allows, reserved for the host or a later minor.
    Reserved,
    /// A number outside its range.
    Range,
    /// A value nested deeper than its limit.
    TooDeep,
}

impl GrammarProblem {
    /// The problem's name.
    pub fn name(&self) -> &'static str {
        match self {
            GrammarProblem::Form => "Form",
            GrammarProblem::Reserved => "Reserved",
            GrammarProblem::Range => "Range",
            GrammarProblem::TooDeep => "TooDeep",
        }
    }
}

impl From<GrammarProblem> for ApiError {
    fn from(problem: GrammarProblem) -> ApiError {
        ApiError::Grammar(problem)
    }
}
