//! Names as the system enumerates them ([`ListedName`]) and their length in UTF-16 units
//! ([`units`]), the unit of every name and path limit.

/// A listed name as the system enumerated it. Windows names are UTF-16 and may hold an
/// unpaired surrogate, which no `String` can; such a name is only known as invalid, and no
/// rule accepts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListedName {
    /// A well-formed name.
    Text(String),
    /// A name with an unpaired surrogate.
    Invalid,
}

impl ListedName {
    /// Decodes an enumerated UTF-16 name.
    pub fn from_utf16(units: &[u16]) -> Self {
        String::from_utf16(units).map_or(ListedName::Invalid, ListedName::Text)
    }

    /// Decodes a name the system gave (UTF-16 on Windows, so an unpaired surrogate is kept
    /// as invalid).
    pub fn from_os(name: &std::ffi::OsStr) -> Self {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt as _;
            Self::from_utf16(&name.encode_wide().collect::<Vec<u16>>())
        }
        #[cfg(not(windows))]
        {
            name.to_str().map_or(ListedName::Invalid, |text| {
                ListedName::Text(text.to_owned())
            })
        }
    }

    /// The well-formed text, if any.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            ListedName::Text(text) => Some(text),
            ListedName::Invalid => None,
        }
    }
}

/// The length of `text` in UTF-16 units.
pub fn units(text: &str) -> usize {
    text.encode_utf16().count()
}
