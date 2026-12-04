//! The main screen: the compact title bar (project chip, app switcher, actions and window
//! controls), concave workspace corner, rail, Sidebar (docked, collapse, floating
//! peek), Bottom, splitters, status bar and the Main area.
//! Geometry comes from `geppio_core::shell`; the animated tracks from [`Regions`].
use std::{collections::HashMap, path::PathBuf, time::Duration};

use geppio_core::shell::{self, Responsive, ShellLayout, Tracks};
use geppui::{
    AnchorHandle, Appearance, AutomationId, Metrics, Rect, TextField, Transition, anchor_probe,
    button, css_weight, icon, icon_button,
    motion::{self, duration},
    spaced_text,
};
use gpui::{
    AnyElement, App, AppContext, Context, Div, Entity, FocusHandle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Task,
    Window, WindowControlArea, div, prelude::FluentBuilder,
};

use geppio_core::layout::Region;
use geppio_core::workbench::{
    ChromeAdoption, EditSession, WorkbenchChrome, WorkbenchStore, widget_registry,
};
use gpui::ScrollHandle;

use crate::{
    automation::Automation,
    bars::BarsUi,
    edit::{EditUi, FileStore},
    edit_view::Ports,
    options::{Options, Start},
    panels::{Menu, Panels},
    prefs::Prefs,
    regions::{Axis, Publish, Regions, SidebarMode},
    widgets::Properties,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A splitter pointer gesture (window CSS px); the sizes live in [`Regions`].
#[derive(Clone, Copy, Debug)]
struct SplitterDrag {
    axis: Axis,
    start: (f32, f32),
    last: (f32, f32),
}

/// The session-local state the edit history and Cancel restore (`LocalSessionState`).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalState {
    theme: String,
    snap: bool,
    project_name: String,
    properties: LocalProperties,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct LocalProperties {
    name: String,
    comfortable: bool,
    details: bool,
}

pub struct Workbench {
    pub(crate) focus: FocusHandle,
    pub(crate) profile: Option<PathBuf>,
    pub(crate) prefs: Prefs,
    pub(crate) regions: Regions,
    pub(crate) menu: Option<Menu>,
    /// The rail's profile avatar (the profile menu opens beside it).
    pub(crate) profile_anchor: AnchorHandle,
    /// The "Todos os aplicativos" chevron's turn (0 down, 1 up while the list is open).
    pub(crate) chevron: Transition,
    pub(crate) panels: Panels,
    pub(crate) plugins: crate::plugins_view::PluginHost,
    pub(crate) bars: BarsUi,
    pub(crate) compositions: crate::compositions_view::CompositionsUi,
    /// The selected experience and GeppIO Code's presentation state.
    pub(crate) apps: crate::app_host::AppHost,
    /// The Explorer shared by GeppIO Code and the widget.
    pub(crate) explorer: crate::explorer_view::ExplorerUi,
    /// The documents shared by GeppIO Code's editor and the file editor widget.
    pub(crate) documents: crate::document_view::DocumentUi,
    /// The terminal shared by GeppIO Code's Bottom card and the terminal widget.
    pub(crate) terminal: Entity<crate::terminal_view::Terminal>,
    /// "Alterações Git": the session shared by the Git activity, the widget and the window.
    pub(crate) git: crate::git_view::GitUi,
    /// "Busca no projeto": the session shared by the Search activity and its window.
    pub(crate) search: crate::search_view::SearchUi,
    /// Quick Open ("Abrir arquivo do projeto").
    pub(crate) quick_open: crate::quick_open_view::QuickOpenUi,
    /// "Relatórios do projeto": the reports session of the open root.
    pub(crate) tools: crate::tools_view::ToolsUi,
    /// The shared floating windows (Git, Search, Tools).
    pub(crate) floating: crate::floating::Floating,
    /// The maximized Main surface (presentation only).
    pub(crate) maximize: crate::maximize_view::MaximizeUi,
    /// Header triggers, which regain focus when their panel closes.
    pub(crate) triggers: Triggers,
    /// A text field to focus at the next render.
    pub(crate) pending_text_focus: Option<Entity<TextField>>,
    /// A control to focus at the next render (the editor after a search or Quick Open).
    pub(crate) pending_handle_focus: Option<FocusHandle>,
    peek_timer: Option<Task<()>>,
    splitter: Option<SplitterDrag>,
    splitter_hover: [Transition; 2],
    splitter_hovered: [bool; 2],
    /// Focus of the Sidebar and Bottom splitters (keyboard resizing).
    pub(crate) splitter_focus: [FocusHandle; 2],
    /// Focus inside the floating Sidebar keeps the peek open.
    pub(crate) peek_focus: FocusHandle,
    /// The Sidebar scroller ("Barra lateral", `tabIndex=0`) and the Main port while it
    /// scrolls (expanded or infeasible): keyboard-scrollable tab stops.
    pub(crate) sidebar_scroll_focus: FocusHandle,
    pub(crate) main_port_focus: FocusHandle,
    /// The `required` bubble on a form submitted empty: the field and a
    /// generation, so a newer bubble outlives an older timer.
    pub(crate) required: Option<(RequiredField, u64)>,
    /// Bubble generations never repeat, so an older timer never hides a newer bubble.
    pub(crate) required_seq: u64,
    peek_focused: bool,
    /// The pointer is over the docked Sidebar content (`.host-sidebar-content`). Collapsing
    /// from its pin hides it under the pointer; the next move is its `pointerleave`.
    sidebar_docked_hovered: bool,
    /// The confirmed chrome the regions last adopted.
    last_chrome: WorkbenchChrome,
    last_viewport: (f64, f64),
    pub(crate) viewport: (f64, f64),
    pub(crate) automation: Automation,
    pub(crate) session: EditSession,
    pub(crate) store: FileStore,
    pub(crate) edit: EditUi,
    pub(crate) ports: Ports,
    pub(crate) metrics: Metrics,
    pub(crate) scrolls: HashMap<String, ScrollHandle>,
    pub(crate) sidebar_scroll: ScrollHandle,
    pub(crate) main_scroll: ScrollHandle,
    pub(crate) properties: Properties,
    pub(crate) edit_focus: FocusHandle,
    pub(crate) save_focus: FocusHandle,
    /// Focus to apply at the next render: true = Salvar edição, false = Editar layout.
    pub(crate) pending_focus: Option<bool>,
    /// View awaiting the remove confirmation.
    pub(crate) removing: Option<String>,
    /// "Nome de exemplo" of the Propriedades demo widget.
    pub(crate) name_field: Entity<TextField>,
    /// The comparison zoom of the test hooks (1 in normal use); the page zoom multiplies it.
    base_zoom: f32,
}

/// Focus handles of the title bar and rail triggers.
pub struct Triggers {
    pub plugins: FocusHandle,
    pub bell: FocusHandle,
    /// The rail's profile avatar.
    pub profile: FocusHandle,
    /// The switcher's "Todos os aplicativos" chevron.
    pub apps: FocusHandle,
    /// The title bar's project chip.
    pub project: FocusHandle,
}

fn regions_width(_s: &ShellLayout) -> f64 {
    geppio_core::shell::SIDEBAR_LIMITS.initial
}

/// The normal line height of Segoe UI.
fn normal_line(size: f32) -> f32 {
    (size * 1.33).round()
}

pub(crate) fn abs(m: Metrics, r: shell_rect::R) -> Div {
    let p = m.place(r.into());
    div()
        .absolute()
        .left(p.left)
        .top(p.top)
        .w(p.width)
        .h(p.height)
}

/// `geppio_core` rectangles (f64) as GeppUI rectangles (f32).
pub(crate) mod shell_rect {
    #[derive(Clone, Copy)]
    pub struct R(pub geppui::Rect);
    impl From<geppio_core::Rect> for R {
        fn from(r: geppio_core::Rect) -> Self {
            R(geppui::Rect::new(
                r.x as f32, r.y as f32, r.w as f32, r.h as f32,
            ))
        }
    }
    impl From<geppui::Rect> for R {
        fn from(r: geppui::Rect) -> Self {
            R(r)
        }
    }
    impl From<R> for geppui::Rect {
        fn from(r: R) -> Self {
            r.0
        }
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> shell_rect::R {
    shell_rect::R(Rect::new(x as f32, y as f32, w as f32, h as f32))
}

impl Workbench {
    pub fn new(options: &Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut prefs = Prefs::load(options.profile.as_deref());
        crate::i18n::install(
            cx,
            crate::i18n::I18n {
                preference: prefs.locale(),
                system: crate::i18n::system_locale(),
            },
        );
        // The layout envelope lives in the native profile. The demonstration widgets are
        // on only with `--geppio-demo-fixtures`; otherwise the first run is empty.
        let demo = options.demo_fixtures;
        let mut store = FileStore {
            dir: options.profile.clone(),
            demo,
        };
        store.seed_demo_from_main();
        // The plugin inventory is read and its folders verified first: its widget types are
        // part of the registry the stored layout is parsed against.
        let plugins = crate::plugins_view::PluginHost::boot(options.profile.as_deref());
        let registry = plugins.registry(&widget_registry(&[], demo), &[], demo);
        // An unreadable file is kept and opens in recovery; only a missing one starts fresh.
        let mut session = match store.get() {
            Ok(stored) => EditSession::open(registry, stored.as_deref(), demo),
            Err(_) => EditSession::open_unreadable(registry, demo),
        };
        // Region chrome lives in the layout document (`organization.chrome`). The regions an
        // older host kept in preferences.json seed a document that still shows the default
        // ones; they stay in preferences.json until the document has settled them.
        if let Some(legacy) = prefs.legacy_chrome() {
            let mut store = store.clone();
            if session.adopt_initial_chrome(legacy, &mut store) != ChromeAdoption::Deferred {
                prefs.clear_legacy();
                let _ = prefs.save(options.profile.as_ref());
            }
        }
        let chrome = session.draft().organization.chrome;
        let mut regions = Regions::from_chrome(&chrome);
        match options.start {
            Start::Docked => {}
            Start::Collapsed => {
                regions = Regions::new(chrome.sidebar.size, chrome.bottom.size, true, false)
            }
            Start::Peek => {
                regions = Regions::new(chrome.sidebar.size, chrome.bottom.size, true, false);
                regions.reduced = true;
                regions.open_peek();
                regions.sample(0.0);
                regions.sample(1.0);
            }
        }
        regions.reduced = geppui::appearance(cx).reduced_motion;
        // The root sorts before every tab group, so Tab from it starts at the header.
        let focus = cx.focus_handle().tab_index(-10);
        window.focus(&focus, cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.window_blur(cx);
            }
            if window.is_window_active() && this.automation.reduced_override.is_none() {
                let reduced = crate::platform::reduced_motion();
                cx.global_mut::<Appearance>().reduced_motion = reduced;
                this.regions.reduced = reduced;
                cx.notify();
            }
        })
        .detach();
        // Closing the window (caption button, Alt+F4) passes the same seam as Ctrl+W.
        let closing = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            closing
                .update(cx, |this, cx| this.close_requested(window, cx))
                .unwrap_or(true)
        });
        let splitter_focus = [cx.focus_handle(), cx.focus_handle()];
        for (i, handle) in splitter_focus.iter().enumerate() {
            let axis = if i == 0 { Axis::X } else { Axis::Y };
            cx.on_blur(handle, window, move |this, _, cx| {
                this.splitter_blur(axis, cx)
            })
            .detach();
        }
        let search = cx.new(|cx| {
            TextField::new(cx)
                .font(12.0, 16.0)
                .search()
                .placeholder(crate::i18n::t("Buscar widgets…"))
                .label(crate::i18n::t("Buscar widgets ou plugins"))
        });
        cx.subscribe(&search, |this, field, event, cx| {
            if *event == geppui::TextFieldEvent::Changed {
                this.edit.catalog.search = field.read(cx).text().to_owned();
                cx.notify();
            }
        })
        .detach();
        let properties = Properties::default();
        let name_field = cx.new(|cx| {
            let mut field = TextField::new(cx)
                .font(10.0, 14.0)
                .label(crate::i18n::t("Nome de exemplo"));
            field.set_text(&properties.name, cx);
            field
        });
        cx.subscribe(&name_field, |this, field, event, cx| {
            if *event == geppui::TextFieldEvent::Changed && !this.editing() {
                this.properties.name = field.read(cx).text().to_owned();
                this.record_local(cx);
                cx.notify();
            }
        })
        .detach();
        let initial = ShellLayout::compute(1280.0, 800.0, Tracks::default());
        // One terminal per window; its changes redraw the window (status bar included).
        let terminal = cx.new(crate::terminal_view::Terminal::new);
        cx.observe(&terminal, |_, _, cx| cx.notify()).detach();
        // Every way this window closes ends its shell, whoever still holds the terminal.
        let closed = (window.window_handle().window_id(), terminal.downgrade());
        cx.on_window_closed(move |cx, id| {
            if id == closed.0 {
                let _ = closed.1.update(cx, |terminal, _| terminal.dispose());
            }
        })
        .detach();
        let mut this = Self {
            focus,
            profile: options.profile.clone(),
            prefs,
            regions,
            menu: None,
            profile_anchor: AnchorHandle::default(),
            chevron: Transition::new(0.0),
            panels: Panels::new(cx),
            plugins,
            bars: BarsUi::new(cx),
            compositions: crate::compositions_view::CompositionsUi::new(cx),
            apps: crate::app_host::AppHost::new(&chrome, cx),
            explorer: crate::explorer_view::ExplorerUi::new(
                crate::explorer_view::protected_folders(options.profile.as_ref()),
                options.profile.clone(),
                cx,
            ),
            documents: crate::document_view::DocumentUi::new(
                crate::explorer_view::protected_folders(options.profile.as_ref()),
                options.profile.clone(),
                cx,
            ),
            terminal,
            git: crate::git_view::GitUi::new(),
            search: crate::search_view::SearchUi::new(cx),
            quick_open: crate::quick_open_view::QuickOpenUi::new(cx),
            tools: crate::tools_view::ToolsUi::new(),
            floating: Default::default(),
            maximize: Default::default(),
            triggers: Triggers {
                plugins: cx.focus_handle(),
                bell: cx.focus_handle(),
                profile: cx.focus_handle().tab_stop(true),
                apps: cx.focus_handle(),
                project: cx.focus_handle().tab_stop(true),
            },
            pending_text_focus: None,
            pending_handle_focus: None,
            peek_timer: None,
            splitter: None,
            splitter_hover: [Transition::new(0.0), Transition::new(0.0)],
            splitter_hovered: [false, false],
            splitter_focus,
            peek_focus: cx.focus_handle(),
            sidebar_scroll_focus: cx.focus_handle(),
            main_port_focus: cx.focus_handle(),
            required: None,
            required_seq: 0,
            peek_focused: false,
            sidebar_docked_hovered: false,
            last_chrome: chrome,
            last_viewport: (1280.0, 800.0),
            viewport: (1280.0, 800.0),
            automation: Automation::new(options),
            session,
            store,
            edit: EditUi::new(search),
            ports: Ports::of(&initial, regions_width(&initial)),
            metrics: Metrics::default(),
            scrolls: HashMap::new(),
            sidebar_scroll: ScrollHandle::new(),
            main_scroll: ScrollHandle::new(),
            properties,
            edit_focus: cx.focus_handle(),
            save_focus: cx.focus_handle(),
            pending_focus: None,
            removing: None,
            name_field,
            base_zoom: options.zoom,
        };
        this.plugins_started(cx);
        this.automation.start(&mut this.regions, cx);
        if this.automation.trace.is_some() {
            // T5: an icon button's 140ms icon scale is traced with the frames (the rail's
            // Settings gear since the theme toggle left the rail).
            geppui::button::probe_hover("rail-settings", cx);
            // The app switcher's pill, per frame.
            geppui::segmented::probe_indicator(crate::app_host::SWITCHER, cx);
        }
        let local = this.local_json(cx);
        this.session.change_local(local);
        // The remembered project's status (never an automatic open).
        this.explorer_load(window, cx);
        // The draft recovery copies of earlier sessions (read off the UI thread).
        this.recovery_start(cx);
        this
    }

    // ---- session-local state (`localState`) --------------------------------------------

    fn local_state(&self, cx: &App) -> LocalState {
        LocalState {
            theme: geppui::theme(cx).name.as_str().into(),
            snap: self.prefs.snap_center,
            project_name: self.prefs.project_name.clone(),
            properties: LocalProperties {
                name: self.properties.name.clone(),
                comfortable: self.properties.comfortable,
                details: self.properties.details,
            },
        }
    }

    fn local_json(&self, cx: &App) -> String {
        serde_json::to_string(&self.local_state(cx)).unwrap_or_default()
    }

    /// Records a change of the local state (`changeLocal`): undoable inside Edit.
    pub(crate) fn record_local(&mut self, cx: &mut Context<Self>) {
        let local = self.local_json(cx);
        if self.session.local() != Some(local.as_str()) {
            self.session.change_local(local);
        }
    }

    /// Applies the session's local state after undo, redo or Cancel (`localOwner.apply`).
    pub(crate) fn apply_local_state(&mut self, cx: &mut Context<Self>) {
        let Some(local) = self
            .session
            .local()
            .and_then(|l| serde_json::from_str::<LocalState>(l).ok())
        else {
            return;
        };
        if local == self.local_state(cx) {
            return;
        }
        let theme = if local.theme == "light" {
            geppui::ThemeName::Light
        } else {
            geppui::ThemeName::Dark
        };
        cx.global_mut::<Appearance>().set_theme(theme);
        self.prefs.snap_center = local.snap;
        self.prefs.project_name = local.project_name;
        if self.properties.name != local.properties.name {
            let name = local.properties.name.clone();
            self.name_field
                .update(cx, |field, cx| field.set_text(&name, cx));
        }
        self.properties.name = local.properties.name;
        self.properties.comfortable = local.properties.comfortable;
        self.properties.details = local.properties.details;
        if !self.save_prefs(cx) {
            self.edit.toast(
                "Preferência alterada somente nesta sessão.",
                geppui::now(cx),
            );
        }
        cx.notify();
    }

    // ---- regions in the layout document (`useRegions.publish`) --------------------------

    /// Records a region intention in `organization.chrome`: saved at once outside Edit
    /// ("Preferência salva."), one undoable intention inside it, refused in recovery. Edit
    /// keeps the confirmed visibility; unchanged chrome records nothing.
    pub(crate) fn publish(&mut self, p: Publish, cx: &mut Context<Self>) {
        let saved = self.session.draft().organization.chrome;
        let confirmed = self.confirmed_chrome();
        let mut chrome = confirmed;
        let (limits, region) = match p.axis {
            Axis::X => (shell::SIDEBAR_LIMITS, &mut chrome.sidebar),
            Axis::Y => (shell::BOTTOM_LIMITS, &mut chrome.bottom),
        };
        region.size = p.size.clamp(limits.min, limits.max);
        if !self.regions.forced {
            region.visible = p.visible;
        }
        if chrome == confirmed {
            return;
        }
        // GeppIO Code keeps its Sidebar in the session; only a Bottom
        // change reaches the layout document.
        let chrome = if self.code_active() {
            match self.apps.code.chrome_for_workbench(&chrome, &saved) {
                Some(next) => next,
                None => {
                    self.last_chrome = self.confirmed_chrome();
                    cx.notify();
                    return;
                }
            }
        } else {
            chrome
        };
        let mut next = self.session.draft().clone();
        next.organization.chrome = chrome;
        let editing = self.editing();
        match self.session.commit_organization(next, &mut self.store) {
            Ok(()) => {
                self.last_chrome = self.confirmed_chrome();
                if !editing {
                    let message = self.session.message().to_owned();
                    self.edit.toast(&message, geppui::now(cx));
                }
            }
            Err(_) => {
                // The confirmed chrome comes back.
                let confirmed = self.confirmed_chrome();
                self.regions.sync(&confirmed);
                self.last_chrome = confirmed;
                let message = self.session.message().to_owned();
                self.edit.toast(&message, geppui::now(cx));
            }
        }
        cx.notify();
    }

    /// A successful experience change (`regions.resetPeek()`): the peek closes at once and
    /// the regions adopt the new experience's chrome.
    pub(crate) fn enter_experience(&mut self) {
        self.peek_timer = None;
        self.regions.reset_peek();
        self.sync_presentation_chrome();
    }

    /// The regions follow the confirmed chrome of the current experience now (its Sidebar
    /// may differ from the other experience's).
    pub(crate) fn sync_presentation_chrome(&mut self) {
        let confirmed = self.confirmed_chrome();
        self.regions.sync(&confirmed);
        self.last_chrome = confirmed;
    }

    /// `revealSidebar`: a collapsed Sidebar opens as a peek at once, with no hover delay.
    pub(crate) fn reveal_sidebar_now(&mut self) {
        if self.regions.forced || !self.regions.sidebar_hidden() {
            return;
        }
        self.peek_timer = None;
        self.regions.block_peek = false;
        self.regions.open_peek();
    }

    /// Follows the confirmed chrome and the Edit forcing rule, and the measured bounds; a
    /// viewport change cancels a splitter drag.
    fn sync_regions(&mut self) {
        let canonical = self.confirmed_chrome();
        let forced = self.editing();
        if forced != self.regions.forced {
            self.splitter = None;
            self.regions.set_forced(forced);
            self.regions.sync(&canonical);
            self.last_chrome = canonical;
        }
        if canonical != self.last_chrome && !self.regions.changing() {
            self.regions.sync(&canonical);
            self.last_chrome = canonical;
        }
        let (w, h) = self.viewport;
        if (w, h) != self.last_viewport {
            if self.regions.cancel_drag() {
                self.splitter = None;
            }
            self.bars.reorder = None;
            self.last_viewport = (w, h);
        }
        self.regions.set_bounds(
            shell::sidebar_max(w),
            (h - shell::HEADER - shell::STATUS).min(shell::BOTTOM_LIMITS.max),
        );
    }

    /// The window lost focus: drags end without recording and keyboard adjustments revert.
    fn window_blur(&mut self, cx: &mut Context<Self>) {
        if self.regions.cancel_drag() {
            self.splitter = None;
        }
        self.regions.revert_keyboard();
        self.bars.reorder = None;
        self.bars.restore = None;
        self.edit_cancel_gesture(cx);
        self.compositions_cancel_drag(cx);
        self.panels_reset();
        self.pairs_blur(cx);
        cx.notify();
    }

    /// Moves focus as the edit UI asked.
    fn apply_edit_focus(
        &mut self,
        request: crate::edit::FocusRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::edit::FocusRequest;
        match request {
            FocusRequest::Search => {
                let handle = gpui::Focusable::focus_handle(&self.edit.search, cx);
                window.focus(&handle, cx);
            }
            FocusRequest::Workbench => window.focus(&self.focus.clone(), cx),
            FocusRequest::Destination => {
                // The first enabled destination: refused areas take no focus.
                let tiles = self.tiles();
                if let Some(area) = self.first_destination(&tiles) {
                    let handle = crate::catalog::control_focus(
                        &format!("catalog-place-{}", area.key()),
                        window,
                        cx,
                    );
                    window.focus(&handle, cx);
                }
            }
            FocusRequest::Control(id) => {
                let handle = crate::catalog::control_focus(&id, window, cx);
                window.focus(&handle, cx);
            }
        }
    }

    /// A pending splitter keyboard resize is its own intention: it is settled before a widget
    /// gesture starts, so the gesture's Esc or undo never takes it along.
    pub(crate) fn settle_splitter_keyboard(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.regions.commit_keyboard() {
            self.publish(p, cx);
        }
    }

    fn splitter_blur(&mut self, axis: Axis, cx: &mut Context<Self>) {
        let _ = axis;
        if let Some(p) = self.regions.commit_keyboard() {
            self.publish(p, cx);
        }
        cx.notify();
    }

    fn splitter_key(
        &mut self,
        axis: Axis,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &e.keystroke;
        let (handled, publish) = self.regions.key(axis, k.key.as_str(), k.modifiers.shift);
        if handled {
            if !self.regions.dragging() {
                self.splitter = None;
            }
            if let Some(p) = publish {
                self.publish(p, cx);
            }
            // Enter collapsed the Sidebar: its splitter is gone (`display: none`).
            self.drop_hidden_splitter_focus(window, cx);
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// Whether the Sidebar splitter is rendered: only while the Sidebar is docked or an X
    /// drag runs (`.workbench:not([data-sidebar-mode="docked"]) .sidebar-splitter`). The
    /// Bottom splitter is always rendered.
    fn sidebar_splitter_shown(&self) -> bool {
        self.regions.mode() == SidebarMode::Docked
            || self.splitter.is_some_and(|d| d.axis == Axis::X)
    }

    /// A focused element that becomes `display: none` drops focus to the document
    /// (`<body>`): a hidden Sidebar splitter hands focus to the root. The blur still commits
    /// a pending keyboard resize (`splitter_blur`).
    fn drop_hidden_splitter_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sidebar_splitter_shown() && self.splitter_focus[0].is_focused(window) {
            window.focus(&self.focus.clone(), cx);
        }
    }

    /// "Escolher widgets" (`begin`): Edit with the catalog on Widgets.
    pub(crate) fn choose_widgets(&mut self, cx: &mut Context<Self>) {
        self.edit.catalog.tab = crate::catalog::CatalogTab::Widgets;
        if self.editing() {
            if !self.edit.catalog_open {
                let now = geppui::now(cx);
                let reduced = geppui::appearance(cx).reduced_motion;
                self.edit.set_catalog(true, now, reduced);
            }
            cx.notify();
        } else {
            self.begin_edit(cx);
        }
    }

    /// Writes preferences.json; false when the write failed (the session keeps the value).
    pub(crate) fn save_prefs(&mut self, cx: &App) -> bool {
        self.prefs.theme = geppui::theme(cx).name.as_str().into();
        // A failed write keeps the session usable; the next change retries.
        self.prefs.save(self.profile.as_ref()).is_ok()
    }

    /// Theme from the rail, the profile menu or Settings (`changeLocal({ theme })`).
    pub(crate) fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let next = geppui::theme(cx).name.toggled();
        cx.global_mut::<Appearance>().set_theme(next);
        if !self.save_prefs(cx) {
            self.edit.toast(
                "Preferência alterada somente nesta sessão.",
                geppui::now(cx),
            );
        }
        self.record_local(cx);
        cx.notify();
    }

    /// Pin button or the active rail bar (`toggle('sidebar')`); nothing in Edit.
    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.peek_timer = None;
        if let Some(p) = self.regions.toggle_sidebar() {
            self.publish(p, cx);
        }
        cx.notify();
    }

    fn schedule_peek(&mut self, open: bool, cx: &mut Context<Self>) {
        let delay = if open { 100 } else { 280 };
        self.peek_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = this.update(cx, |this, cx| {
                if open {
                    this.regions.open_peek();
                } else if !this.peek_focused {
                    // Focus inside the floating Sidebar keeps it open (`:focus-within`).
                    this.regions.close_peek();
                }
                cx.notify();
            });
        }));
    }

    /// `pointerleave` of the docked Sidebar content: `regions.hover(false)`, which acts only
    /// while the Sidebar is collapsed (it clears the collapse's peek block).
    fn sidebar_docked_leave(&mut self, cx: &mut Context<Self>) {
        self.sidebar_docked_hovered = false;
        if self.regions.sidebar_hidden() {
            self.peek_hover(false, cx);
        }
    }

    pub(crate) fn peek_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.peek_timer = None;
            if self.regions.can_peek() {
                self.schedule_peek(true, cx);
            }
        } else {
            self.regions.block_peek = false;
            if self.regions.peek {
                self.schedule_peek(false, cx);
            } else {
                self.peek_timer = None;
            }
        }
    }

    fn splitter_hover(&mut self, index: usize, hovered: bool, cx: &mut Context<Self>) {
        self.splitter_hovered[index] = hovered;
        let active = hovered
            || self
                .splitter
                .is_some_and(|s| (s.axis == Axis::X) == (index == 0));
        let d = geppui::appearance(cx).duration(duration::SPLITTER);
        self.splitter_hover[index].request(if active { 0.75 } else { 0.0 }, d, motion::EASE);
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, m: Metrics, cx: &mut Context<Self>) {
        let Some(mut drag) = self.splitter else {
            return;
        };
        // A release outside the window never reached us: end the gesture here.
        if event.pressed_button != Some(MouseButton::Left) {
            self.on_mouse_up(cx);
            return;
        }
        drag.last = (m.css(event.position.x), m.css(event.position.y));
        self.splitter = Some(drag);
        let delta = match drag.axis {
            Axis::X => (drag.last.0 - drag.start.0) as f64,
            Axis::Y => (drag.start.1 - drag.last.1) as f64,
        };
        self.regions.drag_by(delta);
        cx.notify();
    }

    fn on_mouse_up(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.splitter.take() else {
            return;
        };
        let travel =
            ((drag.last.0 - drag.start.0).abs() + (drag.last.1 - drag.start.1).abs()) as f64;
        // A release under 4px of travel is a click: toggle the region (not in Edit).
        if let Some(p) = self.regions.end_drag(travel) {
            self.publish(p, cx);
        }
        let index = if drag.axis == Axis::X { 0 } else { 1 };
        let hovered = self.splitter_hovered[index];
        self.splitter_hover(index, hovered, cx);
        cx.notify();
    }

    /// The default menu's accelerators kept (View: Actual Size, Zoom In,
    /// Zoom Out, Toggle Full Screen; Window: Minimize, Close), with their exact
    /// modifiers (Zoom In is Ctrl+Plus: Ctrl+Shift+=; Ctrl+= alone does nothing). Reload and
    /// the developer tools are left out on purpose. Inside the terminal only the zoom keys
    /// arrive here (the terminal takes F11, Ctrl+M and Ctrl+W). Returns whether the key was one.
    fn menu_accelerator(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &event.keystroke;
        let ctrl = (k.modifiers.control || k.modifiers.platform) && !k.modifiers.alt;
        let level = self.prefs.zoom_level;
        let mods = geppio_core::terminal::keys::Mods {
            shift: k.modifiers.shift,
            ctrl: k.modifiers.control,
            alt: k.modifiers.alt,
            meta: k.modifiers.platform,
        };
        let step = geppio_core::terminal::keys::zoom_accelerator(&k.key, mods);
        let zoom = match (k.key.as_str(), ctrl) {
            _ if step == Some(0) => Some(0.0),
            _ if step == Some(1) => Some(crate::prefs::zoom_step(level, 0.5)),
            _ if step == Some(-1) => Some(crate::prefs::zoom_step(level, -0.5)),
            ("f11", false) if !k.modifiers.shift => {
                window.toggle_fullscreen();
                return true;
            }
            ("m", true) if !k.modifiers.shift => {
                window.minimize_window();
                return true;
            }
            ("w", true) if !k.modifiers.shift => {
                if self.close_requested(window, cx) {
                    window.remove_window();
                }
                return true;
            }
            _ => return false,
        };
        if let Some(next) = zoom {
            self.set_zoom(next, cx);
        }
        true
    }

    /// Applies and keeps a page zoom level (it is kept across launches).
    fn set_zoom(&mut self, level: f64, cx: &mut Context<Self>) {
        if level == self.prefs.zoom_level {
            return;
        }
        self.prefs.zoom_level = level;
        cx.global_mut::<Appearance>().zoom = self.base_zoom * self.prefs.zoom_factor();
        if self.prefs.save(self.profile.as_ref()).is_err() {
            self.edit.toast(
                "Preferência alterada somente nesta sessão.",
                geppui::now(cx),
            );
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_accelerator(event, window, cx) {
            return;
        }
        // Keys inside the read-only comparison stay there: Escape closes it and Ctrl+S never
        // saves a hidden draft.
        if self.git_comparison_key(event, window, cx) {
            return;
        }
        // Keys inside the open name form stay there: Escape closes only it.
        if self.explorer.form.is_some() {
            if event.keystroke.key == "escape" {
                self.explorer_form_close(window, cx);
            }
            return;
        }
        // Keys inside the open "Remover widget?" dialog stay there: Escape closes only it.
        if self.removing.is_some() {
            if event.keystroke.key == "escape" {
                self.removing = None;
                cx.notify();
            }
            return;
        }
        // Keys inside Quick Open stay there: Escape closes it.
        if self.quick_open_key(event, window, cx) {
            return;
        }
        // Ctrl+P opens Quick Open from the GeppIO Code shell.
        if self.quick_open_shortcut(event, window, cx) {
            return;
        }
        // Escape first closes the presentation menu (`popover="auto"` closes wherever focus
        // is) and ends a running panel, pair or swap gesture.
        if event.keystroke.key == "escape" {
            if let Some((id, _)) = self.edit.panel.menu.clone() {
                self.close_presentation_menu(&id);
                cx.notify();
                return;
            }
            if self.edit.panel.drag.take().is_some() {
                cx.notify();
                return;
            }
            if self.edit.pairs.drag.is_some() {
                self.pair_end(true, cx);
                return;
            }
            if self.edit.pairs.swap.take().is_some() {
                cx.notify();
                return;
            }
        }
        if self.menu.is_none() && self.edit_key(event, cx) {
            return;
        }
        // Ctrl+S saves the active document wherever the focus is.
        if self.document_shortcut(event, cx) {
            return;
        }
        if event.keystroke.key == "escape" {
            if self.regions.cancel_drag() {
                self.splitter = None;
                cx.notify();
                return;
            }
            if self.menu.is_none() && self.compositions_escape(cx) {
                return;
            }
            if self.menu.is_none() && self.bars_escape(cx) {
                return;
            }
            if self.menu.is_none() && self.edit_escape(cx) {
                return;
            }
            if self.menu.is_some() {
                self.set_menu(None, None, Some(window), cx);
            } else if self.regions.peek {
                self.regions.close_peek();
                cx.notify();
            }
        }
    }
}

// ---- rendering --------------------------------------------------------------------------

/// A text field with `required` (`valueMissing` on an empty submit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RequiredField {
    /// "Nome do projeto" in "Renomear layout".
    Rename,
    /// "Nome" in "Salvar nova composição".
    CompositionName,
}

impl Workbench {
    /// Shows the `required` bubble under `field` and hides it after a fixed duration.
    pub(crate) fn show_required(&mut self, field: RequiredField, cx: &mut Context<Self>) {
        self.required_seq += 1;
        let generation = self.required_seq;
        self.required = Some((field, generation));
        let message = geppui::value_missing(crate::platform::portuguese_ui());
        let wait = geppui::validation_duration_ms(message);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(wait as u64))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.required.is_some_and(|(_, g)| g == generation) {
                    this.required = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The bubble for `field` while it shows and the field is still empty (typing hides it).
    pub(crate) fn required_bubble(
        &self,
        field: RequiredField,
        empty: bool,
    ) -> Option<geppui::ValidationBubble> {
        (empty && self.required.is_some_and(|(f, _)| f == field)).then(|| {
            geppui::validation_bubble(geppui::value_missing(crate::platform::portuguese_ui()))
        })
    }
}

/// The accessible name of a region's widget area (`Área de widgets: {region}`, with the
/// region key as given).
fn region_label(region: &str) -> SharedString {
    crate::i18n::t("Área de widgets: {0}")
        .replace("{0}", region)
        .into()
}

struct Ctx {
    m: Metrics,
    t: geppui::Theme,
    r: Responsive,
}

impl Workbench {
    /// The 34px title bar: a three-column grid whose centre stays centred while
    /// the sides have room. Left: the product glyph and the project chip (its menu holds the
    /// project folder and the layout's options). Centre: the app switcher and, while copies
    /// wait, the draft-recovery notice. Right: Plugins, the edit pencil (Workbench only), the
    /// bell, a separator and the window controls.
    fn header(&self, c: &Ctx, cx: &mut Context<Self>) -> Div {
        let (m, t) = (c.m, c.t);
        let tr = crate::i18n::tr(cx);
        let view = cx.entity().downgrade();
        let window_button = |id: &'static str,
                             glyph: &'static str,
                             label: SharedString,
                             area: WindowControlArea| {
            let view = view.clone();
            let b = icon_button(id, glyph)
                .label(label)
                .size(32.0, 16.0)
                .color(t.text)
                .hover_bg(t.chrome_hover);
            let b = if area == WindowControlArea::Close {
                b.destructive()
            } else {
                b
            };
            // The pointer goes through the OS caption buttons (Snap Layouts included);
            // Enter or Space on the focused button runs the same command.
            let b = b.on_click(move |e, window, cx| {
                if e.is_keyboard() {
                    match area {
                        WindowControlArea::Min => window.minimize_window(),
                        WindowControlArea::Max => window.zoom_window(),
                        _ => {
                            let close = view
                                .update(cx, |this, cx| this.close_requested(window, cx))
                                .unwrap_or(true);
                            if close {
                                window.remove_window();
                            }
                        }
                    }
                }
            });
            div().occlude().window_control_area(area).child(b)
        };
        let name = self.shown_project_name();
        let initial: String = name
            .trim()
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default();
        let project_open = self.menu == Some(Menu::Project);
        let ring = t.ring;
        let chip = div()
            .automation_id("project-chip")
            .role(gpui::Role::Button)
            .aria_label(tr.f("Projeto atual: {0}", &[&name]))
            .aria_expanded(project_open)
            .track_focus(&self.triggers.project)
            .focus_visible(move |s| {
                s.shadow(vec![
                    gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                        .spread_radius(gpui::px(2.0)),
                ])
            })
            .occlude()
            .relative()
            .flex()
            .flex_shrink(1.0)
            .items_center()
            .gap(m.px(8.0))
            .min_w_0()
            .max_w(m.px(340.0))
            .h(m.px(26.0))
            .pl(m.px(3.0))
            .pr(m.px(8.0))
            .rounded(m.px(8.0))
            .cursor_pointer()
            .when(project_open, |el| el.bg(t.chrome_hover))
            .hover(move |s| s.bg(t.chrome_hover))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.menu == Some(Menu::Project) {
                    this.set_menu(None, None, Some(window), cx)
                } else {
                    let trigger = this.triggers.project.clone();
                    this.set_menu(Some(Menu::Project), Some(trigger), None, cx)
                }
            }))
            .child(anchor_probe(&self.panels.project_anchor))
            // The mark: the name's first letter on the accent.
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(m.px(20.0))
                    .rounded(m.px(6.0))
                    .border(m.border(1.0))
                    .border_color(t.accent_border)
                    .bg(t.accent_soft)
                    .text_color(t.accent)
                    .text_size(m.px(11.0))
                    .line_height(m.px(14.0))
                    .font_weight(css_weight(750.0))
                    .child(initial),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(m.px(13.0))
                    .line_height(m.px(normal_line(13.0)))
                    .font_weight(css_weight(700.0))
                    .text_color(t.text)
                    .child(name),
            )
            .child(icon("chevron-down", m).size(16.0).color(t.text_muted));
        let left = div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(m.px(6.0))
            .pl(m.px(12.0))
            .child(
                div()
                    .id("product-glyph")
                    .role(gpui::Role::Image)
                    .aria_label("GeppIO")
                    .flex_none()
                    .size(m.px(18.0))
                    .mr(m.px(4.0))
                    .child(icon("workspace", m).size(18.0).color(t.text_muted)),
            )
            .child(chip);
        let center = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(m.px(8.0))
            .child(self.app_switcher(m, t, cx))
            .children(
                self.title_recovery_notice(cx)
                    .map(|notice| div().occlude().child(notice)),
            );
        let editing = self.editing();
        let unread = self.unread_notifications();
        let right = div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .justify_end()
            .gap(m.px(4.0))
            .pr(m.px(shell::SPACE_X as f32))
            .child(
                div()
                    .occlude()
                    .relative()
                    .mr(m.px(4.0))
                    .child(anchor_probe(&self.panels.plugins_anchor))
                    .child(
                        button("plugins")
                            .label(tr.t("Plugins"))
                            .icon("squares-2x2", 14.0)
                            .height(24.0, 7.0)
                            .accent()
                            .expanded(self.menu == Some(Menu::Plugins))
                            .padding_x(9.0)
                            .gap(6.0)
                            .text(12.0, 650.0)
                            .focus(&self.triggers.plugins)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.menu == Some(Menu::Plugins) {
                                    this.set_menu(None, None, Some(window), cx)
                                } else {
                                    let trigger = this.triggers.plugins.clone();
                                    this.set_menu(Some(Menu::Plugins), Some(trigger), None, cx)
                                }
                            })),
                    ),
            )
            // "Editar layout" while the Workbench shows: Edit outside it, the catalog inside.
            .when(!self.code_active(), |el| {
                el.child(
                    div().occlude().child(
                        icon_button("edit-layout", "pencil-square")
                            .label(tr.t("Editar layout"))
                            .size(28.0, 17.0)
                            .color(t.text)
                            .hover_bg(t.chrome_hover)
                            .selected(editing)
                            .pressed(editing)
                            .disabled(self.session.recovery() && !editing)
                            .focus(&self.edit_focus)
                            .on_click(cx.listener(|this, _, _, cx| this.begin_edit(cx))),
                    ),
                )
            })
            .child(
                div()
                    .occlude()
                    .relative()
                    .child(anchor_probe(&self.panels.bell_anchor))
                    .child(
                        icon_button("bell", "bell")
                            .label(if unread > 0 {
                                tr.f("Notificações, {0} não lidas", &[&unread.to_string()])
                            } else {
                                tr.t("Notificações")
                            })
                            .size(28.0, 20.0)
                            .color(t.text)
                            .hover_bg(t.chrome_hover)
                            .focus(&self.triggers.bell)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.menu == Some(Menu::Notifications) {
                                    this.set_menu(None, None, Some(window), cx)
                                } else {
                                    let trigger = this.triggers.bell.clone();
                                    this.set_menu(
                                        Some(Menu::Notifications),
                                        Some(trigger),
                                        None,
                                        cx,
                                    )
                                }
                            })),
                    )
                    .when(unread > 0, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top(m.px(2.0))
                                .right(m.px(2.0))
                                .size(m.px(13.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(t.notification)
                                .text_color(t.primary_foreground)
                                .text_size(m.px(8.0))
                                .child(unread.to_string()),
                        )
                    }),
            )
            .child(
                div()
                    .w(m.border(1.0))
                    .h(m.px(16.0))
                    .mx(m.px(4.0))
                    .bg(t.border)
                    .flex_none(),
            )
            .child(
                div()
                    .id("window-controls")
                    .role(gpui::Role::Group)
                    .aria_label(tr.t("Controles da janela"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .h_full()
                    .gap(m.px(1.0))
                    .ml(m.px(-9.0))
                    .child(window_button(
                        "window-min",
                        "minus",
                        tr.t("Minimizar"),
                        WindowControlArea::Min,
                    ))
                    .child(window_button(
                        "window-max",
                        "stop",
                        tr.t("Maximizar"),
                        WindowControlArea::Max,
                    ))
                    .child(window_button(
                        "window-close",
                        "x-mark",
                        tr.t("Fechar"),
                        WindowControlArea::Close,
                    )),
            );
        div()
            .absolute()
            .left_0()
            .top_0()
            .w_full()
            .h(m.px(shell::HEADER as f32))
            .bg(t.region)
            // Tab order: title bar, rail, regions, status bar
            // (GPUI orders by paint; the title bar is painted late).
            .tab_group()
            .tab_index(-4)
            .window_control_area(WindowControlArea::Drag)
            .flex()
            .items_center()
            .text_color(t.text)
            .child(left)
            .child(center)
            .child(right)
    }

    fn empty_region(&self, c: &Ctx, id: &'static str, cx: &mut Context<Self>) -> Div {
        let (m, t) = (c.m, c.t);
        let disabled = self.session.recovery() && !self.editing();
        let choose_focus =
            geppui::button::registered_focus(&SharedString::from(format!("{id}-choose")), cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(m.px(9.0))
            .text_size(m.px(12.0))
            .line_height(m.px(normal_line(12.0)))
            .text_color(t.text_muted)
            .child(
                div()
                    .opacity(0.55)
                    .child(icon("empty-region", m).size(28.0).color(t.text_muted)),
            )
            .child(
                div()
                    .line_height(m.px(16.0))
                    .font_weight(css_weight(500.0))
                    .child(crate::i18n::t("Nenhum widget nesta área")),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id}-choose")))
                    .role(gpui::Role::Button)
                    .aria_label(crate::i18n::t("Escolher widgets"))
                    .when(!disabled, |el| el.track_focus(&choose_focus))
                    .focus_visible(move |s| {
                        s.shadow(vec![
                            gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), t.ring)
                                .spread_radius(gpui::px(2.0)),
                        ])
                    })
                    .flex()
                    .items_start()
                    .min_h(m.px(28.0))
                    .px(m.px(6.0))
                    .py(m.px(4.0))
                    .rounded(m.px(6.0))
                    .text_size(m.px(11.0))
                    .line_height(m.px(18.0))
                    .when(disabled, |el| el.opacity(0.5))
                    .when(!disabled, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(t.control_hover).text_color(t.text))
                            .on_click(cx.listener(|this, _, _, cx| this.choose_widgets(cx)))
                    })
                    .child(crate::i18n::t("Escolher widgets")),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn sidebar_contents(
        &self,
        c: &Ctx,
        width: f32,
        floating: bool,
        height: f32,
        frames: Vec<AnyElement>,
        world: f32,
        code_panel: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let (m, t) = (c.m, c.t);
        let code = self.code_active();
        let heading = if code {
            // GeppIO Code titles the Sidebar with the selected activity (`rail.heading`).
            SharedString::from(self.apps.code.activity.heading())
        } else {
            let tr = crate::i18n::tr(cx);
            let snapshot = self.session.draft();
            snapshot
                .organization
                .bars
                .iter()
                .find(|b| b.id == snapshot.organization.active_bar)
                .map(|b| self.bar_label(b, tr))
                .unwrap_or_default()
        };
        // The heading: 40px in both (`SIDEBAR_HEADER`), with 9px top padding docked and 4.5px
        // floating; the pin is centred in what the padding leaves.
        let header_h = shell::SIDEBAR_HEADER as f32;
        let (pin_top, heading_top) = if floating { (3.5, 4.5) } else { (8.5, 9.0) };
        let label = if floating {
            crate::i18n::t("Fixar barra lateral")
        } else {
            crate::i18n::t("Recolher barra lateral")
        };
        div()
            .relative()
            .w(m.px(width))
            .h(m.px(height))
            .child(
                div()
                    .absolute()
                    .left(m.px(11.0 + 4.0))
                    .top(m.px(heading_top))
                    .h(m.px(header_h - heading_top - if floating { 5.5 } else { 0.0 }))
                    .flex()
                    .items_center()
                    .child(
                        spaced_text(heading.to_uppercase(), m)
                            .size(14.0, 22.0)
                            .weight(css_weight(500.0))
                            .color(t.text_muted)
                            .letter_spacing_em(0.08),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(m.px(width - 40.0))
                    .top(m.px(pin_top))
                    .child(
                        icon_button(
                            if floating {
                                "pin-floating"
                            } else {
                                "pin-docked"
                            },
                            "sidebar",
                        )
                        .label(label)
                        .size(32.0, 18.0)
                        .color(t.text_muted)
                        .hover_bg(t.chrome_hover)
                        .disabled(self.editing())
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                    ),
            )
            .child({
                let port_h = (height - header_h - 18.0).max(0.0);
                let area = div().absolute().left(m.px(15.0)).top(m.px(header_h + 9.0));
                if code {
                    // The activity's panel takes the Sidebar port.
                    area.w(m.px(width - 30.0))
                        .h(m.px(port_h))
                        .children(code_panel)
                } else if frames.is_empty() {
                    area.w(m.px(width - 30.0))
                        .h(m.px(port_h))
                        .child(self.empty_region(
                            c,
                            if floating {
                                "sidebar-floating"
                            } else {
                                "sidebar"
                            },
                            cx,
                        ))
                } else {
                    // The 15px stable gutter sits right of the widget column (scrollbar).
                    area.w(m.px(width - 15.0)).h(m.px(port_h)).child(
                        geppui::scroll_area(
                            if floating {
                                "sidebar-floating-scroll"
                            } else {
                                "sidebar-scroll"
                            },
                            &self.sidebar_scroll,
                        )
                        .keyboard(
                            &self.sidebar_scroll_focus,
                            gpui::Role::Complementary,
                            crate::i18n::t("Barra lateral"),
                        )
                        .child(
                            div()
                                .id("sidebar-port")
                                .role(gpui::Role::Region)
                                .aria_label(region_label("sidebar"))
                                .relative()
                                .w(m.px(width - 30.0))
                                .h(m.px(world.max(port_h)))
                                .children(frames),
                        ),
                    )
                }
            })
    }

    fn rail_separator(&self, c: &Ctx, s: &ShellLayout, track: f64) -> Option<AnyElement> {
        if track < shell::RAIL + 1.0 || (self.regions.floating && self.regions.sidebar_collapsed) {
            return None;
        }
        let (m, t) = (c.m, c.t);
        let line = t.border.opacity(0.5);
        let top = s.rail.y + 12.0;
        let height = (s.rail.h - 24.0).max(12.0);
        let fade = 6.0;
        let gradient = |down: bool| {
            gpui::linear_gradient(
                if down { 180.0 } else { 0.0 },
                gpui::linear_color_stop(Hsla::transparent_black(), 0.0),
                gpui::linear_color_stop(line, 1.0),
            )
        };
        Some(
            abs(m, rect(shell::RAIL, top, 1.0, height))
                .flex()
                .flex_col()
                .child(div().h(m.px(fade)).w_full().bg(gradient(true)))
                .child(div().flex_1().w_full().bg(line))
                .child(div().h(m.px(fade)).w_full().bg(gradient(false)))
                .into_any_element(),
        )
    }

    fn splitters(
        &self,
        c: &Ctx,
        s: &ShellLayout,
        now: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (m, t) = (c.m, c.t);
        let mut out = Vec::new();
        // `:focus-visible`: the accent line follows keyboard focus (or a pending keyboard
        // resize), not focus that a click or a closing popover left on the splitter.
        let keyboard = window.last_input_was_keyboard();
        let focused = [Axis::X, Axis::Y].map(|axis| {
            let i = if axis == Axis::X { 0 } else { 1 };
            self.splitter_focus[i].is_focused(window)
                && (keyboard || self.regions.keyboard_pending(axis))
        });
        let opacity = |i: usize| {
            if focused[i] {
                0.75
            } else {
                self.splitter_hover[i].value(now) as f32
            }
        };
        let docked = self.regions.mode() == SidebarMode::Docked;
        let (sidebar_aria, bottom_aria) = (self.regions.aria(Axis::X), self.regions.aria(Axis::Y));
        if self.sidebar_splitter_shown() {
            out.push(
                abs(
                    m,
                    rect(
                        s.sidebar_clip.right(),
                        s.work.y,
                        10.0,
                        s.status.y - s.work.y,
                    ),
                )
                .id("sidebar-splitter")
                .role(gpui::Role::Splitter)
                .aria_label(crate::i18n::t("Largura da Sidebar"))
                .aria_orientation(gpui::Orientation::Vertical)
                .aria_numeric_value(sidebar_aria.0)
                .aria_min_numeric_value(sidebar_aria.1)
                .aria_max_numeric_value(sidebar_aria.2)
                .track_focus(&self.splitter_focus[0].clone().tab_stop(docked))
                .cursor_col_resize()
                .on_hover(cx.listener(|this, h: &bool, _, cx| this.splitter_hover(0, *h, cx)))
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                    this.splitter_key(Axis::X, e, window, cx)
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        let pos = (m.css(e.position.x), m.css(e.position.y));
                        this.regions.begin_drag(Axis::X);
                        this.splitter = Some(SplitterDrag {
                            axis: Axis::X,
                            start: pos,
                            last: pos,
                        });
                        window.focus(&this.splitter_focus[0], cx);
                        this.splitter_hover(0, true, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(m.px(2.0))
                        .top(m.px(14.0))
                        .bottom(m.px(14.0))
                        .w(m.px(2.0))
                        .rounded(m.px(3.0))
                        .bg(t.accent)
                        .opacity(opacity(0)),
                )
                .into_any_element(),
            );
        }
        let y = s.bottom_clip.y - 9.0;
        out.push(
            abs(m, rect(s.bottom_clip.x, y, s.bottom_clip.w, 9.0))
                .id("bottom-splitter")
                .role(gpui::Role::Splitter)
                .aria_label(crate::i18n::t("Altura da Bottom"))
                .aria_orientation(gpui::Orientation::Horizontal)
                .aria_numeric_value(bottom_aria.0)
                .aria_min_numeric_value(bottom_aria.1)
                .aria_max_numeric_value(bottom_aria.2)
                .track_focus(&self.splitter_focus[1].clone().tab_stop(true))
                .cursor_row_resize()
                .on_hover(cx.listener(|this, h: &bool, _, cx| this.splitter_hover(1, *h, cx)))
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                    this.splitter_key(Axis::Y, e, window, cx)
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        let pos = (m.css(e.position.x), m.css(e.position.y));
                        this.regions.begin_drag(Axis::Y);
                        this.splitter = Some(SplitterDrag {
                            axis: Axis::Y,
                            start: pos,
                            last: pos,
                        });
                        window.focus(&this.splitter_focus[1], cx);
                        this.splitter_hover(1, true, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(m.px(11.0))
                        .right(m.px(11.0))
                        .top(m.px(3.5))
                        .h(m.px(2.0))
                        .rounded(m.px(3.0))
                        .bg(t.accent)
                        .opacity(opacity(1)),
                )
                .into_any_element(),
        );
        out
    }

    /// The status bar (both experiences): the project's Git (while a folder
    /// is open), the document and terminal
    /// summaries; the terminal item opens GeppIO Code's terminal.
    fn status_bar(&self, c: &Ctx, s: &ShellLayout, cx: &mut Context<Self>) -> Stateful<Div> {
        let (m, t) = (c.m, c.t);
        let gap = if c.r.narrow { 5.0 } else { 10.0 };
        let locked = self.editing();
        let terminal_focus =
            geppui::button::registered_focus(&SharedString::from("status-terminal"), cx);
        let fg = t.status_foreground;
        let (state, title) = self.document_status();
        let document = geppui::titled(
            div().id("status-document").child(state.label()),
            "status-document",
            Some(title.into()),
        );
        let document_items = self.document_status_items(m, t, locked, cx);
        let git = self.git_status_item(m, t);
        let (label, terminal_title, failed) = self.terminal_status(cx);
        // `.status-terminal`: a borderless 23px button; its focus outline is 1px inside;
        // `[data-failed="true"]` shows a failure in the danger colour.
        let terminal = geppui::titled(
            div()
                .id("status-terminal")
                .role(gpui::Role::Button)
                .aria_label(SharedString::from(label.clone()))
                .when(failed, |el| el.text_color(Self::terminal_danger()))
                .when(!locked, |el| el.track_focus(&terminal_focus))
                .flex()
                .items_center()
                .h(m.px(23.0))
                .mt(m.px(-4.0))
                .px(m.px(2.0))
                .border(m.border(1.0))
                .border_color(Hsla::transparent_black())
                .focus_visible(move |st| st.border_color(fg))
                .cursor_pointer()
                .when(!locked, |el| {
                    el.on_click(cx.listener(|this, _, window, cx| this.reveal_terminal(window, cx)))
                })
                .child(label),
            "status-terminal",
            Some(terminal_title.into()),
        );
        abs(m, s.status.into())
            .id("status-bar")
            .role(gpui::Role::ContentInfo)
            .aria_label("Barra de estado")
            .bg(t.status_surface)
            .border_t(m.border(1.0))
            .border_color(t.border)
            .flex()
            .justify_between()
            .px(m.px(11.0))
            .text_size(m.px(11.0))
            .line_height(m.px(normal_line(11.0)))
            .text_color(t.status_foreground)
            .whitespace_nowrap()
            // The 15px line is centred at a fractional offset and rounded up.
            .items_start()
            .pt(m.ceil(4.5))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(m.px(gap))
                    .children(git)
                    .child(document)
                    .child(terminal),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .overflow_hidden()
                    .gap(m.px(gap))
                    .children(document_items.into_iter().flatten())
                    .when(!c.r.narrow, |el| el.child(div().child(VERSION))),
            )
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = geppui::metrics(window, cx);
        let t = geppui::theme(cx);
        let now = geppui::now(cx);
        let vp = window.viewport_size();
        self.viewport = (m.css(vp.width) as f64, m.css(vp.height) as f64);
        self.regions.reduced = geppui::appearance(cx).reduced_motion;
        self.metrics = m;
        // The Explorer row's pencil shows while the tree holds the focus (`:focus-within`).
        self.explorer.tree_focused = self.explorer.tree_focus.is_focused(window);
        // A window resize changes every measured region: a running edit gesture ends.
        if self.viewport != self.last_viewport {
            self.edit_cancel_gesture(cx);
            self.compositions_cancel_drag(cx);
        }
        self.sync_regions();
        // Any other path that hid the Sidebar (a shortcut, a narrow window, a drag ending).
        self.drop_hidden_splitter_focus(window, cx);
        if let Some(request) = self.edit.focus.take() {
            self.apply_edit_focus(request, window, cx);
        }
        // A header panel closed without a window at hand (Enter in a field, a demo item).
        if std::mem::take(&mut self.panels.return_focus)
            && let Some(trigger) = self.panels.trigger.take()
        {
            window.focus(&trigger, cx);
        }
        self.edit.search_focused = self.edit.search.read(cx).is_focused(window);
        self.peek_focused = self.peek_focus.contains_focused(window, cx);
        // The tree viewport is shared by the activity and the widget; the session keeps its
        // offset (`session.scroll`).
        let explorer_scroll = -m.css(self.explorer.scroll.offset().y);
        self.explorer.session.set_scroll(f64::from(explorer_scroll));
        if let Some(field) = self.pending_text_focus.take() {
            let handle = gpui::Focusable::focus_handle(&field, cx);
            window.focus(&handle, cx);
        }
        if let Some(handle) = self.pending_handle_focus.take() {
            window.focus(&handle, cx);
        }
        // A Git query waits for the Explorer, the documents and Edit: once they settled,
        // the deferred one starts.
        if self.git_wants_drain() {
            cx.defer_in(window, |this, _, cx| this.git_drain(cx));
        }
        if let Some(save) = self.pending_focus.take() {
            let handle = if save {
                self.save_focus.clone()
            } else {
                self.edit_focus.clone()
            };
            window.focus(&handle, cx);
        }
        let frame = self.regions.sample(now);
        let catalog_track = self.edit.catalog_track.sample(now);
        self.edit.settle(now);
        self.chevron.sample(now);
        for i in 0..2 {
            self.splitter_hover[i].sample(now);
        }
        let rail_scrolling = self.rail_autoscroll(cx);
        self.panels_focus(window, cx);
        let panels_pending = self.panels_tick(now);
        let edit_scrolling = self.edit_tick(cx) | self.compositions_autoscroll(cx);
        // Undo/redo pressed during a drop flight run when it lands.
        if self.edit.flight.is_none() && !self.edit.queued.is_empty() {
            for command in std::mem::take(&mut self.edit.queued) {
                self.edit_command(command, cx);
            }
        }
        let animating = rail_scrolling
            || panels_pending
            || edit_scrolling
            || self.regions.animating(now)
            || self.chevron.animating(now)
            || self.splitter_hover.iter().any(|h| h.animating(now))
            || self.edit.animating(now)
            || self.compositions.animating(now);
        if animating && !geppui::appearance(cx).clock.frozen() {
            window.request_animation_frame();
        }
        if self.automation.trace.is_some() {
            let reduced = geppui::appearance(cx).reduced_motion;
            let mut motion = Vec::new();
            if let Some(g) = self
                .edit
                .gesture
                .as_ref()
                .filter(|g| g.lifted && !matches!(g.kind, crate::edit::GestureKind::Resize(_)))
            {
                motion.push(("picture", g.picture(now, reduced)));
            }
            if let Some(f) = self.edit.flight.as_ref() {
                motion.push(("flight", f.tween.at(now)));
            }
            // The theme toggle's icon hover (GeppUI's own animation frames): its progress
            // joins the frame lines, and it alone also writes them.
            let hover = geppui::button::probed_hover("rail-settings", now, cx);
            let hover_animating = hover.is_some_and(|(_, a)| a);
            let hover: Vec<(&str, f32)> = hover
                .map(|(p, _)| ("rail-settings", p))
                .into_iter()
                .collect();
            // The app switcher's pill (x and width from the track's inner edge, CSS px).
            let pill = geppui::segmented::probed_indicator(crate::app_host::SWITCHER, now, cx);
            let pill_animating = pill.is_some_and(|p| p.animating);
            if let Some(trace) = self.automation.trace.as_mut() {
                trace.frame(
                    now,
                    &frame,
                    animating || hover_animating || pill_animating,
                    &motion,
                    &hover,
                    pill.map(|p| (p.x, p.width)),
                );
            }
        }
        let (w, h) = self.viewport;
        let tracks = Tracks {
            sidebar: frame.track,
            bottom: frame.bottom,
            sidebar_width: self.regions.shown_sidebar_width(),
            bottom_height: self.regions.bottom_layout_height(),
            catalog: catalog_track,
        };
        let s = ShellLayout::compute(w, h, tracks);
        self.ports = Ports::of(&s, self.regions.shown_sidebar_width());
        self.ports.surfaces.expanded = self.prefs.horizontal_expansion;
        self.edit.panel.full_main = self.ports.main;
        self.arrange_panels();
        self.pairs_sync(cx);
        let main_port = self.ports.main;
        let main_rect = rect(
            main_port.x as f64,
            main_port.y as f64,
            main_port.w as f64,
            main_port.h as f64,
        );
        let editing = self.editing();
        self.maximize_sync();
        // The maximize motion advances before the region frames: a landed restore draws the
        // frame in its region in this same render.
        self.maximize_advance(now, window, cx);
        // GeppIO Code: the Workbench content leaves the frame (invisible, out of the focus
        // order and the accessibility tree); the App's panels take the same ports.
        let code = self.code_active();
        let (main_frames, bottom_frames, sidebar_frames) = if code {
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            (
                self.region_frames(Region::Main, m, t, now, editing, window, cx),
                self.region_frames(Region::Bottom, m, t, now, editing, window, cx),
                self.region_frames(Region::Sidebar, m, t, now, editing, window, cx),
            )
        };
        let sidebar_world = self.sidebar_world();
        let (edit_below, edit_top) = self.edit_layers(&s, m, t, now, window, cx);
        let floating_port = (
            (s.floating.w - 2.0 - 30.0) as f32,
            (s.floating.h - 2.0 - shell::SIDEBAR_HEADER - 18.0) as f32,
        );
        let (floating_frames, floating_world) = if self.regions.floating && !code {
            self.floating_frames(floating_port.0, floating_port.1, m, t, cx)
        } else {
            (Vec::new(), 0.0)
        };
        // The Code panel renders once: in the floating Sidebar while it is presented, else
        // in the docked one.
        // The Sidebar's 15px left padding and its 15px scrollbar gutter, which is sized
        // in whole device pixels (18 at 125%, so the port is 0.6px wider there).
        let gutter = (15.0 * m.device()).floor() / m.device();
        let docked_port = (
            self.regions.shown_sidebar_width() as f32 - 15.0 - gutter,
            (s.sidebar_clip.h - shell::SIDEBAR_HEADER - 18.0) as f32,
        );
        let (mut docked_code, mut floating_code) = (None, None);
        if code {
            if self.regions.floating {
                floating_code =
                    self.code_sidebar_panel(floating_port.0, floating_port.1, m, t, window, cx);
            } else {
                docked_code =
                    self.code_sidebar_panel(docked_port.0, docked_port.1, m, t, window, cx);
            }
        }
        let c = Ctx {
            m,
            t,
            r: Responsive::at(w),
        };
        let mut layers: Vec<AnyElement> = Vec::new();

        // Workspace surface: its 22px top-left corner on the region colour is the concave join.
        layers.push(
            abs(m, s.workspace.into())
                .bg(t.workspace)
                .rounded_tl(m.px(shell::WORKSPACE_RADIUS as f32))
                .into_any_element(),
        );
        // Main region.
        layers.push(if code {
            self.code_editor(main_port, m, t, window, cx)
        } else if main_frames.is_empty() && self.maximized_surface().is_none() {
            // A maximized surface drawn by its layer still belongs to Main: no "Nenhum
            // widget nesta área" behind it (it showed through a restore's motion).
            abs(m, main_rect)
                .child(self.empty_region(&c, "main", cx))
                .into_any_element()
        } else {
            // An infeasible projection keeps the arranged geometry: Main scrolls on both axes with
            // the thin platform bars of `.placement-port`.
            let (world_w, world_h) = self.main_world();
            let keyboard = self.prefs.horizontal_expansion || !self.main_feasible();
            let port = geppui::scroll_area("main-port", &self.main_scroll)
                .both_axes((world_w, world_h), (main_port.w, main_port.h));
            let port = if keyboard {
                port.keyboard(
                    &self.main_port_focus,
                    gpui::Role::Region,
                    region_label("main"),
                )
            } else {
                port
            };
            abs(m, main_rect)
                .id("main-region")
                .when(!keyboard, |el| {
                    el.role(gpui::Role::Region).aria_label(region_label("main"))
                })
                .child(
                    port.child(
                        div()
                            .relative()
                            .w(m.px(world_w))
                            .h(m.px(world_h))
                            .children(main_frames),
                    ),
                )
                .into_any_element()
        });
        if !code {
            let panel_layer = self.panel_layer(m, t, editing, cx);
            layers.extend(panel_layer);
            // The maximized surface and its backdrop sit above Main's frames and panels.
            let maximized = self.maximize_layer(m, t, window, cx);
            layers.extend(maximized);
        }
        // A reveal or a committed change starts its motion while the panels are laid out,
        // after this frame's animation check: keep the frames coming.
        if self.edit.panel.motion.values().any(|tw| !tw.done(now))
            && !geppui::appearance(cx).clock.frozen()
        {
            window.request_animation_frame();
        }
        // Bottom: fixed-height tray anchored to the top of a shrinking clip (it slides down).
        if s.bottom_clip.h > 0.0 {
            let tray = s.bottom_surface;
            layers.push(
                abs(m, s.bottom_clip.into())
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .w_full()
                            .h(m.px(tray.h as f32))
                            .bg(t.region)
                            .border_t(m.border(1.0))
                            .border_l(m.border(1.0))
                            .border_r(m.border(1.0))
                            .border_color(t.border)
                            .rounded_t(m.px(shell::BOTTOM_RADIUS as f32))
                            .pt(m.px(9.0))
                            .px(m.px(11.0))
                            .pb(m.px(10.0))
                            .child(if code {
                                self.code_terminal(m, t, cx)
                            } else if bottom_frames.is_empty() {
                                self.empty_region(&c, "bottom", cx).into_any_element()
                            } else {
                                div()
                                    .id("bottom-port")
                                    .role(gpui::Role::Region)
                                    .aria_label(region_label("bottom"))
                                    .relative()
                                    .size_full()
                                    .children(bottom_frames)
                                    .into_any_element()
                            }),
                    )
                    .into_any_element(),
            );
        }
        // Pair dividers sit above their region's frames (Main 16, Bottom 36); Main's are
        // suspended while a surface is maximized.
        if !code {
            let regions: &[Region] = if self.maximized_surface().is_some() {
                &[Region::Bottom]
            } else {
                &[Region::Main, Region::Bottom]
            };
            let pair_layer = self.pair_layer(regions, m, t, window, cx);
            layers.extend(pair_layer);
        }
        let splitters = self.splitters(&c, &s, now, window, cx);
        // "Ampliar Bottom": Bottom cannot fit its widgets' minimums (`bottom-recovery`).
        let bottom_infeasible = !code && {
            let (view, feasible) = self.session.view(&self.ports.surfaces);
            !feasible.bottom && view.placements.iter().any(|p| p.region == Region::Bottom)
        };
        if bottom_infeasible && s.bottom_clip.h > 30.0 {
            let tr = crate::i18n::tr(cx);
            layers.push(
                abs(
                    m,
                    rect(
                        s.bottom_clip.x + 15.0,
                        s.bottom_clip.y + 15.0,
                        (s.bottom_clip.w - 30.0).max(0.0),
                        (s.bottom_clip.h - 30.0).max(0.0),
                    ),
                )
                .id("bottom-recovery")
                .occlude()
                .flex()
                .flex_wrap()
                .items_center()
                .content_center()
                .gap(m.px(6.0))
                .bg(t.surface)
                .text_color(t.text)
                .child(
                    div()
                        .w_full()
                        .child(tr.t("Espaço insuficiente. Amplie a região antes de salvar.")),
                )
                .child(
                    button("bottom-recovery-expand")
                        .label(tr.t("Ampliar Bottom"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let p = this.regions.expand_bottom();
                            this.publish(p, cx);
                        })),
                )
                .into_any_element(),
            );
        }
        // Peek backdrop: tint only (owner decision; GPUI has no backdrop blur).
        if frame.backdrop > 0.0 {
            layers.push(
                abs(m, s.backdrop.into())
                    .rounded_tl(m.px((shell::WORKSPACE_RADIUS - 1.0) as f32))
                    .bg(t.peek_backdrop.opacity(frame.backdrop as f32))
                    .into_any_element(),
            );
        }
        // Workspace outline: 1px on top and left following the same arc, 70% opacity.
        layers.push(
            abs(m, s.workspace.into())
                .rounded_tl(m.px(shell::WORKSPACE_RADIUS as f32))
                .border_t(m.border(1.0))
                .border_l(m.border(1.0))
                .border_color(t.border.opacity(0.7))
                .into_any_element(),
        );
        // Docked Sidebar: a fixed-width viewport clipped by the animated track (wipe).
        if s.sidebar_clip.w > 0.0 {
            let height = s.sidebar_clip.h as f32;
            layers.push(
                abs(m, s.sidebar_clip.into())
                    .id("sidebar-docked")
                    .tab_group()
                    .tab_index(-1)
                    .overflow_hidden()
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.sidebar_docked_hovered = true;
                        } else {
                            this.sidebar_docked_leave(cx);
                        }
                    }))
                    .child(self.sidebar_contents(
                        &c,
                        self.regions.shown_sidebar_width() as f32,
                        false,
                        height,
                        sidebar_frames,
                        sidebar_world,
                        docked_code,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        if !code {
            let sidebar_pairs = self.pair_layer(&[Region::Sidebar], m, t, window, cx);
            layers.extend(sidebar_pairs);
        }
        // Floating Sidebar.
        if self.regions.floating && (self.regions.peek || frame.peek_opacity > 0.0) {
            let f = s.floating;
            let inner_h = (f.h - 2.0) as f32;
            layers.push(
                abs(m, rect(f.x + frame.peek_x, f.y, f.w, f.h))
                    .id("sidebar-floating")
                    .track_focus(&self.peek_focus)
                    .occlude()
                    .opacity(frame.peek_opacity as f32)
                    .rounded(m.px(14.0))
                    .border(m.border(1.0))
                    .border_color(t.floating_border)
                    .bg(t.region)
                    .shadow(vec![m.shadow(t.shadow_side)])
                    .overflow_hidden()
                    .on_hover(
                        cx.listener(|this, hovered: &bool, _, cx| this.peek_hover(*hovered, cx)),
                    )
                    .child(self.sidebar_contents(
                        &c,
                        (f.w - 2.0) as f32,
                        true,
                        inner_h,
                        floating_frames,
                        floating_world,
                        floating_code.take(),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        layers.push(
            self.rail(m, t, s.rail, cx)
                .id("rail-nav")
                .role(gpui::Role::Navigation)
                .aria_label(if code {
                    SharedString::from("Atividades do Editor")
                } else {
                    crate::i18n::t("Barras do usuário")
                })
                .tab_group()
                .tab_index(-2)
                .into_any_element(),
        );
        if let Some(separator) = self.rail_separator(&c, &s, frame.track) {
            layers.push(separator);
        }
        layers.extend(edit_below);
        // Splitters stay usable in Edit (resize without collapsing).
        layers.extend(splitters);
        layers.push(self.status_bar(&c, &s, cx).into_any_element());
        // The floating windows, over the work area and under the menus and dialogs.
        let windows = self.floating_layers(m, t, window, cx);
        layers.extend(windows);
        layers.push(self.header(&c, cx).into_any_element());
        layers.extend(self.overlays(m, t, window, cx));
        if let Some(form) = self.explorer_form_dialog(m, t, window, cx) {
            layers.push(form);
        }
        if let Some(quick_open) = self.quick_open_dialog(m, t, window, cx) {
            layers.push(quick_open);
        }
        if let Some(comparison) = self.git_comparison_dialog(m, t, cx) {
            layers.push(comparison);
        }
        layers.extend(self.bar_overlays(m, t, window, cx));
        layers.extend(self.composition_overlays(m, t, window, cx));
        if !code {
            layers.extend(self.pairs_overlays(m, t, cx));
            if let Some(menu) = self.presentation_menu(m, t, cx) {
                layers.push(menu);
            }
        }
        layers.extend(edit_top);

        if let Some(drag) = self.splitter.filter(|_| self.regions.resizing.is_some()) {
            let cover =
                div()
                    .id("splitter-drag-cover")
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .occlude()
                    .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                        this.on_mouse_move(e, m, cx)
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| this.on_mouse_up(cx)),
                    );
            layers.push(
                gpui::deferred(if drag.axis == Axis::X {
                    cover.cursor_col_resize()
                } else {
                    cover.cursor_row_resize()
                })
                .with_priority(5)
                .into_any_element(),
            );
        }
        if let Some(cover) = self.floating_drag_cover(cx) {
            layers.push(cover);
        }
        if self.automation.trace.is_some() {
            self.trace_edit_state(now, window, cx);
        }
        let floating = s.floating;
        let status_rect = s.status;
        let peek_open = self.regions.peek;
        div()
            .id("workbench")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(t.region)
            .font_family(geppui::UI_FONT)
            .text_size(m.px(13.0))
            .line_height(m.px(normal_line(13.0)))
            .text_color(t.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "tab" && !e.keystroke.modifiers.control {
                    if e.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    return;
                }
                this.on_key(e, window, cx)
            }))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                // The content collapsed under the pointer no longer holds it.
                if this.sidebar_docked_hovered && this.regions.sidebar_hidden() {
                    this.sidebar_docked_leave(cx);
                }
                if !geppui::appearance(cx).clock.frozen() {
                    let pos = (m.css(e.position.x), m.css(e.position.y));
                    let pressed = e.pressed_button == Some(MouseButton::Left);
                    if !this.document_divider_move(pos, pressed, cx)
                        && !this.floating_move(pos, pressed, cx)
                        && !this.pair_move(pos, pressed, cx)
                        && !this.swap_move(pos, pressed, cx)
                        && !this.panel_move(pos, pressed, cx)
                        && !this.compositions_move(pos, pressed, cx)
                        && !this.bars_move(pos, cx)
                        && !this.edit_move(pos, pressed, cx)
                    {
                        this.on_mouse_move(e, m, cx)
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, cx| {
                    let m = this.metrics;
                    let pos = (m.css(e.position.x), m.css(e.position.y));
                    if !this.document_divider_up(cx)
                        && !this.floating_up(cx)
                        && !this.pair_up(pos, cx)
                        && !this.swap_up(pos, cx)
                        && !this.panel_up(pos, cx)
                        && !this.compositions_up(cx)
                        && !this.bars_up(cx)
                        && !this.edit_up(pos, cx)
                    {
                        this.on_mouse_up(cx)
                    }
                }),
            )
            // The window captures the mouse during a press: a release outside it ends the
            // gesture as a release (pointer capture).
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, cx| {
                    let m = this.metrics;
                    let pos = (m.css(e.position.x), m.css(e.position.y));
                    if !this.document_divider_up(cx)
                        && !this.floating_up(cx)
                        && !this.pair_up(pos, cx)
                        && !this.swap_up(pos, cx)
                        && !this.panel_up(pos, cx)
                        && !this.compositions_up(cx)
                        && !this.bars_up(cx)
                        && !this.edit_up(pos, cx)
                    {
                        this.on_mouse_up(cx)
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    // Pointer-down in the work area outside the panel, rail and the 11px safe gap
                    // closes the peek without swallowing the click.
                    let (x, y) = (m.css(e.position.x) as f64, m.css(e.position.y) as f64);
                    if peek_open
                        && y >= shell::HEADER
                        && x > shell::RAIL + shell::FLOATING_GAP
                        && !floating.contains(x, y)
                        && !status_rect.contains(x, y)
                    {
                        this.regions.close_peek();
                        cx.notify();
                    }
                }),
            )
            .children(layers)
    }
}
