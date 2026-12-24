//! What the system's answer holds: one record per change, each with a name that any program may
//! have chosen. The bytes are read as data, in safe code, by the walk that every such answer
//! goes through ([`crate::answer`]), and a name leaves this module only as Unicode text that is
//! a path below the watched folder. An answer that breaks any of these rules is refused whole
//! ([`read`]), never read in part: what it held is then not known, and the caller is told so.
use crate::answer::{record_at, u32_at, units};
use crate::wide::same_name;

/// Where a record (`FILE_NOTIFY_INFORMATION`) has its values, after the distance to the next
/// one: the action, the length of the name in bytes and the name.
const ACTION: usize = 4;
const NAME_LENGTH: usize = 8;
const NAME: usize = 12;
/// Every record starts at a multiple of this many bytes.
const ALIGN: usize = 4;
/// The longest name of one file or folder, in UTF-16 units.
const PART_UNITS: usize = 255;
/// The longest path of the system, in UTF-16 units.
const PATH_UNITS: usize = 32_767;

/// What happened to a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// It appeared: created, or moved in from another folder.
    Added,
    /// It is gone: deleted, moved to another folder, or replaced by a rename over it.
    Removed,
    /// Its content or size changed; for a folder, something directly inside it was added, removed
    /// or renamed.
    Modified,
    /// It was renamed in its folder: this is the name it had. The name it has now comes as
    /// [`What::RenamedTo`], usually next, but not always in the same answer.
    RenamedFrom,
    /// It was renamed in its folder: this is the name it has now.
    RenamedTo,
}

impl What {
    /// `FILE_ACTION_*`.
    fn of(action: u32) -> Option<Self> {
        Some(match action {
            1 => Self::Added,
            2 => Self::Removed,
            3 => Self::Modified,
            4 => Self::RenamedFrom,
            5 => Self::RenamedTo,
            _ => return None,
        })
    }
}

/// One reported change.
#[derive(Clone, Copy)]
pub struct Change<'a> {
    /// What happened to the name.
    pub what: What,
    /// A path below the watched folder, with `\` between its parts: a hint, never an authority.
    /// It is one only when it is joined to a verbatim path (`\\?\...`): in a plain one a name
    /// such as `NUL`, which any program can give a file, leads to a device.
    pub path: &'a str,
}

/// Whether two paths below one folder, with `\` between their parts, are the same for the file
/// system, which compares names without regard to letter case. A short name is another name of
/// its file: no comparison of names can tell that.
pub fn same_path(a: &str, b: &str) -> bool {
    // Most paths are ASCII, whose letters need no table of the system's: compared in place.
    if a.is_ascii() && b.is_ascii() {
        return if cfg!(windows) {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        };
    }
    // Names compare unit by unit, so two of different lengths are never the same.
    if a.encode_utf16().count() != b.encode_utf16().count() {
        return false;
    }
    let units = |path: &str| path.encode_utf16().collect::<Vec<u16>>();
    same_name(&units(a), &units(b))
}

/// The changes of one answer, in the order the system reported them; never empty. It has no
/// `Debug` form on purpose: the names can come from a folder that the person may not list, so
/// they are not for a log.
pub struct Changes {
    /// The paths, one after the other.
    paths: String,
    /// Each change, with where its path ends in `paths`.
    ends: Vec<(What, usize)>,
}

impl Changes {
    /// Each change, in that order.
    pub fn iter(&self) -> impl Iterator<Item = Change<'_>> {
        let mut start = 0;
        self.ends.iter().map(move |&(what, end)| {
            let path = &self.paths[start..end];
            start = end;
            Change { what, path }
        })
    }

    /// Adds a change whose path is `units`; `None` when they are not a path below a folder.
    fn push(&mut self, what: What, units: impl Iterator<Item = u16>) -> Option<()> {
        let start = self.paths.len();
        for character in char::decode_utf16(units) {
            self.paths.push(character.ok()?);
        }
        below(&self.paths[start..]).then(|| self.ends.push((what, self.paths.len())))
    }
}

/// The changes in the first `bytes` bytes of `buffer`, as many as the system says it wrote;
/// `None` when there are none (the system had more than the buffer holds, and gave up all of
/// them) or when anything in them is not what a record can be.
pub(super) fn read(buffer: &[u8], bytes: usize) -> Option<Changes> {
    let answer = buffer.get(..bytes)?;
    let mut changes = Changes {
        paths: String::with_capacity(answer.len() / 2),
        ends: Vec::new(),
    };
    let mut at = Some(0);
    while let Some(start) = at {
        let record = record_at(answer, start, ALIGN)?;
        let length = usize::try_from(u32_at(record.bytes, NAME_LENGTH)?).ok()?;
        let name = record.bytes.get(NAME..)?.get(..length)?;
        // After a name comes padding at most: where another header would fit, there is a change
        // that would be passed over in silence.
        let ends = record.bytes.len() - NAME - length < NAME;
        if !length.is_multiple_of(2) || length / 2 > PATH_UNITS || !ends {
            return None;
        }
        changes.push(What::of(u32_at(record.bytes, ACTION)?)?, units(name))?;
        at = record.next;
    }
    Some(changes)
}

/// Whether `path` leads below a folder and nowhere else: parts between `\`, none of them empty,
/// `.` or `..` or longer than a name can be, and no other separator, stream colon, terminator
/// or control character. So it takes no part that [`crate::wide::bare`] refuses.
fn below(path: &str) -> bool {
    path.split('\\').all(|part| {
        !matches!(part, "" | "." | "..")
            && part.encode_utf16().count() <= PART_UNITS
            && !part.chars().any(|c| c < ' ' || matches!(c, '/' | ':'))
    })
}

#[cfg(test)]
mod tests;
