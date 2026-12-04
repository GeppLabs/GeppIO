//! Header panels:
//! - the profile menu (account only: theme, language and About) beside the rail;
//! - the Settings dialog and its "Desenvolvimento e recuperação" page;
//! - the notification center;
//! - the project menu under the title bar's project chip (the project folder and its
//!   recovery, then the layout's options) with its rename and information dialogs;
//! - the "Aplicativos" list of the app switcher (in `app_host`);
//! - the plugins popover shell (its content lives in `plugins_view`);
//! - the About dialog.
//!
//! Only one of them is open at a time.
use geppio_core::workbench::active_placements;
use geppio_core::workbench::notifications::{
    Notification, NotificationAction, reduce_notifications, unread,
};
use geppui::{
    AnchorHandle, DialogButtonKind, TextField, ThemeName, checkbox, css_weight, dialog,
    dialog_button, icon, menu_item, popover, popover_heading, select, switch, text_action,
};
use gpui::{
    AnyElement, App, AppContext, Context, Div, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};

use crate::i18n::{I18n, Preference, Tr};
use crate::workbench::{VERSION, Workbench};

/// The open header panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Profile,
    About,
    Settings,
    Notifications,
    Project,
    Rename,
    Info,
    Plugins,
    /// "Aplicativos": every app with its pin, under the switcher's chevron.
    Apps,
    /// The editor's "Organizar abas" menu.
    OrganizeTabs,
    /// The editor's "Cópias de rascunhos" popover.
    DraftRecovery,
    /// "Detalhes do plugin" (the plugins popover closes behind it).
    PluginDetails,
    /// The composition library's "Modelos de plugins".
    PluginTemplates,
}

/// Header panel state that is not the open panel itself.
pub struct Panels {
    /// Focus returns to the panel's trigger at the next render.
    pub return_focus: bool,
    pub settings_advanced: bool,
    pub notifications: Vec<Notification>,
    pub unread_only: bool,
    pub bell_anchor: AnchorHandle,
    pub plugins_anchor: AnchorHandle,
    pub project_anchor: AnchorHandle,
    pub rename_field: Entity<TextField>,
    pub rename_error: bool,
    pub plugin_search: Entity<TextField>,
    pub plugin_sort: SharedString,
    pub plugin_filter: &'static str,
    /// Focus to return to when the panel closes (its trigger).
    pub trigger: Option<FocusHandle>,
}

impl Panels {
    pub fn new(cx: &mut Context<Workbench>) -> Self {
        let rename_field = cx.new(|cx| TextField::new(cx).max_length(60).font(13.0, 18.0));
        let plugin_search = cx.new(|cx| TextField::new(cx).font(12.0, 16.0).search());
        cx.subscribe(&rename_field, |this, _, event, cx| {
            if *event == geppui::TextFieldEvent::Submitted {
                this.submit_rename(cx);
            }
        })
        .detach();
        cx.subscribe(&plugin_search, |_, _, _, cx| cx.notify())
            .detach();
        Self {
            return_focus: false,
            settings_advanced: false,
            notifications: Vec::new(),
            unread_only: false,
            bell_anchor: AnchorHandle::default(),
            plugins_anchor: AnchorHandle::default(),
            project_anchor: AnchorHandle::default(),
            rename_field,
            rename_error: false,
            plugin_search,
            plugin_sort: "original".into(),
            plugin_filter: "all",
            trigger: None,
        }
    }
}

/// The `.workspace-section-label` style: 10/16, 650, uppercase, letter-spaced, muted.
fn section_label(text: SharedString, m: geppui::Metrics, t: geppui::Theme) -> impl IntoElement {
    geppui::spaced_text(text.to_uppercase(), m)
        .size(10.0, 16.0)
        .weight(css_weight(650.0))
        .color(t.text_muted)
        .letter_spacing_em(0.09)
}

fn divider(m: geppui::Metrics, t: geppui::Theme) -> Div {
    div()
        .h(m.border(1.0))
        .mx(m.px(11.0))
        .my(m.px(9.0))
        .bg(t.border)
}

/// A filter chip (`[data-notification-filter]`, `.plugin-filters .ui-button`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn chip(
    id: impl Into<SharedString>,
    label: SharedString,
    count: Option<(usize, bool)>,
    pressed: bool,
    plugin_style: bool,
    m: geppui::Metrics,
    t: geppui::Theme,
    cx: &mut gpui::App,
) -> gpui::Stateful<Div> {
    let id: SharedString = id.into();
    let focus = geppui::button::registered_focus(&id, cx);
    let (size, py, px, radius, min_h) = if plugin_style {
        (12.0, 5.0, 9.0, 8.0, 32.0)
    } else {
        (11.0, 5.0, 7.0, 6.0, 0.0)
    };
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .aria_toggled(if pressed {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .track_focus(&focus)
        .focus_visible(move |s| {
            s.shadow(vec![
                gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), t.ring)
                    .spread_radius(gpui::px(2.0)),
            ])
        })
        .flex()
        .items_center()
        .gap(m.px(if plugin_style { 7.0 } else { 3.0 }))
        .min_h(m.px(min_h))
        .px(m.px(px))
        .py(m.px(py))
        .rounded(m.px(radius))
        .text_size(m.px(size))
        .line_height(m.px(16.0))
        .cursor_pointer()
        .text_color(t.text_muted)
        .when(pressed && !plugin_style, |el| {
            el.text_color(t.text).bg(t.input)
        })
        .when(pressed && plugin_style, |el| {
            el.text_color(t.text).bg(t.accent_soft)
        })
        .when(plugin_style && !pressed, |el| {
            el.hover(move |s| s.bg(t.control_hover))
        })
        .child(label)
        .when_some(count, |el, (n, accent)| {
            el.child(
                div()
                    .when(accent, |d| d.text_color(t.accent))
                    .when(!accent, |d| d.text_size(m.px(10.0)).opacity(0.75))
                    .child(n.to_string()),
            )
        })
}

/// `.workspace-search`: 36px input box with a 16px magnifier and the field.
pub fn search_box(
    field: &Entity<TextField>,
    focused: bool,
    m: geppui::Metrics,
    t: geppui::Theme,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(m.px(9.0))
        .h(m.px(36.0))
        .px(m.px(11.0))
        .rounded(m.px(8.0))
        .border(m.border(1.0))
        .border_color(t.input_border)
        .bg(t.input)
        .when(focused, |el| {
            el.shadow(vec![
                gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), t.ring).spread_radius(m.px(2.0)),
            ])
        })
        .child(icon("magnifying-glass", m).size(16.0).color(t.text_muted))
        .child(div().flex_1().min_w_0().child(field.clone()))
}

/// A panel control built from a div: a button for assistive technology, a tab stop with
/// the focus ring, clicked by Enter or Space.
fn as_button(
    el: gpui::Stateful<Div>,
    id: &str,
    label: SharedString,
    t: geppui::Theme,
    cx: &mut App,
) -> gpui::Stateful<Div> {
    let handle = geppui::button::registered_focus(&SharedString::from(id.to_owned()), cx);
    let ring = t.ring;
    el.role(gpui::Role::Button)
        .aria_label(label)
        .track_focus(&handle)
        .focus_visible(move |s| {
            s.shadow(vec![
                gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                    .spread_radius(gpui::px(2.0)),
            ])
        })
}

impl Workbench {
    pub(crate) fn project_name(&self) -> SharedString {
        if self.prefs.project_name.is_empty() {
            crate::i18n::t("Laboratório")
        } else {
            self.prefs.project_name.clone().into()
        }
    }

    /// Opens or closes a header panel; `trigger` regains focus when it closes.
    pub(crate) fn set_menu(
        &mut self,
        menu: Option<Menu>,
        trigger: Option<FocusHandle>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let closing = menu.is_none();
        if closing && let (Some(window), Some(trigger)) = (window, self.panels.trigger.take()) {
            window.focus(&trigger, cx);
        }
        if trigger.is_some() {
            self.panels.trigger = trigger;
        }
        if menu == Some(Menu::Settings) {
            self.panels.settings_advanced = false;
        }
        if menu == Some(Menu::Rename) {
            let name = self.project_name();
            self.panels.rename_error = false;
            self.required = None;
            self.panels.rename_field.update(cx, |f, cx| {
                f.set_text(&name, cx);
                f.select_all(cx);
            });
            self.pending_text_focus = Some(self.panels.rename_field.clone());
        }
        if menu == Some(Menu::Plugins) {
            self.panels
                .plugin_search
                .update(cx, |f, cx| f.set_text("", cx));
            self.panels.plugin_filter = "all";
            self.pending_text_focus = Some(self.panels.plugin_search.clone());
        }
        self.menu = menu;
        // The "Todos os aplicativos" chevron turns up while its list is open (200ms).
        let d = geppui::appearance(cx).duration(200.0);
        self.chevron.request(
            if menu == Some(Menu::Apps) { 1.0 } else { 0.0 },
            d,
            geppui::motion::REGION,
        );
        cx.notify();
    }

    pub(crate) fn close_handler(
        &self,
        cx: &Context<Self>,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let view = cx.entity().downgrade();
        move |window, cx| {
            let _ = view.update(cx, |this, cx| this.set_menu(None, None, Some(window), cx));
        }
    }

    pub(crate) fn set_language(&mut self, preference: Preference, cx: &mut Context<Self>) {
        self.prefs.locale = preference.as_str().into();
        let system = cx
            .try_global::<I18n>()
            .map(|i| i.system)
            .unwrap_or_default();
        crate::i18n::install(cx, I18n { preference, system });
        let _ = self.prefs.save(self.profile.as_ref());
        cx.notify();
    }

    fn submit_rename(&mut self, cx: &mut Context<Self>) {
        let text = self.panels.rename_field.read(cx).text().to_owned();
        // `required`: an empty field is not submitted.
        if text.is_empty() {
            self.panels.rename_error = false;
            self.pending_text_focus = Some(self.panels.rename_field.clone());
            self.show_required(crate::workbench::RequiredField::Rename, cx);
            return;
        }
        match crate::prefs::valid_name(&text) {
            Some(name) => {
                self.prefs.project_name = name;
                if self.prefs.save(self.profile.as_ref()).is_ok() {
                    // Inside Edit the name is part of the draft (`changeLocal`).
                    self.record_local(cx);
                    self.menu = None;
                    self.panels.return_focus = true;
                } else {
                    self.panels.rename_error = true;
                }
            }
            None => self.panels.rename_error = true,
        }
        cx.notify();
    }

    /// Adds a notification (the plugin manager's events).
    pub(crate) fn notify_event(&mut self, item: Notification, cx: &mut Context<Self>) {
        self.notification_action(NotificationAction::Add(item), cx);
    }

    fn notification_action(&mut self, action: NotificationAction, cx: &mut Context<Self>) {
        self.panels.notifications = reduce_notifications(&self.panels.notifications, &action);
        cx.notify();
    }

    pub(crate) fn unread_notifications(&self) -> usize {
        unread(&self.panels.notifications)
    }

    pub(crate) fn overlays(
        &mut self,
        m: geppui::Metrics,
        t: geppui::Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tr = crate::i18n::tr(cx);
        let Some(menu) = self.menu else {
            return Vec::new();
        };
        vec![match menu {
            Menu::Profile => self.profile_menu(m, t, tr, cx),
            Menu::About => self.about_dialog(m, t, tr, cx),
            Menu::Settings => self.settings_dialog(m, t, tr, window, cx),
            Menu::Notifications => self.notification_center(m, t, tr, window, cx),
            Menu::Project => self.project_menu(m, t, tr, cx),
            Menu::Rename => self.rename_dialog(m, t, tr, window, cx),
            Menu::Info => self.info_dialog(m, t, tr, cx),
            Menu::Plugins => self.plugins_popover(m, t, tr, window, cx),
            Menu::Apps => self.apps_popover(m, t, cx),
            Menu::OrganizeTabs => self.document_organize_menu(m, cx),
            Menu::DraftRecovery => self.recovery_popover(m, window, cx),
            Menu::PluginDetails => self.plugin_details_dialog(m, t, tr, cx),
            Menu::PluginTemplates => self.plugin_templates_dialog(m, t, tr, cx),
        }]
    }

    fn profile_menu(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = t.name == ThemeName::Dark;
        let preference = self.prefs.locale();
        let language = |id: &'static str, label: SharedString, value: Preference| {
            menu_item(id, label)
                .checked(preference == value)
                .on_click(cx.listener(move |this, _, _, cx| this.set_language(value, cx)))
        };
        popover("profile-menu", &self.profile_anchor)
            .placement(geppui::Placement::Rail)
            .width(248.0)
            .padding(9.0, 11.0)
            .menu(
                [
                    "menu-theme",
                    "menu-locale-auto",
                    "menu-locale-pt",
                    "menu-locale-en",
                    "menu-about",
                ]
                .map(SharedString::from)
                .to_vec(),
            )
            .on_dismiss(self.close_handler(cx))
            .on_escape(self.close_handler(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(m.px(3.0))
                    .px(m.px(11.0))
                    .py(m.px(9.0))
                    .mb(m.px(9.0))
                    .border_b(m.border(1.0))
                    .border_color(t.border)
                    .child(
                        div()
                            .text_size(m.px(14.0))
                            .line_height(m.px(19.0))
                            .font_weight(css_weight(600.0))
                            .child("Dev"),
                    )
                    .child(
                        div()
                            .text_size(m.px(12.0))
                            .line_height(m.px(16.0))
                            .text_color(t.text_muted)
                            .child(tr.t("Sua conta no GeppIO")),
                    ),
            )
            .child(
                menu_item(
                    "menu-theme",
                    tr.t(if dark { "Tema claro" } else { "Tema escuro" }),
                )
                .icon(if dark { "sun" } else { "moon" })
                .on_click(cx.listener(|this, _, _, cx| this.toggle_theme(cx))),
            )
            .child(divider(m, t))
            .child(
                div()
                    .px(m.px(11.0))
                    .py(m.px(5.0))
                    .child(section_label(tr.t("Idioma"), m, t)),
            )
            .child(language(
                "menu-locale-auto",
                tr.t("Idioma do sistema"),
                Preference::Auto,
            ))
            .child(language(
                "menu-locale-pt",
                "Português (Brasil)".into(),
                Preference::PtBr,
            ))
            .child(language("menu-locale-en", "English".into(), Preference::En))
            .child(divider(m, t))
            .child(
                menu_item("menu-about", tr.t("Sobre o GeppIO"))
                    .icon("information-circle")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let trigger = this.panels.trigger.clone();
                        this.set_menu(Some(Menu::About), trigger, None, cx)
                    })),
            )
            .into_any_element()
    }

    fn about_dialog(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let done = div()
            .id("about-done")
            .mt(m.px(27.0))
            .w_full()
            .min_h(m.px(36.0))
            .flex()
            .items_center()
            .justify_center()
            .px(m.px(11.0))
            .py(m.px(9.0))
            .rounded(m.px(8.0))
            .border(m.border(1.0))
            .border_color(t.border)
            .bg(t.control_hover)
            .hover(move |s| s.bg(t.chrome_hover))
            .font_weight(css_weight(500.0))
            .cursor_pointer()
            .on_click(
                cx.listener(|this, _, window, cx| this.set_menu(None, None, Some(window), cx)),
            )
            .child(tr.t("Voltar ao trabalho"));
        let done = as_button(done, "about-done", tr.t("Voltar ao trabalho"), t, cx);
        dialog("about", tr.t("Sobre o GeppIO"))
            .close_label(tr.t("Fechar"))
            .on_dismiss(self.close_handler(cx))
            .child(
                div()
                    .mt(m.px(9.0))
                    .text_color(t.text_muted)
                    .line_height(m.px(13.0 * 1.6))
                    .child(tr.t("Seu espaço para criar, organizar e desenvolver.")),
            )
            .child(
                div()
                    .mt(m.px(27.0))
                    .pt(m.px(18.0))
                    .border_t(m.border(1.0))
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(m.px(11.0))
                    .child(
                        div()
                            .text_size(m.px(18.0))
                            .line_height(m.px(24.0))
                            .font_weight(css_weight(600.0))
                            .child("GeppIO"),
                    )
                    .child(
                        div()
                            .px(m.px(8.0))
                            .py(m.px(4.0))
                            .rounded(m.px(6.0))
                            .bg(t.accent_soft)
                            .text_size(m.px(12.0))
                            .line_height(m.px(16.0))
                            .child(VERSION),
                    ),
            )
            .child(
                div()
                    .mt(m.px(9.0))
                    .text_color(t.text_muted)
                    .line_height(m.px(13.0 * 1.6))
                    .child(tr.t("Projetos, ferramentas e widgets em um só lugar.")),
            )
            .child(done)
            .into_any_element()
    }

    fn settings_dialog(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = t.name == ThemeName::Dark;
        let legend = |text: &str| {
            div()
                .text_size(m.px(14.0))
                .line_height(m.px(19.0))
                .font_weight(css_weight(600.0))
                .child(tr.t(text))
        };
        let helper = |text: &str| {
            div()
                .mt(m.px(4.0))
                .text_size(m.px(12.0))
                .line_height(m.px(12.0 * 1.6))
                .text_color(t.text_muted)
                .child(tr.t(text))
        };
        let description = |text: SharedString| {
            div()
                .mt(m.px(9.0))
                .text_color(t.text_muted)
                .line_height(m.px(13.0 * 1.6))
                .child(text)
        };
        let body = if !self.panels.settings_advanced {
            let theme_card = |light: bool| {
                let pressed = light != dark;
                div()
                    .id(if light {
                        "settings-theme-light"
                    } else {
                        "settings-theme-dark"
                    })
                    .flex()
                    .items_center()
                    .gap(m.px(11.0))
                    .min_h(m.px(48.0))
                    .px(m.px(11.0))
                    .py(m.px(9.0))
                    .rounded(m.px(9.0))
                    .border(m.border(1.0))
                    .border_color(if pressed { t.accent_border } else { t.border })
                    .when(pressed, |el| el.bg(t.accent_soft))
                    .when(!pressed, |el| el.hover(move |s| s.bg(t.control_hover)))
                    .font_weight(css_weight(500.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !pressed {
                            this.toggle_theme(cx)
                        }
                    }))
                    .child(
                        icon(if light { "sun" } else { "moon" }, m)
                            .size(20.0)
                            .color(t.text),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(tr.t(if light { "Claro" } else { "Escuro" })),
                    )
                    .when(pressed, |el| {
                        el.child(icon("check", m).size(16.0).color(t.accent))
                    })
            };
            let cards = [theme_card(true), theme_card(false)];
            let [light_card, dark_card] = cards.map(Some);
            let mut wrap = |card: Option<gpui::Stateful<Div>>, light: bool| {
                let id = if light {
                    "settings-theme-light"
                } else {
                    "settings-theme-dark"
                };
                let pressed = light == !dark;
                as_button(
                    card.expect("theme card"),
                    id,
                    tr.t(if light { "Claro" } else { "Escuro" }),
                    t,
                    cx,
                )
                .role(gpui::Role::RadioButton)
                .aria_toggled(if pressed {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
            };
            let light_card = wrap(light_card, true);
            let dark_card = wrap(dark_card, false);
            let snap = self.prefs.snap_center;
            div()
                .child(description(tr.t("Deixe o GeppIO com a sua cara.")))
                .child(
                    div()
                        .mt(m.px(27.0))
                        .child(legend("Aparência"))
                        .child(helper("Escolha o tema do seu espaço de trabalho."))
                        .child(
                            div()
                                .mt(m.px(18.0))
                                .flex()
                                .gap(m.px(11.0))
                                .child(light_card.flex_1())
                                .child(dark_card.flex_1()),
                        ),
                )
                .child(
                    div()
                        .mt(m.px(22.0))
                        .child(legend("Redimensionamento"))
                        .child(
                            div()
                                .id("settings-snap-row")
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(m.px(11.0))
                                .min_h(m.px(41.0))
                                .text_size(m.px(12.0))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_snap(!snap, cx)
                                }))
                                .child(tr.t("Guia e encaixe no centro"))
                                .child(
                                    switch("settings-snap", snap)
                                        .label(tr.t("Guia e encaixe no centro"))
                                        .on_toggle(cx.listener(|this, on: &bool, _, cx| {
                                            this.set_snap(*on, cx)
                                        })),
                                ),
                        )
                        .child(helper(
                            "Mostra a guia e encaixa suavemente as colunas da área principal e da barra inferior em 50%.",
                        )),
                )
                .child(
                    div()
                        .mt(m.px(27.0))
                        .child(legend("Idioma"))
                        .child(helper("O idioma do sistema é usado por padrão."))
                        .child(
                            div().mt(m.px(9.0)).child(
                                select(
                                    "settings-language",
                                    vec![
                                        ("auto".into(), tr.t("Idioma do sistema")),
                                        ("pt-BR".into(), "Português (Brasil)".into()),
                                        ("en".into(), "English".into()),
                                    ],
                                    self.prefs.locale().as_str(),
                                )
                                .label(tr.t("Idioma da interface"))
                                .plain()
                                .metrics(22.0, 13.0, 17.0)
                                .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                                    if let Some(p) = Preference::parse(value) {
                                        this.set_language(p, cx)
                                    }
                                })),
                            ),
                        ),
                )
                .child(
                    div().mt(m.px(22.0)).flex().justify_end().child(
                        text_action("settings-advanced", tr.t("Desenvolvimento e recuperação"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.panels.settings_advanced = true;
                                cx.notify();
                            })),
                    ),
                )
                .into_any_element()
        } else {
            let expanded = self.prefs.horizontal_expansion;
            let tool = |id: &'static str, label: SharedString| {
                geppui::button(id).label(label).text(13.0, 400.0)
            };
            let message = tr.t(self.session.message());
            div()
                .child(
                    text_action("settings-back", tr.t("Voltar às configurações")).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.panels.settings_advanced = false;
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    div()
                        .id("settings-development")
                        .role(gpui::Role::Region)
                        .aria_label(tr.t("Desenvolvimento"))
                        .pb(m.px(16.0))
                        .border_b(m.border(1.0))
                        .border_color(t.border)
                        .flex()
                        .flex_col()
                        .child(div().child(tr.t("Desenvolvimento")))
                        .child(
                            div()
                                .id("settings-expansion-row")
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_expansion(!expanded, cx)
                                }))
                                .child(
                                    checkbox("settings-expansion", expanded)
                                        .label(tr.t("Ativar expansão horizontal"))
                                        .on_toggle(cx.listener(|this, on: &bool, _, cx| {
                                            this.set_expansion(*on, cx)
                                        })),
                                )
                                .child(tr.t("Ativar expansão horizontal")),
                        )
                        .child(
                            div().child(SharedString::from(format!(
                                "{} {}",
                                tr.t("A preferência é independente das posições. Sidebar mantém a organização vertical."),
                                message
                            ))),
                        )
                        .child(
                            div().flex().child(
                                tool("settings-reset-preview", tr.t("Prévia da composição inicial"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let demo = this.session.demo_fixtures();
                                        this.session.reset_preview(demo);
                                        this.set_menu(None, None, Some(window), cx);
                                        this.after_preview(cx);
                                    })),
                            ),
                        )
                        .child(
                            div()
                                .id("settings-import-layout")
                                .when(!self.editing(), |el| {
                                    el.role(gpui::Role::Button)
                                        .aria_label(tr.t("Importar layout"))
                                        .track_focus(&geppui::button::registered_focus(
                                            &"settings-import-layout".into(),
                                            cx,
                                        ))
                                        .focus_visible(move |s| {
                                            s.shadow(vec![
                                                gpui::BoxShadow::new(
                                                    gpui::px(0.0),
                                                    gpui::px(0.0),
                                                    t.ring,
                                                )
                                                .spread_radius(gpui::px(2.0)),
                                            ])
                                        })
                                })
                                .m(m.px(12.0))
                                .text_size(m.px(10.0))
                                .line_height(m.px(13.0))
                                .when(!self.editing(), |el| {
                                    el.cursor_pointer().on_click(cx.listener(|this, _, window, cx| {
                                            this.set_menu(None, None, Some(window), cx);
                                            this.import_layout(cx);
                                        }))
                                })
                                .child(tr.t("Importar layout")),
                        ),
                )
                .child(self.plugin_settings_section(m, t, tr, cx))
                .into_any_element()
        };
        let _ = window;
        // `autoFocus` on the selected theme.
        let selected_theme = geppui::button::registered_focus(
            &SharedString::from(if geppui::theme(cx).name == geppui::ThemeName::Dark {
                "settings-theme-dark"
            } else {
                "settings-theme-light"
            }),
            cx,
        );
        dialog("settings", tr.t("Configurações"))
            .close_label(tr.t("Fechar configurações"))
            .initial_focus(&selected_theme)
            .on_dismiss(self.close_handler(cx))
            .child(body)
            .into_any_element()
    }

    fn notification_center(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let heading = popover_heading(
            "notifications-heading",
            tr.t("Notificações"),
            Some(tr.t("Acompanhe as novidades do seu espaço.")),
            tr.t("Fechar"),
            self.close_handler(cx),
            window,
            cx,
        )
        .into_any_element();
        let items = &self.panels.notifications;
        let unread_count = unread(items);
        let unread_only = self.panels.unread_only;
        let visible: Vec<&Notification> =
            items.iter().filter(|i| !unread_only || !i.read).collect();
        let entries = visible.iter().enumerate().map(|(i, item)| {
            let id = item.id.clone();
            let dismiss = item.id.clone();
            let title = tr.t(&item.title);
            let params: Vec<&str> = item.params.iter().map(String::as_str).collect();
            let time = format_time(item.at, tr.0 == crate::i18n::Locale::En);
            div()
                .flex()
                .gap(m.px(4.0))
                .py(m.px(13.0))
                .when(i + 1 < visible.len(), |el| {
                    el.border_b(m.border(1.0)).border_color(t.border)
                })
                .child(
                    div()
                        .id(SharedString::from(format!("notification-{id}")))
                        .role(gpui::Role::Button)
                        .aria_label(tr.f("Marcar como lida: {0}", &[&title]))
                        .track_focus(&geppui::button::registered_focus(
                            &SharedString::from(format!("notification-{id}")),
                            cx,
                        ))
                        .focus_visible(move |s| {
                            s.shadow(vec![
                                gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), t.ring)
                                    .spread_radius(gpui::px(2.0)),
                            ])
                        })
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .pl(m.px(14.0))
                        .rounded(m.px(5.0))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.notification_action(NotificationAction::Read(Some(id.clone())), cx)
                        }))
                        .when(!item.read, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(m.px(19.0 - 13.0))
                                    .size(m.px(5.0))
                                    .rounded_full()
                                    .bg(t.accent),
                            )
                        })
                        .child(
                            div()
                                .text_size(m.px(12.0))
                                .line_height(m.px(18.0))
                                .font_weight(css_weight(600.0))
                                .child(title),
                        )
                        .child(
                            div()
                                .mt(m.px(4.0))
                                .mb(m.px(5.0))
                                .text_size(m.px(12.0))
                                .line_height(m.px(18.0))
                                .text_color(t.text_muted)
                                .child(tr.f(&item.message, &params)),
                        )
                        .when_some(item.detail.clone(), |el, d| {
                            el.child(
                                div()
                                    .text_size(m.px(12.0))
                                    .text_color(t.text_muted)
                                    .child(d),
                            )
                        })
                        .child(
                            div()
                                .text_size(m.px(10.0))
                                .text_color(t.text_muted)
                                .child(time),
                        ),
                )
                .child(
                    div().mt(m.px(-7.0)).child(
                        geppui::icon_button(
                            SharedString::from(format!("notification-dismiss-{dismiss}")),
                            "x-mark",
                        )
                        .label(tr.f("Dispensar: {0}", &[&tr.t(&item.title)]))
                        .color(t.text_muted)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.notification_action(
                                NotificationAction::Dismiss(dismiss.clone()),
                                cx,
                            )
                        })),
                    ),
                )
        });
        let entries: Vec<_> = entries.collect();
        popover("notifications", &self.panels.bell_anchor)
            .width(378.0)
            .scrollbar()
            .on_dismiss(self.close_handler(cx))
            .on_escape(self.close_handler(cx))
            .child(heading)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(m.px(8.0))
                    .pb(m.px(11.0))
                    .border_b(m.border(1.0))
                    .border_color(t.border)
                    .child(
                        div()
                            .id("notification-filters")
                            .role(gpui::Role::Group)
                            .aria_label(tr.t("Filtrar notificações"))
                            .flex()
                            .gap(m.px(4.0))
                            .child(
                                chip(
                                    "notification-filter-all",
                                    tr.t("Todas"),
                                    None,
                                    !unread_only,
                                    false,
                                    m,
                                    t,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.panels.unread_only = false;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                chip(
                                    "notification-filter-unread",
                                    tr.t("Não lidas"),
                                    Some((unread_count, true)),
                                    unread_only,
                                    false,
                                    m,
                                    t,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.panels.unread_only = true;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        text_action("notifications-read-all", tr.t("Ler todas"))
                            .aria(tr.t("Marcar todas como lidas"))
                            .icon("check")
                            .disabled(unread_count == 0)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notification_action(NotificationAction::Read(None), cx)
                            })),
                    ),
            )
            .children(entries)
            .when(visible.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .py(m.px(29.0))
                        .text_size(m.px(12.0))
                        .text_color(t.text_muted)
                        .child(
                            div()
                                .mb(m.px(12.0))
                                .child(icon("bell", m).size(28.0).color(t.accent)),
                        )
                        .child(
                            div()
                                .text_size(m.px(13.0))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.text)
                                .child(tr.t("Você está em dia")),
                        )
                        .child(
                            div()
                                .mt(m.px(6.0))
                                .child(tr.t("As novidades aparecem por aqui.")),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(m.px(11.0))
                    .mt(m.px(13.0))
                    .pt(m.px(13.0))
                    .border_t(m.border(1.0))
                    .border_color(t.border)
                    .text_size(m.px(11.0))
                    .text_color(t.text_muted)
                    .child(tr.t("Atividade deste espaço"))
                    .child(
                        text_action("notifications-clear", tr.t("Limpar"))
                            .disabled(items.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notification_action(NotificationAction::Clear, cx)
                            })),
                    ),
            )
            .into_any_element()
    }

    /// The project chip's menu: the project folder section (the former
    /// "Projeto local e recuperação" popover), a divider, then the layout's options
    /// rename, copy path, information, export and, while the Workbench
    /// shows, the Git, search and reports windows.
    fn project_menu(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout_only = self.explorer.root_name().is_some();
        let windows = !self.code_active();
        let demo = |this: &mut Self, text: &str, cx: &mut Context<Self>| {
            this.menu = None;
            this.panels.return_focus = true;
            let message = text.to_owned();
            this.edit.toast(&message, geppui::now(cx));
            cx.notify();
        };
        let (section, mut items) = self.project_section(m, t, cx);
        items.extend(
            [
                "project-rename",
                "project-copy-path",
                "project-info",
                "project-export",
            ]
            .map(SharedString::from),
        );
        if windows {
            items.extend(
                [
                    "project-git-window",
                    "project-search-window",
                    "project-tools-window",
                ]
                .map(SharedString::from),
            );
        }
        popover("project-menu", &self.panels.project_anchor)
            .width(260.0)
            .padding(9.0, 11.0)
            .scrollbar()
            .menu(items)
            .on_dismiss(self.close_handler(cx))
            .on_escape(self.close_handler(cx))
            .child(
                div()
                    .id("project-folder")
                    .role(gpui::Role::Group)
                    .aria_label("Projeto local")
                    .flex()
                    .flex_col()
                    .children(section),
            )
            .child(divider(m, t))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(m.px(4.0))
                    .mb(m.px(9.0))
                    .px(m.px(11.0))
                    .pt(m.px(9.0))
                    .pb(m.px(13.0))
                    .border_b(m.border(1.0))
                    .border_color(t.border)
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_weight(css_weight(700.0))
                            .child(self.project_name()),
                    )
                    .child(
                        div()
                            .text_size(m.px(11.0))
                            .text_color(t.text_muted)
                            // `layoutOnly` while a folder is open: the name is the layout's.
                            .child(if layout_only {
                                SharedString::from("Layout de widgets")
                            } else {
                                tr.t("Projeto atual")
                            }),
                    ),
            )
            .child(
                menu_item(
                    "project-rename",
                    if layout_only {
                        SharedString::from("Renomear layout…")
                    } else {
                        tr.t("Renomear projeto…")
                    },
                )
                .icon("pencil-square")
                .on_click(cx.listener(|this, _, _, cx| {
                    let trigger = this.panels.trigger.clone();
                    this.set_menu(Some(Menu::Rename), trigger, None, cx)
                })),
            )
            .child(
                menu_item("project-copy-path", tr.t("Copiar caminho"))
                    .icon("clipboard-document")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let text = crate::i18n::tr(cx)
                            .t("Ação de demonstração. Nenhum caminho de projeto está conectado.");
                        demo(this, &text, cx)
                    })),
            )
            .child(
                menu_item(
                    "project-info",
                    if layout_only {
                        SharedString::from("Informações do layout")
                    } else {
                        tr.t("Informações do projeto")
                    },
                )
                .icon("information-circle")
                .on_click(cx.listener(|this, _, _, cx| {
                    let trigger = this.panels.trigger.clone();
                    this.set_menu(Some(Menu::Info), trigger, None, cx)
                })),
            )
            .child(
                menu_item("project-export", tr.t("Exportar configuração…"))
                    .icon("arrow-down-tray")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let text = crate::i18n::tr(cx)
                            .t("Ação de demonstração. Nenhum arquivo foi exportado.");
                        demo(this, &text, cx)
                    })),
            )
            // The shared views' windows (`openWindow`), while the Workbench shows.
            .when(windows, |el| {
                el.child(
                    menu_item("project-git-window", geppio_core::git::OPEN_WINDOW)
                        .icon("git")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.menu = None;
                            // The window owns the focus; closing it returns to the chip.
                            let opener = this.triggers.project.clone();
                            this.floating_open(crate::floating::Kind::Git, Some(opener), cx);
                        })),
                )
                .child(
                    menu_item(
                        "project-search-window",
                        geppio_core::search::texts::OPEN_WINDOW,
                    )
                    .icon("magnifying-glass")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu = None;
                        let opener = this.triggers.project.clone();
                        this.floating_open(crate::floating::Kind::Search, Some(opener), cx);
                    })),
                )
                .child(
                    menu_item(
                        "project-tools-window",
                        geppio_core::workspace_tools::texts::OPEN_WINDOW,
                    )
                    .icon("document-chart-bar")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu = None;
                        let opener = this.triggers.project.clone();
                        this.floating_open(crate::floating::Kind::Tools, Some(opener), cx);
                    })),
                )
            })
            .into_any_element()
    }

    fn rename_dialog(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.panels.rename_field.read(cx).is_focused(window);
        let title = if self.explorer.root_name().is_some() {
            SharedString::from("Renomear layout")
        } else {
            tr.t("Renomear projeto")
        };
        dialog("rename", title)
            .close_label(tr.t("Fechar"))
            .on_dismiss(self.close_handler(cx))
            .child(
                div()
                    .mt(m.px(9.0))
                    .text_color(t.text_muted)
                    .line_height(m.px(13.0 * 1.6))
                    .child(tr.t("Escolha o nome exibido neste espaço de trabalho.")),
            )
            .child(
                div()
                    .mt(m.px(22.0))
                    .flex()
                    .flex_col()
                    .gap(m.px(9.0))
                    .text_size(m.px(12.0))
                    .font_weight(css_weight(600.0))
                    .child(tr.t("Nome do projeto"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_h(m.px(38.0))
                            .px(m.px(11.0))
                            .rounded(m.px(8.0))
                            .border(m.border(1.0))
                            .border_color(t.input_border)
                            .bg(t.input)
                            .font_weight(css_weight(400.0))
                            .when(focused, |el| {
                                el.shadow(vec![
                                    gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), t.ring)
                                        .spread_radius(m.px(2.0)),
                                ])
                            })
                            .relative()
                            .child(self.panels.rename_field.clone())
                            .children(self.required_bubble(
                                crate::workbench::RequiredField::Rename,
                                self.panels.rename_field.read(cx).text().is_empty(),
                            )),
                    ),
            )
            .when(self.panels.rename_error, |el| {
                el.child(
                    div()
                        .mt(m.px(9.0))
                        .text_size(m.px(12.0))
                        .text_color(t.accent)
                        .child(tr.t("Não foi possível salvar o nome. Tente novamente.")),
                )
            })
            .child(
                div()
                    .mt(m.px(22.0))
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap(m.px(9.0))
                    .child(
                        dialog_button(
                            "rename-cancel",
                            tr.t("Cancelar"),
                            DialogButtonKind::Secondary,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_menu(None, None, Some(window), cx)
                        })),
                    )
                    .child(
                        dialog_button(
                            "rename-save",
                            tr.t("Salvar nome"),
                            DialogButtonKind::Primary,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.submit_rename(cx))),
                    ),
            )
            .into_any_element()
    }

    fn info_dialog(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The visible scene: the edit draft while editing (`tx.snapshot`).
        let widgets = active_placements(self.session.draft(), true).len();
        let rows = [
            (tr.t("Nome"), self.project_name()),
            (tr.t("Caminho"), "—".into()),
            (
                tr.t("Organização"),
                tr.t("Área principal, lateral e inferior"),
            ),
            (
                tr.t("Widgets visíveis"),
                tr.f("{0} widgets", &[&widgets.to_string()]),
            ),
        ];
        let title = if self.explorer.root_name().is_some() {
            SharedString::from("Informações do layout")
        } else {
            tr.t("Informações do projeto")
        };
        dialog("info", title)
            .close_label(tr.t("Fechar"))
            .on_dismiss(self.close_handler(cx))
            .child(
                div()
                    .mt(m.px(9.0))
                    .text_color(t.text_muted)
                    .line_height(m.px(13.0 * 1.6))
                    .child(tr.t("Uma visão geral do seu espaço de trabalho.")),
            )
            .child(
                div()
                    .mt(m.px(20.0))
                    .children(rows.into_iter().map(|(k, v)| {
                        div()
                            .flex()
                            .gap(m.px(11.0))
                            .py(m.px(11.0))
                            .border_t(m.border(1.0))
                            .border_color(t.border)
                            .text_size(m.px(12.0))
                            .line_height(m.px(18.0))
                            .child(
                                div()
                                    .w(m.px(90.0))
                                    .flex_none()
                                    .text_color(t.text_muted)
                                    .child(k),
                            )
                            .child(div().flex_1().min_w_0().child(v))
                    })),
            )
            .into_any_element()
    }

    pub(crate) fn set_snap(&mut self, on: bool, cx: &mut Context<Self>) {
        self.prefs.snap_center = on;
        if self.prefs.save(self.profile.as_ref()).is_err() {
            self.edit.toast(
                "Preferência alterada somente nesta sessão.",
                geppui::now(cx),
            );
        }
        self.record_local(cx);
        cx.notify();
    }

    pub(crate) fn set_expansion(&mut self, on: bool, cx: &mut Context<Self>) {
        // The expansion changes the measured Main: a running gesture ends (`interaction.end`).
        self.edit_cancel_gesture(cx);
        self.prefs.horizontal_expansion = on;
        if self.prefs.save(self.profile.as_ref()).is_err() {
            self.edit.toast(
                "Preferência alterada somente nesta sessão.",
                geppui::now(cx),
            );
        }
        cx.notify();
    }

    /// After a Settings preview opened Edit: catalog closed, message shown.
    pub(crate) fn after_preview(&mut self, cx: &mut Context<Self>) {
        let now = geppui::now(cx);
        let message = self.session.message().to_owned();
        self.edit.toast(&message, now);
        self.pending_focus = Some(true);
        cx.notify();
    }

    /// Settings "Importar layout": the OS file dialog, then the import preview. Only the file
    /// the user picked is read, at most 64 KiB + 1 bytes.
    pub(crate) fn import_layout(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            // Off the UI thread: a cloud placeholder or a slow share must not freeze the
            // window. Metadata first (it does not hydrate a placeholder), then a bounded read.
            let read = cx
                .background_executor()
                .spawn(async move { read_layout_file(&path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let opened = match &read {
                    Ok(text) => this.session.import_preview(text),
                    Err(_) => false,
                };
                if opened {
                    this.after_preview(cx);
                } else {
                    let message = match read {
                        Err(LayoutFileError::TooLarge) => {
                            "A composição deve ter até 64 KiB.".to_owned()
                        }
                        Err(LayoutFileError::Unreadable) => {
                            "Arquivo incompatível. Dados anteriores preservados.".to_owned()
                        }
                        Ok(_) => this.session.message().to_owned(),
                    };
                    this.edit.toast(&message, geppui::now(cx));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

enum LayoutFileError {
    TooLarge,
    Unreadable,
}

/// Reads a user-picked layout file: a regular file of at most 64 KiB, UTF-8, BOM removed
fn read_layout_file(path: &std::path::Path) -> Result<String, LayoutFileError> {
    use std::io::Read as _;
    let max = geppio_core::layout::policy::MAX_BYTES as u64;
    let meta = std::fs::metadata(path).map_err(|_| LayoutFileError::Unreadable)?;
    if !meta.is_file() {
        return Err(LayoutFileError::Unreadable);
    }
    if meta.len() > max {
        return Err(LayoutFileError::TooLarge);
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|_| LayoutFileError::Unreadable)?;
    if bytes.len() as u64 > max {
        return Err(LayoutFileError::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|_| LayoutFileError::Unreadable)?;
    Ok(text
        .strip_prefix('\u{feff}')
        .map(str::to_owned)
        .unwrap_or(text))
}

/// An entry's time as local wall-clock time, `14:05` in Portuguese and `02:05 PM` in English.
/// Without a local conversion it falls back to UTC.
fn format_time(at_ms: f64, english: bool) -> SharedString {
    let (h, mi) = crate::platform::local_hour_minute(at_ms).unwrap_or_else(|| {
        let minutes = (at_ms / 60_000.0).floor() as i64;
        (
            (minutes / 60).rem_euclid(24) as u16,
            minutes.rem_euclid(60) as u16,
        )
    });
    SharedString::from(clock_text(h, mi, english))
}

/// `HH:MM` (24-hour) or `hh:MM AM/PM` (12-hour, as V8 prints English with a plain space).
fn clock_text(hour: u16, minute: u16, english: bool) -> String {
    if english {
        let h12 = if hour.is_multiple_of(12) {
            12
        } else {
            hour % 12
        };
        let half = if hour < 12 { "AM" } else { "PM" };
        format!("{h12:02}:{minute:02} {half}")
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

#[cfg(test)]
mod clock_tests {
    use super::clock_text;

    #[test]
    fn times_follow_the_twelve_and_twenty_four_hour_formats() {
        assert_eq!(clock_text(17, 5, false), "17:05");
        assert_eq!(clock_text(17, 5, true), "05:05 PM");
        assert_eq!(clock_text(0, 0, true), "12:00 AM");
        assert_eq!(clock_text(12, 30, true), "12:30 PM");
        assert_eq!(clock_text(9, 7, false), "09:07");
    }
}
