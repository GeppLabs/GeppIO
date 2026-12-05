//! The files of portable compositions: the rule for a picked path, an exported recipe
//! written once and read back through the same handle, and a picked recipe read bounded
//! from a plain regular file; and a layout file picked in Settings, read bounded. Callers
//! run these off the UI thread.
//!
//! Every system call receives the verbatim spelling of the picked path ([`system`]), so the
//! system takes each component as written: a name such as `con .geppio-layout.json` is an
//! ordinary file here, never a device.
use std::path::{Path, PathBuf};

use geppio_core::workbench::portable::{PortableLayout, parse_portable_text};

use crate::i18n::Msg;

/// The spelling the system receives for `path`: the verbatim form of a drive path
/// ([`crate::host_fs::verbatim`]) or of a network path (`\\?\UNC\server\share\…`); `None` for
/// any other form, which is then not reached at all.
fn system(path: &Path) -> Option<PathBuf> {
    let text = path.to_str()?;
    if let Some(network) = text.strip_prefix(r"\\") {
        if network.starts_with(['?', '.']) {
            return None;
        }
        return Some(PathBuf::from(format!(r"\\?\UNC\{network}")));
    }
    crate::host_fs::verbatim(text).ok().map(PathBuf::from)
}

/// The rule for one component of a picked path: a name shown as it exists
/// (`geppio_fs::name::shown`).
pub fn safe_file_name(name: &str) -> bool {
    geppio_fs::name::shown(name).is_ok()
}

/// A picked `.geppio-layout.json` path that is accepted: valid UTF-16
/// (no lone surrogates), absolute on a drive, every component safe, the name ending in the
/// extension.
pub fn selected_path(path: &Path) -> bool {
    let Some(text) = path.to_str() else {
        return false;
    };
    let bytes = text.as_bytes();
    let drive =
        bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    let name = path.file_name().and_then(|n| n.to_str());
    drive
        && text.len() <= 8192
        && !text.contains("\\\\")
        && text[3..].split('\\').all(safe_file_name)
        && name.is_some_and(|n| n.to_lowercase().ends_with(".geppio-layout.json"))
}

/// No component of `path` (nor `path`) is a link or junction, and its canonical form is the
/// same path (`inspectExplorerPath`). Each folder is reached by its verbatim spelling; the
/// prefix is dropped only for the comparison.
fn plain_chain(path: &Path) -> bool {
    let mut current = Some(path);
    while let Some(p) = current {
        match system(p).map(std::fs::symlink_metadata) {
            Some(Ok(meta)) if !meta.file_type().is_symlink() => {}
            _ => return false,
        }
        current = p.parent().filter(|parent| !parent.as_os_str().is_empty());
    }
    let canonical = system(path).map(std::fs::canonicalize);
    let (Some(Ok(canonical)), Some(text)) = (canonical, path.to_str()) else {
        return false;
    };
    let Some(canonical) = canonical.to_str() else {
        return false;
    };
    let canonical = canonical.strip_prefix(r"\\?\").unwrap_or(canonical);
    canonical.to_lowercase() == text.to_lowercase()
}

/// A file's identity as far as stable std exposes it:
/// creation time, last write time and size.
#[cfg(windows)]
fn identity(meta: &std::fs::Metadata) -> (u64, u64, u64) {
    use std::os::windows::fs::MetadataExt as _;
    (
        meta.creation_time(),
        meta.last_write_time(),
        meta.file_size(),
    )
}
#[cfg(not(windows))]
fn identity(meta: &std::fs::Metadata) -> (u64, u64, u64) {
    use std::os::unix::fs::MetadataExt as _;
    (meta.dev(), meta.ino(), meta.size())
}

/// Read access that lets others read but neither write, rename nor delete while we hold it.
fn exclusive(options: &mut std::fs::OpenOptions) -> &mut std::fs::OpenOptions {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        options.share_mode(0x1); // FILE_SHARE_READ
    }
    options
}

/// Outcome of writing an exported recipe.
#[derive(Debug, PartialEq, Eq)]
pub enum ExportOutcome {
    Written,
    Exists,
    /// The file was created but could not be confirmed.
    Unconfirmed,
    Failed,
}

/// Creates the picked file only if it does not exist, writes, flushes and reads it back through
/// the same handle, then confirms the path still names that file (`exportLayoutFile`). The new
/// file's name must be one the application may create (`geppio_fs::name::created`); the folder
/// the system's dialog chose exists and follows the shown rule ([`selected_path`]). A file this
/// call created is never removed: its state is reported.
pub fn write_export(path: &Path, content: &str) -> ExportOutcome {
    use std::io::{Read as _, Seek as _, Write as _};
    let creatable = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| geppio_fs::name::created(name).is_ok());
    let (Some(parent), Some(target), true) = (path.parent(), system(path), creatable) else {
        return ExportOutcome::Failed;
    };
    if !plain_chain(parent) {
        return ExportOutcome::Failed;
    }
    // `create_new` is atomic and never follows an existing link at the leaf.
    let mut file = match exclusive(
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true),
    )
    .open(&target)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return ExportOutcome::Exists,
        Err(_) => return ExportOutcome::Failed,
    };
    let confirmed = (|| -> std::io::Result<bool> {
        if !file.metadata()?.is_file() || !plain_chain(parent) {
            return Ok(false);
        }
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        file.seek(std::io::SeekFrom::Start(0))?;
        let max = geppio_fs::limits::COMPOSITION as u64;
        let mut back = Vec::new();
        (&file).take(max + 1).read_to_end(&mut back)?;
        let written = identity(&file.metadata()?);
        drop(file);
        Ok(back == content.as_bytes()
            && plain_chain(path)
            && std::fs::symlink_metadata(&target)
                .is_ok_and(|m| m.is_file() && identity(&m) == written))
    })();
    match confirmed {
        Ok(true) => ExportOutcome::Written,
        _ => ExportOutcome::Unconfirmed,
    }
}

/// Reads a picked recipe (`importLayoutFile`): the path rules, then a regular file of at most
/// 64 KiB read through one handle whose identity matches the checked path before and after
/// the read, UTF-8 with one leading BOM removed.
pub fn read_recipe(path: &Path) -> Result<PortableLayout, Msg> {
    use std::io::Read as _;
    if !selected_path(path) {
        return Err(Msg::CompositionsPickLayoutFile);
    }
    const UNREADABLE: Msg = Msg::CompositionsFileUnreadable;
    let max = geppio_fs::limits::COMPOSITION as u64;
    let target = system(path).ok_or(UNREADABLE)?;
    let checked = std::fs::symlink_metadata(&target).map_err(|_| UNREADABLE)?;
    if !checked.is_file()
        || checked.file_type().is_symlink()
        || checked.len() > max
        || !plain_chain(path)
    {
        return Err(UNREADABLE);
    }
    let file = exclusive(std::fs::OpenOptions::new().read(true))
        .open(&target)
        .map_err(|_| UNREADABLE)?;
    let opened = file.metadata().map_err(|_| UNREADABLE)?;
    if !opened.is_file() || opened.len() > max || identity(&opened) != identity(&checked) {
        return Err(UNREADABLE);
    }
    let mut bytes = Vec::new();
    (&file)
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    let after = std::fs::symlink_metadata(&target).map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 > max || identity(&after) != identity(&checked) || !plain_chain(path) {
        return Err(UNREADABLE);
    }
    drop(file);
    let text = String::from_utf8(bytes).map_err(|_| UNREADABLE)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    parse_portable_text(text).map_err(|_| UNREADABLE)
}

/// Why a layout file picked in Settings was not read.
pub enum LayoutFileError {
    TooLarge,
    Unreadable,
}

/// Reads a user-picked layout file: a regular file of at most 64 KiB, UTF-8, BOM removed
pub fn read_layout_file(path: &Path) -> Result<String, LayoutFileError> {
    use std::io::Read as _;
    let max = geppio_fs::limits::WORKBENCH as u64;
    let target = system(path).ok_or(LayoutFileError::Unreadable)?;
    let meta = std::fs::metadata(&target).map_err(|_| LayoutFileError::Unreadable)?;
    if !meta.is_file() {
        return Err(LayoutFileError::Unreadable);
    }
    if meta.len() > max {
        return Err(LayoutFileError::TooLarge);
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&target)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|_| LayoutFileError::Unreadable)?;
    if bytes.len() as u64 > max {
        return Err(LayoutFileError::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|_| LayoutFileError::Unreadable)?;
    Ok(text
        .strip_prefix('\u{feff}')
        .map(str::to_owned)
        .unwrap_or(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picked_paths_follow_the_path_rules() {
        use std::path::Path;
        assert!(selected_path(Path::new(
            r"C:\Users\dev\Documents\composicao.geppio-layout.json"
        )));
        assert!(selected_path(Path::new(r"D:\a\B.GEPPIO-LAYOUT.JSON")));
        assert!(!selected_path(Path::new(r"C:\Users\dev\composicao.json")));
        assert!(!selected_path(Path::new(
            r"\\server\share\a.geppio-layout.json"
        )));
        assert!(!selected_path(Path::new(
            r"C:\Users\..\a.geppio-layout.json"
        )));
        assert!(!selected_path(Path::new(r"C:\con\a.geppio-layout.json")));
        assert!(!selected_path(Path::new(
            r"C:\PROGRA~1\a.geppio-layout.json"
        )));
        assert!(!selected_path(Path::new(r"C:\dir.\a.geppio-layout.json")));
        assert!(!safe_file_name("a:b") && !safe_file_name("lpt1.txt") && safe_file_name("lpt10"));
    }

    #[test]
    fn exports_are_created_once_and_read_back() {
        let dir = std::env::temp_dir().join(format!("geppio-export-test-{}", unique()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let dir = std::path::PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\"));
        let path = dir.join("a.geppio-layout.json");
        assert_eq!(write_export(&path, "{\"x\":1}"), ExportOutcome::Written);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"x\":1}");
        assert_eq!(write_export(&path, "{}"), ExportOutcome::Exists);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"x\":1}");
        // A name the application may not create is refused before anything is created, as a
        // destination it cannot write.
        for name in [
            "COM0.geppio-layout.json",
            "con .geppio-layout.json",
            "conin$.geppio-layout.json",
        ] {
            assert_eq!(
                write_export(&dir.join(name), "{}"),
                ExportOutcome::Failed,
                "{name}"
            );
        }
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            1,
            "nothing created"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A suffix no other test folder has: the process, the time and a counter.
    fn unique() -> String {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("{}-{nanos}-{next}", std::process::id())
    }

    /// A fresh directory in a plain (canonical, link-free) temp path.
    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("geppio-{tag}-{}", unique()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        std::path::PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\"))
    }

    const RECIPE: &str = r#"{"kind":"geppio-layout","version":1,"name":"R","mode":"format","scopes":["main"],"reference":{"main":{"width":1200,"height":700}},"chrome":{},"format":[{"key":"s1","region":"main","x":0,"y":0,"width":590,"height":700}],"views":[],"placements":[],"groups":[]}"#;

    /// A file whose name the system maps to a device outside the verbatim form (`con` with a
    /// space before the dot) is read as the ordinary file it is.
    #[cfg(windows)]
    #[test]
    fn device_looking_names_are_ordinary_files_through_the_verbatim_form() {
        let dir = scratch("verbatim");
        let recipe = dir.join("con .geppio-layout.json");
        let layout = dir.join("con .json");
        let verbatim = |path: &Path| PathBuf::from(format!(r"\\?\{}", path.display()));
        std::fs::write(verbatim(&recipe), RECIPE).unwrap();
        std::fs::write(verbatim(&layout), "{\"a\":1}").unwrap();
        assert!(read_recipe(&recipe).is_ok());
        assert!(matches!(read_layout_file(&layout), Ok(text) if text == "{\"a\":1}"));
        // Network paths keep their verbatim form; other forms reach nothing.
        assert_eq!(
            system(Path::new(r"\\server\share\a.json")),
            Some(PathBuf::from(r"\\?\UNC\server\share\a.json"))
        );
        assert_eq!(system(Path::new(r"\\?\C:\a.json")), None);
        assert_eq!(system(Path::new("relative.json")), None);
        std::fs::remove_file(verbatim(&recipe)).unwrap();
        std::fs::remove_file(verbatim(&layout)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_refuse_dot_dot_prefixes_and_lone_surrogates() {
        use std::path::Path;
        assert!(!selected_path(Path::new(r"C:\..x.geppio-layout.json")));
        assert!(!safe_file_name("..x") && !safe_file_name(".") && safe_file_name(".x"));
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt as _;
            let mut wide: Vec<u16> = r"C:\".encode_utf16().collect();
            wide.push(0xd800);
            wide.extend(".geppio-layout.json".encode_utf16());
            let path = std::path::PathBuf::from(std::ffi::OsString::from_wide(&wide));
            assert!(!selected_path(&path));
        }
    }

    #[test]
    fn recipes_are_read_bounded_from_plain_regular_files() {
        let dir = scratch("import-test");
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        assert!(read_recipe(&file("ok.geppio-layout.json", RECIPE.as_bytes())).is_ok());
        let bom = [&[0xef, 0xbb, 0xbf][..], RECIPE.as_bytes()].concat();
        assert!(read_recipe(&file("bom.geppio-layout.json", &bom)).is_ok());
        let mut big = RECIPE.as_bytes().to_vec();
        big.resize(geppio_fs::limits::COMPOSITION + 1, b' ');
        assert!(read_recipe(&file("big.geppio-layout.json", &big)).is_err());
        assert!(read_recipe(&file("bad.geppio-layout.json", &[0xff, 0xfe, 0x7b])).is_err());
        std::fs::create_dir(dir.join("dir.geppio-layout.json")).unwrap();
        assert!(read_recipe(&dir.join("dir.geppio-layout.json")).is_err());
        let refused = read_recipe(&dir.join("x.json")).unwrap_err();
        assert_eq!(
            geppio_i18n::text(geppio_i18n::Locale::PtBr, refused),
            "Selecione um arquivo .geppio-layout.json."
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A directory junction needs no privilege (`mklink /J`).
    #[cfg(windows)]
    #[test]
    fn junctions_in_the_chain_are_refused() {
        let dir = scratch("junction-test");
        let target = dir.join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("in.geppio-layout.json"), RECIPE).unwrap();
        let link = dir.join("link");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .output()
            .is_ok_and(|o| o.status.success());
        if made {
            assert!(read_recipe(&link.join("in.geppio-layout.json")).is_err());
            assert_eq!(
                write_export(&link.join("out.geppio-layout.json"), RECIPE),
                ExportOutcome::Failed
            );
            assert!(!target.join("out.geppio-layout.json").exists());
            std::fs::remove_dir(&link).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
