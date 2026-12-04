//! GeppIO Code's presentation state and the summaries
//! its panels and the status bar show before any project, document or terminal session
//! exists.
//!
//! The Code Sidebar is session-only: it starts docked at the Workbench's width and never
//! writes the layout document. Bottom changes made in Code go to the shared layout (the
//! Workbench's `organization.chrome`), so both experiences keep one terminal height.

use crate::workbench::{RegionChrome, WorkbenchChrome};

/// An activity of the rail ("Atividades do Editor").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CodeActivity {
    #[default]
    Explorer,
    Search,
    Git,
}

impl CodeActivity {
    pub const ALL: [Self; 3] = [Self::Explorer, Self::Search, Self::Git];

    pub fn id(self) -> &'static str {
        match self {
            Self::Explorer => "explorer",
            Self::Search => "search",
            Self::Git => "git",
        }
    }
    /// The rail button's accessible name, which is also its tooltip.
    pub fn label(self) -> &'static str {
        match self {
            Self::Explorer => "Explorador",
            Self::Search => "Busca no projeto",
            Self::Git => "Alterações Git",
        }
    }
    /// The Sidebar heading while the activity is selected (`rail.heading`).
    pub fn heading(self) -> &'static str {
        self.label()
    }
}

/// What selecting an activity asks of the Sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityRequest {
    /// The active activity again: collapse or show the Sidebar (`regions.toggle('sidebar')`).
    ToggleSidebar,
    /// Another activity: it became active; a collapsed Sidebar opens as a peek
    /// (`regions.revealSidebar()`), a docked one stays as it is.
    Reveal,
}

/// How the Sidebar shows (`regions.sidebarMode`): docked, collapsed, or collapsed with the
/// floating peek open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarPresence {
    Visible,
    Collapsed,
    Peek,
}

impl SidebarPresence {
    pub fn of(docked: bool, peek: bool) -> Self {
        if docked {
            Self::Visible
        } else if peek {
            Self::Peek
        } else {
            Self::Collapsed
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Collapsed => "collapsed",
            Self::Peek => "peek",
        }
    }
}

/// The session-only Sidebar and the selected activity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CodePresentation {
    pub sidebar: RegionChrome,
    pub activity: CodeActivity,
}

impl CodePresentation {
    /// The state at the start of a session: the Workbench's Sidebar size, docked, on the
    /// Explorer.
    pub fn new(workbench: &WorkbenchChrome) -> Self {
        Self {
            sidebar: RegionChrome {
                visible: true,
                ..workbench.sidebar
            },
            activity: CodeActivity::Explorer,
        }
    }

    /// The chrome the regions follow in Code: this Sidebar and the shared Bottom.
    pub fn chrome(&self, workbench: &WorkbenchChrome) -> WorkbenchChrome {
        WorkbenchChrome {
            sidebar: self.sidebar,
            bottom: workbench.bottom,
        }
    }

    /// A region intention made in Code: the Sidebar part stays in this
    /// session; the chrome to save is returned only when the Bottom changed.
    pub fn chrome_for_workbench(
        &mut self,
        chrome: &WorkbenchChrome,
        saved: &WorkbenchChrome,
    ) -> Option<WorkbenchChrome> {
        self.sidebar = chrome.sidebar;
        if chrome.bottom.size == saved.bottom.size && chrome.bottom.visible == saved.bottom.visible
        {
            return None;
        }
        Some(WorkbenchChrome {
            bottom: chrome.bottom,
            ..*saved
        })
    }

    /// "Ver arquivos": the Sidebar docks on the Explorer.
    pub fn open_explorer(&mut self) {
        self.sidebar.visible = true;
        self.activity = CodeActivity::Explorer;
    }

    /// A rail activity was clicked.
    pub fn select_activity(&mut self, next: CodeActivity) -> ActivityRequest {
        if next == self.activity {
            ActivityRequest::ToggleSidebar
        } else {
            self.activity = next;
            ActivityRequest::Reveal
        }
    }

    /// `aria-pressed` of a rail activity: the selected one while the Sidebar shows (docked or
    /// as a peek).
    pub fn pressed(&self, activity: CodeActivity, presence: SidebarPresence) -> bool {
        activity == self.activity && presence != SidebarPresence::Collapsed
    }
}

/// The Git panel's content (`state.mode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GitMode {
    #[default]
    Changes,
    History,
}

impl GitMode {
    /// The header's refresh action for this mode.
    pub fn refresh_label(self) -> &'static str {
        match self {
            Self::Changes => "Atualizar Git",
            Self::History => "Atualizar histórico",
        }
    }
}

// ---- status bar ---------------------------------------------------------

/// The document summary without an open document.
pub const NO_DOCUMENT: &str = "Nenhum documento";
/// The document name in summaries without an open document.
pub const NO_OPEN_FILE: &str = "Nenhum arquivo aberto";
/// The terminal label of a terminal that never started.
pub const TERMINAL_NO_SESSION: &str = "Terminal: sem sessão";

/// The document item's tooltip: `{name ?? 'Nenhum arquivo aberto'} · {status}`.
pub fn document_title(name: Option<&str>, status: &str) -> String {
    format!("{} · {status}", name.unwrap_or(NO_OPEN_FILE))
}

/// The terminal item's tooltip: `{label}. Mostrar Terminal. {error ?? ''}` (the trailing
/// space stays when there is no error).
pub fn terminal_title(label: &str, error: Option<&str>) -> String {
    format!("{label}. Mostrar Terminal. {}", error.unwrap_or(""))
}

// ---- project search policy ----------

/// `SEARCH_LIMITS.query` in UTF-16 code units.
pub const SEARCH_QUERY_LIMIT: usize = crate::search::SEARCH_LIMITS.query;
/// The search filter limits in UTF-16 code units.
pub const SEARCH_PATH_LIMIT: usize = crate::search::PATH_LIMIT;
pub const SEARCH_EXTENSIONS_LIMIT: usize = crate::search::EXTENSIONS_LIMIT;
/// Folders the project search never enters, besides `.git`.
pub use crate::search::EXCLUDED_DIRECTORIES as SEARCH_EXCLUDED_DIRECTORIES;
/// The "Pastas excluídas" list, the query validation and the filter validation
/// ([`crate::search`]).
pub use crate::search::{
    excluded_directories, valid_filters as valid_search_filters, valid_query as valid_search_query,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn chrome(sidebar: (f64, bool), bottom: (f64, bool)) -> WorkbenchChrome {
        let region = |(size, visible): (f64, bool)| RegionChrome {
            visible,
            size,
            size_first: false,
        };
        WorkbenchChrome {
            sidebar: region(sidebar),
            bottom: region(bottom),
        }
    }

    #[test]
    fn the_sidebar_starts_docked_at_the_workbench_width_and_stays_in_the_session() {
        let saved = chrome((300.0, false), (167.0, true));
        let mut code = CodePresentation::new(&saved);
        assert_eq!(code.activity, CodeActivity::Explorer);
        assert_eq!(code.sidebar.size, 300.0);
        assert!(code.sidebar.visible);
        assert_eq!(code.chrome(&saved), chrome((300.0, true), (167.0, true)));
        // A Sidebar change in Code saves nothing; the Workbench keeps its own.
        let collapsed = chrome((320.0, false), (167.0, true));
        assert_eq!(code.chrome_for_workbench(&collapsed, &saved), None);
        assert_eq!(code.sidebar, collapsed.sidebar);
        // A Bottom change is saved with the Workbench's Sidebar.
        let taller = chrome((320.0, false), (240.0, true));
        assert_eq!(
            code.chrome_for_workbench(&taller, &saved),
            Some(chrome((300.0, false), (240.0, true)))
        );
        let hidden = chrome((320.0, false), (167.0, false));
        assert_eq!(
            code.chrome_for_workbench(&hidden, &saved),
            Some(chrome((300.0, false), (167.0, false)))
        );
        code.activity = CodeActivity::Git;
        code.open_explorer();
        assert!(code.sidebar.visible);
        assert_eq!(code.activity, CodeActivity::Explorer);
    }

    #[test]
    fn the_active_activity_toggles_the_sidebar_and_another_reveals_it() {
        let mut code = CodePresentation::new(&chrome((283.0, true), (167.0, true)));
        assert_eq!(
            code.select_activity(CodeActivity::Explorer),
            ActivityRequest::ToggleSidebar
        );
        assert_eq!(code.activity, CodeActivity::Explorer);
        assert_eq!(
            code.select_activity(CodeActivity::Search),
            ActivityRequest::Reveal
        );
        assert_eq!(code.activity, CodeActivity::Search);
        assert_eq!(
            code.select_activity(CodeActivity::Git),
            ActivityRequest::Reveal
        );
        assert_eq!(
            CodeActivity::ALL.map(CodeActivity::heading),
            ["Explorador", "Busca no projeto", "Alterações Git"]
        );
        // Pressed: the selected activity while the Sidebar shows, docked or as a peek.
        for (presence, pressed) in [
            (SidebarPresence::Visible, true),
            (SidebarPresence::Peek, true),
            (SidebarPresence::Collapsed, false),
        ] {
            assert_eq!(code.pressed(CodeActivity::Git, presence), pressed);
            assert!(!code.pressed(CodeActivity::Explorer, presence));
        }
        assert_eq!(SidebarPresence::of(true, true), SidebarPresence::Visible);
        assert_eq!(SidebarPresence::of(false, true).as_str(), "peek");
        assert_eq!(SidebarPresence::of(false, false).as_str(), "collapsed");
    }

    #[test]
    fn status_summaries_without_document_or_terminal_session() {
        assert_eq!(
            document_title(None, NO_DOCUMENT),
            "Nenhum arquivo aberto · Nenhum documento"
        );
        assert_eq!(
            terminal_title(TERMINAL_NO_SESSION, None),
            "Terminal: sem sessão. Mostrar Terminal. "
        );
        assert_eq!(GitMode::default().refresh_label(), "Atualizar Git");
        assert_eq!(GitMode::History.refresh_label(), "Atualizar histórico");
    }

    #[test]
    fn search_policy_matches_the_recorded_limits() {
        assert_eq!(
            excluded_directories(),
            ".git, node_modules, vendor, .venv, venv, dist, build, out, coverage"
        );
        assert!(!valid_search_query(""));
        assert!(valid_search_query("fn main"));
        assert!(valid_search_query(&"é".repeat(256)));
        assert!(!valid_search_query(&"a".repeat(257)));
        assert!(!valid_search_query("a\u{7}"));
        assert!(!valid_search_query("a\u{2028}b"));
        assert!(valid_search_filters("", ""));
        assert!(valid_search_filters("src/", "ts, txt"));
        assert!(valid_search_filters("src/editor.ts", "TS"));
        for path in ["/src", "src//a", "./src", "src/..", "a:b", "a*b", "a\\b"] {
            assert!(!valid_search_filters(path, ""), "{path}");
        }
        assert!(!valid_search_filters(&"a/".repeat(33), ""));
        for extensions in [".ts", "ts,", "t s", &"a".repeat(17)] {
            assert!(!valid_search_filters("", extensions), "{extensions}");
        }
        assert!(!valid_search_filters("", &["a"; 13].join(",")));
    }
}
