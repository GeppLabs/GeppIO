//! The repository's configuration, read as data: the records of
//! `config --no-includes --null --file <copy> --list` of the original, checked here, and the
//! private configuration Git runs with, rebuilt from the checked values only.
//!
//! Accepted: version 0 without extensions; version 1 with `extensions.objectformat` exactly
//! `sha1` or `sha256` and, if present, `extensions.refstorage` exactly `files`, in any order of
//! the keys. Every other extension, an extension with version 0, another version or value,
//! filters, a work tree, external excludes or attributes and a bare repository refuse. The
//! private configuration carries the object format and nothing else of the extensions.

use super::failure::GitFailure;
use super::format::ObjectFormat;

/// The `core` values every private configuration fixes after its version: not bare, and no
/// file-system monitor, untracked cache or preloading.
const FIXED: &str =
    "bare = false\nfsmonitor = false\nuntrackedCache = false\npreloadindex = false\n";

/// A checked repository configuration: its object format and the validated local `core`
/// values (`filemode`, `ignorecase`, `symlinks`, `autocrlf`, `eol`) in the order read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryConfig {
    format: ObjectFormat,
    core: String,
}

/// Keeps the one value of a key that decides the format; a key without a value, or repeated
/// with another value, refuses.
fn keep<'a>(slot: &mut Option<&'a str>, value: Option<&'a str>) -> Result<(), GitFailure> {
    let value = value.ok_or_else(GitFailure::unsupported)?;
    if slot.is_some_and(|kept| kept != value) {
        return Err(GitFailure::unsupported());
    }
    *slot = Some(value);
    Ok(())
}

impl RepositoryConfig {
    /// What a private copy holds until the original's configuration is read: SHA-1, version 0,
    /// no extensions and no local values.
    pub fn base() -> Self {
        Self {
            format: ObjectFormat::Sha1,
            core: String::new(),
        }
    }

    /// The object format the configuration names, which the rendered one carries.
    pub fn format(&self) -> ObjectFormat {
        self.format
    }

    /// Checks the NUL-separated `key\nvalue` records of the original configuration.
    pub fn parse(listing: &str) -> Result<Self, GitFailure> {
        let refuse = GitFailure::unsupported;
        let (mut version, mut format, mut storage) = (None, None, None);
        let mut core = String::new();
        for record in listing.split('\0').filter(|r| !r.is_empty()) {
            let (key, value) = match record.split_once('\n') {
                Some((key, value)) => (key.to_lowercase(), Some(value)),
                None => (record.to_lowercase(), None),
            };
            match key.as_str() {
                "core.repositoryformatversion" => keep(&mut version, value)?,
                "extensions.objectformat" => keep(&mut format, value)?,
                "extensions.refstorage" => keep(&mut storage, value)?,
                "core.worktree" | "core.excludesfile" | "core.attributesfile" => {
                    return Err(refuse());
                }
                _ if key.starts_with("extensions.") || key.starts_with("filter.") => {
                    return Err(refuse());
                }
                "core.bare" if value != Some("false") => return Err(refuse()),
                "core.filemode" | "core.ignorecase" | "core.symlinks" => {
                    if let Some(value) = value {
                        if !matches!(value, "true" | "false") {
                            return Err(refuse());
                        }
                        core.push_str(&format!("{} = {value}\n", &key[5..]));
                    }
                }
                "core.autocrlf" => {
                    if let Some(value) = value {
                        if !matches!(value, "true" | "false" | "input") {
                            return Err(refuse());
                        }
                        core.push_str(&format!("autocrlf = {value}\n"));
                    }
                }
                "core.eol" => {
                    if let Some(value) = value {
                        if !matches!(value, "lf" | "crlf" | "native") {
                            return Err(refuse());
                        }
                        core.push_str(&format!("eol = {value}\n"));
                    }
                }
                _ => {}
            }
        }
        let format = match (version.unwrap_or("0"), format, storage) {
            ("0", None, None) => ObjectFormat::Sha1,
            ("1", Some(named), None | Some("files")) => ObjectFormat::ALL
                .into_iter()
                .find(|format| format.value() == named)
                .ok_or_else(refuse)?,
            _ => return Err(refuse()),
        };
        Ok(Self { format, core })
    }

    /// The private configuration: version 0 for SHA-1; for SHA-256 version 1 and
    /// `[extensions] objectformat = sha256`; the fixed and the validated `core` values.
    pub fn render(&self) -> String {
        let version = match self.format {
            ObjectFormat::Sha1 => 0,
            ObjectFormat::Sha256 => 1,
        };
        let mut text = format!(
            "[core]\nrepositoryformatversion = {version}\n{FIXED}{}",
            self.core
        );
        if self.format != ObjectFormat::Sha1 {
            text.push_str(&format!(
                "[extensions]\nobjectformat = {}\n",
                self.format.value()
            ));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "[core]\nrepositoryformatversion = 0\nbare = false\nfsmonitor = false\nuntrackedCache = false\npreloadindex = false\n";

    fn format_of(listing: &str) -> Option<ObjectFormat> {
        RepositoryConfig::parse(listing).ok().map(|c| c.format())
    }

    #[test]
    fn configuration_is_rebuilt_from_validated_core_values_only() {
        assert_eq!(RepositoryConfig::base().render(), BASE);
        let listing = "core.repositoryformatversion\n0\0core.filemode\nfalse\0core.bare\nfalse\0core.ignorecase\ntrue\0core.autocrlf\ninput\0core.eol\nlf\0core.hookspath\nC:/x\0alias.x\n!evil\0user.name\nDev\0core.fsmonitor\nC:/hook.bat\0";
        let safe = RepositoryConfig::parse(listing).unwrap().render();
        assert_eq!(
            safe,
            format!("{BASE}filemode = false\nignorecase = true\nautocrlf = input\neol = lf\n")
        );
        assert!(!safe.contains("hook") && !safe.contains("alias") && !safe.contains("C:/"));
        for refused in [
            "extensions.worktreeConfig\ntrue\0",
            "filter.lfs.clean\ngit-lfs clean\0",
            "FILTER.x.smudge\ncmd\0",
            "core.worktree\n..\0",
            "core.excludesFile\nx\0",
            "core.attributesfile\nx\0",
            "core.bare\ntrue\0",
            "core.bare\0",
            "core.filemode\nyes\0",
            "core.autocrlf\nmaybe\0",
            "core.eol\ncr\0",
            "extensions.objectformat\0",
        ] {
            assert_eq!(
                RepositoryConfig::parse(refused),
                Err(GitFailure::unsupported()),
                "{refused}"
            );
        }
    }

    #[test]
    fn the_configuration_accepts_only_the_object_format_extensions() {
        let v1 = "core.repositoryformatversion\n1\0";
        let v0 = "core.repositoryformatversion\n0\0";
        let files = "extensions.refstorage\nfiles\0";
        for (format, named) in [
            (ObjectFormat::Sha1, "extensions.objectformat\nsha1\0"),
            (ObjectFormat::Sha256, "extensions.objectformat\nsha256\0"),
        ] {
            for listing in [
                format!("{v1}{named}"),
                format!("{named}{v1}"),
                format!("{v1}{named}{files}"),
                format!("{files}{named}{v1}"),
                format!("{named}core.bare\nfalse\0{v1}{named}"),
            ] {
                assert_eq!(format_of(&listing), Some(format), "{listing:?}");
            }
        }
        assert_eq!(format_of(""), Some(ObjectFormat::Sha1));
        assert_eq!(format_of(v0), Some(ObjectFormat::Sha1));
        for refused in [
            // An extension with version 0, or without a version (which is 0).
            format!("{v0}extensions.objectformat\nsha256\0"),
            "extensions.objectformat\nsha256\0".to_owned(),
            format!("extensions.objectformat\nsha1\0{v0}"),
            format!("{v0}{files}"),
            // Any other version, version 1 without the object format.
            "core.repositoryformatversion\n2\0extensions.objectformat\nsha256\0".to_owned(),
            "core.repositoryformatversion\n01\0extensions.objectformat\nsha1\0".to_owned(),
            "core.repositoryformatversion\0".to_owned(),
            v1.to_owned(),
            format!("{v1}{files}"),
            // Every other extension, with or beside the object format.
            format!("{v1}extensions.objectformat\nsha256\0extensions.compatobjectformat\nsha1\0"),
            format!("{v1}extensions.objectformat\nsha1\0extensions.partialclone\norigin\0"),
            format!("{v1}extensions.objectformat\nsha1\0extensions.worktreeconfig\ntrue\0"),
            format!("{v1}extensions.objectformat\nsha1\0extensions.preciousobjects\ntrue\0"),
            format!("{v1}extensions.objectformat\nsha1\0extensions.noop\ntrue\0"),
            format!("extensions.relativeworktrees\ntrue\0{v1}extensions.objectformat\nsha1\0"),
            // An unknown value, a missing one, two different ones.
            format!("{v1}extensions.objectformat\nsha512\0"),
            format!("{v1}extensions.objectformat\nSHA256\0"),
            format!("{v1}extensions.objectformat\0"),
            format!("{v1}extensions.objectformat\nsha256\0extensions.refstorage\nreftable\0"),
            format!("{v1}extensions.objectformat\nsha256\0extensions.refstorage\0"),
            format!("{v1}extensions.objectformat\nsha1\0extensions.objectformat\nsha256\0"),
            format!("{v1}core.repositoryformatversion\n0\0extensions.objectformat\nsha1\0"),
        ] {
            assert_eq!(
                RepositoryConfig::parse(&refused),
                Err(GitFailure::unsupported()),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn the_private_configuration_carries_the_object_format() {
        let sha256 = "extensions.objectformat\nsha256\0core.repositoryformatversion\n1\0core.filemode\nfalse\0extensions.refstorage\nfiles\0core.symlinks\nfalse\0";
        let config = RepositoryConfig::parse(sha256).unwrap();
        assert_eq!(config.format(), ObjectFormat::Sha256);
        assert_eq!(
            config.render(),
            "[core]\nrepositoryformatversion = 1\nbare = false\nfsmonitor = false\nuntrackedCache = false\npreloadindex = false\nfilemode = false\nsymlinks = false\n[extensions]\nobjectformat = sha256\n"
        );
        // Nothing else of the extensions: `refstorage = files` is what Git assumes anyway.
        assert!(!config.render().contains("refstorage"));
        // SHA-1 named explicitly with version 1 is the plain version 0 configuration.
        let sha1 = "core.repositoryformatversion\n1\0extensions.objectformat\nsha1\0core.eol\nlf\0";
        assert_eq!(
            RepositoryConfig::parse(sha1).unwrap().render(),
            format!("{BASE}eol = lf\n")
        );
    }
}
