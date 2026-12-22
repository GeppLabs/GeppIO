//! Reading the real repository: files, the tree and `cargo metadata`. Everything else in
//! this crate works on what these functions return.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::Error;
use crate::sibling::{self, Folder};
use crate::tree::{self, Entry};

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

/// The entries under GeppUI's libraries ([`sibling::SOURCES`]), with their paths from `root`,
/// the ones the walk skips included (`check policy` refuses them); none when that folder does
/// not exist.
pub fn library_entries(root: &Path) -> Result<Vec<Entry>, Error> {
    let folder = root.join(sibling::SOURCES);
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let mut entries = tree::walk_with_skipped(&folder)?;
    for entry in &mut entries {
        entry.path = format!("{}{}", sibling::SOURCES, entry.path);
    }
    Ok(entries)
}

/// Which of `../GeppUI/src` and the libraries' folders are symbolic links (or other reparse
/// points), read without following them.
pub fn sibling_links(root: &Path) -> Result<Vec<String>, Error> {
    let sources = sibling::SOURCES.trim_end_matches('/');
    let folders = std::iter::once(sources).chain(sibling::LIBRARIES.iter().map(|(_, f)| *f));
    let mut links = Vec::new();
    for folder in folders {
        match std::fs::symlink_metadata(root.join(folder)) {
            Ok(metadata) if metadata.file_type().is_symlink() => links.push(folder.to_owned()),
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(Error::io(folder, error)),
        }
    }
    Ok(links)
}

/// What [`sibling::FOLDER`] is: missing, a link, not the top folder of a Git repository, or
/// a repository with its `HEAD`, its uncommitted changes and the files Git is told not to
/// compare, as Git reads them there.
pub fn sibling_folder(root: &Path) -> Result<Folder, Error> {
    let folder = root.join(sibling::FOLDER);
    match std::fs::symlink_metadata(&folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Folder::Missing),
        Err(error) => return Err(Error::io(sibling::FOLDER, error)),
        Ok(metadata) if metadata.file_type().is_symlink() => return Ok(Folder::Link),
        Ok(metadata) if !metadata.is_dir() => {
            return Ok(Folder::NotRepository("it is a file".to_owned()));
        }
        Ok(_) => {}
    }
    match git(&folder, &["rev-parse", "--show-cdup"])? {
        Err(reason) => return Ok(Folder::NotRepository(reason)),
        Ok(up) if !up.trim().is_empty() => {
            return Ok(Folder::NotRepository(
                "it is a folder inside another repository".to_owned(),
            ));
        }
        Ok(_) => {}
    }
    let head = git(&folder, &["rev-parse", "--verify", "--quiet", "HEAD"])?
        .ok()
        .map(|head| head.trim().to_owned());
    let changes = match git(
        &folder,
        &["status", "--porcelain", "--untracked-files=normal"],
    )? {
        Ok(status) => status.lines().map(str::to_owned).collect(),
        Err(reason) => return Ok(Folder::NotRepository(reason)),
    };
    // `git ls-files -v` tags a file marked assume-unchanged with a lowercase letter and one
    // marked skip-worktree with `S`.
    let marked = match git(&folder, &["ls-files", "-v"])? {
        Ok(listing) => listing
            .lines()
            .filter(|line| {
                line.chars()
                    .next()
                    .is_some_and(|tag| tag.is_ascii_lowercase() || tag == 'S')
            })
            .map(|line| line.get(2..).unwrap_or(line).to_owned())
            .collect(),
        Err(reason) => return Ok(Folder::NotRepository(reason)),
    };
    Ok(Folder::Repository {
        head,
        changes,
        marked,
    })
}

/// Git's options for every read of [`sibling::FOLDER`]: objects as they are (no replacement)
/// and no file system monitor or untracked cache, whose answers come from outside Git's own
/// comparison (and a monitor is a program the repository's configuration names).
const GIT_OPTIONS: [&str; 5] = [
    "--no-replace-objects",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.untrackedCache=false",
];

/// Runs Git with `args` in `folder`: `Ok(Ok(output))` when it succeeds, `Ok(Err(reason))`,
/// Git's first line of error, when it fails. It runs with [`GIT_OPTIONS`], without any `GIT_`
/// variable of this process's environment (one of an enclosing Git command would point it
/// elsewhere or change what it reads) and without optional locks, so it writes nothing there.
fn git(folder: &Path, args: &[&str]) -> Result<Result<String, String>, Error> {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(&name);
        }
    }
    let output = command
        .args(GIT_OPTIONS)
        .args(args)
        .current_dir(folder)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .map_err(|source| Error::Spawn {
            program: "git",
            source,
        })?;
    if output.status.success() {
        return Ok(Ok(String::from_utf8_lossy(&output.stdout).into_owned()));
    }
    let detail = String::from_utf8_lossy(&output.stderr);
    let reason = detail
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Git failed without a message");
    Ok(Err(reason.to_owned()))
}
