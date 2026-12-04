//! The plugin inventory's file system side (without code): the external
//! folder's identity, the bounded `plugin.json` read and `plugins.v1.json` in the native
//! profile. The model and its rules are `geppio_core::plugins`.
//!
//! - **No plugin code is read.** A folder contributes only its identity chain and its
//!   `plugin.json` (at most 16 KiB, read through an authorized handle as `tools_fs` reads
//!   `.geppio/tools.json`; links, junctions and cloud placeholders are refused). The entry
//!   module is never opened.
//! - **Folder identity** comes from the Explorer's inspection (`store::inspect`): the
//!   lexical path, every ancestor a plain directory (no link or junction) and the identity
//!   chain (volume, file index, creation time) of the folder and its ancestors, as the
//!   remembered project stores it. A moved, replaced or missing folder no longer matches.
//! - **The inventory file** is read bounded (1 MiB) as a regular file. A write first rereads
//!   the file and compares it with what this process last read or wrote (an external change
//!   refuses), creates a uniquely named staging file exclusively, writes and flushes it,
//!   renames it over the file and reads the result back. A readback that differs is an
//!   unconfirmed outcome. Flush and rename are not power-loss durability.
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use geppio_core::document::codec::DocumentError;
use geppio_core::explorer::store::{self, Expect};
use geppio_core::explorer::{ExplorerError, paths};
use geppio_core::plugins::{
    Check, FILE_NAME, Inventory, Record, Source, check_folder, limits, parse_inventory,
    serialize_inventory, texts,
};

use crate::document_fs::{self, Binding};
use crate::explorer_fs::{HostFs, verbatim};
use crate::platform;

/// An inspected external folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Folder {
    pub path: String,
    pub chain: String,
}

/// Inspects a picked folder (`inspectPackage`'s regular-folder check).
pub(crate) fn inspect_folder(path: &str) -> Result<Folder, String> {
    match store::inspect(path, Expect::Directory, &mut HostFs) {
        Ok(evidence) => Ok(Folder {
            path: evidence.path,
            chain: evidence.chain,
        }),
        Err(ExplorerError::Unavailable) => Err(texts::UNREADABLE.to_owned()),
        Err(_) => Err(texts::REGULAR_FOLDER.to_owned()),
    }
}

/// The ancestors' part of a chain (everything after its leaf).
fn parent_of(chain: &str) -> &str {
    chain.split_once('/').map_or("", |(_, rest)| rest)
}

/// The folder or the file changed between two checks.
const CHANGED: &str = "Pacote mudou durante a leitura. Tente novamente.";
/// A link, junction, cloud placeholder or other entry that is not a plain local file or
/// folder.
const NOT_PLAIN: &str = "Caminho ou link não permitido no pacote.";

/// The stamp of the object at the verbatim `target`, opened as itself, when it is local:
/// no reparse point, offline or recall attribute (a cloud placeholder is never read).
fn local(target: &str) -> Result<platform::Stamp, String> {
    match platform::file_stamp(target) {
        Some(stamp) if stamp.attributes & platform::NOT_LOCAL == 0 => Ok(stamp),
        Some(_) => Err(NOT_PLAIN.to_owned()),
        None => Err(texts::UNREADABLE.to_owned()),
    }
}

/// Reads a folder's `plugin.json` with the project reports' sequence (`tools_fs`): the
/// folder is a local plain directory; the file a local, plain, single-link file of at most
/// 16 KiB whose chain continues the folder's. It is opened through the authorized handle
/// ([`document_fs::authorize`], local only, opened as itself) whose stamp is the path's and
/// whose identity is the chain's leaf; exactly the authorized size is read, then the file's
/// chain and stamp and the folder's chain are checked again. UTF-8; a leading BOM is
/// dropped, as `TextDecoder` does.
pub(crate) fn read_manifest(path: &str) -> Result<(Folder, String), String> {
    let folder = inspect_folder(path)?;
    let unreadable = |_| texts::UNREADABLE.to_owned();
    let folder_target = verbatim(&folder.path).map_err(unreadable)?;
    local(&folder_target)?;
    let file = paths::join(&folder.path, "plugin.json");
    let target = verbatim(&file).map_err(unreadable)?;
    let size = match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(texts::MANIFEST_MISSING.to_owned());
        }
        Err(_) => return Err(texts::UNREADABLE.to_owned()),
        Ok(meta) if !meta.file_type().is_file() => return Err(NOT_PLAIN.to_owned()),
        Ok(meta) => meta.len(),
    };
    let inspect = || {
        store::inspect(&file, Expect::File, &mut HostFs)
            .map(|evidence| evidence.chain)
            .map_err(|e| match e {
                ExplorerError::Unavailable => texts::UNREADABLE.to_owned(),
                _ => NOT_PLAIN.to_owned(),
            })
    };
    let chain = inspect()?;
    if parent_of(&chain) != folder.chain {
        return Err(CHANGED.to_owned());
    }
    let stamp = local(&target)?;
    let max = limits::MANIFEST_BYTES as u64;
    if size > max {
        return Err(texts::MANIFEST_TOO_LARGE.to_owned());
    }
    let (mut handle, opened, length) = document_fs::authorize(&target, &chain, Binding::Local)
        .map_err(|e| match e {
            DocumentError::Unsupported => NOT_PLAIN.to_owned(),
            _ => CHANGED.to_owned(),
        })?;
    if opened != stamp || length != size {
        return Err(CHANGED.to_owned());
    }
    // Exactly the authorized size; one byte more tells growth apart.
    let mut bytes = Vec::with_capacity(size as usize);
    (&mut handle)
        .take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| texts::UNREADABLE.to_owned())?;
    if bytes.len() as u64 != size || platform::handle_stamp(&handle) != Some(stamp) {
        return Err(CHANGED.to_owned());
    }
    drop(handle);
    if inspect()? != chain || platform::file_stamp(&target) != Some(stamp) {
        return Err(CHANGED.to_owned());
    }
    if inspect_folder(&folder.path)? != folder {
        return Err(CHANGED.to_owned());
    }
    let text = String::from_utf8(bytes).map_err(|_| texts::MANIFEST_JSON.to_owned())?;
    let text = text
        .strip_prefix('\u{feff}')
        .map(str::to_owned)
        .unwrap_or(text);
    Ok((folder, text))
}

/// Checks an external record's folder: the same identity chain and the accepted
/// `plugin.json` text.
pub(crate) fn check(record: &Record) -> Check {
    let Source::External { path, .. } = &record.source else {
        return Check::Unavailable;
    };
    match read_manifest(path) {
        Ok((folder, text)) => check_folder(record, Some(&folder.chain), Some(text.as_bytes())),
        Err(_) => Check::Unavailable,
    }
}

/// What the profile holds.
#[derive(Debug)]
pub(crate) enum Loaded {
    /// No file (or no profile): an empty inventory.
    Fresh,
    /// The file and its bytes (the witness of the next write).
    Read(Inventory, Vec<u8>),
    /// The file exists but cannot be used: management is blocked and the file kept.
    Unreadable,
}

fn file(profile: &Path) -> PathBuf {
    profile.join(FILE_NAME)
}

/// Reads at most 1 MiB + 1 of a regular file; `Ok(None)` when it is absent.
fn read_bounded(path: &Path) -> Result<Option<Vec<u8>>, ()> {
    let meta = match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
        Ok(meta) => meta,
    };
    if !meta.is_file() || meta.len() > limits::STATE_BYTES as u64 {
        return Err(());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| {
            f.take(limits::STATE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| ())?;
    if bytes.len() > limits::STATE_BYTES {
        return Err(());
    }
    Ok(Some(bytes))
}

/// Loads `plugins.v1.json` from the native profile.
pub(crate) fn load(profile: Option<&Path>) -> Loaded {
    let Some(profile) = profile else {
        return Loaded::Fresh;
    };
    match read_bounded(&file(profile)) {
        Ok(None) => Loaded::Fresh,
        Ok(Some(bytes)) => match std::str::from_utf8(&bytes).ok().map(parse_inventory) {
            Some(Ok(inventory)) => Loaded::Read(inventory, bytes),
            _ => Loaded::Unreadable,
        },
        Err(()) => Loaded::Unreadable,
    }
}

/// Why a write did not happen or could not be confirmed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SaveError {
    /// Nothing changed on disk (the reason is the user-visible text).
    Refused(&'static str),
    /// The rename may or may not have happened.
    Unconfirmed,
}

/// Writes the inventory. `witness` is what this process last read or wrote (`None` for an
/// absent file); it advances only on a confirmed write.
pub(crate) fn save(
    profile: Option<&Path>,
    inventory: &Inventory,
    witness: &mut Option<Vec<u8>>,
) -> Result<(), SaveError> {
    let Some(profile) = profile else {
        return Ok(());
    };
    let text = serialize_inventory(inventory);
    if text.len() > limits::STATE_BYTES {
        return Err(SaveError::Refused(texts::STATE_TOO_LARGE));
    }
    std::fs::create_dir_all(profile).map_err(|_| SaveError::Refused(texts::UNREADABLE))?;
    let target = file(profile);
    let current = read_bounded(&target).map_err(|_| SaveError::Refused(texts::STATE_UNREADABLE))?;
    if current != *witness {
        return Err(SaveError::Refused(
            "Estado externo mudou. Reinicie antes de continuar.",
        ));
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let staging = profile.join(format!("{FILE_NAME}.{}-{stamp}.tmp", std::process::id()));
    let staged = (|| {
        let mut f = std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(&staging)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()
    })();
    if staged.is_err() {
        let _ = std::fs::remove_file(&staging);
        return Err(SaveError::Refused(texts::UNREADABLE));
    }
    if std::fs::rename(&staging, &target).is_err() {
        let _ = std::fs::remove_file(&staging);
        // The file is unchanged when it still reads as before.
        return match read_bounded(&target) {
            Ok(bytes) if bytes == *witness => Err(SaveError::Refused(texts::UNREADABLE)),
            _ => Err(SaveError::Unconfirmed),
        };
    }
    match read_bounded(&target) {
        Ok(Some(bytes)) if bytes == text.as_bytes() => {
            *witness = Some(bytes);
            Ok(())
        }
        _ => Err(SaveError::Unconfirmed),
    }
}

/// Rereads the file for "Atualizar lista de plugins".
pub(crate) fn reread(profile: Option<&Path>) -> Loaded {
    load(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new(tag: &str) -> Self {
            // The long, plain form of the temp folder: a runner's `TEMP` can hold an 8.3
            // short name (`RUNNER~1`), which the folder checks refuse as not regular.
            let temp = std::fs::canonicalize(std::env::temp_dir()).expect("temp folder");
            let temp = PathBuf::from(crate::explorer_fs::plain_path(&temp).expect("drive temp"));
            let dir = temp.join(format!("geppio-test-plugins-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> String {
            self.0.to_str().unwrap().to_owned()
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const MANIFEST: &str = r#"{"schemaVersion":1,"apiVersion":1,"id":"local.counter","name":"Contador local","version":"1.0.0","entry":"entry.js","widgets":[{"id":"counter","title":"Contador do plugin","surface":"declarative"}]}"#;

    #[test]
    fn folders_are_identified_and_reverified() {
        let root = Temp::new("folder");
        let plugin = root.0.join("counter");
        std::fs::create_dir_all(&plugin).unwrap();
        let path = plugin.to_str().unwrap().to_owned();
        assert_eq!(
            read_manifest(&path),
            Err(texts::MANIFEST_MISSING.to_owned())
        );
        // A BOM is dropped; the entry module is never looked up.
        std::fs::write(plugin.join("plugin.json"), format!("\u{feff}{MANIFEST}")).unwrap();
        let (folder, text) = read_manifest(&path).unwrap();
        assert_eq!(text, MANIFEST);
        let mut inventory = Inventory {
            developer_mode: true,
            entries: Vec::new(),
        };
        inventory
            .add_external(&text, &folder.path, &folder.chain)
            .unwrap();
        let record = inventory.record("local.counter").unwrap().clone();
        assert_eq!(check(&record), Check::Verified);
        // A changed manifest, then a moved folder, are unavailable.
        std::fs::write(
            plugin.join("plugin.json"),
            MANIFEST.replace("1.0.0", "1.0.1"),
        )
        .unwrap();
        assert_eq!(check(&record), Check::Unavailable);
        std::fs::write(plugin.join("plugin.json"), MANIFEST).unwrap();
        assert_eq!(check(&record), Check::Verified);
        let moved = root.0.join("moved");
        std::fs::rename(&plugin, &moved).unwrap();
        assert_eq!(check(&record), Check::Unavailable);
        // A new folder at the old path is a different identity.
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(plugin.join("plugin.json"), MANIFEST).unwrap();
        assert_eq!(check(&record), Check::Unavailable);
        // Oversized manifests and files are refused before parsing.
        std::fs::write(plugin.join("plugin.json"), " ".repeat(16 * 1024 + 1)).unwrap();
        assert_eq!(
            read_manifest(&path),
            Err(texts::MANIFEST_TOO_LARGE.to_owned())
        );
        let file = plugin.join("plugin.json");
        assert_eq!(
            inspect_folder(file.to_str().unwrap()),
            Err(texts::REGULAR_FOLDER.to_owned())
        );
        let _ = root.path();
    }

    #[test]
    fn the_inventory_file_round_trips_with_readback_and_witness() {
        let profile = Temp::new("state");
        let dir = profile.0.as_path();
        assert!(matches!(load(Some(dir)), Loaded::Fresh));
        let plugin = profile.0.join("p");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(plugin.join("plugin.json"), MANIFEST).unwrap();
        let (folder, text) = read_manifest(plugin.to_str().unwrap()).unwrap();
        let mut inventory = Inventory {
            developer_mode: true,
            entries: Vec::new(),
        };
        inventory
            .add_external(&text, &folder.path, &folder.chain)
            .unwrap();
        let mut witness = None;
        save(Some(dir), &inventory, &mut witness).unwrap();
        let Loaded::Read(back, bytes) = load(Some(dir)) else {
            panic!("not read")
        };
        assert_eq!(back, inventory);
        assert_eq!(Some(bytes), witness);
        // No staging file is left behind.
        let leftovers = std::fs::read_dir(dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")
            })
            .count();
        assert_eq!(leftovers, 0);
        // An external change refuses the next write and keeps the file.
        std::fs::write(dir.join(FILE_NAME), b"changed").unwrap();
        assert_eq!(
            save(Some(dir), &inventory, &mut witness),
            Err(SaveError::Refused(
                "Estado externo mudou. Reinicie antes de continuar."
            ))
        );
        assert_eq!(std::fs::read(dir.join(FILE_NAME)).unwrap(), b"changed");
        // A corrupt file is unreadable (management blocked), and kept.
        assert!(matches!(load(Some(dir)), Loaded::Unreadable));
        // An oversized file is unreadable without being parsed.
        std::fs::write(dir.join(FILE_NAME), vec![b' '; limits::STATE_BYTES + 1]).unwrap();
        assert!(matches!(load(Some(dir)), Loaded::Unreadable));
        // A folder in its place is unreadable.
        std::fs::remove_file(dir.join(FILE_NAME)).unwrap();
        std::fs::create_dir_all(dir.join(FILE_NAME)).unwrap();
        assert!(matches!(load(Some(dir)), Loaded::Unreadable));
        // Without a profile nothing is persisted.
        let mut none = None;
        assert_eq!(save(None, &inventory, &mut none), Ok(()));
    }
}

/// Links, junctions and placeholders around a plugin folder (`tools_fs`'s scratch pattern).
#[cfg(test)]
#[cfg(windows)]
mod link_tests {
    use super::*;

    struct Scratch {
        root: PathBuf,
        links: Vec<PathBuf>,
    }

    impl Scratch {
        fn new(tag: &str) -> Self {
            let temp = std::fs::canonicalize(std::env::temp_dir()).expect("temp folder");
            let unique = format!(
                "geppio-plugins-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos()
            );
            let root = PathBuf::from(crate::explorer_fs::plain_path(&temp).expect("drive temp"))
                .join(unique);
            std::fs::create_dir(&root).expect("scratch folder");
            Self {
                root,
                links: Vec::new(),
            }
        }
        fn path(&self, relative: &str) -> PathBuf {
            self.root.join(relative)
        }
        fn text(&self, relative: &str) -> String {
            self.path(relative).to_str().unwrap().to_owned()
        }
        fn write(&self, relative: &str, bytes: &[u8]) {
            let path = self.path(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        fn cmd(&mut self, args: &[&str], link: &str, target: &Path) -> bool {
            let made = std::process::Command::new("cmd")
                .args(args)
                .arg(self.path(link))
                .arg(target)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if made {
                self.links.push(self.path(link));
            }
            made
        }
        fn attrib(&self, flag: &str, relative: &str) -> bool {
            std::process::Command::new("cmd")
                .args(["/c", "attrib", flag])
                .arg(self.path(relative))
                .stdout(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // Links go first and alone: removing a junction's tree would follow it.
            for link in self.links.drain(..) {
                if std::fs::symlink_metadata(&link).is_ok_and(|m| m.is_dir()) {
                    let _ = std::fs::remove_dir(&link);
                } else {
                    let _ = std::fs::remove_file(&link);
                }
                if std::fs::symlink_metadata(&link).is_ok() {
                    return;
                }
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const MANIFEST: &str = r#"{"schemaVersion":1,"apiVersion":1,"id":"local.counter","name":"Contador local","version":"1.0.0","entry":"entry.js","widgets":[]}"#;

    fn refused(path: &str) -> bool {
        read_manifest(path).is_err()
    }

    #[test]
    fn a_linked_folder_or_ancestor_is_refused() {
        let mut scratch = Scratch::new("folder-links");
        let outside = Scratch::new("folder-links-outside");
        outside.write(r"real\plugin.json", MANIFEST.as_bytes());
        assert!(read_manifest(&outside.text("real")).is_ok());
        // The folder itself as a junction, and a junction among its ancestors.
        assert!(scratch.cmd(&["/c", "mklink", "/J"], "folder", &outside.path("real")));
        assert!(refused(&scratch.text("folder")));
        assert!(scratch.cmd(&["/c", "mklink", "/J"], "ancestor", &outside.root));
        assert!(refused(&scratch.text(r"ancestor\real")));
        // A directory symbolic link, where this account may create one.
        if scratch.cmd(&["/c", "mklink", "/D"], "symlinked", &outside.path("real")) {
            assert!(refused(&scratch.text("symlinked")));
        }
    }

    #[test]
    fn a_linked_or_hard_linked_manifest_is_refused() {
        let mut scratch = Scratch::new("file-links");
        scratch.write(r"p\real.json", MANIFEST.as_bytes());
        std::fs::create_dir_all(scratch.path("q")).unwrap();
        // A hard link is not a single-link file.
        assert!(scratch.cmd(
            &["/c", "mklink", "/H"],
            r"p\plugin.json",
            &scratch.path(r"p\real.json")
        ));
        assert!(refused(&scratch.text("p")));
        // A file symbolic link, where this account may create one.
        if scratch.cmd(
            &["/c", "mklink"],
            r"q\plugin.json",
            &scratch.path(r"p\real.json"),
        ) {
            assert!(refused(&scratch.text("q")));
        }
        // A folder named plugin.json.
        std::fs::create_dir_all(scratch.path(r"r\plugin.json")).unwrap();
        assert_eq!(read_manifest(&scratch.text("r")), Err(NOT_PLAIN.to_owned()));
    }

    /// An offline manifest or folder (as a recalled or archived cloud placeholder shows it)
    /// is never opened, and an accepted record whose manifest goes offline is unavailable.
    #[test]
    fn an_offline_manifest_or_folder_is_refused() {
        let scratch = Scratch::new("offline");
        scratch.write(r"p\plugin.json", MANIFEST.as_bytes());
        let (folder, text) = read_manifest(&scratch.text("p")).unwrap();
        let mut inventory = Inventory {
            developer_mode: true,
            entries: Vec::new(),
        };
        inventory
            .add_external(&text, &folder.path, &folder.chain)
            .unwrap();
        let record = inventory.record("local.counter").unwrap().clone();
        assert_eq!(check(&record), Check::Verified);
        assert!(
            scratch.attrib("+O", r"p\plugin.json"),
            "attrib +O on a file"
        );
        assert_eq!(read_manifest(&scratch.text("p")), Err(NOT_PLAIN.to_owned()));
        assert_eq!(check(&record), Check::Unavailable);
        assert!(scratch.attrib("-O", r"p\plugin.json"));
        assert_eq!(check(&record), Check::Verified);
        assert!(scratch.attrib("+O", "p"), "attrib +O on a folder");
        assert!(refused(&scratch.text("p")));
        assert_eq!(check(&record), Check::Unavailable);
        assert!(scratch.attrib("-O", "p"));
    }
}
