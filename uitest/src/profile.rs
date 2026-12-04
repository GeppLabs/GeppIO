//! Disposable folders directly under the system temp folder, named `geppio-test-*` as the
//! application's test hooks require, removed with their content when dropped.
use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

/// A folder that exists until the value is dropped.
#[derive(Debug)]
pub struct Disposable(PathBuf);

impl Disposable {
    /// A new, empty `geppio-test-ui-<process>-<time>-<n><suffix>` folder; `suffix` is empty
    /// or starts with `-` and holds only letters, digits, `-` and `_`.
    pub fn create(suffix: &str) -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = format!(
            "geppio-test-ui-{}-{nanos}-{}{suffix}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = temp()?.join(name);
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    /// The folder `name` (`geppio-test-…`) directly under the system temp folder, new and
    /// empty: a folder left by an interrupted run of the runner is removed first. A name that
    /// never changes keeps what the application shows of it (a project's name) the same
    /// from run to run; one application runs at a time, so it is never shared.
    pub fn fixed(name: &str) -> io::Result<Self> {
        let path = temp()?.join(name);
        if let Ok(meta) = std::fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(io::Error::other(format!(
                    "{} is not a plain folder; remove it by hand",
                    path.display()
                )));
            }
            std::fs::remove_dir_all(&path)?;
        }
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Disposable {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The system temp folder, resolved, without the extended-length prefix the application's
/// own lexical check does not expect.
fn temp() -> io::Result<PathBuf> {
    let resolved = std::fs::canonicalize(std::env::temp_dir())?;
    let text = resolved.to_string_lossy();
    let plain = text.strip_prefix(r"\\?\").unwrap_or(&text);
    // A drive path only (`C:\…`): a network temp folder would lose its root with the prefix.
    let bytes = plain.as_bytes();
    let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == br":\";
    if drive {
        Ok(PathBuf::from(plain.to_owned()))
    } else {
        Err(io::Error::other(format!(
            "the temp folder {} is not on a drive",
            resolved.display()
        )))
    }
}

/// Writes `files` (relative `/`-separated path and content) inside `root`, creating folders.
pub fn write_files(root: &Path, files: &[(&str, &str)]) -> io::Result<()> {
    for (relative, content) in files {
        let path = relative
            .split('/')
            .fold(root.to_path_buf(), |path, part| path.join(part));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, content)?;
    }
    Ok(())
}
