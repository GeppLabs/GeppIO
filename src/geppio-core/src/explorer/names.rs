//! What was heard about the entries of a folder that another program may have changed: a few
//! names, until the folder is looked at ([`super::DirectoryStore::look`]).

use std::fmt;

use super::Listed;

/// The names kept for a folder between two looks. A program that touches more entries at once
/// moves the folder's time as well, so more names would tell nothing.
pub const NAMES: usize = 16;

/// What was heard about the entries of one folder since it was last looked at: up to [`NAMES`]
/// names, each with the last thing said of it, else that there were more. It is a hint, which can
/// only ask for a listing. No name leaves here, not even to a log.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Names {
    /// Each name, and whether an entry has it now.
    said: Vec<(String, bool)>,
    more: bool,
}

impl Names {
    /// The entry `name` came, or went (`there` is `false`).
    pub fn hear(&mut self, name: &str, there: bool) {
        if self.more {
            return;
        }
        if let Some((_, last)) = self.said.iter_mut().find(|(own, _)| own == name) {
            *last = there;
        } else if self.said.len() < NAMES {
            self.said.push((name.to_owned(), there));
        } else {
            (self.said, self.more) = (Vec::new(), true);
        }
    }

    /// `later` was heard after these.
    pub fn extend(&mut self, later: Names) {
        for (name, there) in later.said {
            self.hear(&name, there);
        }
        if later.more {
            (self.said, self.more) = (Vec::new(), true);
        }
    }

    /// Whether `listed` can be what the folder holds after all that was heard.
    pub(super) fn agree(&self, listed: &Listed) -> bool {
        !self.more && (self.said.iter()).all(|(name, there)| listed.has(name) == *there)
    }
}

impl fmt::Debug for Names {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (said, more) = (self.said.len(), self.more);
        write!(f, "Names({said}, more: {more})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name that a watch reported may be one that the person may not see.
    #[test]
    fn no_name_is_printed() {
        let mut names = Names::default();
        names.hear("secret.txt", true);
        assert_eq!(format!("{names:?}"), "Names(1, more: false)");
        (0..=NAMES).for_each(|n| names.hear(&format!("secret-{n}"), false));
        assert_eq!(format!("{names:?}"), "Names(0, more: true)");
    }
}
