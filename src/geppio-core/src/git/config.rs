//! The repository's configuration, read as data: the records of
//! `config --no-includes --null --file <copy> --list` of the original, checked here, and the
//! private configuration Git runs with, rebuilt from the checked values only.
//!
//! Accepted: version 0 without extensions; version 1 with `extensions.objectformat` exactly
//! `sha1` or `sha256`, `extensions.refstorage` exactly `files` or `reftable`, or both (SHA-1
//! when only the ref storage is named), in any order of the keys. Every other extension, an
//! extension with version 0, version 1 without either, another version or value, filters, a
//! work tree, external excludes or attributes and a bare repository refuse. The private
//! configuration carries the object format and the ref storage and nothing else of the
//! extensions.

use super::failure::GitFailure;
use super::format::ObjectFormat;

/// Where the repository keeps its references (`extensions.refstorage`; files when the
/// configuration names none).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefStorage {
    /// `HEAD`, the loose references under `refs/` and `packed-refs`.
    Files,
    /// The tables `reftable/tables.list` names.
    Reftable,
}

impl RefStorage {
    /// The value of `extensions.refstorage` that names it, as `rev-parse --show-ref-format`
    /// prints it.
    pub const fn value(self) -> &'static str {
        match self {
            RefStorage::Files => "files",
            RefStorage::Reftable => "reftable",
        }
    }
}

/// The `core` values every private configuration fixes after its version: not bare; no
/// file-system monitor or untracked cache; the entries compared with the disk on several
/// threads, each by a look at the file itself (listings kept in memory follow a link in a
/// folder's place); and, for the object folder Git reads in place, no commit graph and no
/// multi-pack index, which could describe other objects than the ones there. Paths may pass
/// 260 characters.
const FIXED: &str = "bare = false\nfsmonitor = false\nuntrackedCache = false\npreloadindex = true\nfscache = false\ncommitGraph = false\nmultiPackIndex = false\nlongpaths = true\n";
/// The files beside a pack that Git makes from it are not read either; and the index is read by
/// one thread, from its first entry to its last: several start where a table in it says.
const PACKS: &str = "[pack]\nuseBitmaps = false\nreadReverseIndex = false\n[index]\nthreads = 1\n";

/// A checked repository configuration: its object format, its ref storage and the validated
/// local `core` values (`filemode`, `ignorecase`, `symlinks`, `autocrlf`, `eol`) in the order
/// read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryConfig {
    format: ObjectFormat,
    storage: RefStorage,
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
            storage: RefStorage::Files,
            core: String::new(),
        }
    }

    /// The object format the configuration names, which the rendered one carries.
    pub fn format(&self) -> ObjectFormat {
        self.format
    }

    /// The ref storage the configuration names, which the rendered one carries.
    pub fn storage(&self) -> RefStorage {
        self.storage
    }

    /// The same configuration with the references in files: for a private copy that holds no
    /// reference but its `HEAD`.
    pub fn in_files(&self) -> Self {
        Self {
            storage: RefStorage::Files,
            ..self.clone()
        }
    }

    /// Whether the private configuration makes Git compare names without regard to the case of
    /// ASCII letters (the last `ignorecase` read, as Git takes it).
    pub fn folds_case(&self) -> bool {
        let last = self.core.lines().rfind(|l| l.starts_with("ignorecase"));
        last == Some("ignorecase = true")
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
        let named_storage = match storage {
            None => None,
            Some(named) => Some(
                [RefStorage::Files, RefStorage::Reftable]
                    .into_iter()
                    .find(|storage| storage.value() == named)
                    .ok_or_else(refuse)?,
            ),
        };
        let format = match (version.unwrap_or("0"), format, named_storage) {
            ("0", None, None) => ObjectFormat::Sha1,
            ("1", Some(named), _) => ObjectFormat::ALL
                .into_iter()
                .find(|format| format.value() == named)
                .ok_or_else(refuse)?,
            ("1", None, Some(_)) => ObjectFormat::Sha1,
            _ => return Err(refuse()),
        };
        let storage = named_storage.unwrap_or(RefStorage::Files);
        Ok(Self {
            format,
            storage,
            core,
        })
    }

    /// The private configuration: version 0 for SHA-1 with references in files; otherwise
    /// version 1 and `[extensions]` with `objectformat = sha256` and `refstorage = reftable`
    /// where they apply; the fixed and the validated `core` values; the fixed `pack` and `index`
    /// values.
    pub fn render(&self) -> String {
        let sha256 = self.format != ObjectFormat::Sha1;
        let reftable = self.storage != RefStorage::Files;
        let version = u8::from(sha256 || reftable);
        let mut text = format!(
            "[core]\nrepositoryformatversion = {version}\n{FIXED}{}{PACKS}",
            self.core
        );
        if sha256 || reftable {
            text.push_str("[extensions]\n");
        }
        if sha256 {
            text.push_str(&format!("objectformat = {}\n", self.format.value()));
        }
        if reftable {
            text.push_str(&format!("refstorage = {}\n", self.storage.value()));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "[core]\nrepositoryformatversion = 0\nbare = false\nfsmonitor = false\nuntrackedCache = false\npreloadindex = true\nfscache = false\ncommitGraph = false\nmultiPackIndex = false\nlongpaths = true\n";
    const PACK: &str =
        "[pack]\nuseBitmaps = false\nreadReverseIndex = false\n[index]\nthreads = 1\n";

    fn format_of(listing: &str) -> Option<ObjectFormat> {
        RepositoryConfig::parse(listing).ok().map(|c| c.format())
    }

    /// The references in files change nothing else, and nothing at all where they are already.
    #[test]
    fn the_configuration_in_files_differs_in_the_ref_storage_only() {
        let v1 = "core.repositoryformatversion\n1\0core.ignorecase\ntrue\0";
        let (sha256, tables) = (
            "extensions.objectformat\nsha256\0",
            "extensions.refstorage\nreftable\0",
        );
        let parsed = |listing: String| RepositoryConfig::parse(&listing).unwrap();
        let files = parsed(format!("{v1}{sha256}"));
        assert_eq!(files.in_files(), files);
        assert_eq!(parsed(format!("{v1}{sha256}{tables}")).in_files(), files);
        let sha1 = parsed(format!("{v1}{tables}")).in_files().render();
        assert_eq!(sha1, format!("{BASE}ignorecase = true\n{PACK}"));
    }

    /// Git takes the last value of a key, and none as a comparison byte for byte.
    #[test]
    fn the_case_rule_is_the_last_one_read() {
        let folds = |listing: &str| RepositoryConfig::parse(listing).unwrap().folds_case();
        assert!(!RepositoryConfig::base().folds_case());
        assert!(!folds("core.repositoryformatversion\n0\0"));
        let (yes, no) = ("core.ignorecase\ntrue\0", "core.ignorecase\nfalse\0");
        assert!(folds(yes) && folds(&format!("{no}{yes}core.symlinks\nfalse\0")));
        assert!(!folds(no) && !folds(&format!("{yes}{no}")));
    }

    #[test]
    fn configuration_is_rebuilt_from_validated_core_values_only() {
        assert_eq!(RepositoryConfig::base().render(), format!("{BASE}{PACK}"));
        let listing = "core.repositoryformatversion\n0\0core.filemode\nfalse\0core.bare\nfalse\0core.ignorecase\ntrue\0core.autocrlf\ninput\0core.eol\nlf\0core.hookspath\nC:/x\0alias.x\n!evil\0user.name\nDev\0core.fsmonitor\nC:/hook.bat\0";
        let safe = RepositoryConfig::parse(listing).unwrap().render();
        assert_eq!(
            safe,
            format!(
                "{BASE}filemode = false\nignorecase = true\nautocrlf = input\neol = lf\n{PACK}"
            )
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
            format!(
                "[core]\nrepositoryformatversion = 1\nbare = false\nfsmonitor = false\nuntrackedCache = false\npreloadindex = true\nfscache = false\ncommitGraph = false\nmultiPackIndex = false\nlongpaths = true\nfilemode = false\nsymlinks = false\n{PACK}[extensions]\nobjectformat = sha256\n"
            )
        );
        // Nothing else of the extensions: `refstorage = files` is what Git assumes anyway.
        assert!(!config.render().contains("refstorage"));
        // SHA-1 named explicitly with version 1 is the plain version 0 configuration.
        let sha1 = "core.repositoryformatversion\n1\0extensions.objectformat\nsha1\0core.eol\nlf\0";
        assert_eq!(
            RepositoryConfig::parse(sha1).unwrap().render(),
            format!("{BASE}eol = lf\n{PACK}")
        );
    }

    /// `refstorage` is `files` or `reftable`, with version 1, beside either object format or
    /// alone (SHA-1, as Git writes it for a SHA-1 repository with `reftable` references); the
    /// private configuration carries `reftable` and nothing else new.
    #[test]
    fn the_configuration_accepts_the_ref_storage() {
        let v1 = "core.repositoryformatversion\n1\0";
        let of = |listing: &str| {
            RepositoryConfig::parse(listing)
                .ok()
                .map(|c| (c.format(), c.storage()))
        };
        let (sha1, sha256) = (ObjectFormat::Sha1, ObjectFormat::Sha256);
        let (files, reftable) = (RefStorage::Files, RefStorage::Reftable);
        for (listing, expected) in [
            (
                format!("{v1}extensions.refstorage\nreftable\0"),
                (sha1, reftable),
            ),
            (
                format!("extensions.refstorage\nreftable\0{v1}"),
                (sha1, reftable),
            ),
            (format!("{v1}extensions.refstorage\nfiles\0"), (sha1, files)),
            (
                format!("extensions.objectformat\nsha256\0extensions.refstorage\nreftable\0{v1}"),
                (sha256, reftable),
            ),
            (
                format!("{v1}extensions.objectformat\nsha1\0extensions.refstorage\nreftable\0"),
                (sha1, reftable),
            ),
            (
                format!("{v1}extensions.objectformat\nsha256\0"),
                (sha256, files),
            ),
            (String::new(), (sha1, files)),
        ] {
            assert_eq!(of(&listing), Some(expected), "{listing:?}");
        }
        for refused in [
            "extensions.refstorage\nreftable\0".to_owned(),
            "core.repositoryformatversion\n0\0extensions.refstorage\nreftable\0".to_owned(),
            "core.repositoryformatversion\n2\0extensions.refstorage\nreftable\0".to_owned(),
            format!("{v1}extensions.refstorage\nREFTABLE\0"),
            format!("{v1}extensions.refstorage\nreftables\0"),
            format!("{v1}extensions.refstorage\0"),
            format!("{v1}extensions.refstorage\nfiles\0extensions.refstorage\nreftable\0"),
            format!("{v1}extensions.refstorage\nreftable\0extensions.compatobjectformat\nsha1\0"),
        ] {
            assert_eq!(of(&refused), None, "{refused:?}");
        }
        let fixed = "bare = false\nfsmonitor = false\nuntrackedCache = false\npreloadindex = true\nfscache = false\ncommitGraph = false\nmultiPackIndex = false\nlongpaths = true\n";
        let render = |listing: &str| RepositoryConfig::parse(listing).unwrap().render();
        assert_eq!(
            render(&format!(
                "{v1}extensions.refstorage\nreftable\0core.symlinks\nfalse\0"
            )),
            format!(
                "[core]\nrepositoryformatversion = 1\n{fixed}symlinks = false\n{PACK}[extensions]\nrefstorage = reftable\n"
            )
        );
        assert_eq!(
            render(&format!(
                "{v1}extensions.refstorage\nreftable\0extensions.objectformat\nsha256\0"
            )),
            format!(
                "[core]\nrepositoryformatversion = 1\n{fixed}{PACK}[extensions]\nobjectformat = sha256\nrefstorage = reftable\n"
            )
        );
        // `refstorage = files` alone is the plain version 0 configuration.
        assert_eq!(
            render(&format!("{v1}extensions.refstorage\nfiles\0")),
            format!("{BASE}{PACK}")
        );
    }
}
