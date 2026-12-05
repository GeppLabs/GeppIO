//! Identity witnesses: what an observation of a file system object saw, compared later to
//! tell whether it is still the same object in the same state. A read compares the witness of
//! the path with the witness of the handle it reads through, before and after; a write
//! compares the target's witness with the one its caller observed.
pub use geppio_platform::Identity;

/// One observation of an object: its identity (volume, file index, creation time and link
/// count), its attributes, its change time (any change of content or metadata moves it) and
/// its size. Two witnesses are equal when the object did not change between them as far as
/// the system reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Witness {
    pub identity: Identity,
    /// `FILE_ATTRIBUTE_*`.
    pub attributes: u32,
    pub change_time: u64,
    pub size: u64,
}

impl Witness {
    /// The witness of a status the platform read.
    pub fn of(status: &geppio_platform::Status) -> Self {
        Self {
            identity: status.stamp.identity,
            attributes: status.stamp.attributes,
            change_time: status.stamp.change_time,
            size: status.size,
        }
    }

    /// Whether both observations are of the same object, whatever changed in it.
    pub fn same_object(&self, other: &Witness) -> bool {
        same_object(&self.identity, &other.identity)
    }

    /// Whether both observations are of the file with the same index on the same volume,
    /// whatever its creation time. Only for a file this process holds or has just renamed:
    /// renaming a file to a name deleted moments before may give it that file's creation
    /// time (the system's name tunnelling), so [`Witness::same_object`] would see another
    /// object.
    pub fn same_index(&self, other: &Witness) -> bool {
        self.identity.volume_serial == other.identity.volume_serial
            && self.identity.file_index == other.identity.file_index
    }
}

/// Whether two identities name the same object: the same volume, file index and creation
/// time (the creation time guards against an index given again to a new object).
pub fn same_object(a: &Identity, b: &Identity) -> bool {
    a.volume_serial == b.volume_serial
        && a.file_index == b.file_index
        && a.creation_time == b.creation_time
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(index: u64, created: u64, links: u32) -> Identity {
        Identity {
            volume_serial: 7,
            file_index: index,
            creation_time: created,
            links,
        }
    }

    #[test]
    fn witnesses_tell_a_changed_object_from_another_object() {
        let first = Witness {
            identity: identity(1, 10, 1),
            attributes: 0x20,
            change_time: 100,
            size: 5,
        };
        let changed = Witness {
            change_time: 101,
            size: 6,
            ..first
        };
        assert_ne!(first, changed);
        assert!(first.same_object(&changed));
        let linked = Witness {
            identity: identity(1, 10, 2),
            ..first
        };
        assert_ne!(first, linked);
        assert!(first.same_object(&linked));
        // An index reused by a newer object is another object.
        let reused = Witness {
            identity: identity(1, 11, 1),
            ..first
        };
        assert!(!first.same_object(&reused));
        let other_volume = Identity {
            volume_serial: 8,
            ..first.identity
        };
        assert!(!same_object(&first.identity, &other_volume));
        // Its index alone: a creation time given again by the system is the same file.
        assert!(first.same_index(&reused));
        let other = Witness {
            identity: identity(2, 10, 1),
            ..first
        };
        assert!(!first.same_index(&other));
    }
}
