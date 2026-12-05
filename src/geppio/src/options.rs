//! Launch options. Normal use reads none of the `GEPPIO_TEST_*` hooks: they take
//! effect only together with a valid `GEPPIO_TEST_PROFILE`, an existing directory
//! named `geppio-test-*` directly under the system temp folder, confirmed on disk
//! after resolving links, junctions and short names. A present but rejected test profile
//! disables persistence instead of falling back to the owner's profile.
use std::path::{Component, Path, PathBuf};

use geppui::ThemeName;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// Data directory (preferences). `None` disables persistence.
    pub profile: Option<PathBuf>,
    pub theme: Option<ThemeName>,
    /// Emulated zoom for 125% comparisons on a 100% display.
    pub zoom: f32,
    pub reduced_motion: Option<bool>,
    /// Content size in CSS pixels.
    pub size: Option<(f32, f32)>,
    pub start: Start,
    /// A motion state frozen at a fraction of its duration, for stills.
    pub freeze: Option<(Freeze, f64)>,
    /// Scripted input scenario for traces.
    pub script: Option<Script>,
    /// JSON-lines trace file (inside the test profile).
    pub trace: Option<PathBuf>,
    /// Milliseconds each file of a filtered replacement holds its document transaction
    /// before its checks and write (`GEPPIO_TEST_REPLACE_HOLD`, at most 5,000): the
    /// flows' deterministic "in flight" window.
    pub replace_hold: Option<u64>,
    /// `GEPPIO_TEST_CRASH=1`: a background thread panics shortly after the window opens,
    /// to exercise the crash report.
    pub crash: bool,
    /// `--geppio-demo-fixtures`: the demonstration widgets. Without it the first run is
    /// empty and stored demo widgets are retired.
    pub demo_fixtures: bool,
    /// `GEPPIO_TEST_LANGUAGE` (`pt-BR` or `en`): the interface language, whatever the
    /// stored preference and the system language say.
    pub language: Option<crate::i18n::Preference>,
    /// `GEPPIO_TEST_PROJECT`: the folder "Abrir pasta" opens instead of asking the system's
    /// folder dialog; a `geppio-test-*` folder directly under the system temp folder, other
    /// than the test profile.
    pub project: Option<PathBuf>,
    /// `GEPPIO_TEST_AUTOMATION=1`: serve the automation channel on standard input and output.
    /// Only a build with the `automation` feature has the channel; every other build ignores
    /// this.
    pub automation: bool,
}

/// Whether the command line asks for the demonstration widgets (`--geppio-demo-fixtures`).
/// Raw OS arguments: a non-Unicode argument never panics and simply does not match.
pub fn demo_requested(args: impl IntoIterator<Item = std::ffi::OsString>) -> bool {
    args.into_iter()
        .skip(1)
        .any(|a| a == "--geppio-demo-fixtures")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Docked,
    Collapsed,
    Peek,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freeze {
    Collapse,
    Expand,
    Peek,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    CollapseFull,
    CollapseInterrupt,
    Peek,
    PeekInterrupt,
    Bottom,
    Theme,
    /// Workbench → GeppIO Code and back through the app switcher.
    AppSwitch,
}

impl Script {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "collapse-full" => Self::CollapseFull,
            "collapse-interrupt" => Self::CollapseInterrupt,
            "peek" => Self::Peek,
            "peek-interrupt" => Self::PeekInterrupt,
            "bottom" => Self::Bottom,
            "theme" => Self::Theme,
            "app-switch" => Self::AppSwitch,
            _ => return None,
        })
    }
}

fn parse_freeze(value: &str) -> Option<(Freeze, f64)> {
    let (state, fraction) = value.split_once('@')?;
    let fraction: f64 = fraction
        .parse()
        .ok()
        .filter(|f: &f64| (0.0..=1.0).contains(f))?;
    let state = match state {
        "collapse" => Freeze::Collapse,
        "expand" => Freeze::Expand,
        "peek" => Freeze::Peek,
        "bottom" => Freeze::Bottom,
        _ => return None,
    };
    Some((state, fraction))
}

/// The vendor folder and the application's folder inside it, under `%APPDATA%`.
const PROFILE_PARTS: [&str; 2] = ["GeppLabs", "GeppIO"];

/// Folders of other programs under `%APPDATA%` that this application never reads or writes.
pub const FOREIGN_FOLDERS: [&str; 2] = ["geppio", "geppio-native"];

/// The application's own data folder: `%APPDATA%\GeppLabs\GeppIO`.
pub fn default_profile(app_data: Option<&Path>) -> Option<PathBuf> {
    app_data
        .filter(|p| p.is_absolute())
        .map(|base| base.join(PROFILE_PARTS[0]).join(PROFILE_PARTS[1]))
}

/// The owner profile. The deepest existing folder of the pair (the profile, else the vendor
/// folder) must be a plain directory (`canonical` rejects links and junctions) that resolves
/// outside every foreign folder, so the application can never write another program's data.
/// Missing folders are created later as plain directories.
pub fn owner_profile(
    app_data: Option<&Path>,
    exists: impl Fn(&Path) -> bool,
    canonical: impl Fn(&Path) -> Option<PathBuf>,
) -> Option<PathBuf> {
    let base = app_data.filter(|p| p.is_absolute())?;
    let profile = default_profile(app_data)?;
    let vendor = base.join(PROFILE_PARTS[0]);
    let existing = if exists(&profile) {
        &profile
    } else if exists(&vendor) {
        &vendor
    } else {
        return Some(profile);
    };
    let resolved = canonical(existing)?;
    let foreign = FOREIGN_FOLDERS
        .iter()
        .filter_map(|name| canonical(&base.join(name)))
        .any(|folder| within(&resolved, &folder));
    (!foreign).then_some(profile)
}

fn same_component(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    match (a.to_str(), b.to_str()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => a == b,
    }
}

/// `path` equals `base` or lies under it, per component and without regard to ASCII case.
fn within(path: &Path, base: &Path) -> bool {
    let (path, base): (Vec<_>, Vec<_>) = (path.components().collect(), base.components().collect());
    path.len() >= base.len()
        && path
            .iter()
            .zip(&base)
            .all(|(a, b)| same_component(a.as_os_str(), b.as_os_str()))
}

/// The name every disposable test profile folder starts with.
const TEST_PROFILE_PREFIX: &str = "geppio-test-";

/// `value` is exactly `<temp>\geppio-test-<[A-Za-z0-9_-]+>`, compared per component
/// without regard to ASCII case, with no `.`/`..` components.
pub fn lexically_valid(value: &Path, temp: &Path) -> bool {
    if !value.is_absolute()
        || value
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return false;
    }
    let (value, temp): (Vec<_>, Vec<_>) =
        (value.components().collect(), temp.components().collect());
    if value.len() != temp.len() + 1
        || !value
            .iter()
            .zip(&temp)
            .all(|(a, b)| same_component(a.as_os_str(), b.as_os_str()))
    {
        return false;
    }
    value
        .last()
        .and_then(|c| c.as_os_str().to_str())
        .and_then(|name| {
            name.get(..TEST_PROFILE_PREFIX.len())
                .filter(|p| p.eq_ignore_ascii_case(TEST_PROFILE_PREFIX))
                .map(|_| &name[TEST_PROFILE_PREFIX.len()..])
        })
        .is_some_and(|tail| {
            !tail.is_empty()
                && tail.len() <= 64
                && tail
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
}

/// Lexical rule plus the same rule on the resolved paths: a junction, symbolic link or
/// redirected temp component makes the canonical paths disagree and the profile is rejected.
pub fn validated_test_profile(
    value: &Path,
    temp: &Path,
    canonical: &impl Fn(&Path) -> Option<PathBuf>,
) -> Option<PathBuf> {
    if !lexically_valid(value, temp) {
        return None;
    }
    let (resolved, resolved_temp) = (canonical(value)?, canonical(temp)?);
    lexically_valid(&resolved, &resolved_temp).then(|| value.to_path_buf())
}

/// Resolves an existing, non-link directory.
pub fn canonical_dir(path: &Path) -> Option<PathBuf> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return None;
    }
    std::fs::canonicalize(path).ok()
}

fn trace_name(value: &str) -> Option<&str> {
    let stem = value.strip_suffix(".jsonl")?;
    let upper = stem.to_ascii_uppercase();
    let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT")) && upper.len() == 4);
    if device {
        return None;
    }
    (!stem.is_empty()
        && stem.len() <= 64
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    .then_some(value)
}

impl Options {
    pub fn from_env(
        get: impl Fn(&str) -> Option<String>,
        temp: &Path,
        canonical: impl Fn(&Path) -> Option<PathBuf>,
    ) -> Self {
        let owner = owner_profile(
            get("APPDATA").as_deref().map(Path::new),
            |p| std::fs::symlink_metadata(p).is_ok(),
            &canonical,
        );
        let Some(requested) = get("GEPPIO_TEST_PROFILE") else {
            return Self {
                profile: owner,
                zoom: 1.0,
                ..Self::default()
            };
        };
        // A redirected TMP/TEMP must not place a test profile inside the roaming profiles
        // (the application's own data folder or another program's).
        let app_data = get("APPDATA").and_then(|a| canonical(Path::new(&a)));
        let inside_app_data = |p: &Path| app_data.as_ref().is_some_and(|app| within(p, app));
        let checked = validated_test_profile(Path::new(&requested), temp, &canonical)
            .filter(|p| canonical(p).is_some_and(|resolved| !inside_app_data(&resolved)));
        let Some(test_profile) = checked else {
            // Never fall back to the owner's data when a test asked for isolation.
            return Self {
                profile: None,
                zoom: 1.0,
                ..Self::default()
            };
        };
        let size = get("GEPPIO_TEST_SIZE").and_then(|v| {
            let (w, h) = v.split_once('x')?;
            let (w, h): (f32, f32) = (w.parse().ok()?, h.parse().ok()?);
            let ok = |v: f32| v.is_finite() && (320.0..=8192.0).contains(&v);
            (ok(w) && ok(h)).then_some((w, h))
        });
        Self {
            theme: get("GEPPIO_TEST_THEME")
                .as_deref()
                .and_then(ThemeName::parse),
            zoom: get("GEPPIO_TEST_ZOOM")
                .and_then(|v| v.parse().ok())
                .filter(|z: &f32| (0.5..=3.0).contains(z))
                .unwrap_or(1.0),
            reduced_motion: get("GEPPIO_TEST_REDUCED_MOTION").map(|v| v == "1"),
            size,
            start: match get("GEPPIO_TEST_START").as_deref() {
                Some("collapsed") => Start::Collapsed,
                Some("peek") => Start::Peek,
                _ => Start::Docked,
            },
            freeze: get("GEPPIO_TEST_FREEZE").as_deref().and_then(parse_freeze),
            script: get("GEPPIO_TEST_SCRIPT").as_deref().and_then(Script::parse),
            trace: get("GEPPIO_TEST_TRACE")
                .as_deref()
                .and_then(trace_name)
                .map(|name| test_profile.join(name)),
            replace_hold: get("GEPPIO_TEST_REPLACE_HOLD")
                .and_then(|v| v.parse().ok())
                .filter(|ms: &u64| (1..=5000).contains(ms)),
            crash: get("GEPPIO_TEST_CRASH").as_deref() == Some("1"),
            language: get("GEPPIO_TEST_LANGUAGE")
                .as_deref()
                .and_then(crate::i18n::Preference::parse)
                .filter(|p| *p != crate::i18n::Preference::Auto),
            project: get("GEPPIO_TEST_PROJECT")
                .and_then(|p| validated_test_profile(Path::new(&p), temp, &canonical))
                .filter(|p| canonical(p).is_some_and(|resolved| !inside_app_data(&resolved)))
                .filter(|p| match (canonical(p), canonical(&test_profile)) {
                    (Some(project), Some(profile)) => !within(&project, &profile),
                    _ => false,
                }),
            automation: get("GEPPIO_TEST_AUTOMATION").as_deref() == Some("1"),
            profile: Some(test_profile),
            demo_fixtures: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_fixtures_need_the_exact_argument() {
        let args = |list: &[&str]| {
            list.iter()
                .map(std::ffi::OsString::from)
                .collect::<Vec<_>>()
        };
        assert!(!demo_requested(args(&["geppio.exe"])));
        assert!(demo_requested(args(&[
            "geppio.exe",
            "--geppio-demo-fixtures"
        ])));
        // The program name never counts, and near misses are ignored.
        assert!(!demo_requested(args(&["--geppio-demo-fixtures"])));
        assert!(!demo_requested(args(&[
            "geppio.exe",
            "--geppio-demo-fixtures=1"
        ])));
        assert!(!demo_requested(args(&[
            "geppio.exe",
            "--GEPPIO-DEMO-FIXTURES"
        ])));
    }

    fn identity(p: &Path) -> Option<PathBuf> {
        Some(p.to_path_buf())
    }

    #[test]
    fn test_profiles_are_confined_to_temp() {
        let temp = Path::new(r"C:\Temp");
        let ok = |v: &str| validated_test_profile(Path::new(v), temp, &identity).is_some();
        assert!(ok(r"C:\Temp\geppio-test-abc"));
        assert!(
            ok(r"c:\temp\GEPPIO-TEST-abc"),
            "case-insensitive like the file system"
        );
        assert!(
            !ok(r"C:\Temp\geppio-test-abc\data"),
            "only the directory itself"
        );
        assert!(!ok(r"C:\Temp\geppio-test-"));
        assert!(!ok(r"C:\Temp\geppio-test-a.b"));
        assert!(!ok(r"C:\Temp2\geppio-test-abc"), "prefix of another path");
        assert!(!ok(r"C:\Temp\geppio-smoke-abc"));
        assert!(!ok(r"C:\Temp\geppio-test-a\..\..\x"));
        assert!(!ok(r"C:\Users\x\AppData\Roaming\geppio"));
        assert!(!ok("relative"));
    }

    #[test]
    fn a_resolved_path_outside_temp_is_rejected() {
        let temp = Path::new(r"C:\Temp");
        // A junction at the test directory resolves into the legacy profile folder.
        let junction = |p: &Path| {
            Some(if p.ends_with("geppio-test-j") {
                PathBuf::from(r"C:\Users\x\AppData\Roaming\geppio")
            } else {
                p.to_path_buf()
            })
        };
        assert!(
            validated_test_profile(Path::new(r"C:\Temp\geppio-test-j"), temp, &junction).is_none()
        );
        // A missing directory is rejected.
        assert!(
            validated_test_profile(Path::new(r"C:\Temp\geppio-test-m"), temp, &|_: &Path| None)
                .is_none()
        );
    }

    #[test]
    fn hooks_need_a_valid_test_profile_and_never_reach_the_owner_profile() {
        let temp = Path::new(r"C:\Temp");
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        let owner = Options::from_env(
            env(&[
                ("APPDATA", r"C:\Users\x\AppData\Roaming"),
                ("GEPPIO_TEST_SCRIPT", "theme"),
                ("GEPPIO_TEST_REPLACE_HOLD", "900"),
                ("GEPPIO_TEST_CRASH", "1"),
            ]),
            temp,
            identity,
        );
        assert!(!owner.crash, "the crash hook needs a test profile");
        assert!(
            !owner.automation,
            "the automation channel needs a test profile"
        );
        assert_eq!((owner.language, owner.project), (None, None));
        assert_eq!(
            owner.replace_hold, None,
            "the replacement hold needs a test profile"
        );
        assert_eq!(
            owner.profile.unwrap(),
            Path::new(r"C:\Users\x\AppData\Roaming\GeppLabs\GeppIO")
        );
        assert_eq!(owner.script, None, "hooks are ignored outside test mode");
        let rejected = Options::from_env(
            env(&[
                ("APPDATA", r"C:\Users\x\AppData\Roaming"),
                ("GEPPIO_TEST_PROFILE", r"C:\Users\x\AppData\Roaming\geppio"),
                ("GEPPIO_TEST_SCRIPT", "theme"),
                ("GEPPIO_TEST_AUTOMATION", "1"),
            ]),
            temp,
            identity,
        );
        assert_eq!((rejected.profile, rejected.script), (None, None));
        assert!(
            !rejected.automation,
            "a rejected test profile starts no channel"
        );
        let test = Options::from_env(
            env(&[
                ("GEPPIO_TEST_PROFILE", r"C:\Temp\geppio-test-a"),
                ("GEPPIO_TEST_ZOOM", "1.25"),
                ("GEPPIO_TEST_SIZE", "1280x800"),
                ("GEPPIO_TEST_FREEZE", "collapse@0.5"),
                ("GEPPIO_TEST_SCRIPT", "peek"),
                ("GEPPIO_TEST_TRACE", "trace.jsonl"),
                ("GEPPIO_TEST_REPLACE_HOLD", "900"),
                ("GEPPIO_TEST_CRASH", "1"),
                ("GEPPIO_TEST_AUTOMATION", "1"),
                ("GEPPIO_TEST_LANGUAGE", "en"),
                ("GEPPIO_TEST_PROJECT", r"C:\Temp\geppio-test-a-project"),
            ]),
            temp,
            identity,
        );
        assert!(test.crash);
        assert!(test.automation);
        assert_eq!(test.language, Some(crate::i18n::Preference::En));
        assert_eq!(
            test.project.unwrap(),
            Path::new(r"C:\Temp\geppio-test-a-project")
        );
        assert_eq!(test.replace_hold, Some(900));
        assert_eq!(test.zoom, 1.25);
        assert_eq!(test.size, Some((1280.0, 800.0)));
        assert_eq!(test.freeze, Some((Freeze::Collapse, 0.5)));
        assert_eq!(test.script, Some(Script::Peek));
        assert_eq!(
            test.trace.unwrap(),
            Path::new(r"C:\Temp\geppio-test-a\trace.jsonl")
        );
        assert_eq!(default_profile(Some(Path::new("relative"))), None);
        // TMP/TEMP redirected into the roaming profile: the test profile is refused.
        let redirected = Options::from_env(
            env(&[
                ("APPDATA", r"C:\Users\x\AppData\Roaming"),
                (
                    "GEPPIO_TEST_PROFILE",
                    r"C:\Users\x\AppData\Roaming\geppio\geppio-test-a",
                ),
            ]),
            Path::new(r"C:\Users\x\AppData\Roaming\geppio"),
            identity,
        );
        assert_eq!(redirected.profile, None);
    }

    #[test]
    fn owner_profile_never_resolves_into_foreign_data() {
        let app = Path::new(r"C:\Users\x\AppData\Roaming");
        let vendor = app.join("GeppLabs");
        let own = vendor.join("GeppIO");
        let missing = owner_profile(Some(app), |_| false, |_| None);
        assert_eq!(missing.as_deref(), Some(own.as_path()));
        let plain = owner_profile(Some(app), |_| true, identity);
        assert_eq!(plain.as_deref(), Some(own.as_path()));
        // A junction at the profile into each foreign folder (resolved by the canonicaliser).
        for folder in ["GEPPIO", "geppio-native"] {
            let into_foreign = |p: &Path| {
                Some(if p == own.as_path() {
                    app.join(folder).join("sub")
                } else {
                    p.to_path_buf()
                })
            };
            assert_eq!(owner_profile(Some(app), |_| true, into_foreign), None);
        }
        // Only the vendor folder exists, as a junction into a foreign folder.
        let vendor_only = |p: &Path| p == vendor.as_path();
        let vendor_into_foreign = |p: &Path| {
            Some(if p == vendor.as_path() {
                app.join("geppio")
            } else {
                p.to_path_buf()
            })
        };
        assert_eq!(
            owner_profile(Some(app), vendor_only, vendor_into_foreign),
            None
        );
        assert_eq!(
            owner_profile(Some(app), vendor_only, identity).as_deref(),
            Some(own.as_path())
        );
        // A link the canonicaliser refuses to follow.
        assert_eq!(owner_profile(Some(app), |_| true, |_| None), None);
    }

    #[test]
    fn invalid_test_inputs_are_ignored() {
        for bad in [
            r"..\x.jsonl",
            "..",
            "preferences.json",
            "x:ads.jsonl",
            "NUL",
            "nul.jsonl",
            "COM1.jsonl",
            "a/b.jsonl",
            ".jsonl",
        ] {
            assert_eq!(trace_name(bad), None, "{bad}");
        }
        for bad in [
            "collapse@NaN",
            "collapse@2",
            "collapse@-1",
            "other@0.5",
            "collapse",
        ] {
            assert_eq!(parse_freeze(bad), None, "{bad}");
        }
        assert_eq!(Script::parse("unknown"), None);
        assert_eq!(Script::parse("app-switch"), Some(Script::AppSwitch));
    }

    #[test]
    fn language_project_and_automation_hooks_are_validated() {
        let temp = Path::new(r"C:\Temp");
        let with = |pairs: Vec<(&'static str, &'static str)>| {
            let mut all = vec![("GEPPIO_TEST_PROFILE", r"C:\Temp\geppio-test-a")];
            all.extend(pairs);
            Options::from_env(
                move |k: &str| {
                    all.iter()
                        .find(|(key, _)| *key == k)
                        .map(|(_, v)| v.to_string())
                },
                temp,
                identity,
            )
        };
        // Only the two interface languages, never the system default or another value.
        for (value, expected) in [
            ("pt-BR", Some(crate::i18n::Preference::PtBr)),
            ("en", Some(crate::i18n::Preference::En)),
            ("auto", None),
            ("fr", None),
            ("EN", None),
        ] {
            assert_eq!(
                with(vec![("GEPPIO_TEST_LANGUAGE", value)]).language,
                expected
            );
        }
        // The project is another disposable folder directly under temp: never the profile,
        // a nested folder, a relative path or anything outside temp.
        for bad in [
            r"C:\Temp\geppio-test-a",
            r"C:\Temp\GEPPIO-TEST-A",
            r"C:\Temp\geppio-test-a\project",
            r"C:\Temp\project",
            r"C:\Users\x\geppio-test-p",
            "geppio-test-p",
            r"C:\Temp\geppio-test-p\..\..\x",
        ] {
            let project = with(vec![("GEPPIO_TEST_PROJECT", bad)]).project;
            assert_eq!(project, None, "{bad}");
        }
        // Only the exact value `1` starts the channel.
        for value in ["0", "true", "yes", ""] {
            assert!(
                !with(vec![("GEPPIO_TEST_AUTOMATION", value)]).automation,
                "{value}"
            );
        }
    }
}
