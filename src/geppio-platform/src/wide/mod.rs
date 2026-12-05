//! UTF-16 strings for the wide system functions.

/// A UTF-16 string that ends in exactly one NUL and holds no other: what a wide system
/// function reads up to its terminator. It is built only through the checks below, so a
/// pointer to it always names one complete, terminated string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WideString(Vec<u16>);

/// The verbatim prefix, which makes the wide file functions take a path as written.
const VERBATIM: &str = r"\\?\";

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

#[cfg(test)]
mod tests;
