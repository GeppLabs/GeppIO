//! The native identity of an object: what the host's `lstat` found it to be, and what an
//! identity chain records of it.
//!
//! In memory it is three numbers. In a chain it is the text `volume:index:creation`, in
//! decimal, and a chain joins those texts with `/`, the object first and the volume root last.
//! A chain is stored (with the remembered project and the list of projects) and compared as
//! text, so an identity has one text only: [`FileId::parse`] refuses every other spelling of the same numbers.

use std::fmt::{self, Write as _};

/// The most bytes the text of an identity takes: three 64-bit numbers of 20 digits at most and
/// the two colons between them.
const TEXT_BYTES: usize = 20 + 1 + 20 + 1 + 20;

/// The native identity of an object: its volume, its index there and when it was created. It
/// changes when a path is replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileId {
    pub volume: u64,
    pub index: u64,
    pub created: u64,
}

impl FileId {
    /// What stands for the identity of an entry that the system gives no access to. It is no
    /// object's: such an entry is never opened, and nothing is compared with it but another
    /// listing of the same name.
    pub const UNTOLD: Self = Self {
        volume: 0,
        index: 0,
        created: 0,
    };

    /// The identity whose text is `text`, if it is one, exactly as [`Self`] writes it.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(':').map(number);
        let id = Self {
            volume: parts.next()??,
            index: parts.next()??,
            created: parts.next()??,
        };
        parts.next().is_none().then_some(id)
    }

    /// The identity of a chain's first object.
    pub fn first_of(chain: &str) -> Option<Self> {
        Self::parse(chain.split('/').next()?)
    }

    /// Whether the volume numbers the object. An index of 0 or of all ones stands for none:
    /// other objects of the volume have the same.
    pub fn is_indexed(self) -> bool {
        self.index != 0 && self.index != u64::MAX
    }

    /// Whether this, found at the name the application itself just gave the file `before`, is
    /// that file: the same volume and index, whatever the creation times.
    ///
    /// The system gives a file that takes a name freed moments before the creation time of the
    /// one that had it, and keeps its index. Without an index ([`Self::is_indexed`]) the whole
    /// identity is compared, although it may not tell the file from one put there moments
    /// later.
    pub fn renamed_from(self, before: Self) -> bool {
        self == before
            || self.is_indexed() && (self.volume, self.index) == (before.volume, before.index)
    }
}

/// The text a chain records: `volume:index:creation`.
impl fmt::Display for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.volume, self.index, self.created)
    }
}

/// A decimal number as it is written: digits alone, with no leading zero.
fn number(text: &str) -> Option<u64> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let plain = digits && (text == "0" || !text.starts_with('0'));
    if plain { text.parse().ok() } else { None }
}

/// The chain of `ids`, the object first, continued by `above`, the chain of the folder that
/// holds the last one (none at a volume root).
pub(super) fn chain(ids: impl ExactSizeIterator<Item = FileId>, above: Option<&str>) -> String {
    let above_bytes = above.map_or(0, str::len);
    let mut text = String::with_capacity(ids.len() * (TEXT_BYTES + 1) + above_bytes);
    for id in ids {
        if !text.is_empty() {
            text.push('/');
        }
        // Writing to a `String` cannot fail.
        let _ = write!(text, "{id}");
    }
    if let Some(above) = above {
        if !text.is_empty() {
            text.push('/');
        }
        text.push_str(above);
    }
    text
}

/// The identity that `chain` has, alone, before `above`, the chain of the folder that holds the
/// object. An identity has one text, so `chain` is then the two of them and nothing besides.
pub(super) fn below(chain: &str, above: &str) -> Option<FileId> {
    FileId::parse(chain.strip_suffix(above)?.strip_suffix('/')?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn id(volume: u64, index: u64, created: u64) -> FileId {
        FileId {
            volume,
            index,
            created,
        }
    }

    /// The text is the one chains have always recorded, at the extremes of each field too, and
    /// it reads back to the same identity.
    #[test]
    fn the_identity_text_reads_back_and_is_unchanged() {
        const MAX: u64 = u64::MAX;
        for (identity, text) in [
            (id(7, 42, 1000), "7:42:1000"),
            (id(0, 0, 0), "0:0:0"),
            (id(u64::from(u32::MAX), 1, 2), "4294967295:1:2"),
            (id(MAX, 0, 0), "18446744073709551615:0:0"),
            (id(0, MAX, 0), "0:18446744073709551615:0"),
            (id(0, 0, MAX), "0:0:18446744073709551615"),
        ] {
            assert_eq!(identity.to_string(), text);
            assert_eq!(FileId::parse(text), Some(identity), "{text}");
        }
        assert_eq!(id(MAX, MAX, MAX).to_string().len(), TEXT_BYTES);
    }

    /// No second spelling of an identity is read, so equal texts and equal identities are the
    /// same thing.
    #[test]
    fn an_identity_has_one_text() {
        for refused in [
            "",
            ":",
            "7",
            "7:42",
            "7:42:",
            ":42:1000",
            "7::1000",
            "7:42:1000:1",
            "+7:42:1000",
            "-7:42:1000",
            "07:42:1000",
            "7:00:1000",
            " 7:42:1000",
            "7:42:1000 ",
            "7:42:1000/7:1:1000",
            "7:42:0x3e8",
            "18446744073709551616:0:0",
        ] {
            assert_eq!(FileId::parse(refused), None, "{refused:?}");
        }
    }

    /// The chain of what a folder holds is one identity and then the folder's whole chain.
    #[test]
    fn what_a_folder_holds_is_one_identity_more() {
        let folder = "7:2:2000/7:1:1000";
        let held = below("7:3:3000/7:2:2000/7:1:1000", folder);
        assert_eq!(held, Some(id(7, 3, 3000)));
        for (refused, folder) in [
            (folder, folder),
            ("7:3:3000", folder),
            ("7:3:3000/7:2:2001/7:1:1000", folder),
            ("7:4:4000/7:3:3000/7:2:2000/7:1:1000", folder),
            ("7:3:30007:2:2000/7:1:1000", folder),
            ("7:3:3000/17:2:2000/7:1:1000", folder),
            ("7:03:3000/7:2:2000/7:1:1000", folder),
            ("/7:2:2000/7:1:1000", folder),
            ("7:3:3000", ""),
        ] {
            assert_eq!(below(refused, folder), None, "{refused:?}");
        }
    }

    #[test]
    fn a_renamed_file_keeps_its_volume_and_its_index() {
        let own = id(7, 3, 3000);
        assert!(own.renamed_from(own), "nothing changed");
        assert!(id(7, 3, 1000).renamed_from(own), "another's creation time");
        assert!(!id(7, 4, 3000).renamed_from(own), "another file");
        assert!(!id(8, 3, 3000).renamed_from(own), "another volume");
        // Without an index only the whole identity tells one file from another.
        for none in [0, u64::MAX] {
            assert!(id(7, none, 3000).renamed_from(id(7, none, 3000)));
            assert!(!id(7, none, 1000).renamed_from(id(7, none, 3000)));
        }
    }

    #[test]
    fn a_chain_starts_with_its_object() {
        let ids = [id(7, 3, 3000), id(7, 2, 2000)];
        let whole = chain(ids.into_iter(), Some("7:1:1000"));
        assert_eq!(whole, "7:3:3000/7:2:2000/7:1:1000");
        assert_eq!(FileId::first_of(&whole), Some(ids[0]));
        assert_eq!(chain(ids.into_iter(), None), "7:3:3000/7:2:2000");
        assert_eq!(chain([].into_iter(), Some("7:1:1000")), "7:1:1000");
        assert_eq!(FileId::first_of(""), None);
        assert_eq!(FileId::first_of("x/7:1:1000"), None);
    }
}
