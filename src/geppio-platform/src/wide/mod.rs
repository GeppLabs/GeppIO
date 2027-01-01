//! UTF-16 strings for the wide system functions, and the rules of the names in them.

/// A UTF-16 string that ends in exactly one NUL and holds no other: what a wide system
/// function reads up to its terminator. It is built only through the checks below, so a
/// pointer to it always names one complete, terminated string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WideString(Vec<u16>);

/// The verbatim prefix, which makes the wide file functions take a path as written.
pub(crate) const VERBATIM: &str = r"\\?\";

#[cfg_attr(not(windows), allow(dead_code))]
impl WideString {
    /// `text` exactly; `None` when it holds a NUL.
    pub(crate) fn new(text: &str) -> Option<Self> {
        if text.contains('\0') {
            return None;
        }
        Some(Self(
            text.encode_utf16().chain(std::iter::once(0)).collect(),
        ))
    }

    /// `text` with every NUL dropped: dialog text, where an interior NUL would end the text
    /// early.
    pub(crate) fn lossy(text: &str) -> Self {
        Self(
            text.encode_utf16()
                .filter(|&unit| unit != 0)
                .chain(std::iter::once(0))
                .collect(),
        )
    }

    /// UTF-16 units without a NUL (a path joined from checked parts); `None` when one is a
    /// NUL.
    pub(crate) fn from_units(units: &[u16]) -> Option<Self> {
        if units.contains(&0) {
            return None;
        }
        let mut buffer = Vec::with_capacity(units.len() + 1);
        buffer.extend_from_slice(units);
        buffer.push(0);
        Some(Self(buffer))
    }

    /// `path` as the wide file functions read it, or `None` when it holds a NUL. A verbatim
    /// path (`\\?\C:\...`, the form the Explorer uses for every call) is used exactly as given,
    /// never prefixed twice. Any other drive path long enough to reach `MAX_PATH` takes the
    /// verbatim prefix, as the standard library does.
    pub(crate) fn path(path: &str) -> Option<Self> {
        if path.contains('\0') {
            return None;
        }
        let bytes = path.as_bytes();
        let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
        let mut wide: Vec<u16> = Vec::with_capacity(path.len() + 5);
        if drive && !path.starts_with(VERBATIM) && path.encode_utf16().count() >= 248 {
            wide.extend(VERBATIM.encode_utf16());
        }
        wide.extend(path.encode_utf16());
        wide.push(0);
        Some(Self(wide))
    }

    /// The units, without the terminator.
    pub(crate) fn units(&self) -> &[u16] {
        // The buffer always ends in its terminator, so it is never empty.
        &self.0[..self.0.len() - 1]
    }

    /// The first unit of the terminated buffer, for a call that reads up to the NUL. The
    /// pointer is valid while `self` is borrowed.
    pub(crate) fn as_ptr(&self) -> *const u16 {
        self.0.as_ptr()
    }

    /// The terminated buffer, given up: for a call that may write into its input
    /// (`CreateProcessW`'s command line), after which the string is not used again.
    pub(crate) fn into_buffer(self) -> Vec<u16> {
        self.0
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
const SEPARATOR: u16 = b'\\' as u16;

/// `parent` + `\` + `child` (no doubled separator after a volume root).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn joined(parent: &[u16], child: &[u16]) -> Vec<u16> {
    let mut out = parent.to_vec();
    if out.last() != Some(&SEPARATOR) {
        out.push(SEPARATOR);
    }
    out.extend_from_slice(child);
    out
}

/// One bare component: not empty, no NUL, separator, `:`, `.` or `..`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn bare(name: &[u16]) -> bool {
    let dot = u16::from(b'.');
    !name.is_empty()
        && !name
            .iter()
            .any(|&u| u == 0 || u == SEPARATOR || u == u16::from(b'/') || u == u16::from(b':'))
        && name != [dot]
        && name != [dot, dot]
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CompareStringOrdinal(
        first: *const u16,
        first_length: i32,
        second: *const u16,
        second_length: i32,
        ignore_case: i32,
    ) -> i32;
}

/// `CompareStringOrdinal`'s answer for equal strings (`CSTR_EQUAL`); 0 is a failure.
#[cfg(windows)]
const CSTR_EQUAL: i32 = 2;

/// Whether two UTF-16 names are the same for the file system: the system's ordinal comparison
/// ignoring case (`CompareStringOrdinal`, the case mapping names compare by), on the raw units,
/// so an unpaired surrogate is never merged with another.
#[cfg(windows)]
pub(crate) fn same_name(a: &[u16], b: &[u16]) -> bool {
    let (Ok(a_length), Ok(b_length)) = (i32::try_from(a.len()), i32::try_from(b.len())) else {
        return false;
    };
    // SAFETY: both slices are live for the call and each length is its exact number of UTF-16
    // units, so the call reads no terminator and nothing past them; TRUE ignores case.
    let order = unsafe { CompareStringOrdinal(a.as_ptr(), a_length, b.as_ptr(), b_length, 1) };
    order == CSTR_EQUAL
}

/// Off Windows no name is compared for a system call: only equal ones are the same.
#[cfg(not(windows))]
pub(crate) fn same_name(a: &[u16], b: &[u16]) -> bool {
    a == b
}

#[cfg(test)]
mod tests;
