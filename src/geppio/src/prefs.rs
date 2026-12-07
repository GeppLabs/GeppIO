//! Interface preferences of the application, in its own profile (`preferences.json`,
//! `kind` `geppio-preferences`, `version` 1; `docs/architecture/data.md`).
//!
//! - Unknown, corrupt, oversized or out-of-range data falls back to defaults; a field this
//!   version does not know is ignored and not written back. A file of another kind or
//!   version is not read.
//! - An unrecognized file is preserved as `preferences.unrecognized-<ms>.json` before the
//!   first write replaces it.
//! - The file is read and written through the data folder ([`geppio_fs::Profile`]): a read
//!   opens the file as itself (a link is refused, never followed) and a write replaces it
//!   atomically, so a crash leaves either the old or the new file. Writes run on the writer's
//!   thread, in the background ([`Prefs::save`]).
use std::time::{SystemTime, UNIX_EPOCH};

use geppio_core::apps::{self, pins};
use geppio_core::stored::{self, LenientFormat};
use geppio_fs::{Disk, Expect, FileName, FsError, Profile, ProfileFile, Writer, limits};
use geppui::ThemeName;
use serde::{Deserialize, Serialize};

/// The preferences file's format, read leniently within its version.
pub const FORMAT: LenientFormat = LenientFormat {
    kind: "geppio-preferences",
    version: 1,
    max_bytes: limits::PREFERENCES,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    /// `geppio-preferences`.
    pub kind: String,
    /// 1.
    pub version: u32,
    /// "light" or "dark".
    pub theme: String,
    /// "auto", "pt-BR" or "en".
    pub locale: String,
    /// "Guia e encaixe no centro" (on by default).
    pub snap_center: bool,
    /// "Ativar expansão horizontal" (off by default).
    pub horizontal_expansion: bool,
    /// Display name of the layout; empty shows "Laboratório".
    pub project_name: String,
    /// The interface scale chosen with Zoom In, Zoom Out and Actual Size (kept across
    /// launches), as a percentage: 50 to 300 in steps of 10; 100 is the default.
    pub zoom: u32,
    /// The apps pinned beside the Workbench in the title bar's switcher, at most
    /// two ids of the official registry. Missing means the default (`["geppio-code"]`);
    /// unknown and repeated ids are dropped on read. Written only once the person chose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned_apps: Option<Vec<String>>,
    /// The file on disk was not a readable v1 document; keep its bytes before replacing it.
    #[serde(skip)]
    pub unrecognized: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            kind: FORMAT.kind.into(),
            version: FORMAT.version,
            theme: "dark".into(),
            locale: "auto".into(),
            snap_center: true,
            horizontal_expansion: false,
            project_name: String::new(),
            zoom: ZOOM_DEFAULT,
            pinned_apps: None,
            unrecognized: false,
        }
    }
}

/// Characters a displayed name never carries: controls, bidi embeddings/overrides/isolates,
/// zero-width and invisible format characters, and line/paragraph separators (they would
/// let a name spoof the text around it).
pub fn hidden_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
        )
}

/// A layout name trimmed, non-empty, at most 60 characters,
/// without hidden characters.
pub fn valid_name(value: &str) -> Option<String> {
    let name = value.trim();
    (!name.is_empty() && name.chars().count() <= 60 && !name.chars().any(hidden_char))
        .then(|| name.to_owned())
}

/// The interface scale's percentages: 50% to 300% in steps of 10%; 100% by default.
pub const ZOOM_MIN: u32 = 50;
pub const ZOOM_MAX: u32 = 300;
pub const ZOOM_STEP: u32 = 10;
pub const ZOOM_DEFAULT: u32 = 100;

/// Whether `percent` is one of the scale's steps.
pub fn valid_zoom(percent: u32) -> bool {
    (ZOOM_MIN..=ZOOM_MAX).contains(&percent) && percent.is_multiple_of(ZOOM_STEP)
}

/// The scale factor of a percentage (`1.1` for 110%).
pub fn zoom_factor(percent: u32) -> f32 {
    percent as f32 / 100.0
}

/// The percentage `steps` steps away (1 for Zoom In, -1 for Zoom Out), within the limits.
pub fn zoom_step(percent: u32, steps: i32) -> u32 {
    let next = i64::from(percent) + i64::from(steps) * i64::from(ZOOM_STEP);
    let next = next.clamp(i64::from(ZOOM_MIN), i64::from(ZOOM_MAX));
    u32::try_from(next).unwrap_or(ZOOM_DEFAULT)
}

/// Replaces `preferences.json` with `bytes` (on the writer's thread), while it is still the
/// file the job read: a file these preferences read is replaced while unchanged; one they do
/// not read (another kind or version, not JSON, too large) is first moved aside as
/// `preferences.unrecognized-<ms>.json`, never written over, and the new file is then written
/// where none is. Only a plain file is moved. A file that cannot be read (a link, a sharing
/// violation) fails the job and is left as it is. When the file changes meanwhile, the job
/// reads it again once and decides again. The job decides all this itself, so a newer save
/// that replaces a queued one never skips it.
fn write_file<D: Disk>(profile: &Profile<D>, bytes: &[u8]) -> Result<(), FsError> {
    match write_once(profile, bytes) {
        Err(FsError::Changed) => write_once(profile, bytes),
        other => other,
    }
}

/// One read, one decision and one write of [`write_file`].
fn write_once<D: Disk>(profile: &Profile<D>, bytes: &[u8]) -> Result<(), FsError> {
    let expect = match profile.read(ProfileFile::Preferences, limits::PREFERENCES) {
        Ok(None) | Err(FsError::Missing) => Expect::Absent,
        Ok(Some(contents)) if !Prefs::parse(&contents.bytes).unrecognized => {
            Expect::Unchanged(contents.witness)
        }
        Ok(Some(contents)) => set_aside(profile, &contents.witness)?,
        Err(FsError::TooLarge) => match profile.entry(ProfileFile::Preferences)? {
            Some(entry) => set_aside(profile, &entry.witness)?,
            None => Expect::Absent,
        },
        Err(error) => return Err(error),
    };
    profile
        .write(
            ProfileFile::Preferences,
            bytes,
            &expect,
            limits::PREFERENCES,
        )
        .map(|_| ())
}

/// Moves the unrecognized file `witness` aside (renamed, not copied: the whole file is kept,
/// whatever its size); the new file is then written where none is.
fn set_aside<D: Disk>(
    profile: &Profile<D>,
    witness: &geppio_fs::Witness,
) -> Result<Expect, FsError> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let aside = FileName::new(&format!("preferences.unrecognized-{stamp}.json"))?;
    profile.rename_to(ProfileFile::Preferences, witness, &aside, false)?;
    Ok(Expect::Absent)
}

impl Prefs {
    pub fn theme(&self) -> ThemeName {
        ThemeName::parse(&self.theme).unwrap_or_default()
    }
    fn sanitized(mut self) -> Self {
        self.kind = FORMAT.kind.into();
        self.version = FORMAT.version;
        self.theme = self.theme().as_str().into();
        if crate::i18n::Preference::parse(&self.locale).is_none() {
            self.locale = "auto".into();
        }
        self.project_name = valid_name(&self.project_name).unwrap_or_default();
        if !valid_zoom(self.zoom) {
            self.zoom = ZOOM_DEFAULT;
        }
        self.pinned_apps = self
            .pinned_apps
            .map(|stored| pins::read(Some(stored.as_slice()), &apps::official_ids()));
        self
    }
    /// The switcher's pinned apps (the default while none was chosen).
    pub fn pinned(&self) -> Vec<String> {
        pins::read(self.pinned_apps.as_deref(), &apps::official_ids())
    }
    /// The interface scale factor of the stored percentage.
    pub fn zoom_factor(&self) -> f32 {
        zoom_factor(self.zoom)
    }
    pub fn locale(&self) -> crate::i18n::Preference {
        crate::i18n::Preference::parse(&self.locale).unwrap_or_default()
    }
    pub fn parse(bytes: &[u8]) -> Self {
        let read = std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| stored::read_lenient::<Prefs>(text, &FORMAT).ok());
        match read {
            Some(p) => p.sanitized(),
            None => Self {
                unrecognized: true,
                ..Self::default()
            },
        }
    }
    pub fn load<D: Disk>(profile: Option<&Profile<D>>) -> Self {
        let Some(profile) = profile else {
            return Self::default();
        };
        // Only a missing file (or data folder) means defaults; a file that exists but cannot
        // be read (a link, too large, changing under the read) is kept aside before the next
        // write, never written over.
        match profile.read(ProfileFile::Preferences, limits::PREFERENCES) {
            Ok(Some(contents)) => Self::parse(&contents.bytes),
            Ok(None) | Err(FsError::Missing) => Self::default(),
            Err(_) => Self {
                unrecognized: true,
                ..Self::default()
            },
        }
    }
    /// Writes the preferences through the writer, in the background (`crate::writes`): the
    /// interface goes on at once, and a failure comes back as the writer's failure. Without a
    /// data folder nothing is written.
    pub fn save<D: Disk>(
        &mut self,
        profile: Option<&Profile<D>>,
        writer: Option<&Writer<D>>,
    ) -> Result<(), FsError> {
        let Some(profile) = profile else {
            return Ok(());
        };
        self.unrecognized = false;
        let clean = self.clone().sanitized();
        let bytes = stored::write(&clean).map_err(|_| FsError::Io)?.into_bytes();
        crate::writes::submit(profile, writer, ProfileFile::Preferences, move |profile| {
            write_file(profile, &bytes)
        })
    }
}

#[cfg(test)]
mod tests {
    use geppio_fs::disk::memory::{MemoryDisk, Step};

    use super::*;

    const FILE: &str = r"C:\Temp\geppio-test-prefs\preferences.json";

    #[test]
    fn the_zoom_is_a_percentage_in_steps_of_ten_within_its_limits() {
        let zoom = |raw: &str| Prefs::parse(raw.as_bytes());
        assert_eq!(Prefs::default().zoom, 100);
        assert_eq!(
            zoom(r#"{"kind":"geppio-preferences","version":1,"zoom":130}"#).zoom,
            130
        );
        // A percentage that is not a step, or out of range, is 100%; so is the earlier
        // exponential level, which this version no longer reads.
        for raw in [
            r#"{"kind":"geppio-preferences","version":1,"zoom":125}"#,
            r#"{"kind":"geppio-preferences","version":1,"zoom":40}"#,
            r#"{"kind":"geppio-preferences","version":1,"zoom":310}"#,
            r#"{"kind":"geppio-preferences","version":1,"zoom":0}"#,
            r#"{"kind":"geppio-preferences","version":1,"zoomLevel":1.5}"#,
        ] {
            let p = zoom(raw);
            assert_eq!((p.zoom, p.unrecognized), (100, false), "{raw}");
        }
        // A value of another type is a corrupt file, as for every field.
        let p = zoom(r#"{"kind":"geppio-preferences","version":1,"zoom":"big"}"#);
        assert_eq!((p.zoom, p.unrecognized), (100, true));
        assert_eq!(zoom_step(100, 1), 110);
        assert_eq!(zoom_step(100, -1), 90);
        assert_eq!(zoom_step(300, 1), 300);
        assert_eq!(zoom_step(50, -1), 50);
        assert_eq!(zoom_step(60, -3), 50);
        assert!((zoom_factor(110) - 1.1).abs() < 1e-6);
        assert_eq!((zoom_factor(50), zoom_factor(300)), (0.5, 3.0));
        let steps: Vec<u32> = (0..=300).filter(|p| valid_zoom(*p)).collect();
        assert_eq!(steps.len(), 26);
        assert_eq!((steps[0], steps[25]), (50, 300));
        // Written as an integer.
        let text = serde_json::to_string(&Prefs::default()).unwrap();
        assert!(text.contains(r#""zoom":100"#), "{text}");
    }

    #[test]
    fn invalid_values_fall_back() {
        assert!(Prefs::parse(b"not json").unrecognized);
        // A repeated key or a body nested too deeply is not read either.
        assert!(
            Prefs::parse(
                br#"{"kind":"geppio-preferences","version":1,"theme":"light","theme":"dark"}"#
            )
            .unrecognized
        );
        let deep = format!(
            r#"{{"kind":"geppio-preferences","version":1,"x":{}{}}}"#,
            "[".repeat(70),
            "]".repeat(70)
        );
        assert!(Prefs::parse(deep.as_bytes()).unrecognized);
        // A file without the envelope, or of another kind, is not read.
        assert!(Prefs::parse(br#"{"version":1,"theme":"light"}"#).unrecognized);
        assert!(Prefs::parse(br#"{"kind":"geppio-workbench","version":1}"#).unrecognized);
        assert_eq!(
            Prefs::parse(br#"{"kind":"geppio-preferences","version":2,"theme":"light"}"#).theme(),
            ThemeName::Dark
        );
        let named = Prefs::parse(
            r#"{"kind":"geppio-preferences","version":1,"locale":"fr","projectName":"  Estúdio  ","snapCenter":false}"#
                .as_bytes(),
        );
        assert_eq!(
            (
                named.locale.as_str(),
                named.project_name.as_str(),
                named.snap_center
            ),
            ("auto", "Estúdio", false)
        );
        assert_eq!(valid_name("a\u{202E}b"), None);
        assert_eq!(valid_name(" Estúdio "), Some("Estúdio".into()));
        let long = format!(
            r#"{{"kind":"geppio-preferences","version":1,"projectName":"{}"}}"#,
            "x".repeat(61)
        );
        assert_eq!(Prefs::parse(long.as_bytes()).project_name, "");
        // A field this version does not know is ignored and not written back.
        let p = Prefs::parse(
            br#"{"kind":"geppio-preferences","version":1,"theme":"neon","sidebarWidth":200}"#,
        );
        assert_eq!((p.theme(), p.unrecognized), (ThemeName::Dark, false));
        let text = serde_json::to_string(&p).unwrap();
        assert!(!text.contains("sidebarWidth"), "{text}");
    }

    #[test]
    fn pinned_apps_are_an_optional_additive_field() {
        // Without the field: the default, and nothing is written for it.
        let plain = Prefs::parse(br#"{"kind":"geppio-preferences","version":1,"theme":"light"}"#);
        assert_eq!(
            (
                plain.pinned_apps.clone(),
                plain.pinned(),
                plain.unrecognized
            ),
            (None, vec!["geppio-code".to_owned()], false)
        );
        let text = serde_json::to_string(&plain).unwrap();
        assert!(!text.contains("pinnedApps"), "{text}");
        // With it: unknown, repeated and Workbench ids are dropped on read.
        let chosen = Prefs::parse(
            br#"{"kind":"geppio-preferences","version":1,"pinnedApps":["workbench","motion","geppio-code","geppio-code"]}"#,
        );
        assert_eq!(chosen.pinned_apps, Some(vec!["geppio-code".to_owned()]));
        assert_eq!(chosen.pinned(), ["geppio-code"]);
        // An empty list is a choice and round-trips.
        let none = Prefs::parse(br#"{"kind":"geppio-preferences","version":1,"pinnedApps":[]}"#);
        assert_eq!(
            (none.pinned_apps.clone(), none.pinned()),
            (Some(vec![]), vec![])
        );
        let text = serde_json::to_string(&none).unwrap();
        assert!(text.contains(r#""pinnedApps":[]"#), "{text}");
        // A field of another type is a corrupt file: defaults, kept aside on write.
        let wrong = Prefs::parse(
            br#"{"kind":"geppio-preferences","version":1,"theme":"light","pinnedApps":"code"}"#,
        );
        assert!(wrong.unrecognized);
        assert_eq!((wrong.theme(), wrong.pinned_apps), (ThemeName::Dark, None));
        // Written and read back through a profile.
        let (_disk, profile) = crate::testkit::memory_profile("prefs");
        let mut prefs = Prefs {
            pinned_apps: Some(vec![]),
            ..Prefs::default()
        };
        prefs.save(Some(&profile), None).unwrap();
        assert_eq!(Prefs::load(Some(&profile)).pinned_apps, Some(vec![]));
    }

    #[test]
    fn round_trip_through_a_profile() {
        let (disk, profile) = crate::testkit::memory_profile("prefs");
        let mut prefs = Prefs {
            theme: "light".into(),
            snap_center: false,
            ..Prefs::default()
        };
        prefs.save(Some(&profile), None).unwrap();
        let mut loaded = Prefs::load(Some(&profile));
        assert_eq!(loaded, prefs);
        loaded.save(Some(&profile), None).unwrap();
        assert_eq!(disk.names(profile.path().as_str()), ["preferences.json"]);
        assert_eq!(Prefs::load::<MemoryDisk>(None), Prefs::default());
    }

    #[test]
    fn invalid_values_are_never_written_and_foreign_files_are_kept() {
        let (disk, profile) = crate::testkit::memory_profile("prefs");
        disk.add_file(FILE, br#"{"version":7,"future":true}"#)
            .unwrap();
        let mut prefs = Prefs::load(Some(&profile));
        assert!(prefs.unrecognized);
        prefs.zoom = 1000;
        prefs.save(Some(&profile), None).unwrap();
        let saved = Prefs::load(Some(&profile));
        assert_eq!((saved.zoom, saved.unrecognized), (100, false));
        let kept: Vec<String> = disk
            .names(profile.path().as_str())
            .into_iter()
            .filter(|name| name.starts_with("preferences.unrecognized-"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(
            disk.file(&format!(r"{}\{}", profile.path(), kept[0]))
                .unwrap(),
            br#"{"version":7,"future":true}"#
        );
        disk.write_file(FILE, &vec![b' '; limits::PREFERENCES + 10])
            .unwrap();
        assert!(Prefs::load(Some(&profile)).unrecognized);
        // A link where the file goes is never read, and a save never follows or moves it.
        disk.remove_entry(FILE).unwrap();
        disk.add_file(r"C:\Temp\elsewhere.json", b"{}").unwrap();
        disk.add_link(FILE, r"C:\Temp\elsewhere.json").unwrap();
        let mut linked = Prefs::load(Some(&profile));
        assert!(linked.unrecognized);
        assert_eq!(linked.save(Some(&profile), None), Err(FsError::Link));
        assert_eq!(disk.file(r"C:\Temp\elsewhere.json").unwrap(), b"{}");
    }

    fn set_aside(disk: &MemoryDisk, profile: &Profile<MemoryDisk>) -> Vec<Vec<u8>> {
        disk.names(profile.path().as_str())
            .into_iter()
            .filter(|name| name.starts_with("preferences.unrecognized-"))
            .filter_map(|name| disk.file(&format!(r"{}\{name}", profile.path())))
            .collect()
    }

    const OTHER: &[u8] = br#"{"kind":"geppio-preferences","version":1,"theme":"light"}"#;

    #[test]
    fn a_file_that_cannot_be_read_fails_the_save_and_is_kept() {
        let (disk, profile) = crate::testkit::memory_profile("prefs");
        disk.add_file(FILE, OTHER).unwrap();
        // A read that fails (a sharing violation, say) is not a file to set aside.
        disk.fail(Step::Read, disk.count(Step::Read) + 1);
        let mut prefs = Prefs::default();
        assert_eq!(prefs.save(Some(&profile), None), Err(FsError::Io));
        assert_eq!(disk.file(FILE).unwrap(), OTHER);
        assert!(set_aside(&disk, &profile).is_empty());
        // An oversized file is set aside whole, and the new file written where none is.
        let big = vec![b' '; limits::PREFERENCES + 10];
        disk.write_file(FILE, &big).unwrap();
        prefs.save(Some(&profile), None).unwrap();
        assert_eq!(set_aside(&disk, &profile), [big]);
        assert_eq!(Prefs::load(Some(&profile)), prefs);
    }

    #[test]
    fn a_file_changed_during_the_save_is_read_again_once() {
        let (disk, profile) = crate::testkit::memory_profile("prefs");
        disk.add_file(FILE, br#"{"kind":"geppio-preferences","version":1}"#)
            .unwrap();
        let mut prefs = Prefs {
            snap_center: false,
            ..Prefs::default()
        };
        // Another writer replaces the file right after the save read it: the write is
        // refused, the file read again, and the save decided again on what is there now.
        disk.rewrite_after_read(disk.count(Step::Read) + 1, OTHER);
        prefs.save(Some(&profile), None).unwrap();
        assert_eq!(Prefs::load(Some(&profile)), prefs);
        assert!(set_aside(&disk, &profile).is_empty());
        // What is there now may be a file to set aside.
        disk.rewrite_after_read(disk.count(Step::Read) + 1, b"not json");
        prefs.save(Some(&profile), None).unwrap();
        assert_eq!(set_aside(&disk, &profile), [b"not json".to_vec()]);
        assert_eq!(Prefs::load(Some(&profile)), prefs);
        // Changed again after the second read: the save fails and the file is kept.
        let next = disk.count(Step::Read) + 1;
        disk.rewrite_after_read(next, OTHER);
        disk.rewrite_after_read(next + 1, OTHER);
        assert_eq!(prefs.save(Some(&profile), None), Err(FsError::Changed));
        assert_eq!(disk.file(FILE).unwrap(), OTHER);
        assert_eq!(set_aside(&disk, &profile).len(), 1);
    }
}
