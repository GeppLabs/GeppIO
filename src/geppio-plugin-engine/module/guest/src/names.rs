//! The names of the members of one value, each with what was learnt of it when it first came. Free
//! of the engine, so that a test of the application's can count its steps.

use std::collections::BTreeMap;

/// The names a value had so far. `K` is the number the engine has for a name, `H` what is held of
/// it, `T` what is known of it.
///
/// A name is found in two ways, neither of which the names that a plugin picks can make slow. The
/// objects of a list mostly have the same names in one order, so the one after the last is tried
/// first; any other is looked for in a tree, whose depth depends on how many there are and not on
/// which. In a table by their hashes, names picked to fall in one place would be passed one by one.
pub struct Names<K, H, T> {
    /// In the order in which they first came.
    known: Vec<(H, T)>,
    places: BTreeMap<K, usize>,
    /// Where in `known` the next is expected.
    next: usize,
}

impl<K, H, T> Default for Names<K, H, T> {
    fn default() -> Self {
        Names {
            known: Vec::new(),
            places: BTreeMap::new(),
            next: 0,
        }
    }
}

impl<K: Ord, H, T: Copy> Names<K, H, T> {
    /// What is known of the name expected next, when `is` says that it came.
    pub fn expected(&mut self, is: impl FnOnce(&H) -> bool) -> Option<T> {
        let (held, known) = self.known.get(self.next)?;
        if !is(held) {
            return None;
        }
        let known = *known;
        self.came(self.next);
        Some(known)
    }

    /// What is known of the name of this number.
    pub fn find(&mut self, number: &K) -> Option<T> {
        let place = *self.places.get(number)?;
        self.came(place);
        self.known.get(place).map(|(_, known)| *known)
    }

    /// Adds a name that [`Names::find`] did not find.
    pub fn add(&mut self, number: K, held: H, known: T) {
        let place = self.known.len();
        self.places.insert(number, place);
        self.known.push((held, known));
        self.came(place);
    }

    /// After the last of all, the first is expected: that of the next object with the same names.
    fn came(&mut self, place: usize) {
        self.next = if place + 1 < self.known.len() {
            place + 1
        } else {
            0
        };
    }
}
