//! Helpers the modules' tests share.

/// A disposable folder under the canonical temp folder. A junction made inside is unlinked
/// with `rmdir` (never a recursive delete through it) before the folder itself is removed; if
/// one cannot be unlinked, everything is left in place.
#[cfg(windows)]
pub(crate) struct Scratch {
    pub(crate) root: std::path::PathBuf,
    junctions: Vec<std::path::PathBuf>,
}

#[cfg(windows)]
impl Scratch {
    pub(crate) fn new(tag: &str) -> Self {
        let unique = format!(
            "geppio-platform-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let root = std::fs::canonicalize(std::env::temp_dir())
            .expect("temp")
            .join(unique);
        std::fs::create_dir(&root).expect("scratch");
        Self {
            root,
            junctions: Vec::new(),
        }
    }

    /// The scratch folder's own path (canonical paths already carry the verbatim prefix).
    pub(crate) fn folder(&self) -> String {
        self.root.to_str().expect("unicode").to_owned()
    }

    /// The verbatim spelling of a child.
    pub(crate) fn path(&self, name: &str) -> String {
        self.root.join(name).to_str().expect("unicode").to_owned()
    }

    /// The plain drive spelling of a child (without the verbatim prefix).
    pub(crate) fn plain(&self, name: &str) -> String {
        let text = self.path(name);
        text.strip_prefix(r"\\?\")
            .map(str::to_owned)
            .unwrap_or(text)
    }

    /// Removes the junction `link` (relative to the scratch folder) with `rmdir`; whether it
    /// is gone.
    pub(crate) fn unlink(&mut self, link: &str) -> bool {
        let path = self.root.join(link);
        let _ = std::process::Command::new("cmd")
            .args(["/c", "rmdir"])
            .arg(self.plain(link))
            .status();
        let gone = std::fs::symlink_metadata(&path).is_err();
        if gone {
            self.junctions.retain(|junction| junction != &path);
        }
        gone
    }

    /// `mklink /J link target`, both relative to the scratch folder.
    pub(crate) fn junction(&mut self, link: &str, target: &str) -> bool {
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(self.plain(link))
            .arg(self.plain(target))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if made {
            self.junctions.push(self.root.join(link));
        }
        made
    }

    /// Makes the empty folder `folder` a junction to `target`, both relative to the scratch
    /// folder, in its place, as another program can: it stays the same object of the volume.
    /// While the handle that this returns is open, a listing of the folder it is in can still
    /// call it a folder.
    pub(crate) fn junction_in_place(
        &mut self,
        folder: &str,
        target: &str,
    ) -> std::os::windows::io::OwnedHandle {
        use crate::identity::windows::{SHARE_ALL, open_as_itself};
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
        let path = crate::wide::WideString::path(&self.path(folder)).expect("a path");
        let made = open_as_itself(&path, GENERIC_WRITE, SHARE_ALL).expect("the folder");
        // `REPARSE_DATA_BUFFER`: the tag, the length of what follows its first 8 bytes, where
        // the target's name starts and its length, the same for a name to show (none), and the
        // two names, each with its terminator.
        let name = format!(r"\??\{}", self.plain(target));
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let length = u16::try_from(name.len()).expect("a short path");
        let mut data = IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes().to_vec();
        for number in [length + 12, 0, 0, length, length + 2, 0] {
            data.extend(number.to_le_bytes());
        }
        data.extend(name);
        data.extend([0; 4]);
        assert!(
            set_link(&made, &data),
            "a junction in the place of {folder}"
        );
        self.junctions.push(self.root.join(folder));
        made
    }

    /// Gives the empty folder `folder`, relative to the scratch folder, a reparse point that names
    /// no other object, of no program's.
    pub(crate) fn mark_in_place(&self, folder: &str) {
        use crate::identity::windows::{SHARE_ALL, open_as_itself};
        const GENERIC_WRITE: u32 = 0x4000_0000;
        let path = crate::wide::WideString::path(&self.path(folder)).expect("a path");
        let made = open_as_itself(&path, GENERIC_WRITE, SHARE_ALL).expect("the folder");
        // `REPARSE_GUID_DATA_BUFFER`: a tag that is not the system's, the length of what follows
        // the owner's id, the id and that.
        let mut data = 0x0000_4747_u32.to_le_bytes().to_vec();
        data.extend([4, 0, 0, 0]);
        data.extend([0x47; 16]);
        data.extend([1; 4]);
        assert!(set_link(&made, &data), "a mark on {folder}");
    }

    /// Makes the file `file`, relative to the scratch folder, a link in its place: it stays the
    /// same object of the volume. It is a link of the system's Linux programs, which needs no
    /// right that a symbolic one does and which Windows itself does not know how to follow.
    pub(crate) fn link_in_place(&self, file: &str) {
        use crate::identity::windows::{SHARE_ALL, open_as_itself};
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        const IO_REPARSE_TAG_LX_SYMLINK: u32 = 0xA000_001D;
        let path = crate::wide::WideString::path(&self.path(file)).expect("a path");
        let made = open_as_itself(&path, FILE_WRITE_ATTRIBUTES, SHARE_ALL).expect("the file");
        // The tag, the length of what follows its first 8 bytes, the version of what follows and
        // the target.
        let target = b"elsewhere.txt";
        let length = u16::try_from(4 + target.len()).expect("a short path");
        let mut data = IO_REPARSE_TAG_LX_SYMLINK.to_le_bytes().to_vec();
        data.extend(length.to_le_bytes());
        data.extend([0, 0, 2, 0, 0, 0]);
        data.extend(target);
        assert!(set_link(&made, &data), "a link in the place of {file}");
    }
}

/// Makes the open object a link by `data`, a `REPARSE_DATA_BUFFER`; whether it did.
#[cfg(windows)]
fn set_link(object: &std::os::windows::io::OwnedHandle, data: &[u8]) -> bool {
    use std::os::windows::io::AsRawHandle as _;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    let mut written = 0;
    // SAFETY: the handle is open for the call, which reads `data`, a live buffer of the size
    // passed; it has no answer to write but the count, to a live local, and returns when it
    // is done.
    let set = unsafe {
        DeviceIoControl(
            object.as_raw_handle(),
            FSCTL_SET_REPARSE_POINT,
            data.as_ptr().cast(),
            data.len() as u32,
            core::ptr::null_mut(),
            0,
            &mut written,
            core::ptr::null_mut(),
        )
    };
    set != 0
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeviceIoControl(
        device: *mut core::ffi::c_void,
        code: u32,
        input: *const core::ffi::c_void,
        input_size: u32,
        output: *mut core::ffi::c_void,
        output_size: u32,
        written: *mut u32,
        overlapped: *mut core::ffi::c_void,
    ) -> i32;
}

#[cfg(windows)]
impl Drop for Scratch {
    fn drop(&mut self) {
        for link in self.junctions.drain(..) {
            let text = link.to_str().unwrap_or_default();
            let plain = text.strip_prefix(r"\\?\").unwrap_or(text).to_owned();
            let _ = std::process::Command::new("cmd")
                .args(["/c", "rmdir"])
                .arg(plain)
                .status();
            if std::fs::symlink_metadata(&link).is_ok() {
                // The junction is still there: leave everything rather than recurse.
                return;
            }
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Marks what is at `path` as not plainly on the volume, as a program that keeps the content
/// elsewhere does.
#[cfg(windows)]
pub(crate) fn set_offline(path: &str) {
    let marked = std::process::Command::new(system32("attrib.exe"))
        .args(["+O", path])
        .status();
    assert!(marked.is_ok_and(|status| status.success()), "attrib");
}

/// `%SystemRoot%\System32\<name>`.
#[cfg(windows)]
pub(crate) fn system32(name: &str) -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
    format!(r"{}\System32\{name}", root.trim_end_matches('\\'))
}

/// The test process's environment without the hidden `=C:` drive variables, which an
/// environment block refuses.
#[cfg(windows)]
pub(crate) fn host_environment() -> Vec<(String, String)> {
    std::env::vars()
        .filter(|(k, _)| !k.starts_with('='))
        .collect()
}

/// The temp folder as a plain drive path, a working directory for a child.
#[cfg(windows)]
pub(crate) fn temp_folder() -> String {
    let directory = std::env::temp_dir();
    directory
        .to_str()
        .expect("unicode")
        .trim_end_matches('\\')
        .to_owned()
}
