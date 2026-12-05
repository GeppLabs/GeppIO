//! Interface preferences of the application, in its own profile (`preferences.json`,
//! `kind` `geppio-preferences`, `version` 1; `docs/architecture/data.md`).
//!
//! - Unknown, corrupt, oversized or out-of-range data falls back to defaults; a field this
//!   version does not know is ignored and not written back. A file of another kind or
//!   version is not read.
//! - An unrecognized file is preserved as `preferences.unrecognized-<ms>.json` before the
//!   first write replaces it.
//! - Writes go to a freshly created, uniquely named temporary file that is flushed to disk and
//!   then renamed over the target, so links are never followed and a crash leaves either the
//!   old or the new file.
use std::{
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use geppio_core::apps::{self, pins};
use geppio_core::stored::{self, Format};
use geppui::ThemeName;
use serde::{Deserialize, Serialize};

const FILE: &str = "preferences.json";
const MAX_BYTES: u64 = 64 * 1024;
/// The preferences file's format.
pub const FORMAT: Format = Format {
    kind: "geppio-preferences",
    version: 1,
    max_bytes: MAX_BYTES as usize,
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
    /// Page zoom level of the default menu's Zoom In / Zoom Out / Actual Size (kept
    /// across launches): factor 1.2^level, 0 is 100%.
    pub zoom_level: f64,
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
            zoom_level: 0.0,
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

/// A layout name trimmed, non-empty, at most 60 UTF-16 units,
/// without hidden characters.
pub fn valid_name(value: &str) -> Option<String> {
    let name = value.trim();
    (!name.is_empty() && name.encode_utf16().count() <= 60 && !name.chars().any(hidden_char))
        .then(|| name.to_owned())
}

/// The zoom limits (factor 0.25 to 5) as levels of 1.2.
pub const ZOOM_LEVELS: (f64, f64) = (-7.6035, 8.8274);

/// Zoom factor of a level (`1.2^level`).
pub fn zoom_factor(level: f64) -> f32 {
    1.2f64.powf(level) as f32
}

/// The next level of the menu's Zoom In (+0.5) / Zoom Out (−0.5), within the limits.
pub fn zoom_step(level: f64, by: f64) -> f64 {
    (level + by).clamp(ZOOM_LEVELS.0, ZOOM_LEVELS.1)
}

fn within(value: f64, min: f64, max: f64, initial: f64) -> f64 {
    if value.is_finite() && (min..=max).contains(&value) {
        value
    } else {
        initial
    }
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
        self.zoom_level = within(self.zoom_level, ZOOM_LEVELS.0, ZOOM_LEVELS.1, 0.0);
        self.pinned_apps = self
            .pinned_apps
            .map(|stored| pins::read(Some(stored.as_slice()), &apps::official_ids()));
        self
    }
    /// The switcher's pinned apps (the default while none was chosen).
    pub fn pinned(&self) -> Vec<String> {
        pins::read(self.pinned_apps.as_deref(), &apps::official_ids())
    }
    /// The page zoom factor of the stored level.
    pub fn zoom_factor(&self) -> f32 {
        zoom_factor(self.zoom_level)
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
    pub fn load(profile: Option<&Path>) -> Self {
        let Some(path) = profile.map(|p| p.join(FILE)) else {
            return Self::default();
        };
        // Only a missing file means defaults; a file that exists but cannot be opened is
        // kept aside before the next write, never written over.
        let file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(_) => {
                return Self {
                    unrecognized: true,
                    ..Self::default()
                };
            }
        };
        let mut bytes = Vec::new();
        if file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err()
            || bytes.len() as u64 > MAX_BYTES
        {
            return Self {
                unrecognized: true,
                ..Self::default()
            };
        }
        Self::parse(&bytes)
    }
    pub fn save(&mut self, profile: Option<&PathBuf>) -> std::io::Result<()> {
        let Some(dir) = profile else { return Ok(()) };
        std::fs::create_dir_all(dir)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let target = dir.join(FILE);
        if self.unrecognized && target.exists() {
            // Moved aside, not copied: the whole file is kept without being read, whatever its
            // size, and a link is moved rather than followed.
            std::fs::rename(
                &target,
                dir.join(format!("preferences.unrecognized-{stamp}.json")),
            )?;
        }
        self.unrecognized = false;
        let clean = self.clone().sanitized();
        let bytes = stored::write(&clean).map_err(std::io::Error::other)?;
        let temp = dir.join(format!("{FILE}.{}-{stamp}.tmp", std::process::id()));
        let written = (|| {
            let mut file = std::fs::File::options()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            file.write_all(bytes.as_bytes())?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&temp, &target)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_profile(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("geppio-test-prefs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn zoom_level_stays_within_zoom_limits() {
        assert_eq!(Prefs::default().zoom_level, 0.0);
        assert_eq!(
            Prefs::parse(br#"{"kind":"geppio-preferences","version":1,"zoomLevel":1.5}"#)
                .zoom_level,
            1.5
        );
        // Out of range or not a number falls back to 100%.
        for raw in [
            br#"{"kind":"geppio-preferences","version":1,"zoomLevel":40}"#.as_slice(),
            br#"{"kind":"geppio-preferences","version":1,"zoomLevel":-9}"#,
            br#"{"kind":"geppio-preferences","version":1,"zoomLevel":"big"}"#,
        ] {
            let p = Prefs::parse(raw);
            assert!(p.zoom_level == 0.0 || p.unrecognized, "{p:?}");
        }
        assert_eq!(zoom_step(8.5, 0.5), ZOOM_LEVELS.1);
        assert_eq!(zoom_step(-7.5, -0.5), ZOOM_LEVELS.0);
        assert!((zoom_factor(1.0) - 1.2).abs() < 1e-6);
        assert!(zoom_factor(ZOOM_LEVELS.0) >= 0.249 && zoom_factor(ZOOM_LEVELS.1) <= 5.001);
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
        let dir = temp_profile("pins");
        let mut prefs = Prefs {
            pinned_apps: Some(vec![]),
            ..Prefs::default()
        };
        prefs.save(Some(&dir)).unwrap();
        assert_eq!(Prefs::load(Some(&dir)).pinned_apps, Some(vec![]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn round_trip_through_a_profile() {
        let dir = temp_profile("round");
        let mut prefs = Prefs {
            theme: "light".into(),
            snap_center: false,
            ..Prefs::default()
        };
        prefs.save(Some(&dir)).unwrap();
        let mut loaded = Prefs::load(Some(&dir));
        assert_eq!(loaded, prefs);
        loaded.save(Some(&dir)).unwrap();
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(Prefs::load(None), Prefs::default());
    }

    #[test]
    fn non_finite_values_are_never_written_and_foreign_files_are_kept() {
        let dir = temp_profile("foreign");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), br#"{"version":7,"future":true}"#).unwrap();
        let mut prefs = Prefs::load(Some(&dir));
        assert!(prefs.unrecognized);
        prefs.zoom_level = f64::NAN;
        prefs.save(Some(&dir)).unwrap();
        let saved = Prefs::load(Some(&dir));
        assert_eq!((saved.zoom_level, saved.unrecognized), (0.0, false));
        let kept: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("preferences.unrecognized-")
            })
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(
            std::fs::read(kept[0].path()).unwrap(),
            br#"{"version":7,"future":true}"#
        );
        std::fs::write(dir.join(FILE), vec![b' '; (MAX_BYTES + 10) as usize]).unwrap();
        assert!(Prefs::load(Some(&dir)).unrecognized);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
