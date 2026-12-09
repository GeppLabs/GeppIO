//! The project reports' operating-system side: the read of the
//! two fixed children `.geppio/tools.json` of the authorized root. It blocks and runs off the
//! UI thread with the root-only copy of the Explorer's grant; nothing is enumerated or written
//! and no path reaches the UI.
//!
//! - The root is revalidated through the grant (`directories.folder`) before and after every
//!   step; a root that no longer validates expires the read.
//! - `.geppio` must be a plain folder (no link, junction or other reparse point) whose chain
//!   continues the root's; `tools.json` a plain single-link file of at most 64 KiB whose chain
//!   continues the folder's. A missing entry is confirmed absent between two checks of its
//!   parent.
//! - The file is opened through the authorized-handle pattern ([`document_fs::authorize`],
//!   local only and opened as itself): the handle must be the chain's leaf, with the stamp
//!   the path showed, before a byte is read. Exactly the authorized size is read; the
//!   handle's stamp, the path's stamp and both chains are checked again afterwards.
//! - The bytes go to the strict parser ([`workspace_tools::parse`]).
use std::io::Read as _;

use geppio_core::explorer::store;
use geppio_core::explorer::{NodeId, RootGrant};
use geppio_core::host::Expect;
use geppio_core::workspace_tools::{self, ReadResult};
use geppio_fs::limits;
use geppio_fs::path::native as paths;
use geppio_platform::Stamp;

use crate::document_fs::{self, Binding};
use crate::host_fs::{HostFs, verbatim};

/// Why a step stopped.
enum Fail {
    /// The root no longer validates.
    Lost,
    /// The folder or the file changed, or is not what the read accepts.
    Changed,
}

/// What an entry is, from the entry itself (never following it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Directory,
    File,
    Other,
}

/// `lstat`: `None` when nothing is there; a link, junction or other reparse point is
/// [`Kind::Other`].
fn entry(path: &str) -> Result<Option<(Kind, u64)>, Fail> {
    let target = verbatim(path).map_err(|_| Fail::Changed)?;
    let meta = match std::fs::symlink_metadata(&target) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Fail::Changed),
    };
    let reparse = {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt as _;
            meta.file_attributes() & geppio_platform::REPARSE_POINT != 0
        }
        #[cfg(not(windows))]
        {
            false
        }
    };
    let kind = meta.file_type();
    let kind = if kind.is_symlink() || reparse {
        Kind::Other
    } else if kind.is_dir() {
        Kind::Directory
    } else if kind.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    Ok(Some((kind, meta.len())))
}

/// The ancestors' part of a chain (everything after its leaf).
fn parent_of(chain: &str) -> &str {
    chain.split_once('/').map_or("", |(_, rest)| rest)
}

/// `readWorkspaceTools`: the reports of the root `root` of `grant`, the root-only copy of the
/// Explorer's grant.
pub fn read(grant: &RootGrant, root: NodeId) -> ReadResult {
    match read_checked(grant, root) {
        Ok(result) => result,
        Err(Fail::Lost) => ReadResult::Expired,
        Err(Fail::Changed) => {
            if grant.folder(root, &mut HostFs).is_ok() {
                ReadResult::Failed
            } else {
                ReadResult::Expired
            }
        }
    }
}

fn read_checked(grant: &RootGrant, root: NodeId) -> Result<ReadResult, Fail> {
    let root_path = || grant.folder(root, &mut HostFs).map_err(|_| Fail::Lost);
    let folder = root_path()?;
    let root_chain = grant.descriptor().ok_or(Fail::Lost)?.1.to_owned();
    // A missing entry: its parent checked, the entry still absent, the parent again.
    let missing = |path: &str, parent: &dyn Fn() -> Result<(), Fail>| {
        parent()?;
        if entry(path)?.is_some() {
            return Err(Fail::Changed);
        }
        parent()?;
        Ok(ReadResult::Missing)
    };
    let dir = paths::join(&folder, workspace_tools::FOLDER_NAME);
    match entry(&dir)? {
        None => return missing(&dir, &|| root_path().map(|_| ())),
        Some((Kind::Directory, _)) => {}
        Some(_) => return Err(Fail::Changed),
    }
    let inspect = |path: &str, expect: Expect| {
        store::inspect(path, expect, &mut HostFs)
            .map(|evidence| evidence.chain)
            .map_err(|_| Fail::Changed)
    };
    let dir_chain = inspect(&dir, Expect::Directory)?;
    if parent_of(&dir_chain) != root_chain {
        return Err(Fail::Changed);
    }
    let verify_dir = || -> Result<(), Fail> {
        root_path()?;
        if inspect(&dir, Expect::Directory)? != dir_chain {
            return Err(Fail::Changed);
        }
        Ok(())
    };
    verify_dir()?;
    let file = paths::join(&dir, workspace_tools::FILE_NAME);
    let size = match entry(&file)? {
        None => return missing(&file, &verify_dir),
        Some((Kind::File, size)) if size <= limits::PROJECT_REPORTS as u64 => size,
        Some(_) => return Err(Fail::Changed),
    };
    let chain = inspect(&file, Expect::File)?;
    if parent_of(&chain) != dir_chain {
        return Err(Fail::Changed);
    }
    let target = verbatim(&file).map_err(|_| Fail::Changed)?;
    let stamp: Stamp = geppio_platform::file_stamp(&target).ok_or(Fail::Changed)?;
    // The folder, the file's chain and the path's stamp and size, all unchanged.
    let verify_file = || -> Result<(), Fail> {
        verify_dir()?;
        if inspect(&file, Expect::File)? != chain {
            return Err(Fail::Changed);
        }
        let now = entry(&file)?;
        if geppio_platform::file_stamp(&target) != Some(stamp) || now != Some((Kind::File, size)) {
            return Err(Fail::Changed);
        }
        Ok(())
    };
    verify_file()?;
    // `authorize`: a handle on the object at the path itself, local only, whose stamp is the
    // path's and whose identity is the chain's leaf, before a byte is read.
    let (mut handle, opened, length) =
        document_fs::authorize(&target, &chain, Binding::Local).map_err(|_| Fail::Changed)?;
    if opened != stamp || length != size {
        return Err(Fail::Changed);
    }
    verify_file()?;
    // Exactly the authorized size; one byte more tells growth apart.
    let mut bytes = Vec::with_capacity(size as usize);
    (&mut handle)
        .take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Fail::Changed)?;
    if bytes.len() as u64 != size || geppio_platform::handle_stamp(&handle) != Some(stamp) {
        return Err(Fail::Changed);
    }
    drop(handle);
    verify_file()?;
    let reports = workspace_tools::parse(&bytes).map_err(|_| Fail::Changed)?;
    Ok(ReadResult::Ready(reports))
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use geppio_core::explorer::DirectoryStore;
    use std::path::PathBuf;

    struct Scratch {
        root: PathBuf,
        links: Vec<PathBuf>,
    }

    impl Scratch {
        fn new(tag: &str) -> Self {
            let temp = std::fs::canonicalize(std::env::temp_dir()).expect("temp folder");
            let unique = format!(
                "geppio-tools-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos()
            );
            let root =
                PathBuf::from(crate::host_fs::plain_path(&temp).expect("drive temp")).join(unique);
            std::fs::create_dir(&root).expect("scratch folder");
            Self {
                root,
                links: Vec::new(),
            }
        }
        fn path(&self, relative: &str) -> PathBuf {
            self.root.join(relative)
        }
        fn write(&self, relative: &str, bytes: &[u8]) {
            let path = self.path(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        fn junction(&mut self, link: &str, target: &std::path::Path) {
            let link = self.path(link);
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&link)
                .arg(target)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            assert!(made, "mklink /J must succeed in the temp folder");
            self.links.push(link);
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            for link in self.links.drain(..) {
                let _ = std::process::Command::new("cmd")
                    .args(["/c", "rmdir"])
                    .arg(&link)
                    .status();
                if std::fs::symlink_metadata(&link).is_ok() {
                    return;
                }
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn select(scratch: &Scratch) -> (DirectoryStore, NodeId) {
        let mut store = DirectoryStore::new();
        let node = store
            .select(scratch.root.to_str().unwrap(), &mut HostFs)
            .expect("the temp folder is grantable");
        (store, node.id)
    }

    /// The root-only copy of the grant, as the Explorer hands it to the reports.
    fn grant(scratch: &Scratch) -> (RootGrant, NodeId) {
        let (store, root) = select(scratch);
        (store.root_grant(), root)
    }

    const VALID: &str = r#"{"kind":"geppio-project-reports","version":1,"reports":[{"id":"qualidade","title":"Qualidade","blocks":[{"type":"text","text":"ok"}]}]}"#;

    #[test]
    fn reads_missing_and_invalid_files() {
        let scratch = Scratch::new("read");
        let (mut whole, root) = select(&scratch);
        let store = whole.root_grant();
        // No folder, then a folder without the file: confirmed missing.
        assert_eq!(read(&store, root), ReadResult::Missing);
        std::fs::create_dir(scratch.path(".geppio")).unwrap();
        assert_eq!(read(&store, root), ReadResult::Missing);
        // A valid file.
        scratch.write(r".geppio\tools.json", VALID.as_bytes());
        match read(&store, root) {
            ReadResult::Ready(reports) => assert_eq!(reports[0].title, "Qualidade"),
            other => panic!("{other:?}"),
        }
        // Invalid JSON, a duplicate key, more than 64 KiB: a failed read on a valid root.
        scratch.write(r".geppio\tools.json", b"{");
        assert_eq!(read(&store, root), ReadResult::Failed);
        scratch.write(
            r".geppio\tools.json",
            br#"{"kind":"geppio-project-reports","version":1,"version":1,"reports":[]}"#,
        );
        assert_eq!(read(&store, root), ReadResult::Failed);
        let mut big = VALID.as_bytes().to_vec();
        big.extend(std::iter::repeat_n(b' ', limits::PROJECT_REPORTS));
        scratch.write(r".geppio\tools.json", &big);
        assert_eq!(read(&store, root), ReadResult::Failed);
        // A folder where the file should be, and a file where the folder should be.
        std::fs::remove_file(scratch.path(r".geppio\tools.json")).unwrap();
        std::fs::create_dir(scratch.path(r".geppio\tools.json")).unwrap();
        assert_eq!(read(&store, root), ReadResult::Failed);
        std::fs::remove_dir_all(scratch.path(".geppio")).unwrap();
        scratch.write(".geppio", b"x");
        assert_eq!(read(&store, root), ReadResult::Failed);
        // The grant goes: expired.
        whole.revoke();
        assert_eq!(read(&whole.root_grant(), root), ReadResult::Expired);
    }

    /// An offline `tools.json` (as a recalled or archived file shows it) is never opened: the
    /// read fails on a valid root ("Não foi possível ler…"), like any unsupported file.
    #[test]
    fn an_offline_file_is_refused() {
        let scratch = Scratch::new("offline");
        scratch.write(r".geppio\tools.json", VALID.as_bytes());
        let (store, root) = grant(&scratch);
        assert!(matches!(read(&store, root), ReadResult::Ready(_)));
        let set = std::process::Command::new("cmd")
            .args(["/c", "attrib", "+O"])
            .arg(scratch.path(r".geppio\tools.json"))
            .status()
            .is_ok_and(|s| s.success());
        assert!(set, "attrib +O must succeed in the temp folder");
        assert_eq!(read(&store, root), ReadResult::Failed);
    }

    #[test]
    fn links_junctions_and_a_replaced_root_are_refused() {
        let mut scratch = Scratch::new("links");
        let outside = Scratch::new("links-outside");
        outside.write(r"tools.json", VALID.as_bytes());
        let (store, root) = grant(&scratch);
        // `.geppio` as a junction to a folder outside the grant: never followed.
        scratch.junction(".geppio", &outside.root);
        assert_eq!(read(&store, root), ReadResult::Failed);
        // A hard-linked file is not a plain single-link file.
        let _ = std::process::Command::new("cmd")
            .args(["/c", "rmdir"])
            .arg(scratch.path(".geppio"))
            .status();
        scratch.links.clear();
        scratch.write(r".geppio\real.json", VALID.as_bytes());
        let linked = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/H"])
            .arg(scratch.path(r".geppio\tools.json"))
            .arg(scratch.path(r".geppio\real.json"))
            .stdout(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        assert!(linked, "mklink /H must succeed in the temp folder");
        assert_eq!(read(&store, root), ReadResult::Failed);
        // The root replaced by another folder of the same name: expired.
        let moved = scratch.root.with_extension("old");
        std::fs::rename(&scratch.root, &moved).unwrap();
        std::fs::create_dir(&scratch.root).unwrap();
        scratch.write(r".geppio\tools.json", VALID.as_bytes());
        assert_eq!(read(&store, root), ReadResult::Expired);
        let _ = std::fs::remove_dir_all(&moved);
    }
}
