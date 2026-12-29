//! Launch options. The data folder is the owner's (`geppio_fs::profile::locate::owner`).
//! Normal use reads none of the `GEPPIO_TEST_*` hooks: they take effect only together with a
//! valid `GEPPIO_TEST_PROFILE`, an existing folder named `geppio-test-*` directly under the
//! system temp folder, confirmed on disk after resolving links, junctions and short names
//! (`geppio_fs::profile::locate::test`). A present but rejected test profile disables
//! persistence instead of falling back to the owner's profile.
use std::path::{Path, PathBuf};

use geppio_core::workbench::{Registry, WidgetSet};
use geppio_fs::profile::locate::{self, Location};
use geppio_fs::{AbsPath, Disk, FileName, Profile, RealDisk};
use geppui::ThemeName;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// The data folder. `None` disables persistence.
    pub profile: Option<Profile>,
    /// The writer of the data folder, started by `main` once the profile is known; `None`
    /// without a data folder and in view tests.
    pub writes: Option<crate::writes::Writes>,
    /// The plugins the application has. None is installed yet: only [`Options::test_plugins`] gives
    /// it some, after these options were read.
    pub plugins: crate::plugins_start::Had,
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
    /// `GEPPIO_TEST_SAMPLES=1`: the workbench offers the sample widgets and a fresh profile
    /// starts with them. Only a build with the `automation` feature has them; every other
    /// build ignores this.
    pub samples: bool,
    /// `GEPPIO_TEST_PLUGINS`: the names of test plugins, divided by commas, that the application
    /// starts with, each allowed its widgets; a name that is not one ends the start. Only a build
    /// with the `automation` feature has them; every other build ignores this.
    pub test_plugins: Option<String>,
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

/// A trace file name: `<1 to 64 of A-Z, a-z, 0-9, - and _>.jsonl`, a valid file name (never a
/// device name).
fn trace_name(value: &str) -> Option<&str> {
    let stem = value.strip_suffix(".jsonl")?;
    (!stem.is_empty()
        && stem.len() <= 64
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && FileName::new(value).is_ok())
    .then_some(value)
}

/// The data folder at a validated location, on the real disk.
fn profile_at(location: Result<Location, geppio_fs::FsError>) -> Option<Profile> {
    location
        .ok()
        .and_then(|location| Profile::new(RealDisk, location).ok())
}

impl Options {
    /// The options of a launch: `get` reads the environment, `temp` is the system temp
    /// folder and `disk` validates the data folder and the test folders.
    pub fn from_env(get: impl Fn(&str) -> Option<String>, temp: &Path, disk: &impl Disk) -> Self {
        let app_data = get("APPDATA");
        let Some(requested) = get("GEPPIO_TEST_PROFILE") else {
            return Self {
                profile: profile_at(locate::owner(disk, app_data.as_deref())),
                zoom: 1.0,
                ..Self::default()
            };
        };
        // A redirected TMP/TEMP must not place a test profile inside the roaming profiles
        // (the application's own data folder or another program's).
        let Some(test_profile) =
            profile_at(locate::test(disk, &requested, temp, app_data.as_deref()))
        else {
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
        // The project is another disposable folder, never the test profile or inside it.
        let outside_profile = |project: &AbsPath| match (
            disk.canonical(project),
            disk.canonical(test_profile.path()),
        ) {
            (Ok(project), Ok(profile)) => !project.within(&profile),
            _ => false,
        };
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
                .map(|name| test_profile.path().to_path_buf().join(name)),
            replace_hold: get("GEPPIO_TEST_REPLACE_HOLD")
                .and_then(|v| v.parse().ok())
                .filter(|ms: &u64| (1..=5000).contains(ms)),
            crash: get("GEPPIO_TEST_CRASH").as_deref() == Some("1"),
            language: get("GEPPIO_TEST_LANGUAGE")
                .as_deref()
                .and_then(crate::i18n::Preference::parse)
                .filter(|p| *p != crate::i18n::Preference::Auto),
            project: get("GEPPIO_TEST_PROJECT")
                .and_then(|p| locate::disposable(disk, &p, temp, app_data.as_deref()).ok())
                .filter(outside_profile)
                .map(|p| p.to_path_buf()),
            automation: get("GEPPIO_TEST_AUTOMATION").as_deref() == Some("1"),
            samples: get("GEPPIO_TEST_SAMPLES").as_deref() == Some("1"),
            test_plugins: get("GEPPIO_TEST_PLUGINS"),
            profile: Some(test_profile),
            writes: None,
            plugins: Default::default(),
        }
    }

    /// The writer of the data folder, once `main` started it.
    pub fn writer(&self) -> Option<geppio_fs::Writer> {
        crate::writes::writer(&self.writes).cloned()
    }

    /// The data folder and its writer.
    pub fn folder(&self) -> crate::writes::Folder {
        (self.profile.clone(), self.writer())
    }

    /// What the workbench opens with: the widgets of `registry`, and the product's start and
    /// presets, or in the test-only build the samples' when `GEPPIO_TEST_SAMPLES` asks for them.
    pub fn widgets(&self, registry: Registry) -> WidgetSet {
        #[cfg(feature = "automation")]
        if self.samples {
            return geppio_core::workbench::samples::widgets_of(registry);
        }
        geppio_core::workbench::product::widgets_of(registry)
    }
}

/// The folders a chosen project must not contain: the profile in use, the application's
/// default data folder and the folders of other programs it never writes
/// ([`geppio_fs::profile::locate::FOREIGN`]). An empty list (no profile and no `APPDATA`)
/// makes the Explorer refuse every project.
pub fn protected_folders(profile: Option<&geppio_fs::Profile>) -> Vec<PathBuf> {
    use geppio_fs::profile::locate::{APPLICATION, FOREIGN, VENDOR};
    let app_data = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|base| base.is_absolute());
    let mut out: Vec<PathBuf> = profile
        .map(|profile| profile.path().to_path_buf())
        .into_iter()
        .collect();
    let owner = app_data
        .as_ref()
        .map(|base| base.join(VENDOR).join(APPLICATION));
    let foreign = app_data
        .iter()
        .flat_map(|base| FOREIGN.iter().map(move |name| base.join(name)));
    for dir in owner.into_iter().chain(foreign) {
        if !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use geppio_fs::disk::memory::MemoryDisk;

    use super::*;

    const APP_DATA: &str = r"C:\Users\x\AppData\Roaming";

    /// A disk with the roaming folder, the temp folder, a test profile and a test project.
    fn disk() -> MemoryDisk {
        let disk = MemoryDisk::new();
        for folder in [
            APP_DATA,
            r"C:\Temp\geppio-test-a",
            r"C:\Temp\geppio-test-a-project",
            r"C:\Temp\geppio-test-a\project",
            r"C:\Temp\geppio-test-p",
            r"C:\Temp\project",
            r"C:\Users\x\geppio-test-p",
            r"C:\Users\x\AppData\Roaming\geppio\geppio-test-a",
        ] {
            disk.add_folders(folder).unwrap();
        }
        disk
    }

    /// Starting reads the data folder (the owner's location, the preferences, the layout, the
    /// remembered project and the copies of drafts) and writes the preferences, with both
    /// foreign folders present and in use: none of them is ever reached.
    #[test]
    fn starting_never_reaches_a_foreign_folder() {
        use geppio_core::workbench::WorkbenchStore as _;
        let disk = disk();
        for foreign in locate::FOREIGN {
            disk.add_folders(&format!(r"{APP_DATA}\{foreign}")).unwrap();
            disk.add_file(&format!(r"{APP_DATA}\{foreign}\workbench.json"), b"{}")
                .unwrap();
        }
        disk.forget_touched();
        let location = locate::owner(&disk, Some(APP_DATA)).unwrap();
        let profile = Profile::new(disk.clone(), location).unwrap();
        let mut prefs = crate::prefs::Prefs::load(Some(&profile));
        let (writer, _failures) = geppio_fs::Writer::start(profile.clone()).unwrap();
        assert_eq!(
            crate::layout_store::FileStore::new(Some(profile.clone()), Some(writer.clone())).get(),
            Ok(None)
        );
        crate::workspace_fs::Memory::new(Some(profile.clone()), None).load();
        assert!(
            crate::draft_fs::Io::new(Some(profile.clone()))
                .load()
                .is_ok()
        );
        prefs.save(Some(&profile), Some(&writer)).unwrap();
        assert!(writer.flush(std::time::Duration::from_secs(10)).complete);
        assert!(disk.exists(&format!(r"{APP_DATA}\GeppLabs\GeppIO\preferences.json")));
        let reached: Vec<String> = disk
            .touched()
            .into_iter()
            .filter(|path| {
                let path = path.to_lowercase();
                locate::FOREIGN.iter().any(|foreign| {
                    let folder = format!(r"{APP_DATA}\{foreign}").to_lowercase();
                    path == folder || path.starts_with(&format!(r"{folder}\"))
                })
            })
            .collect();
        assert!(reached.is_empty(), "{reached:?}");
        assert!(
            !disk.touched().is_empty(),
            "the access log records the reads"
        );
    }

    fn env(pairs: Vec<(&'static str, &'static str)>) -> impl Fn(&str) -> Option<String> {
        move |k: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == k)
                .map(|(_, v)| v.to_string())
        }
    }

    fn path(profile: &Option<Profile>) -> Option<&str> {
        profile.as_ref().map(|profile| profile.path().as_str())
    }

    /// Whatever the environment asks of a launch, in test mode or not, no plugin is in what is read
    /// of it. A test build adds those that `GEPPIO_TEST_PLUGINS` names afterwards, in `test_plugins`
    /// alone, and no other build has any until one records what the person installed.
    #[test]
    fn nothing_in_the_environment_gives_the_application_a_plugin() {
        let disk = disk();
        let asked = std::cell::Cell::new(0);
        for test in [
            None,
            Some(r"C:\Temp\geppio-test-a"),
            Some(r"C:\Temp\project"),
        ] {
            let every = |name: &str| {
                asked.set(asked.get() + 1);
                let value = match name {
                    "APPDATA" => APP_DATA,
                    "GEPPIO_TEST_PROFILE" => return test.map(str::to_owned),
                    "GEPPIO_TEST_PROJECT" => r"C:\Temp\geppio-test-a-project",
                    _ => "1",
                };
                Some(value.to_owned())
            };
            let options = Options::from_env(every, Path::new(r"C:\Temp"), &disk);
            assert_eq!(options.plugins, crate::plugins_start::Had::default());
        }
        assert!(asked.get() > 10, "the hooks were read");
    }

    #[test]
    fn hooks_need_a_valid_test_profile_and_never_reach_the_owner_profile() {
        let disk = disk();
        let temp = Path::new(r"C:\Temp");
        let owner = Options::from_env(
            env(vec![
                ("APPDATA", APP_DATA),
                ("GEPPIO_TEST_SCRIPT", "theme"),
                ("GEPPIO_TEST_REPLACE_HOLD", "900"),
                ("GEPPIO_TEST_CRASH", "1"),
                ("GEPPIO_TEST_SAMPLES", "1"),
                ("GEPPIO_TEST_PLUGINS", "panel-form"),
            ]),
            temp,
            &disk,
        );
        assert_eq!(owner.test_plugins, None, "test plugins need a test profile");
        assert!(!owner.crash, "the crash hook needs a test profile");
        assert!(!owner.samples, "the sample widgets need a test profile");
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
            path(&owner.profile),
            Some(r"C:\Users\x\AppData\Roaming\GeppLabs\GeppIO")
        );
        assert_eq!(owner.script, None, "hooks are ignored outside test mode");
        let rejected = Options::from_env(
            env(vec![
                ("APPDATA", APP_DATA),
                ("GEPPIO_TEST_PROFILE", r"C:\Users\x\AppData\Roaming\geppio"),
                ("GEPPIO_TEST_SCRIPT", "theme"),
                ("GEPPIO_TEST_AUTOMATION", "1"),
                ("GEPPIO_TEST_SAMPLES", "1"),
                ("GEPPIO_TEST_PLUGINS", "panel-form"),
            ]),
            temp,
            &disk,
        );
        assert_eq!((path(&rejected.profile), rejected.script), (None, None));
        assert_eq!(
            rejected.test_plugins, None,
            "a rejected test profile has no test plugins"
        );
        assert!(
            !rejected.automation,
            "a rejected test profile starts no channel"
        );
        assert!(
            !rejected.samples,
            "a rejected test profile offers no sample widgets"
        );
        let test = Options::from_env(
            env(vec![
                ("APPDATA", APP_DATA),
                ("GEPPIO_TEST_PROFILE", r"C:\Temp\geppio-test-a"),
                ("GEPPIO_TEST_ZOOM", "1.25"),
                ("GEPPIO_TEST_SIZE", "1280x800"),
                ("GEPPIO_TEST_FREEZE", "collapse@0.5"),
                ("GEPPIO_TEST_SCRIPT", "peek"),
                ("GEPPIO_TEST_TRACE", "trace.jsonl"),
                ("GEPPIO_TEST_REPLACE_HOLD", "900"),
                ("GEPPIO_TEST_CRASH", "1"),
                ("GEPPIO_TEST_AUTOMATION", "1"),
                ("GEPPIO_TEST_SAMPLES", "1"),
                ("GEPPIO_TEST_LANGUAGE", "en"),
                ("GEPPIO_TEST_PROJECT", r"C:\Temp\geppio-test-a-project"),
            ]),
            temp,
            &disk,
        );
        assert_eq!(path(&test.profile), Some(r"C:\Temp\geppio-test-a"));
        assert!(test.crash);
        assert!(test.automation);
        assert!(test.samples);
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
        // A relative APPDATA: no data folder.
        let relative = Options::from_env(env(vec![("APPDATA", "relative")]), temp, &disk);
        assert_eq!(path(&relative.profile), None);
        // TMP/TEMP redirected into the roaming profile: the test profile is refused.
        let redirected = Options::from_env(
            env(vec![
                ("APPDATA", APP_DATA),
                (
                    "GEPPIO_TEST_PROFILE",
                    r"C:\Users\x\AppData\Roaming\geppio\geppio-test-a",
                ),
            ]),
            Path::new(r"C:\Users\x\AppData\Roaming\geppio"),
            &disk,
        );
        assert_eq!(path(&redirected.profile), None);
        // Without APPDATA a test profile cannot be checked against it: refused, no hooks.
        let unchecked = Options::from_env(
            env(vec![
                ("GEPPIO_TEST_PROFILE", r"C:\Temp\geppio-test-a"),
                ("GEPPIO_TEST_AUTOMATION", "1"),
            ]),
            temp,
            &disk,
        );
        assert_eq!(path(&unchecked.profile), None);
        assert!(!unchecked.automation);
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
        assert_eq!(trace_name("trace-1_a.jsonl"), Some("trace-1_a.jsonl"));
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
    fn language_project_automation_and_sample_hooks_are_validated() {
        let disk = disk();
        let temp = Path::new(r"C:\Temp");
        let with = |pairs: Vec<(&'static str, &'static str)>| {
            let mut all = vec![
                ("APPDATA", APP_DATA),
                ("GEPPIO_TEST_PROFILE", r"C:\Temp\geppio-test-a"),
            ];
            all.extend(pairs);
            Options::from_env(env(all), temp, &disk)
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
            r"C:\Temp\geppio-test-missing",
        ] {
            let project = with(vec![("GEPPIO_TEST_PROJECT", bad)]).project;
            assert_eq!(project, None, "{bad}");
        }
        assert!(
            with(vec![("GEPPIO_TEST_PROJECT", r"C:\Temp\geppio-test-p")])
                .project
                .is_some()
        );
        // Only the exact value `1` starts the channel or offers the sample widgets.
        for value in ["0", "true", "yes", "", " 1"] {
            assert!(
                !with(vec![("GEPPIO_TEST_AUTOMATION", value)]).automation,
                "{value}"
            );
            assert!(
                !with(vec![("GEPPIO_TEST_SAMPLES", value)]).samples,
                "{value}"
            );
        }
        assert!(with(vec![("GEPPIO_TEST_SAMPLES", "1")]).samples);
        assert!(!with(vec![]).samples, "off without the hook");
    }
}
