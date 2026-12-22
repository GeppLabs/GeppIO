//! The name of a listed entry, held once: the grant, the session, the session's copies and the
//! rows on screen share it.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

/// An entry's own name; empty only for the root of a volume, which has none. It reads as a
/// `str`; a copy of it copies a reference. How the text is kept is this module's alone.
#[derive(Clone, PartialEq, Eq)]
pub struct EntryName(Arc<str>);

impl EntryName {
    /// The name's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name's text as whoever draws it may keep it, without a copy.
    pub fn shared(&self) -> Arc<str> {
        self.0.clone()
    }
}

impl Deref for EntryName {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<&str> for EntryName {
    fn from(name: &str) -> Self {
        Self(name.into())
    }
}

impl From<String> for EntryName {
    fn from(name: String) -> Self {
        Self(name.into())
    }
}

impl PartialEq<str> for EntryName {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for EntryName {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for EntryName {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}

impl fmt::Display for EntryName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// As the text's: a failed comparison shows the name alone.
impl fmt::Debug for EntryName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_reads_as_its_text_and_its_copies_share_it() {
        let (name, owned) = (EntryName::from("main.rs"), "main.rs".to_owned());
        assert!(name == "main.rs" && name == *"main.rs" && name == owned);
        assert!(name != "main.r" && name != "Main.rs");
        assert_eq!(name, EntryName::from(owned));
        assert_eq!((name.len(), name.to_string()), (7, "main.rs".to_owned()));
        assert_eq!(format!("{name:?}"), "\"main.rs\"");
        assert!(EntryName::from("").is_empty());
        let copy = name.clone();
        assert!(std::ptr::eq(name.as_str(), copy.as_str()), "one text");
        assert!(std::ptr::eq(name.as_str(), &*name.shared()));
    }
}
