//! What the system's answer holds: one record per entry of the folder
//! (`FILE_ID_BOTH_DIR_INFO`). A pure function over its bytes, in safe code: every length is
//! checked against its own record, and an answer that breaks a rule is refused from there on.
use crate::answer::{record_at, u32_at, u64_at, units};
use crate::identity::QueryFailed;

/// The bytes each record starts at a multiple of.
pub(super) const ALIGN: usize = 8;

// Where a record holds each value, in bytes from its start. The times, the sizes and the short
// name between them are not read: a file system may bring them up to date late.
/// `FileAttributes`.
const ATTRIBUTES: usize = 56;
/// `FileNameLength`, in bytes.
const NAME_LENGTH: usize = 60;
/// `FileId`.
const FILE_ID: usize = 96;
/// `FileName`, up to its length: it has no terminator.
const NAME: usize = 104;

/// One entry as its folder names it.
pub(super) struct Entry<'a> {
    /// The bytes of its name, two for each unit.
    name: &'a [u8],
    /// `FILE_ATTRIBUTE_*`, as the folder has them.
    pub(super) attributes: u32,
    /// Its 64-bit index on the volume, as the folder has it.
    pub(super) file_index: u64,
}

impl<'a> Entry<'a> {
    /// The entry in `record`; `None` when its name is empty, has half a unit or is not all in
    /// the record.
    fn read(record: &'a [u8]) -> Option<Self> {
        let length = usize::try_from(u32_at(record, NAME_LENGTH)?).ok()?;
        let name = record.get(NAME..)?.get(..length)?;
        if name.is_empty() || !length.is_multiple_of(2) {
            return None;
        }
        Some(Self {
            name,
            attributes: u32_at(record, ATTRIBUTES)?,
            file_index: u64_at(record, FILE_ID)?,
        })
    }

    /// Its name in UTF-16 units, as they came: the name of a file system of another program
    /// may hold anything.
    pub(super) fn units(&self) -> impl Iterator<Item = u16> {
        units(self.name)
    }

    /// Whether it is `.` or `..`: the folder itself or the one above it.
    fn is_dots(&self) -> bool {
        self.name.len() <= 4 && self.units().all(|unit| unit == u16::from(b'.'))
    }
}

/// The first entry of `answer` from the record at `at` on, `.` and `..` passed over, with
/// where the record after it starts. `Ok(None)` when no entry is left; [`QueryFailed`] when a
/// record is not what one can be.
pub(super) fn entry_from(
    answer: &[u8],
    mut at: usize,
) -> Result<Option<(Entry<'_>, Option<usize>)>, QueryFailed> {
    loop {
        let record = record_at(answer, at, ALIGN).ok_or(QueryFailed::Other)?;
        let entry = Entry::read(record.bytes).ok_or(QueryFailed::Other)?;
        if !entry.is_dots() {
            return Ok(Some((entry, record.next)));
        }
        let Some(next) = record.next else {
            return Ok(None);
        };
        at = next;
    }
}
