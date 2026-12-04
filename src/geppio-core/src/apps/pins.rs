//! The app switcher of the compact title bar: the
//! Bancada (the Workbench) is always first and cannot be unpinned, up to [`MAX_PINNED`]
//! apps the person pins follow it, and an active app that is not pinned shows as a
//! temporary segment until the person leaves it.
//!
//! Pure rules over a registry given as a list of app ids, so they are testable with any
//! registry; the host passes [`super::official_ids`]. The pins persist in the host's
//! `preferences.json`.

use super::WORKBENCH_ID;

/// At most this many apps follow the Bancada.
pub const MAX_PINNED: usize = 2;
/// The pins of a profile that never chose any (a missing `pinnedApps`).
pub const DEFAULT_PINNED: &[&str] = &["geppio-code"];

/// The pins a stored list means: a missing list is [`DEFAULT_PINNED`]; the Workbench, ids
/// outside `known` and repeated ids are dropped, and only the first [`MAX_PINNED`] stay.
pub fn read(stored: Option<&[String]>, known: &[&str]) -> Vec<String> {
    let ids: Vec<&str> = match stored {
        None => DEFAULT_PINNED.to_vec(),
        Some(list) => list.iter().map(String::as_str).collect(),
    };
    let mut pins: Vec<String> = Vec::new();
    for id in ids {
        if pins.len() == MAX_PINNED {
            break;
        }
        if id != WORKBENCH_ID && known.contains(&id) && !pins.iter().any(|p| p == id) {
            pins.push(id.to_owned());
        }
    }
    pins
}

/// The trailing control of an app's row in the "Aplicativos" list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinState {
    /// The Bancada: "Sempre".
    Always,
    /// "Fixado" (pressed).
    Pinned,
    /// "Fixar".
    Available,
    /// "Fixar", disabled: [`MAX_PINNED`] apps are already pinned.
    Full,
}

pub fn state(pins: &[String], id: &str) -> PinState {
    if id == WORKBENCH_ID {
        PinState::Always
    } else if pins.iter().any(|p| p == id) {
        PinState::Pinned
    } else if pins.len() >= MAX_PINNED {
        PinState::Full
    } else {
        PinState::Available
    }
}

/// Why a pin toggle changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinRefusal {
    /// The Bancada is always pinned.
    Always,
    /// Not an app of the registry.
    Unknown,
    /// [`MAX_PINNED`] apps are already pinned.
    Full,
}

/// The pins after toggling `id`: a pinned app is unpinned, another one is pinned after the
/// others.
pub fn toggle(pins: &[String], id: &str, known: &[&str]) -> Result<Vec<String>, PinRefusal> {
    if id == WORKBENCH_ID {
        return Err(PinRefusal::Always);
    }
    if !known.contains(&id) {
        return Err(PinRefusal::Unknown);
    }
    match state(pins, id) {
        PinState::Pinned => Ok(pins.iter().filter(|p| *p != id).cloned().collect()),
        PinState::Full => Err(PinRefusal::Full),
        PinState::Available | PinState::Always => {
            let mut next = pins.to_vec();
            next.push(id.to_owned());
            Ok(next)
        }
    }
}

/// One segment of the switcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub id: String,
    /// Not pinned: shown (in italic) only while it is active or the pill heads to it.
    pub temporary: bool,
}

/// The switcher's segments: the Bancada, the pins in order, then the active app and the
/// pill's pending target when they are not pinned.
pub fn segments(pins: &[String], active: &str, shown: &str) -> Vec<Segment> {
    let mut out: Vec<Segment> = std::iter::once(WORKBENCH_ID.to_owned())
        .chain(pins.iter().filter(|p| *p != WORKBENCH_ID).cloned())
        .map(|id| Segment {
            id,
            temporary: false,
        })
        .collect();
    for id in [active, shown] {
        if !out.iter().any(|s| s.id == id) {
            out.push(Segment {
                id: id.to_owned(),
                temporary: true,
            });
        }
    }
    out
}

/// Where the switcher's pill heads. A click moves the pill at once; the experience switch
/// runs then (or after a short deferral) through the guarded transition, and the pill then
/// follows the experience actually shown, so a refused switch slides it back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SwitchIntent {
    pending: Option<String>,
}

impl SwitchIntent {
    /// A click on `id` while `current` shows. Returns whether a switch is to run; a click on
    /// the current app only brings the pill back.
    pub fn request(&mut self, id: &str, current: &str) -> bool {
        if id == current {
            self.pending = None;
            return false;
        }
        self.pending = Some(id.to_owned());
        true
    }
    /// The target of a switch that has not run yet.
    pub fn pending(&self) -> Option<&str> {
        self.pending.as_deref()
    }
    /// The segment the pill marks.
    pub fn shown<'a>(&'a self, current: &'a str) -> &'a str {
        self.pending.as_deref().unwrap_or(current)
    }
    /// The switch ran, whatever its outcome: the pill follows the experience now shown.
    pub fn settle(&mut self) {
        self.pending = None;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Experience, ExperienceTransition, GEPPIO_CODE, experience_transition};
    use super::*;

    /// A registry of four apps besides the Workbench (the official one has a single app).
    const KNOWN: &[&str] = &["geppio-code", "notes", "music", "maps"];

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn shown(segments: &[Segment]) -> Vec<(&str, bool)> {
        segments
            .iter()
            .map(|s| (s.id.as_str(), s.temporary))
            .collect()
    }

    #[test]
    fn a_missing_field_is_the_default() {
        assert_eq!(read(None, KNOWN), ["geppio-code"]);
        assert_eq!(read(None, &super::super::official_ids()), ["geppio-code"]);
        // The default never names an app the registry lacks.
        assert_eq!(read(None, &["notes"]), Vec::<String>::new());
        // An empty list is a choice: nothing pinned.
        assert_eq!(read(Some(&[][..]), KNOWN), Vec::<String>::new());
    }

    #[test]
    fn unknown_duplicate_and_extra_ids_are_dropped_on_read() {
        let stored = ids(&[
            "workbench",
            "missing",
            "notes",
            "notes",
            "GEPPIO-CODE",
            " maps",
            "music",
            "maps",
        ]);
        assert_eq!(read(Some(stored.as_slice()), KNOWN), ["notes", "music"]);
        assert_eq!(
            read(
                Some(ids(&["maps", "geppio-code", "notes"]).as_slice()),
                KNOWN
            ),
            ["maps", "geppio-code"]
        );
    }

    #[test]
    fn at_most_two_apps_are_pinned() {
        let pins = ids(&["geppio-code"]);
        let pins = toggle(&pins, "notes", KNOWN).unwrap();
        assert_eq!(pins, ["geppio-code", "notes"]);
        assert_eq!(state(&pins, "music"), PinState::Full);
        assert_eq!(toggle(&pins, "music", KNOWN), Err(PinRefusal::Full));
        assert_eq!(state(&pins, "workbench"), PinState::Always);
        assert_eq!(toggle(&pins, "workbench", KNOWN), Err(PinRefusal::Always));
        assert_eq!(toggle(&pins, "other", KNOWN), Err(PinRefusal::Unknown));
        // Unpinning frees a place; pinning again appends.
        let pins = toggle(&pins, "geppio-code", KNOWN).unwrap();
        assert_eq!(pins, ["notes"]);
        assert_eq!(state(&pins, "music"), PinState::Available);
        assert_eq!(state(&pins, "notes"), PinState::Pinned);
        assert_eq!(toggle(&pins, "music", KNOWN).unwrap(), ["notes", "music"]);
    }

    #[test]
    fn the_bancada_leads_and_an_unpinned_active_app_is_temporary() {
        let pins = ids(&["geppio-code", "notes"]);
        assert_eq!(
            shown(&segments(&pins, "workbench", "workbench")),
            [
                ("workbench", false),
                ("geppio-code", false),
                ("notes", false)
            ]
        );
        // Opened from the list: an extra segment after the pinned ones, until it is left.
        assert_eq!(
            shown(&segments(&pins, "maps", "maps")),
            [
                ("workbench", false),
                ("geppio-code", false),
                ("notes", false),
                ("maps", true)
            ]
        );
        assert_eq!(segments(&pins, "notes", "notes").len(), 3);
        // While the pill heads to an unpinned app, its segment exists already.
        assert_eq!(
            shown(&segments(&ids(&[]), "workbench", "music")),
            [("workbench", false), ("music", true)]
        );
        // Unpinning the active app keeps it, as a temporary segment.
        let unpinned = toggle(&pins, "notes", KNOWN).unwrap();
        assert_eq!(
            shown(&segments(&unpinned, "notes", "notes")),
            [
                ("workbench", false),
                ("geppio-code", false),
                ("notes", true)
            ]
        );
    }

    #[test]
    fn a_refused_switch_brings_the_pill_back() {
        let mut intent = SwitchIntent::default();
        let current = Experience::Workbench;
        assert_eq!(intent.shown(current.id()), "workbench");
        assert!(intent.request("geppio-code", current.id()));
        assert_eq!(intent.shown(current.id()), "geppio-code");
        assert_eq!(intent.pending(), Some("geppio-code"));
        // The live guard refuses (an edit, a gesture, an open dialog).
        let outcome = experience_transition(current, "geppio-code", || true);
        assert_eq!(outcome, ExperienceTransition::Blocked);
        intent.settle();
        assert_eq!(intent.shown(current.id()), "workbench");
        // An accepted one: the pill stays on the new experience.
        assert!(intent.request("geppio-code", current.id()));
        let ExperienceTransition::Changed(next) =
            experience_transition(current, "geppio-code", || false)
        else {
            panic!("the switch was refused");
        };
        intent.settle();
        assert_eq!(next, Experience::App(&GEPPIO_CODE));
        assert_eq!(intent.shown(next.id()), "geppio-code");
        // A click back on the current app before the switch ran only brings the pill back.
        assert!(intent.request("workbench", next.id()));
        assert!(!intent.request("geppio-code", next.id()));
        assert_eq!(intent.pending(), None);
        assert_eq!(intent.shown(next.id()), "geppio-code");
    }
}
