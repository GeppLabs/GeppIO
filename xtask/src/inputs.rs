//! Reading the real repository: files, the tree and `cargo metadata`. Everything else in
//! this crate works on what these functions return.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::Error;
use crate::tree::Entry;

/// The repository root: the folder above this crate's manifest.
pub fn repository_root() -> PathBuf {
    let manifest_folder = std::env::var_os("CARGO_MANIFEST_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from);
    manifest_folder
        .parent()
        .map_or_else(|| manifest_folder.clone(), Path::to_path_buf)
}

/// The bytes of `relative`, or `None` when it does not exist.
pub fn read_bytes(root: &Path, relative: &str) -> Result<Option<Vec<u8>>, Error> {
    match std::fs::read(root.join(relative)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::io(relative, error)),
    }
}

/// The text of `relative` (invalid UTF-8 replaced), or `None` when it does not exist.
pub fn read_text(root: &Path, relative: &str) -> Result<Option<String>, Error> {
    Ok(read_bytes(root, relative)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

/// `(path, text)` of every file entry `select` accepts.
pub fn read_selected(
    root: &Path,
    entries: &[Entry],
    select: impl Fn(&Entry) -> bool,
) -> Result<Vec<(String, String)>, Error> {
    let mut files = Vec::new();
    for entry in entries
        .iter()
        .filter(|entry| entry.is_file() && select(entry))
    {
        if let Some(text) = read_text(root, &entry.path)? {
            files.push((entry.path.clone(), text));
        }
    }
    Ok(files)
}

pub fn write_text(root: &Path, relative: &str, text: &str) -> Result<(), Error> {
    std::fs::write(root.join(relative), text).map_err(|error| Error::io(relative, error))
}

/// `cargo metadata --format-version 1 --locked` for the workspace at `root`, with the cargo
/// that runs this program.
pub fn cargo_metadata(root: &Path) -> Result<String, Error> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--manifest-path",
        ])
        .arg(root.join("Cargo.toml"))
        .current_dir(root)
        .output()
        .map_err(|error| Error::Cargo(error.to_string()))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(Error::Cargo(detail.trim().to_owned()));
    }
    String::from_utf8(output.stdout).map_err(|_| Error::Metadata("UTF-8 output"))
}
