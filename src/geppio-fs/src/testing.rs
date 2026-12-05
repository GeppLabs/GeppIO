//! What the real-disk tests share: a disposable `geppio-test-fs-*` folder under the resolved
//! temp folder, removed afterwards. A junction made inside is unlinked with `rmdir` (never a
//! recursive delete through it) before the folder is removed; if one cannot be unlinked,
//! everything is left in place.
#![cfg(windows)]

use crate::path::AbsPath;

pub(crate) struct Scratch {
    pub(crate) root: AbsPath,
    junctions: Vec<String>,
}

impl Scratch {
    pub(crate) fn new(tag: &str) -> Self {
        let unique = format!(
            "geppio-test-fs-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let temp = std::fs::canonicalize(std::env::temp_dir()).expect("temp");
        let temp = temp.to_str().expect("unicode");
        let temp = AbsPath::parse(temp.strip_prefix(r"\\?\").unwrap_or(temp)).expect("temp path");
        let root = AbsPath::parse(&format!("{temp}\\{unique}")).expect("scratch path");
        std::fs::create_dir(root.as_str()).expect("scratch");
        Self {
            root,
            junctions: Vec::new(),
        }
    }

    /// The path of `relative` (`\`-separated) inside the scratch folder.
    pub(crate) fn path(&self, relative: &str) -> AbsPath {
        AbsPath::parse(&format!("{}\\{relative}", self.root)).expect("scratch child")
    }

    /// `relative` as text, for the standard library.
    pub(crate) fn text(&self, relative: &str) -> String {
        self.path(relative).as_str().to_owned()
    }

    /// `mklink /J link target`, both relative to the scratch folder; whether it was made.
    pub(crate) fn junction(&mut self, link: &str, target: &str) -> bool {
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(self.text(link))
            .arg(self.text(target))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if made {
            self.junctions.push(self.text(link));
        }
        made
    }

    /// Removes the junction `link` with `rmdir` and makes it again towards `target`; whether
    /// both happened.
    pub(crate) fn unlink_and_point(&mut self, link: &str, target: &str) -> bool {
        let _ = std::process::Command::new("cmd")
            .args(["/c", "rmdir"])
            .arg(self.text(link))
            .status();
        if std::fs::symlink_metadata(self.text(link)).is_ok() {
            return false;
        }
        let path = self.text(link);
        self.junctions.retain(|junction| *junction != path);
        self.junction(link, target)
    }

    /// `mklink link target` (a file symbolic link): needs the privilege to create symbolic
    /// links, which this machine may not hold; whether it was made.
    pub(crate) fn symlink(&self, link: &str, target: &str) -> bool {
        std::os::windows::fs::symlink_file(self.text(target), self.text(link)).is_ok()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for link in self.junctions.drain(..) {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "rmdir"])
                .arg(&link)
                .status();
            if std::fs::symlink_metadata(&link).is_ok() {
                return;
            }
        }
        let _ = std::fs::remove_dir_all(self.root.as_str());
    }
}
