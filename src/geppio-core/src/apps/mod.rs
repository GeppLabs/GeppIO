//! The App Host boundary: the closed registry of official Apps and the experience transition the
//! shell asks before it swaps the Workbench for an App's presentation.
//!
//! The Workbench is the default experience and is not an App. Each official App declares a
//! presentation (how the shell shows it) and the capabilities it borrows from the shared
//! sessions; the host renders a presentation without knowing which App asked for it.
//! [`code`] holds the GeppIO Code presentation state; [`pins`] the app switcher's pinned
//! apps and segments.

pub mod code;
pub mod pins;

use geppio_i18n::Msg;

/// How the shell presents an official App.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    /// Activity rail, Sidebar panels, an editor in Main and a terminal in Bottom.
    Code,
}

/// A shared session an App may borrow (in declaration order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Documents,
    Explorer,
    Git,
    Terminal,
    Search,
}

impl Capability {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Documents => "documents",
            Self::Explorer => "explorer",
            Self::Git => "git",
            Self::Terminal => "terminal",
            Self::Search => "search",
        }
    }
}

/// An entry of the official App registry (`OFFICIAL_APPS`).
#[derive(Debug, PartialEq, Eq)]
pub struct OfficialApp {
    pub id: &'static str,
    pub name: Msg,
    /// The app switcher's segment label; the full [`Self::name`] is its tooltip and
    /// accessible name.
    pub short_name: Msg,
    /// The one-line description of the "Aplicativos" list.
    pub description: Msg,
    pub presentation: Presentation,
    pub capabilities: &'static [Capability],
}

/// GeppIO Code (a product name, the same text in every language).
pub const GEPPIO_CODE: OfficialApp = OfficialApp {
    id: "geppio-code",
    name: Msg::AppsGeppioCode,
    short_name: Msg::AppsGeppioCodeShort,
    description: Msg::AppsGeppioCodeDescription,
    presentation: Presentation::Code,
    capabilities: &[
        Capability::Documents,
        Capability::Explorer,
        Capability::Git,
        Capability::Terminal,
        Capability::Search,
    ],
};

/// The closed registry: only these identities can become an experience.
pub const OFFICIAL_APPS: &[OfficialApp] = &[GEPPIO_CODE];

/// The ids of the official Apps, in registry order (the Workbench is not one).
pub fn official_ids() -> Vec<&'static str> {
    OFFICIAL_APPS.iter().map(|app| app.id).collect()
}

/// The official App with exactly this id (case-sensitive, no inherited names).
pub fn official_app(id: &str) -> Option<&'static OfficialApp> {
    OFFICIAL_APPS.iter().find(|app| app.id == id)
}

/// What the shell shows: the Workbench or one official App.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Experience {
    #[default]
    Workbench,
    App(&'static OfficialApp),
}

/// `DEFAULT_EXPERIENCE`: the session always starts on the Workbench.
pub const DEFAULT_EXPERIENCE: Experience = Experience::Workbench;

/// The Workbench's identity in the experience switch.
pub const WORKBENCH_ID: &str = "workbench";

impl Experience {
    pub fn id(self) -> &'static str {
        match self {
            Self::Workbench => WORKBENCH_ID,
            Self::App(app) => app.id,
        }
    }
    /// The switch label (`EXPERIENCES[].name`).
    pub fn name(self) -> Msg {
        match self {
            Self::Workbench => Msg::AppsWorkbench,
            Self::App(app) => app.name,
        }
    }
    /// The app switcher's segment label ("Bancada", "Code").
    pub fn short_name(self) -> Msg {
        match self {
            Self::Workbench => Msg::AppsWorkbenchShort,
            Self::App(app) => app.short_name,
        }
    }
    /// The one-line description of the "Aplicativos" list.
    pub fn description(self) -> Msg {
        match self {
            Self::Workbench => Msg::AppsWorkbenchDescription,
            Self::App(app) => app.description,
        }
    }
    /// The official App behind the experience; none for the Workbench.
    pub fn app(self) -> Option<&'static OfficialApp> {
        match self {
            Self::Workbench => None,
            Self::App(app) => Some(app),
        }
    }
    pub fn presentation(self) -> Option<Presentation> {
        self.app().map(|app| app.presentation)
    }
    /// The experience with this id, if it is the Workbench or an official App.
    pub fn parse(id: &str) -> Option<Self> {
        if id == WORKBENCH_ID {
            Some(Self::Workbench)
        } else {
            official_app(id).map(Self::App)
        }
    }
}

/// `EXPERIENCES`: the Workbench first, then the official Apps in registry order.
pub fn experiences() -> impl Iterator<Item = Experience> {
    std::iter::once(Experience::Workbench).chain(OFFICIAL_APPS.iter().map(Experience::App))
}

/// The outcome of a requested experience change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExperienceTransition {
    /// The identity is neither the Workbench nor an official App; the guard is not asked.
    Unsupported,
    /// The live guard refused (an edit, a gesture or an open dialog), even for the current
    /// experience.
    Blocked,
    /// Already there.
    Unchanged,
    Changed(Experience),
}

/// Validates `requested` against the closed registry first, then reads the live guard, then
/// compares with `current`.
pub fn experience_transition(
    current: Experience,
    requested: &str,
    blocked: impl FnOnce() -> bool,
) -> ExperienceTransition {
    let Some(next) = Experience::parse(requested) else {
        return ExperienceTransition::Unsupported;
    };
    if blocked() {
        return ExperienceTransition::Blocked;
    }
    if next == current {
        ExperienceTransition::Unchanged
    } else {
        ExperienceTransition::Changed(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_i18n::{Locale, text};

    /// The experiences' texts of one kind in `locale`.
    fn texts(locale: Locale, of: fn(Experience) -> Msg) -> Vec<&'static str> {
        experiences().map(|e| text(locale, of(e))).collect()
    }

    #[test]
    fn workbench_is_the_default_experience_independently_of_the_registry() {
        assert_eq!(DEFAULT_EXPERIENCE, Experience::Workbench);
        assert_eq!(official_app(WORKBENCH_ID), None);
        assert_eq!(DEFAULT_EXPERIENCE.app(), None);
        assert_eq!(
            experiences().map(Experience::id).collect::<Vec<_>>(),
            ["workbench", "geppio-code"]
        );
        let pt = Locale::PtBr;
        assert_eq!(
            texts(pt, Experience::name),
            ["Bancada de Trabalho", "GeppIO Code"]
        );
        assert_eq!(texts(pt, Experience::short_name), ["Bancada", "Code"]);
        assert_eq!(
            texts(pt, Experience::description),
            [
                "Seus widgets e ferramentas",
                "Arquivos, editor, Git e terminal"
            ]
        );
        // The product name is the same in every language.
        assert_eq!(
            texts(Locale::En, Experience::name),
            ["Workbench", "GeppIO Code"]
        );
        assert_eq!(
            texts(Locale::En, Experience::short_name),
            ["Workbench", "Code"]
        );
        assert_eq!(official_ids(), ["geppio-code"]);
        let code = official_app("geppio-code").unwrap();
        assert_eq!(code.id, "geppio-code");
        assert_eq!(code.name, Msg::AppsGeppioCode);
        assert_eq!(code.presentation, Presentation::Code);
        assert_eq!(
            code.capabilities
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>(),
            ["documents", "explorer", "git", "terminal", "search"]
        );
        assert_eq!(
            Experience::parse("geppio-code").and_then(Experience::presentation),
            Some(Presentation::Code)
        );
    }

    #[test]
    fn selection_is_closed_to_unknown_identities_and_reads_the_live_guard() {
        let current = Experience::Workbench;
        for bad in ["editor", "constructor", "GEPPIO-CODE", " geppio-code", ""] {
            assert_eq!(official_app(bad), None);
            assert_eq!(
                experience_transition(current, bad, || panic!("unsupported id reached the guard")),
                ExperienceTransition::Unsupported
            );
        }
        let busy = std::cell::Cell::new(true);
        let blocked = || busy.get();
        assert_eq!(
            experience_transition(current, "geppio-code", blocked),
            ExperienceTransition::Blocked
        );
        assert_eq!(
            experience_transition(current, "workbench", blocked),
            ExperienceTransition::Blocked
        );
        busy.set(false);
        let code = Experience::App(&GEPPIO_CODE);
        assert_eq!(
            experience_transition(current, "geppio-code", blocked),
            ExperienceTransition::Changed(code)
        );
        assert_eq!(
            experience_transition(code, "workbench", blocked),
            ExperienceTransition::Changed(Experience::Workbench)
        );
        assert_eq!(
            experience_transition(code, "geppio-code", blocked),
            ExperienceTransition::Unchanged
        );
    }
}
