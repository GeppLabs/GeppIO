//! The App Host: which experience
//! the shell shows, the title bar's app switcher (the Bancada, the pinned apps and
//! the "Aplicativos" list), the guarded transition, the shell paths into GeppIO Code ("Ver
//! arquivos", the status bar's terminal item) and the project controls both experiences share,
//! the first section of the project menu.
//!
//! The registry, the transition rule and the pin rules live in `geppio_core::apps`. While an
//! App is active the Workbench hides its own content and hands the Sidebar port, Main and the
//! Bottom tray to the App's presentation ([`crate::code_view`]); the title bar, splitters and
//! status bar stay.
use geppio_core::apps::{
    self, Experience, ExperienceTransition, Presentation,
    code::{ActivityRequest, CodeActivity, CodePresentation, SidebarPresence},
    pins::{self, PinState, SwitchIntent},
};
use geppio_core::workbench::WorkbenchChrome;
use geppui::{
    AnchorHandle, Metrics, Segment, Theme, anchor_probe, checkbox, css_weight, icon, icon_button,
    menu_item, popover, segmented,
};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::{code_view::CodeUi, panels::Menu, workbench::Workbench};

/// The toast of a change refused by the live guard.
const CHANGE_REFUSED: &str = "Conclua ou cancele a operação atual antes de trocar de experiência.";
/// The switch's tooltip while Edit is open (only then).
const SWITCH_LOCKED: &str = "Conclua ou cancele a edição do layout antes de trocar de experiência.";
/// The switcher's segmented control id (also the trace probe's).
pub(crate) const SWITCHER: &str = "app-switcher";
/// How long a switch waits after the click before the experience changes, so the pill's
/// slide starts before the content switch. At most 300; 0 switches in the click's frame. Reduced
/// motion never waits.
pub(crate) const SWITCH_DEFER_MS: u64 = 300;

/// The icon of an experience's segment and list row.
pub(crate) fn app_icon(experience: Experience) -> &'static str {
    match experience.presentation() {
        None => "workspace",
        Some(Presentation::Code) => "code-bracket",
    }
}

/// The selected experience and the presentation state that outlives it (`useAppHost`).
pub struct AppHost {
    /// Session-only: every launch starts on the Workbench.
    pub experience: Experience,
    /// GeppIO Code's session-only Sidebar and activity, kept while the Workbench shows.
    pub code: CodePresentation,
    /// GeppIO Code's panel state.
    pub ui: CodeUi,
    /// Where the switcher's pill heads while a deferred switch waits.
    pub intent: SwitchIntent,
    /// The deferred switch's generation: a newer click or a switch from elsewhere voids it.
    switch_seq: u64,
    /// "Todos os aplicativos" (the chevron beside the switcher).
    pub apps_anchor: AnchorHandle,
}

impl AppHost {
    pub fn new(chrome: &WorkbenchChrome, cx: &mut Context<Workbench>) -> Self {
        Self {
            experience: apps::DEFAULT_EXPERIENCE,
            code: CodePresentation::new(chrome),
            ui: CodeUi::new(cx),
            intent: SwitchIntent::default(),
            switch_seq: 0,
            apps_anchor: AnchorHandle::default(),
        }
    }
}

/// A `.workspace-actions p` (12px, line height 1.45).
fn note_text(text: String, m: Metrics) -> impl IntoElement {
    div()
        .text_size(m.px(12.0))
        .line_height(m.px(12.0 * 1.45))
        .whitespace_normal()
        .child(text)
}

impl Workbench {
    /// Whether GeppIO Code's presentation replaces the Workbench content.
    pub(crate) fn code_active(&self) -> bool {
        self.apps.experience.presentation() == Some(Presentation::Code)
    }

    /// The chrome the regions follow: the saved one, or Code's session Sidebar over the
    /// saved Bottom (`presentation.chrome`).
    pub(crate) fn confirmed_chrome(&self) -> WorkbenchChrome {
        let saved = self.session.draft().organization.chrome;
        if self.code_active() {
            self.apps.code.chrome(&saved)
        } else {
            saved
        }
    }

    /// The Code Sidebar as the rail and the traces report it.
    pub(crate) fn code_sidebar_presence(&self) -> SidebarPresence {
        if self.code_active() {
            SidebarPresence::of(!self.regions.sidebar_hidden(), self.regions.peek)
        } else {
            SidebarPresence::of(self.apps.code.sidebar.visible, false)
        }
    }

    /// `changingExperienceBlocked`: Edit or a saving transaction, a running gesture of any
    /// kind, a splitter drag or keyboard adjustment, or an open dialog.
    pub(crate) fn experience_blocked(&self) -> bool {
        self.editing()
            || self.session.gesture_active()
            || self.edit.gesture.is_some()
            || self.edit.pairs.drag.is_some()
            || self.edit.pairs.swap.is_some()
            || self.edit.panel.drag.is_some()
            || self.regions.changing()
            || self.compositions.drag.is_some()
            || self.bars.reorder.is_some()
            || self.bars.restore.is_some()
            || self.dialog_open()
    }

    /// `dialog[open]`: the modal dialogs of the header, the bars and the library.
    fn dialog_open(&self) -> bool {
        let library = &self.compositions;
        matches!(
            self.menu,
            Some(Menu::About | Menu::Settings | Menu::Rename | Menu::Info)
        ) || self.removing.is_some()
            || self.bars.form.is_some()
            || self.bars.confirm.is_some()
            || library.form.is_some()
            || library.confirm.is_some()
            || library.replace.is_some()
            || library.mapping.is_some()
            || library.import.is_some()
            || self.explorer.form.is_some()
            || self.quick_open.visible
    }

    /// `selectExperience`: a refused change explains itself in the toast; a change closes the
    /// peek and the regions adopt the new experience's chrome. Returns whether the requested
    /// experience is now shown.
    pub(crate) fn select_experience(&mut self, requested: &str, cx: &mut Context<Self>) -> bool {
        let blocked = self.experience_blocked();
        match apps::experience_transition(self.apps.experience, requested, || blocked) {
            ExperienceTransition::Unsupported => false,
            ExperienceTransition::Blocked => {
                self.edit.toast(CHANGE_REFUSED, geppui::now(cx));
                cx.notify();
                false
            }
            ExperienceTransition::Unchanged => true,
            ExperienceTransition::Changed(next) => {
                self.apps.experience = next;
                self.apps.intent.settle();
                self.apps.switch_seq += 1;
                self.maximize_clear();
                // The rail's bar menus belong to the Workbench rail.
                self.bars.library = false;
                self.bars.library_menu = None;
                self.bars.context = None;
                self.enter_experience();
                cx.notify();
                true
            }
        }
    }

    /// "Ver arquivos" (`projectEditor`): GeppIO Code with the Sidebar docked on the Explorer.
    pub(crate) fn browse_project(&mut self, cx: &mut Context<Self>) {
        if !self.select_experience(apps::GEPPIO_CODE.id, cx) {
            return;
        }
        self.apps.code.open_explorer();
        self.sync_presentation_chrome();
        cx.notify();
    }

    /// "Mostrar Terminal" and the status bar's terminal item (`revealTerminal`): GeppIO Code
    /// with the Bottom at its maximum, saved to the shared layout ("Preferência salva." when
    /// it changed), and the terminal focused. Showing it never starts a shell.
    pub(crate) fn reveal_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.select_experience(apps::GEPPIO_CODE.id, cx) {
            return;
        }
        let p = self.regions.expand_bottom();
        self.publish(p, cx);
        self.terminal_focus(window, cx);
        cx.notify();
    }

    /// A rail activity (`selectActivity`): the active one collapses or shows the Sidebar,
    /// another one switches and reveals a collapsed Sidebar as a peek.
    pub(crate) fn select_code_activity(&mut self, activity: CodeActivity, cx: &mut Context<Self>) {
        match self.apps.code.select_activity(activity) {
            ActivityRequest::ToggleSidebar => self.toggle_sidebar(cx),
            ActivityRequest::Reveal => {
                self.reveal_sidebar_now();
                cx.notify();
            }
        }
    }

    /// A segment or a row of the "Aplicativos" list (`choose`): the pill heads to the app at
    /// once; the experience switches now, or after [`SWITCH_DEFER_MS`], through the guarded
    /// transition, and the pill follows the experience then shown (a refused switch slides
    /// it back).
    pub(crate) fn switcher_select(&mut self, id: &str, cx: &mut Context<Self>) {
        if Experience::parse(id).is_none() {
            return;
        }
        let current = self.apps.experience.id();
        self.apps.switch_seq += 1;
        if !self.apps.intent.request(id, current) {
            cx.notify();
            return;
        }
        if let Some(trace) = self.automation.trace.as_mut() {
            trace.event(geppui::now(cx), &format!("switch:{id}"));
        }
        let reduced = geppui::appearance(cx).reduced_motion;
        if SWITCH_DEFER_MS == 0 || reduced || self.experience_blocked() {
            self.select_experience(id, cx);
            self.apps.intent.settle();
            cx.notify();
            return;
        }
        let seq = self.apps.switch_seq;
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(SWITCH_DEFER_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.apps.switch_seq != seq {
                    return;
                }
                // A window close (its unsaved-documents dialog) or a document operation that
                // began during the deferral voids the switch: the pill returns to the
                // experience still shown.
                if this.documents.closing || this.documents.busy {
                    this.apps.intent.settle();
                    cx.notify();
                    return;
                }
                this.select_experience(&id, cx);
                this.apps.intent.settle();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// "Fixar" / "Fixado" in the "Aplicativos" list: saved at once in preferences.json.
    pub(crate) fn toggle_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let pinned = self.prefs.pinned();
        let Ok(next) = pins::toggle(&pinned, id, &apps::official_ids()) else {
            return;
        };
        self.prefs.pinned_apps = Some(next);
        if !self.save_prefs(cx) {
            self.edit.toast(
                "Preferência alterada somente nesta sessão.",
                geppui::now(cx),
            );
        }
        cx.notify();
    }

    // ---- rendering -------------------------------------------------------------------------

    /// The title bar's centre: the app switcher (a GeppUI segmented control named
    /// "Aplicativos": the Bancada, the pinned apps and a temporary segment for an active app
    /// that is not pinned) and the "Todos os aplicativos" chevron. Both are disabled in Edit.
    pub(crate) fn app_switcher(&self, m: Metrics, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let disabled = self.editing();
        let current = self.apps.experience;
        let pinned = self.prefs.pinned();
        let shown = self.apps.intent.shown(current.id()).to_owned();
        let entries: Vec<(Experience, bool)> = pins::segments(&pinned, current.id(), &shown)
            .into_iter()
            .filter_map(|s| Experience::parse(&s.id).map(|e| (e, s.temporary)))
            .collect();
        let tr = crate::i18n::tr(cx);
        let segments = entries
            .iter()
            .map(|(e, temporary)| {
                Segment::new(
                    SharedString::from(format!("app-{}", e.id())),
                    e.short_name(),
                )
                .icon(app_icon(*e))
                .name(tr.t(e.name()))
                .italic(*temporary)
            })
            .collect();
        let selected = entries.iter().position(|(e, _)| e.id() == shown);
        let pressed = entries.iter().position(|(e, _)| *e == current);
        let ids: Vec<&'static str> = entries.iter().map(|(e, _)| e.id()).collect();
        let view = cx.entity().downgrade();
        let open = self.menu == Some(Menu::Apps);
        let turn = self.chevron.value(geppui::now(cx)) as f32;
        div()
            .id("app-switcher-group")
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .gap(m.px(4.0))
            // A press the guard would refuse keeps focus where it is (`preventDefault` on
            // mousedown): a pending splitter adjustment is not committed by a blur.
            .capture_any_mouse_down(cx.listener(|this, _, window, _| {
                if this.experience_blocked() {
                    window.prevent_default();
                }
            }))
            .child(
                segmented(SWITCHER, segments)
                    .label(tr.t("Aplicativos"))
                    .selected(selected)
                    .pressed(pressed)
                    .disabled(disabled)
                    .disabled_tooltip(SWITCH_LOCKED)
                    .on_select(move |i, _, cx| {
                        let id = ids[i];
                        let _ = view.update(cx, |this, cx| this.switcher_select(id, cx));
                    }),
            )
            .child(
                div()
                    .relative()
                    .child(anchor_probe(&self.apps.apps_anchor))
                    .child(
                        icon_button("apps-all", "chevron-down")
                            .label(tr.t("Todos os aplicativos"))
                            .size(24.0, 14.0)
                            .radius(7.0)
                            .color(t.text_muted)
                            .hover_bg(t.chrome_hover)
                            .expanded(open)
                            .rotate_half_turns(turn)
                            .disabled(disabled)
                            .focus(&self.triggers.apps)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.menu == Some(Menu::Apps) {
                                    this.set_menu(None, None, Some(window), cx)
                                } else {
                                    let trigger = this.triggers.apps.clone();
                                    this.set_menu(Some(Menu::Apps), Some(trigger), None, cx)
                                }
                            })),
                    ),
            )
            .into_any_element()
    }

    /// "Aplicativos": every app of the registry with its pin. A row opens its app and closes
    /// the list; the pin toggle does not open it. Arrow keys move through rows and pins,
    /// Escape returns focus to the chevron.
    pub(crate) fn apps_popover(&self, m: Metrics, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let tr = crate::i18n::tr(cx);
        let current = self.apps.experience;
        let pinned = self.prefs.pinned();
        let mut items: Vec<SharedString> = Vec::new();
        let rows: Vec<AnyElement> = apps::experiences()
            .map(|e| {
                let id = e.id();
                let open_id = SharedString::from(format!("apps-open-{id}"));
                let pin_id = SharedString::from(format!("apps-pin-{id}"));
                let is_current = e == current;
                let state = pins::state(&pinned, id);
                items.push(open_id.clone());
                if matches!(state, PinState::Pinned | PinState::Available) {
                    items.push(pin_id.clone());
                }
                let focus = geppui::button::registered_focus(&open_id, cx);
                let ring = t.ring;
                let tile = div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(m.px(30.0))
                    .rounded(m.px(8.0))
                    .border(m.border(1.0))
                    .border_color(if is_current {
                        t.accent_border
                    } else {
                        t.border
                    })
                    .bg(t.workspace)
                    .child(icon(app_icon(e), m).size(16.0).color(if is_current {
                        t.accent
                    } else {
                        t.text
                    }));
                let text = div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(m.px(1.0))
                    .child(
                        div()
                            .text_size(m.px(12.5))
                            .line_height(m.px(16.0))
                            .font_weight(css_weight(650.0))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(tr.t(e.name())),
                    )
                    .child(
                        div()
                            .text_size(m.px(11.0))
                            .line_height(m.px(14.0))
                            .text_color(t.text_muted)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(tr.t(e.description())),
                    );
                let opener = div()
                    .id(open_id)
                    .role(gpui::Role::MenuItem)
                    .aria_label(tr.t(e.name()))
                    .when(is_current, |el| el.aria_selected(true))
                    .track_focus(&focus)
                    .focus_visible(move |s| {
                        s.shadow(vec![
                            gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                                .spread_radius(gpui::px(2.0)),
                        ])
                    })
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(m.px(10.0))
                    .px(m.px(8.0))
                    .py(m.px(7.0))
                    .rounded(m.px(9.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.chrome_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_menu(None, None, Some(window), cx);
                        this.switcher_select(id, cx);
                    }))
                    .child(tile)
                    .child(text)
                    .when(is_current, |el| {
                        el.child(
                            div()
                                .ml_auto()
                                .flex_none()
                                .child(icon("check", m).size(15.0).color(t.accent)),
                        )
                    });
                let trailing = |el: gpui::Stateful<gpui::Div>| {
                    el.flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .min_w(m.px(58.0))
                        .h(m.px(24.0))
                        .px(m.px(6.0))
                        .rounded(m.px(7.0))
                        .text_size(m.px(11.0))
                        .line_height(m.px(14.0))
                        .font_weight(css_weight(600.0))
                };
                let pin = match state {
                    PinState::Always => trailing(div().id(pin_id))
                        .text_color(t.text_muted)
                        .child(tr.t("Sempre"))
                        .into_any_element(),
                    _ => {
                        let on = state == PinState::Pinned;
                        let full = state == PinState::Full;
                        let tip = if full {
                            tr.f(
                                "Máximo de {0} fixos. Desafixe um para trocar.",
                                &[&pins::MAX_PINNED.to_string()],
                            )
                        } else if on {
                            tr.t("Remover do topo")
                        } else {
                            tr.t("Fixar no topo")
                        };
                        let label = tr.t(if on { "Fixado" } else { "Fixar" });
                        let pin_focus = geppui::button::registered_focus(&pin_id, cx);
                        geppui::titled(
                            trailing(div().id(pin_id.clone()))
                                .role(gpui::Role::Button)
                                .aria_label(label.clone())
                                .aria_toggled(if on {
                                    gpui::Toggled::True
                                } else {
                                    gpui::Toggled::False
                                })
                                .when(!full, |el| el.track_focus(&pin_focus))
                                .focus_visible(move |s| {
                                    s.shadow(vec![
                                        gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                                            .spread_radius(gpui::px(2.0)),
                                    ])
                                })
                                .border(m.border(1.0))
                                .border_color(if on { t.accent_border } else { t.input_border })
                                .text_color(if on { t.accent } else { t.text_muted })
                                .when(on, |el| el.bg(t.accent_soft))
                                .when(full, |el| el.opacity(0.45))
                                .when(!full, |el| {
                                    el.cursor_pointer()
                                        .when(!on, |el| {
                                            el.hover(move |s| {
                                                s.bg(t.chrome_hover).text_color(t.text)
                                            })
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_pin(id, cx)
                                        }))
                                })
                                .child(label),
                            pin_id,
                            Some(tip),
                        )
                        .into_any_element()
                    }
                };
                div()
                    .flex()
                    .items_center()
                    .gap(m.px(6.0))
                    .pr(m.px(6.0))
                    .rounded(m.px(9.0))
                    .when(is_current, |el| el.bg(t.accent_soft))
                    .child(opener)
                    .child(pin)
                    .into_any_element()
            })
            .collect();
        popover("apps-list", &self.apps.apps_anchor)
            .width(340.0)
            .menu(items)
            .on_dismiss(self.close_handler(cx))
            .on_escape(self.close_handler(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(m.px(2.0))
                    .px(m.px(14.0))
                    .pt(m.px(12.0))
                    .pb(m.px(8.0))
                    .child(
                        div()
                            .font_weight(css_weight(700.0))
                            .child(tr.t("Aplicativos")),
                    )
                    .child(
                        div()
                            .text_size(m.px(11.0))
                            .line_height(m.px(14.0))
                            .text_color(t.text_muted)
                            .child(tr.f(
                                "Fixe até {0} ao lado da Bancada",
                                &[&pins::MAX_PINNED.to_string()],
                            )),
                    ),
            )
            .child(
                div()
                    .id("apps-rows")
                    .role(gpui::Role::Menu)
                    .aria_label(tr.t("Aplicativos"))
                    .flex()
                    .flex_col()
                    .gap(m.px(2.0))
                    .px(m.px(6.0))
                    .pb(m.px(6.0))
                    .children(rows),
            )
            .into_any_element()
    }

    /// The draft-recovery notice beside the switcher while the Workbench shows and copies
    /// wait (`DraftRecoveryNotice`): a compact button that fits the title bar.
    pub(crate) fn title_recovery_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.code_active() {
            return None;
        }
        self.recovery_notice(cx)
    }

    /// The project menu's first section (`ProjectActions` and the former "Projeto local e
    /// recuperação" popover): the open folder's actions, "Lembrar projeto e abas salvas", the
    /// remembered project with its restoration, "Esquecer recuperação local" and the status
    /// line, with their existing rules. Returns the elements and the ids its arrow keys
    /// visit.
    pub(crate) fn project_section(
        &self,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<SharedString>) {
        let locked = self.explorer_disabled();
        // `editor.tabs.length`: a restoration never replaces open documents.
        let tabs_open = !self.documents.registry.is_empty();
        let open = self.explorer.root_name().is_some();
        let workspace = self.explorer.workspace.clone();
        // `state.error ?? workspace.error ?? workspace.notice`.
        let status = self
            .explorer
            .session
            .error()
            .map(str::to_owned)
            .or_else(|| {
                workspace
                    .as_ref()
                    .and_then(|w| w.error.map(str::to_owned).or_else(|| w.notice.clone()))
            });
        let remember = workspace.as_ref().is_none_or(|w| w.remember);
        let remember_locked = locked || workspace.is_none();
        let recovery = workspace
            .as_ref()
            .and_then(|w| w.recovery.clone())
            .filter(|_| !open);
        let forgettable = workspace
            .as_ref()
            .is_some_and(|w| w.recovery.is_some() || w.error.is_some() || !w.remember);
        let standalone_locked = locked || self.documents_disabled();
        let mut ids: Vec<SharedString> = Vec::new();
        let mut push = |id: &'static str, enabled: bool| {
            if enabled {
                ids.push(id.into());
            }
        };
        push("project-open", !locked);
        push("project-browse", open);
        push("project-standalone", !standalone_locked);
        push("project-close", open && !locked);
        push("workspace-remember", !remember_locked);
        push(
            "workspace-restore",
            recovery.is_some() && !locked && !tabs_open,
        );
        push("workspace-forget", forgettable && !locked);
        let note = |text: &'static str| {
            div()
                .px(m.px(11.0))
                .text_size(m.px(11.0))
                .line_height(m.px(11.0 * 1.45))
                .text_color(t.text_muted)
                .whitespace_normal()
                .child(text)
        };
        let mut out: Vec<AnyElement> = Vec::new();
        out.push(
            div()
                .px(m.px(11.0))
                .pt(m.px(24.0))
                .pb(m.px(13.0))
                .child(
                    geppui::spaced_text(
                        if open {
                            "PASTA DO PROJETO"
                        } else {
                            "SEM PASTA ABERTA"
                        },
                        m,
                    )
                    .size(10.0, 16.0)
                    .weight(css_weight(650.0))
                    .color(t.text_muted)
                    .letter_spacing_em(0.09),
                )
                .into_any_element(),
        );
        out.push(
            menu_item(
                "project-open",
                if open {
                    "Trocar projeto…"
                } else {
                    "Abrir projeto…"
                },
            )
            .icon("folder-open")
            .disabled(locked)
            .on_click(cx.listener(|this, _, window, cx| {
                this.set_menu(None, None, Some(window), cx);
                this.select_project_folder(true, cx)
            }))
            .into_any_element(),
        );
        if open {
            out.push(
                menu_item("project-browse", crate::i18n::tr(cx).t("Ver arquivos"))
                    .icon("document-text")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_menu(None, None, Some(window), cx);
                        this.browse_project(cx)
                    }))
                    .into_any_element(),
            );
        }
        // `standalone`: a picked file opens; then the project closes.
        out.push(
            menu_item("project-standalone", "Abrir arquivo avulso…")
                .icon("document-plus")
                .disabled(standalone_locked)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.set_menu(None, None, Some(window), cx);
                    this.document_open(true, cx)
                }))
                .into_any_element(),
        );
        if open {
            out.push(
                menu_item("project-close", "Fechar projeto")
                    .icon("x-mark")
                    .disabled(locked)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_menu(None, None, Some(window), cx);
                        this.release_project(cx)
                    }))
                    .into_any_element(),
            );
        }
        out.push(
            div()
                .flex()
                .items_center()
                .gap(m.px(8.0))
                .px(m.px(11.0))
                .py(m.px(6.0))
                .child(
                    checkbox("workspace-remember", remember)
                        .label("Lembrar projeto e abas salvas")
                        .disabled(remember_locked)
                        .on_toggle(cx.listener(move |this, _, _, cx| {
                            this.workspace_configure(!remember, cx)
                        })),
                )
                .child("Lembrar projeto e abas salvas")
                .into_any_element(),
        );
        // `.workspace-recovery`: the remembered project while none is open.
        if let Some(recovery) = recovery {
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(m.px(6.0))
                    .mt(m.px(3.0))
                    .pt(m.px(8.0))
                    .border_t(m.border(1.0))
                    .border_color(t.border)
                    .child(div().px(m.px(11.0)).child(format!(
                        "Último projeto: {} · {} aba(s)",
                        recovery.name, recovery.tabs
                    )))
                    .when(recovery.unsaved > 0, |el| {
                        el.child(note(
                            "Havia rascunhos não salvos. Consulte as cópias no editor. Restaurar o projeto abre os arquivos do disco.",
                        ))
                    })
                    .child(
                        menu_item("workspace-restore", "Restaurar projeto anterior")
                            .icon("arrow-path")
                            .disabled(locked || tabs_open)
                            .on_click(cx.listener(|this, _, _, cx| this.workspace_restore(cx))),
                    )
                    .when(tabs_open, |el| {
                        el.child(note(
                            "A recuperação não substitui os arquivos já abertos. Abra uma pasta explicitamente para continuar com essas abas.",
                        ))
                    })
                    .into_any_element(),
            );
        }
        if forgettable {
            out.push(
                menu_item("workspace-forget", "Esquecer recuperação local")
                    .icon("archive-box")
                    .disabled(locked)
                    .on_click(cx.listener(|this, _, _, cx| this.workspace_forget(cx)))
                    .into_any_element(),
            );
        }
        // `<p role="status">`: the Explorer's message, else the remembered project's error
        // or notice.
        if let Some(status) = status {
            out.push(
                div()
                    .id("workspace-status")
                    .role(gpui::Role::Status)
                    .px(m.px(11.0))
                    .pt(m.px(4.0))
                    .child(note_text(status, m))
                    .into_any_element(),
            );
        }
        (out, ids)
    }
}
