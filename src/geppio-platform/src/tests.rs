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
