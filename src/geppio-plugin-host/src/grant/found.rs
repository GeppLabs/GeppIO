//! What the person allowed besides what the manifest says: for a program, the files that were
//! found for it ([`Found`]); for a folder, which one it is and what of it is read ([`Folder`]).
//!
//! Both are checked as they are made, so a grant never holds one that could not be written and
//! read back. Nothing here looks at a disk: that the files are still those is asked at each start.
//! `Debug` tells no path, no identity and no signer's name: a path has the name of the account.

use std::fmt;

use geppio_fs::name;
use geppio_fs::path::native;
use geppio_plugin_api::{Fingerprint, Program, text};

use crate::error::Invalid;

/// A path: at most this many UTF-16 units, those Windows opens as they are written.
pub const PATH_UNITS: usize = 259;
/// The largest file of a program, in bytes: what is hashed before the person is asked.
pub const PROGRAM_BYTES: u64 = 1 << 30;
/// The name of a signer: at most this many UTF-16 units.
pub const SIGNER_UNITS: usize = 128;
/// The names one folder's grant reads: at most this many patterns.
pub const PATTERNS: usize = 8;
/// A pattern: at most this many bytes.
pub const PATTERN_BYTES: usize = 64;
/// How many folders below the allowed one are read.
pub const DEPTH: u8 = 8;

/// How a program is installed, which says the files that take part in a start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// The program's own file.
    File,
    /// A link to it.
    Link,
    /// A batch file that starts a script with a script host.
    Script,
    /// A batch file that starts a program.
    Starter,
}

impl Shape {
    /// Every shape.
    pub const ALL: [Shape; 4] = [Shape::File, Shape::Link, Shape::Script, Shape::Starter];

    /// Its name in the grants file.
    pub fn name(self) -> &'static str {
        match self {
            Shape::File => "file",
            Shape::Link => "link",
            Shape::Script => "script",
            Shape::Starter => "starter",
        }
    }

    /// The files that take part, in their order: what runs first, what it was found by last.
    pub fn parts(self) -> &'static [Part] {
        match self {
            Shape::File | Shape::Link => &[Part::Program],
            Shape::Script => &[Part::Program, Part::Script, Part::Batch],
            Shape::Starter => &[Part::Program, Part::Batch],
        }
    }
}

/// What a file is in the start of a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The file that runs.
    Program,
    /// The script it runs.
    Script,
    /// The batch file it was found by.
    Batch,
}

impl Part {
    /// Every part.
    pub const ALL: [Part; 3] = [Part::Program, Part::Script, Part::Batch];

    /// Its name in the grants file.
    pub fn name(self) -> &'static str {
        match self {
            Part::Program => "program",
            Part::Script => "script",
            Part::Batch => "batch",
        }
    }
}

/// Who signed a file, as the system says.
#[derive(Clone, PartialEq, Eq)]
pub struct Signer {
    /// The name, as it is shown.
    pub name: String,
    /// The SHA-256 of the encoded name, which is what is compared.
    pub subject: Fingerprint,
}

impl fmt::Debug for Signer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signer").finish_non_exhaustive()
    }
}

/// One file that takes part, as it was when the person allowed it.
#[derive(Clone, PartialEq, Eq)]
pub struct FoundFile {
    /// What it is in the start.
    pub part: Part,
    /// Its final path, no link in it.
    pub path: String,
    /// Its identity, `volume:index:creation`.
    pub identity: String,
    /// Its size, in bytes.
    pub size: u64,
    /// When it changed last, in the system's 100 ns.
    pub changed: u64,
    /// The SHA-256 of what it holds.
    pub sha256: Fingerprint,
    /// Who signed it, if anybody did.
    pub signer: Option<Signer>,
}

impl fmt::Debug for FoundFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FoundFile")
            .field("part", &self.part)
            .field("signed", &self.signer.is_some())
            .finish_non_exhaustive()
    }
}

/// What was found for a program's name.
#[derive(Clone, PartialEq, Eq)]
pub struct Found {
    path: String,
    shape: Shape,
    files: Vec<FoundFile>,
}

impl fmt::Debug for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Found")
            .field("shape", &self.shape)
            .field("files", &self.files)
            .finish_non_exhaustive()
    }
}

impl Found {
    /// What was found at `path`: `files` are the parts of `shape`, in their order. `path` is the
    /// final one of the last of them, the program's own file or the batch file; of a link it is
    /// another place. Refused when it is not, or when a path, an identity, a size or a signer's
    /// name is outside its form.
    pub fn new(path: String, shape: Shape, files: Vec<FoundFile>) -> Result<Found, Invalid> {
        let parts = files.iter().map(|file| file.part);
        let own = files.last().is_some_and(|file| file.path == path);
        let whole = place(&path)
            && parts.eq(shape.parts().iter().copied())
            && own != (shape == Shape::Link)
            && files.iter().all(|file| {
                let signed = file.signer.as_ref();
                place(&file.path)
                    && identified(&file.identity)
                    && file.size <= PROGRAM_BYTES
                    && signed.is_none_or(|by| text::check(&by.name, SIGNER_UNITS).is_ok())
            });
        if whole {
            Ok(Found { path, shape, files })
        } else {
            Err(Invalid::Found)
        }
    }

    /// Where it was found: a link or a batch file, when it is one.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// How it is installed.
    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// The files that take part, what runs first.
    pub fn files(&self) -> &[FoundFile] {
        &self.files
    }
}

/// The folder a grant for one allows, and what of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Folder {
    path: String,
    identity: String,
    files: Vec<String>,
    depth: u8,
}

impl fmt::Debug for Folder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Folder")
            .field("files", &self.files)
            .field("depth", &self.depth)
            .finish_non_exhaustive()
    }
}

impl Folder {
    /// The folder at `path`, of which the names that match one of `files` are read, down to
    /// `depth` folders below it. Refused when any of them is outside its form.
    pub fn new(
        path: String,
        identity: String,
        files: Vec<String>,
        depth: u8,
    ) -> Result<Folder, Invalid> {
        let whole = place(&path)
            && identified(&identity)
            && (1..=PATTERNS).contains(&files.len())
            && files.iter().all(|one| pattern(one))
            && depth <= DEPTH;
        if whole {
            Ok(Folder {
                path,
                identity,
                files,
                depth,
            })
        } else {
            Err(Invalid::Found)
        }
    }

    /// Its path.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Its identity, `volume:index:creation`.
    pub fn identity(&self) -> &str {
        &self.identity
    }

    /// The names that are read: each text, with one `*` at most for any other text.
    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// How many folders below it are read.
    pub fn depth(&self) -> u8 {
        self.depth
    }
}

/// What a grant for one thing remembers of it; of a program, first as the manifest asked for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Thing {
    Program(Program, Found),
    Folder(Folder),
}

/// Whether `path` has the form of a place below a drive, by the path authority's rules for a text:
/// each name one that a list shows, which that of a drive alone is not, and no longer than what
/// Windows opens as it is written.
fn place(path: &str) -> bool {
    path.encode_utf16().count() <= PATH_UNITS
        && native::lexical(path)
        && path
            .split(native::SEPARATOR)
            .skip(1)
            .all(|part| name::shown(part).is_ok())
}

/// Whether `text` is three numbers of 64 bits as they are written, `:` between them, and not all
/// zero, which would be no file's.
fn identified(text: &str) -> bool {
    let parts: Option<Vec<u64>> = text.split(':').map(number).collect();
    parts.is_some_and(|parts| parts.len() == 3 && parts.iter().any(|part| *part != 0))
}

/// The number `text` is, in decimal without a leading zero.
pub(crate) fn number(text: &str) -> Option<u64> {
    let read: u64 = text.parse().ok()?;
    (read.to_string() == text).then_some(read)
}

/// Whether `text` is a name with one `*` at most, which never leaves its folder.
fn pattern(text: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'*');
    (1..=PATTERN_BYTES).contains(&text.len())
        && text.bytes().all(plain)
        && text.matches('*').count() <= 1
        && !text.contains("..")
}

#[cfg(test)]
mod tests;
