//! Plugin management without a plugin runtime.
//!
//! The owner decided (2026-12-03) that plugins only need their appearance: this
//! host shows the plugin screens and states, reads real manifests and persists the
//! inventory, and never reads, imports, evaluates or runs plugin code.
//!
//! - **Inventory**: `geppio_core::plugins` (rules, file format, phases, notifications);
//!   `plugins_fs` (folder identity, bounded reads, the exclusive write with readback).
//! - **Phases without a runtime**: enabling shows Ativando while the host rechecks the
//!   accepted folder, then Ativo with the detail "Execução de plugins indisponível nesta
//!   versão."; disabling shows Desativando, then Desativado. A failed check is Falha, with
//!   "Tentar novamente".
//! - **Widgets**: the registry follows the inventory; a plugin's widgets
//!   are placeable while it is enabled and active, and their body is a placeholder in a
//!   regular frame.
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use geppio_core::plugins::{
    Check, Installed, Inventory, Phases, Source, Status, View, composition_templates,
    failure_notice, inventory_notices, texts,
};
use geppio_core::workbench::notifications::Notification;
use geppio_core::workbench::{InstalledPlugin, PluginWidget, Registry, WorkbenchSnapshot};
use geppui::{
    DialogButtonKind, Placement, css_weight, dialog, dialog_button, disclosure, icon, popover,
    popover_heading, select, switch, text_action,
};
use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::i18n::Tr;
use crate::panels::{Menu, search_box};
use crate::plugins_fs::{self, Loaded, SaveError};
use crate::workbench::Workbench;

/// How long Ativando and Desativando stay visible.
const PHASE: Duration = Duration::from_millis(350);

/// The plugin manager's state: the persisted inventory, the folder checks, the phases and
/// the managers' message.
pub struct PluginHost {
    pub inventory: Inventory,
    witness: Option<Vec<u8>>,
    pub checks: HashMap<String, Check>,
    pub view: View,
    pub phases: Phases,
    /// The status line (`plugins.message`), a catalogue key.
    pub message: String,
    /// An operation runs (`busy`): "Processando plugins…".
    pub busy: bool,
    /// The inventory file is unreadable: every operation is refused and the file kept.
    pub blocked: bool,
    /// The last write's outcome is unknown (`inventoryUnconfirmed`).
    pub unconfirmed: bool,
    /// The plugin whose "Detalhes do plugin" dialog is open.
    pub details: Option<String>,
    /// Open "Eventos desta sessão" sections (`details:<id>` and `settings:<id>`).
    pub events_open: HashSet<String>,
    pub scroll: ScrollHandle,
    seq: u64,
}

impl PluginHost {
    /// Loads and verifies the inventory at startup (synchronously, before the workbench
    /// document is read: the registry depends on it).
    pub fn boot(profile: Option<&std::path::Path>) -> Self {
        let (inventory, witness, blocked) = match plugins_fs::load(profile) {
            Loaded::Fresh => (Inventory::default(), None, false),
            Loaded::Read(inventory, bytes) => (inventory, Some(bytes), false),
            Loaded::Unreadable => (Inventory::default(), None, true),
        };
        let checks = inventory
            .records()
            .map(|r| (r.id.clone(), plugins_fs::check(r)))
            .collect();
        let mut host = Self {
            inventory,
            witness,
            checks,
            view: View::default(),
            phases: Phases::default(),
            message: if blocked {
                texts::STATE_UNREADABLE.to_owned()
            } else {
                String::new()
            },
            busy: false,
            blocked,
            unconfirmed: false,
            details: None,
            events_open: HashSet::new(),
            scroll: ScrollHandle::new(),
            seq: 0,
        };
        host.view = host.compute_view();
        host
    }

    fn compute_view(&self) -> View {
        self.inventory.view(&|id| self.checks.get(id).cloned())
    }

    /// The widget registry for the current inventory. Types the documents still reference
    /// whose plugin is gone stay registered as recovery declarations (hidden from the
    /// catalog), so the open session keeps every frame until the next launch.
    pub fn registry(
        &self,
        previous: &Registry,
        documents: &[&WorkbenchSnapshot],
        demo: bool,
    ) -> Registry {
        let mut plugins: Vec<InstalledPlugin> = self
            .view
            .plugins
            .iter()
            .map(Installed::registry_entry)
            .collect();
        for document in documents {
            for (plugin, widget) in plugin_types(document) {
                let title = previous
                    .get(&format!("plugin:{plugin}:{widget}"))
                    .map_or_else(|| widget.clone(), |t| t.title.clone());
                let entry = match plugins.iter_mut().find(|p| p.id == plugin) {
                    Some(entry) => entry,
                    None => {
                        plugins.push(InstalledPlugin {
                            id: plugin.clone(),
                            name: plugin.clone(),
                            api_version: 1,
                            widgets: Vec::new(),
                            recovery_widgets: Vec::new(),
                        });
                        plugins.last_mut().expect("pushed")
                    }
                };
                if !entry
                    .widgets
                    .iter()
                    .chain(&entry.recovery_widgets)
                    .any(|w| w.id == widget)
                {
                    entry
                        .recovery_widgets
                        .push(PluginWidget { id: widget, title });
                }
            }
        }
        geppio_core::workbench::widget_registry(&plugins, demo)
    }

    /// `disabledWidgetOwners`, plus the owners of recovery declarations of removed plugins.
    pub fn disabled_owners(&self, registry: &Registry) -> Vec<String> {
        let mut owners = self.phases.disabled_owners(&self.view.plugins);
        for t in registry.types() {
            if t.owner.starts_with("plugin:")
                && !self
                    .view
                    .plugins
                    .iter()
                    .any(|p| format!("plugin:{}", p.id()) == t.owner)
                && !owners.contains(&t.owner)
            {
                owners.push(t.owner.clone());
            }
        }
        owners
    }

    fn installed(&self, id: &str) -> Option<&Installed> {
        self.view.plugins.iter().find(|p| p.id() == id)
    }

    fn status(&self, id: &str) -> Status {
        self.phases.get(id).map_or(Status::Disabled, |p| p.status)
    }
}

/// `plugin:<plugin>:<widget>` widget types a document references: its views, its bars'
/// members, its compositions' saved views and its archived views. Only widget-type fields
/// are read (a composition or bar named `plugin:a:b` is not a reference).
fn plugin_types(document: &WorkbenchSnapshot) -> Vec<(String, String)> {
    let organization = &document.organization;
    let types = organization
        .views
        .iter()
        .map(|view| view.type_id.as_str())
        .chain(
            organization
                .bars
                .iter()
                .flat_map(|bar| bar.members.iter().map(String::as_str)),
        )
        .chain(
            organization
                .compositions
                .iter()
                .flat_map(|c| c.views.iter().map(|view| view.type_id.as_str())),
        )
        .chain(
            document
                .retired_demos
                .iter()
                .flat_map(|archive| archive.views.iter().map(|view| view.type_id.as_str())),
        );
    let mut out: Vec<(String, String)> = Vec::new();
    for type_id in types {
        let Some((plugin, widget)) = type_id
            .strip_prefix("plugin:")
            .and_then(|rest| rest.split_once(':'))
        else {
            continue;
        };
        if geppio_core::workbench::portable::plugin_id(plugin)
            && geppio_core::workbench::portable::plugin_id(widget)
            && !out.iter().any(|(p, w)| p == plugin && w == widget)
        {
            out.push((plugin.to_owned(), widget.to_owned()));
        }
    }
    out
}

/// The status chip (`.plugin-state`): a 5px dot and the phase.
fn state_chip(label: SharedString, disabled: bool, m: geppui::Metrics, t: geppui::Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(m.px(5.0))
        .text_size(m.px(11.0))
        .line_height(m.px(16.0))
        .text_color(t.text_muted)
        .child(
            div()
                .flex_none()
                .size(m.px(5.0))
                .rounded_full()
                .bg(if disabled { t.text_muted } else { t.accent })
                .when(disabled, |el| el.opacity(0.5)),
        )
        .child(label)
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

impl Workbench {
    // ---- state changes -----------------------------------------------------------------

    /// After the window exists: the boot phases, the registry and the render tables.
    pub(crate) fn plugins_started(&mut self, cx: &mut Context<Self>) {
        let steps = self.plugins.phases.sync(&self.plugins.view.plugins);
        self.plugins_schedule(steps, cx);
        self.plugins_publish();
    }

    /// The managers' owners whose widgets are paused.
    pub(crate) fn plugin_disabled_owners(&self) -> Vec<String> {
        self.plugins.disabled_owners(self.session.registry())
    }

    /// The registry and the widget/catalog tables after the inventory or a phase changed.
    fn plugins_publish(&mut self) {
        let registry = {
            let session = &self.session;
            self.plugins.registry(
                session.registry(),
                &[
                    session.committed(),
                    session.draft(),
                    session.checkpoint(),
                    session.shown(),
                ],
                session.demo_fixtures(),
            )
        };
        let disabled = self.plugins.disabled_owners(&registry);
        let mut widgets = Vec::new();
        let mut owners = Vec::new();
        for t in registry.types() {
            let Some(plugin) = t.plugin_id.as_deref() else {
                continue;
            };
            let state = if t.missing {
                crate::widgets::PluginBody::Missing
            } else if disabled.contains(&t.owner) {
                crate::widgets::PluginBody::Inactive
            } else {
                crate::widgets::PluginBody::Active
            };
            widgets.push((t.id.clone(), t.title.clone(), state));
            let name = self
                .plugins
                .installed(plugin)
                .map_or_else(|| plugin.to_owned(), |p| p.manifest.name.clone());
            owners.push((t.owner.clone(), name));
        }
        crate::widgets::set_plugin_widgets(widgets);
        crate::catalog::set_owner_names(owners);
        self.session.set_registry(registry);
    }

    /// A new view of the inventory: notifications, phases, registry.
    fn plugins_refresh(&mut self, previous: Vec<Installed>, cx: &mut Context<Self>) {
        self.plugins.view = self.plugins.compute_view();
        for notice in inventory_notices(&previous, &self.plugins.view.plugins) {
            self.plugin_notify(notice, None, cx);
        }
        let steps = self.plugins.phases.sync(&self.plugins.view.plugins);
        self.plugins_schedule(steps, cx);
        if self
            .plugins
            .details
            .as_deref()
            .is_some_and(|id| self.plugins.installed(id).is_none())
        {
            self.plugins.details = None;
            if self.menu == Some(Menu::PluginDetails) {
                self.menu = None;
            }
        }
        self.plugins_publish();
        cx.notify();
    }

    fn plugin_notify(
        &mut self,
        notice: geppio_core::plugins::Notice,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.plugins.seq += 1;
        let item = Notification {
            id: format!("plugin-{}-{}", self.plugins.seq, now_ms()),
            title: notice.title.to_owned(),
            message: notice.message.to_owned(),
            params: vec![notice.name],
            detail,
            at: now_ms(),
            read: false,
        };
        self.notify_event(item, cx);
    }

    /// Timers for the visible phases. Ativando rechecks the folder off the UI thread.
    fn plugins_schedule(&mut self, steps: geppio_core::plugins::Steps, cx: &mut Context<Self>) {
        for id in steps.start {
            let record = self.plugins.inventory.record(&id).cloned();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PHASE).await;
                let verified = match record {
                    Some(record) => {
                        cx.background_executor()
                            .spawn(async move { plugins_fs::check(&record) == Check::Verified })
                            .await
                    }
                    None => false,
                };
                let _ = this.update(cx, |this, cx| this.plugin_activated(&id, verified, cx));
            })
            .detach();
        }
        for id in steps.stop {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PHASE).await;
                let _ = this.update(cx, |this, cx| {
                    if this.plugins.phases.stopped(&id) {
                        let steps = this.plugins.phases.sync(&this.plugins.view.plugins);
                        this.plugins_schedule(steps, cx);
                        this.plugins_publish();
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    fn plugin_activated(&mut self, id: &str, verified: bool, cx: &mut Context<Self>) {
        if !self.plugins.phases.activated(id, verified) {
            return;
        }
        if !verified {
            self.plugins
                .checks
                .insert(id.to_owned(), Check::Unavailable);
            if let Some(plugin) = self.plugins.installed(id) {
                let notice = failure_notice(&plugin.manifest.name);
                self.plugin_notify(notice, Some(texts::FAILED.to_owned()), cx);
            }
        }
        // The phase changed but the effective inventory did not: re-sync for a plugin that
        // was disabled meanwhile.
        let steps = self.plugins.phases.sync(&self.plugins.view.plugins);
        self.plugins_schedule(steps, cx);
        self.plugins_publish();
        cx.notify();
    }

    /// Writes `next` and adopts it, or keeps the current inventory with the refusal text.
    fn plugins_commit(&mut self, next: Inventory, cx: &mut Context<Self>) -> bool {
        match plugins_fs::save(self.profile.as_deref(), &next, &mut self.plugins.witness) {
            Ok(()) => {
                let previous = self.plugins.view.plugins.clone();
                self.plugins.inventory = next;
                self.plugins.unconfirmed = false;
                self.plugins_refresh(previous, cx);
                true
            }
            Err(SaveError::Refused(text)) => {
                self.plugins.message = text.to_owned();
                cx.notify();
                false
            }
            Err(SaveError::Unconfirmed) => {
                self.plugins.message = texts::STATE_UNCONFIRMED.to_owned();
                self.plugins.unconfirmed = true;
                cx.notify();
                false
            }
        }
    }

    /// Whether management may start an operation (`locked`).
    fn plugins_ready(&mut self, cx: &mut Context<Self>) -> bool {
        if self.plugins.busy {
            return false;
        }
        if self.plugins.blocked {
            self.plugins.message = texts::STATE_UNREADABLE.to_owned();
            cx.notify();
            return false;
        }
        self.plugins.message.clear();
        true
    }

    /// Runs `work` on a thread of its own (native dialogs block it; file checks are bounded)
    /// with "Processando plugins…", then `then` on the UI thread.
    fn plugins_background<R: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> R + Send + 'static,
        then: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("geppio-plugins".into())
            .spawn(move || {
                let _ = sender.send(work());
            });
        if spawned.is_err() {
            // No worker: nothing ran; say so instead of failing silently.
            self.plugins.message = texts::UNREADABLE.to_owned();
            cx.notify();
            return;
        }
        self.plugins.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { receiver.recv().ok() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.plugins.busy = false;
                if let Some(result) = result {
                    then(this, result, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The card switch and "Ativar/Desativar plugin" (`toggle`).
    pub(crate) fn plugin_toggle(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.plugins_ready(cx) {
            return;
        }
        let Some(plugin) = self.plugins.installed(&id) else {
            return;
        };
        let enable = !plugin.desired_enabled;
        let external = matches!(plugin.source, Source::External { .. });
        if enable && external {
            if !self.plugins.inventory.developer_mode {
                self.plugins.message = texts::REQUIRE_DEVELOPER.to_owned();
                cx.notify();
                return;
            }
            // `setEnabled` verifies the accepted source before enabling.
            let Some(record) = self.plugins.inventory.record(&id).cloned() else {
                return;
            };
            self.plugins_background(
                move || plugins_fs::check(&record),
                move |this, check, cx| {
                    let previous = this.plugins.view.plugins.clone();
                    this.plugins.checks.insert(id.clone(), check.clone());
                    if check != Check::Verified {
                        this.plugins.message = texts::SOURCE_CHANGED.to_owned();
                        this.plugins_refresh(previous, cx);
                        return;
                    }
                    this.plugins_set_enabled(&id, true, cx);
                },
                cx,
            );
            return;
        }
        self.plugins_set_enabled(&id, enable, cx);
    }

    fn plugins_set_enabled(&mut self, id: &str, enabled: bool, cx: &mut Context<Self>) {
        let mut next = self.plugins.inventory.clone();
        match next.set_enabled(id, enabled) {
            Ok(()) => {
                self.plugins_commit(next, cx);
            }
            Err(message) => {
                self.plugins.message = message;
                cx.notify();
            }
        }
    }

    /// "Tentar novamente" (`retry`).
    pub(crate) fn plugin_retry(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.plugins_ready(cx) {
            return;
        }
        let Some(record) = self.plugins.inventory.record(&id).cloned() else {
            return;
        };
        self.plugins_background(
            move || plugins_fs::check(&record),
            move |this, check, cx| {
                let previous = this.plugins.view.plugins.clone();
                this.plugins.checks.insert(id.clone(), check.clone());
                if check != Check::Verified {
                    this.plugins.message = texts::SOURCE_CHANGED.to_owned();
                    this.plugins_refresh(previous, cx);
                    return;
                }
                this.plugins_refresh(previous, cx);
                if this.plugins.phases.retry(&id) {
                    let steps = geppio_core::plugins::Steps {
                        start: vec![id.clone()],
                        stop: Vec::new(),
                    };
                    this.plugins_schedule(steps, cx);
                    this.plugins_publish();
                }
            },
            cx,
        );
    }

    /// "Remover" and "Remover instalação inválida": the registration only. No confirmation
    /// is asked; an external folder is never written or deleted.
    pub(crate) fn plugin_remove(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.plugins_ready(cx) {
            return;
        }
        let mut next = self.plugins.inventory.clone();
        match next.remove(&id) {
            Ok(()) => {
                self.plugins.checks.remove(&id);
                self.plugins_commit(next, cx);
            }
            Err(message) => {
                self.plugins.message = message;
                cx.notify();
            }
        }
    }

    /// "Recarregar" (`reload`): reads the folder's manifest again and accepts it.
    pub(crate) fn plugin_reload(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.plugins_ready(cx) {
            return;
        }
        if !self.plugins.inventory.developer_mode {
            self.plugins.message = texts::REQUIRE_DEVELOPER.to_owned();
            cx.notify();
            return;
        }
        let Some(Source::External { path, chain }) =
            self.plugins.inventory.record(&id).map(|r| r.source.clone())
        else {
            self.plugins.message = texts::RELOAD_EXTERNAL_ONLY.to_owned();
            cx.notify();
            return;
        };
        self.plugins_background(
            move || plugins_fs::read_manifest(&path),
            move |this, read, cx| {
                let (folder, text) = match read {
                    Ok(read) => read,
                    Err(message) => {
                        this.plugins.message = message;
                        return;
                    }
                };
                if folder.chain != chain {
                    this.plugins.message = texts::SOURCE_UNAVAILABLE.to_owned();
                    return;
                }
                let mut next = this.plugins.inventory.clone();
                if let Err(message) = next.reload(&id, &text) {
                    this.plugins.message = message;
                    return;
                }
                this.plugins.checks.insert(id.clone(), Check::Verified);
                if this.plugins_commit(next, cx) && this.plugins.phases.restart(&id) {
                    // The new accepted manifest starts again (the Worker is replaced once).
                    let steps = geppio_core::plugins::Steps {
                        start: vec![id.clone()],
                        stop: Vec::new(),
                    };
                    this.plugins_schedule(steps, cx);
                    this.plugins_publish();
                }
            },
            cx,
        );
    }

    /// "Modo desenvolvedor": off pauses the external folders and keeps
    /// their preferences, data and positions; on rechecks every accepted folder.
    pub(crate) fn plugin_set_developer(&mut self, on: bool, cx: &mut Context<Self>) {
        if !self.plugins_ready(cx) || self.plugins.inventory.developer_mode == on {
            return;
        }
        let mut next = self.plugins.inventory.clone();
        next.developer_mode = on;
        if !on {
            self.plugins_commit(next, cx);
            return;
        }
        let records: Vec<_> = next.records().cloned().collect();
        self.plugins_background(
            move || {
                records
                    .iter()
                    .map(|r| (r.id.clone(), plugins_fs::check(r)))
                    .collect::<Vec<_>>()
            },
            move |this, checks, cx| {
                this.plugins.checks.extend(checks);
                this.plugins_commit(next, cx);
            },
            cx,
        );
    }

    /// "Carregar pasta local" (`install`): the native folder dialog, then `plugin.json`
    /// only. Loading starts disabled ("Carregar desativado").
    pub(crate) fn plugin_load_folder(&mut self, cx: &mut Context<Self>) {
        if !self.plugins_ready(cx) {
            return;
        }
        if !self.plugins.inventory.developer_mode {
            self.plugins.message = texts::FOLDERS_NEED_DEVELOPER.to_owned();
            cx.notify();
            return;
        }
        if self.plugins.inventory.entries.len() >= geppio_core::plugins::limits::PLUGINS {
            self.plugins.message = texts::LIMIT.to_owned();
            cx.notify();
            return;
        }
        let owner = crate::platform::active_window();
        self.plugins_background(
            move || {
                let picked = crate::platform::pick(
                    owner,
                    true,
                    "Carregar pasta local confiável",
                    "Carregar desativado",
                    None,
                )?;
                Some(plugins_fs::read_manifest(&picked))
            },
            |this, read, cx| {
                let Some(read) = read else {
                    return;
                };
                let (folder, text) = match read {
                    Ok(read) => read,
                    Err(message) => {
                        this.plugins.message = message;
                        return;
                    }
                };
                let mut next = this.plugins.inventory.clone();
                match next.add_external(&text, &folder.path, &folder.chain) {
                    Ok(id) => {
                        this.plugins.checks.insert(id, Check::Verified);
                        this.plugins_commit(next, cx);
                    }
                    Err(message) => this.plugins.message = message,
                }
            },
            cx,
        );
    }

    /// "Instalar arquivo assinado": the native file dialog filtered to `.gpp`, then a
    /// refusal. No byte of the package is read: signed packages arrive with the new plugin
    /// language (their Ed25519 check would need a new crate and owner approval).
    pub(crate) fn plugin_install_signed(&mut self, cx: &mut Context<Self>) {
        if !self.plugins_ready(cx) {
            return;
        }
        let owner = crate::platform::active_window();
        self.plugins_background(
            move || {
                crate::platform::pick(
                    owner,
                    false,
                    "Instalar arquivo assinado",
                    "Selecionar pacote",
                    Some(("Plugin GeppIO assinado", "*.gpp")),
                )
                .is_some()
            },
            |this, picked, _| {
                if picked {
                    this.plugins.message = texts::SIGNED_REFUSED.to_owned();
                }
            },
            cx,
        );
    }

    /// "Atualizar lista de plugins" (`refresh`): rereads the file after an unknown outcome.
    pub(crate) fn plugin_reread(&mut self, cx: &mut Context<Self>) {
        if self.plugins.busy {
            return;
        }
        // The file and every folder check run on the worker thread, never on the UI thread.
        let profile = self.profile.clone();
        let current: Vec<_> = self.plugins.inventory.records().cloned().collect();
        self.plugins_background(
            move || {
                let loaded = plugins_fs::reread(profile.as_deref());
                let checks: HashMap<String, Check> = match &loaded {
                    Loaded::Fresh => HashMap::new(),
                    Loaded::Read(inventory, _) => inventory
                        .records()
                        .map(|r| (r.id.clone(), plugins_fs::check(r)))
                        .collect(),
                    // A blocked file keeps the inventory in memory: its folders are checked.
                    Loaded::Unreadable => current
                        .iter()
                        .map(|r| (r.id.clone(), plugins_fs::check(r)))
                        .collect(),
                };
                (loaded, checks)
            },
            |this, (loaded, checks), cx| {
                let previous = this.plugins.view.plugins.clone();
                match loaded {
                    Loaded::Fresh => {
                        this.plugins.inventory = Inventory::default();
                        this.plugins.witness = None;
                        this.plugins.blocked = false;
                    }
                    Loaded::Read(inventory, bytes) => {
                        this.plugins.inventory = inventory;
                        this.plugins.witness = Some(bytes);
                        this.plugins.blocked = false;
                    }
                    Loaded::Unreadable => {
                        this.plugins.blocked = true;
                        this.plugins.message = texts::STATE_UNREADABLE.to_owned();
                    }
                }
                this.plugins.unconfirmed = false;
                this.plugins.checks = checks;
                this.plugins_refresh(previous, cx);
            },
            cx,
        );
    }

    /// The plugin templates of the composition library (`compositionTemplates`).
    pub(crate) fn plugin_templates(&self) -> Vec<(String, String, String, String)> {
        composition_templates(&self.plugins.view.plugins)
            .into_iter()
            .map(|(p, t)| {
                (
                    p.id().to_owned(),
                    t.id.clone(),
                    p.manifest.name.clone(),
                    p.manifest.version.clone(),
                )
            })
            .collect()
    }

    /// "Ver modelo …": the template's recipe in the import preview.
    pub(crate) fn plugin_template_preview(
        &mut self,
        plugin: &str,
        template: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let recipe = self
            .plugins
            .installed(plugin)
            .filter(|p| p.unavailable.is_none())
            .and_then(|p| p.manifest.templates.iter().find(|t| t.id == template))
            .map(|t| t.composition.clone());
        self.set_menu(None, None, Some(window), cx);
        if self.compositions.working || !self.import_allowed() {
            return;
        }
        if let Some(recipe) = recipe {
            self.preview_recipe(recipe, cx);
        }
    }

    /// The trace's plugin state (automated flows).
    pub(crate) fn plugins_trace(&self, cx: &gpui::App) -> serde_json::Value {
        let plugins: Vec<serde_json::Value> = self
            .plugins
            .view
            .plugins
            .iter()
            .map(|p| {
                let phase = self.plugins.phases.get(p.id());
                serde_json::json!({
                    "id": p.id(),
                    "name": p.manifest.name,
                    "enabled": p.enabled,
                    "desired": p.desired_enabled,
                    "status": phase.map(|ph| ph.status.key()),
                    "detail": phase.map(|ph| ph.detail.clone()),
                    "unavailable": p.unavailable,
                    "templates": p.manifest.templates.len(),
                })
            })
            .collect();
        serde_json::json!({
            "developerMode": self.plugins.inventory.developer_mode,
            "plugins": plugins,
            "errors": self.plugins.view.errors,
            "message": self.plugins.message,
            "busy": self.plugins.busy,
            "blocked": self.plugins.blocked,
            "unconfirmed": self.plugins.unconfirmed,
            "details": self.plugins.details,
            "search": self.panels.plugin_search.read(cx).text(),
            "menu": self.menu.map(|m| format!("{m:?}")),
            "shown": self
                .plugin_rows(cx)
                .iter()
                .filter(|(_, shown)| *shown)
                .map(|(p, _)| p.id().to_owned())
                .collect::<Vec<_>>(),
            "templateNames": self.plugin_templates().into_iter().map(|t| t.1).collect::<Vec<_>>(),
            "filter": self.panels.plugin_filter,
            "sort": self.panels.plugin_sort.to_string(),
            "disabledOwners": self.plugin_disabled_owners(),
        })
    }

    // ---- rendering ---------------------------------------------------------------------

    /// The plugins in display order (`ordered`) and whether each passes the filters.
    fn plugin_rows(&self, cx: &gpui::App) -> Vec<(Installed, bool)> {
        let mut ordered = self.plugins.view.plugins.clone();
        if self.panels.plugin_sort.as_ref() == "name" {
            // `localeCompare`: accents and case are secondary differences.
            ordered.sort_by_cached_key(|p| {
                (
                    crate::catalog::normalize(&p.manifest.name),
                    p.manifest.name.clone(),
                )
            });
        }
        let search = crate::catalog::normalize(self.panels.plugin_search.read(cx).text());
        let filter = self.panels.plugin_filter;
        ordered
            .into_iter()
            .map(|p| {
                let text = std::iter::once(p.manifest.name.clone())
                    .chain(std::iter::once(p.id().to_owned()))
                    .chain(p.manifest.widgets.iter().map(|w| w.title.clone()))
                    .collect::<Vec<_>>()
                    .join(" ");
                let shown = (filter == "all" || (filter == "active") == p.enabled)
                    && crate::catalog::normalize(&text).contains(&search);
                (p, shown)
            })
            .collect()
    }

    fn plugin_card(
        &self,
        plugin: &Installed,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = plugin.id().to_owned();
        let name = plugin.manifest.name.clone();
        let status = self.plugins.status(&id);
        let phase = self.plugins.phases.get(&id);
        let busy = self.plugins.busy;
        let developer = self.plugins.inventory.developer_mode;
        let external = matches!(plugin.source, Source::External { .. });
        let switch_disabled = busy
            || matches!(status, Status::Starting | Status::Stopping)
            || (external && !developer);
        let description: SharedString = match (plugin.unavailable, status) {
            (Some(text), _) => tr.t(text),
            (None, Status::Error) => phase.map(|p| p.detail.clone()).unwrap_or_default().into(),
            _ => format!("{} · {}", id, plugin.manifest.version).into(),
        };
        let widgets: SharedString = if plugin.manifest.widgets.is_empty() {
            tr.t("Sem widgets")
        } else {
            plugin
                .manifest
                .widgets
                .iter()
                .map(|w| w.title.as_str())
                .collect::<Vec<_>>()
                .join(" · ")
                .into()
        };
        let toggle_id = id.clone();
        let details_id = id.clone();
        let retry_id = id.clone();
        div()
            .id(SharedString::from(format!("plugin-card-{id}")))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .pt(m.px(12.0))
            .px(m.px(11.0))
            .pb(m.px(7.0))
            .rounded(m.px(10.0))
            .border(m.border(1.0))
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(m.px(11.0))
                    .child(
                        div()
                            .flex_none()
                            .size(m.px(34.0))
                            .rounded(m.px(9.0))
                            .bg(t.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("squares-2x2", m).size(20.0).color(t.accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                // `.plugin-card-title` gap: 4.5px between the h3 and the state.
                                div()
                                    .mb(m.px(4.5))
                                    .text_size(m.px(13.0))
                                    .line_height(m.px(18.0))
                                    .font_weight(css_weight(600.0))
                                    .text_color(t.text)
                                    .child(name.clone()),
                            )
                            .child(state_chip(tr.t(status.label()), !plugin.enabled, m, t)),
                    )
                    .child(
                        switch(
                            SharedString::from(format!("plugin-switch-{id}")),
                            plugin.desired_enabled,
                        )
                        .label(tr.f(
                            if plugin.enabled {
                                "Desativar {0}"
                            } else {
                                "Ativar {0}"
                            },
                            &[&name],
                        ))
                        .disabled(switch_disabled)
                        .on_toggle(cx.listener(move |this, _, _, cx| {
                            this.plugin_toggle(toggle_id.clone(), cx)
                        })),
                    ),
            )
            .child(
                div()
                    .mt(m.px(9.0))
                    .mb(m.px(3.0))
                    .text_size(m.px(12.0))
                    .line_height(m.px(18.0))
                    .text_color(t.text_muted)
                    .child(description),
            )
            .child(
                div()
                    .mt_auto()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(m.px(11.0))
                    .text_size(m.px(11.0))
                    .text_color(t.text_muted)
                    .child(
                        div()
                            .min_w_0()
                            .line_height(m.px(16.0))
                            .line_clamp(2)
                            .child(widgets),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .mr(m.px(-5.0))
                            .child(
                                text_action(
                                    SharedString::from(format!("plugin-details-{id}")),
                                    tr.t("Detalhes"),
                                )
                                .trailing("chevron-right")
                                .aria(tr.f("Detalhes de {0}", &[&name]))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.plugins.details = Some(details_id.clone());
                                        this.set_menu(
                                            Some(Menu::PluginDetails),
                                            None,
                                            Some(window),
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .when(status == Status::Error, |el| {
                                el.child(
                                    text_action(
                                        SharedString::from(format!("plugin-retry-{id}")),
                                        tr.t("Tentar novamente"),
                                    )
                                    .disabled(busy)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.plugin_retry(retry_id.clone(), cx)
                                        },
                                    )),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    /// An error card (`.plugin-error`) with "Remover instalação inválida" when the text
    /// starts with an identity.
    fn plugin_error(
        &self,
        index: usize,
        error: &str,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = error
            .split_once(':')
            .map(|(id, _)| id.to_owned())
            .filter(|id| geppio_core::workbench::portable::plugin_id(id));
        let busy = self.plugins.busy;
        div()
            .id(SharedString::from(format!("plugin-error-{index}")))
            // `.plugin-error`: the text and the button with no padding and
            // the first card row starts right below it (53px for one line and a button).
            .pl(m.px(12.0))
            .border_l(m.px(3.0))
            .border_color(t.accent)
            .text_size(m.px(13.0))
            .line_height(m.px(17.0))
            .child(div().child(error.to_owned()))
            .when_some(id, |el, id| {
                el.child(
                    div().flex().child(
                        geppui::button(SharedString::from(format!(
                            "plugin-remove-invalid-{index}"
                        )))
                        .label(tr.t("Remover instalação inválida"))
                        .text(13.0, 400.0)
                        .disabled(busy)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.plugin_remove(id.clone(), cx)),
                        ),
                    ),
                )
            })
            .into_any_element()
    }

    pub(crate) fn plugins_popover(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let heading = popover_heading(
            "plugins-heading",
            "Plugins",
            Some(tr.t("As ferramentas que fazem parte do seu espaço.")),
            tr.t("Fechar"),
            self.close_handler(cx),
            window,
            cx,
        )
        .into_any_element();
        let focused = self.panels.plugin_search.read(cx).is_focused(window);
        self.panels
            .plugin_search
            .update(cx, |f, _| f.set_placeholder(tr.t("Buscar plugins…")));
        let rows = self.plugin_rows(cx);
        let total = rows.len();
        let active = self
            .plugins
            .view
            .plugins
            .iter()
            .filter(|p| p.enabled)
            .count();
        let shown: Vec<&Installed> = rows.iter().filter(|(_, s)| *s).map(|(p, _)| p).collect();
        let filter = self.panels.plugin_filter;
        let busy = self.plugins.busy;
        let developer = self.plugins.inventory.developer_mode;
        let mut filter_chips: Vec<AnyElement> = Vec::new();
        for (id, label, count) in [
            ("all", "Todos", total),
            ("active", "Ativos", active),
            ("disabled", "Desativados", total - active),
        ] {
            let el = crate::panels::chip(
                SharedString::from(format!("plugin-filter-{id}")),
                tr.t(label),
                Some((count, false)),
                filter == id,
                true,
                m,
                t,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.panels.plugin_filter = id;
                this.plugins
                    .scroll
                    .set_offset(gpui::point(gpui::px(0.0), gpui::px(0.0)));
                cx.notify();
            }));
            filter_chips.push(el.into_any_element());
        }
        let status_line = if busy {
            Some(tr.t("Processando plugins…"))
        } else if !self.plugins.message.is_empty() {
            Some(tr.t(&self.plugins.message))
        } else {
            None
        };
        let mut cards: Vec<AnyElement> = Vec::new();
        for (i, error) in self.plugins.view.errors.iter().enumerate() {
            cards.push(self.plugin_error(i, error, m, t, tr, cx));
        }
        let mut grid: Vec<AnyElement> = Vec::new();
        for (row, pair) in shown.chunks(2).enumerate() {
            let mut line = div()
                .id(SharedString::from(format!("plugin-row-{row}")))
                .flex()
                .gap(m.px(11.0));
            for plugin in pair {
                line = line.child(self.plugin_card(plugin, m, t, tr, cx));
            }
            if pair.len() == 1 {
                // The empty grid cell: the same padding and border as a card, so a zero flex
                // basis splits the row as `repeat(2, minmax(0, 1fr))` does.
                line = line.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(m.px(11.0))
                        .border(m.border(1.0))
                        .border_color(gpui::transparent_black()),
                );
            }
            grid.push(line.into_any_element());
        }
        let empty = shown.is_empty();
        let clear_focus =
            geppui::button::registered_focus(&SharedString::from("plugins-clear-filters"), cx);
        popover("plugins", &self.panels.plugins_anchor)
            .placement(Placement::Below)
            .width(650.0)
            .height(620.0)
            .contained()
            .on_dismiss(self.close_handler(cx))
            .on_escape(self.close_handler(cx))
            .child(heading)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(m.px(11.0))
                    .child(div().flex_1().min_w_0().child(search_box(
                        &self.panels.plugin_search,
                        focused,
                        m,
                        t,
                    )))
                    .child(
                        div().w(m.px(145.0)).flex_none().child(
                            select(
                                "plugins-sort",
                                vec![
                                    ("original".into(), tr.t("Ordem original")),
                                    ("name".into(), tr.t("Nome (A–Z)")),
                                ],
                                self.panels.plugin_sort.clone(),
                            )
                            .label(tr.t("Ordenar plugins"))
                            .metrics(36.0, 11.0, 15.0)
                            .on_change(cx.listener(
                                |this, v: &SharedString, _, cx| {
                                    this.panels.plugin_sort = v.clone();
                                    this.plugins
                                        .scroll
                                        .set_offset(gpui::point(gpui::px(0.0), gpui::px(0.0)));
                                    cx.notify();
                                },
                            )),
                        ),
                    ),
            )
            .child(
                div()
                    .id("plugins-developer-row")
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .min_h(m.px(41.0))
                    .when(!busy, |el| {
                        el.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.plugin_set_developer(!developer, cx)
                            }))
                    })
                    .child(tr.t("Modo desenvolvedor"))
                    .child(
                        geppui::checkbox("plugins-developer", developer)
                            .label(tr.t("Modo desenvolvedor"))
                            .disabled(busy)
                            .on_toggle(cx.listener(|this, on: &bool, _, cx| {
                                this.plugin_set_developer(*on, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .my(m.px(9.0))
                    .flex()
                    .flex_none()
                    .gap(m.px(4.0))
                    .children(filter_chips),
            )
            .when_some(status_line, |el, text| {
                el.child(
                    div()
                        .id("plugins-status")
                        .role(gpui::Role::Status)
                        .flex_none()
                        // The list follows the 17px line directly.
                        .text_size(m.px(13.0))
                        .line_height(m.px(17.0))
                        .child(text),
                )
            })
            .when(self.plugins.unconfirmed, |el| {
                el.child(
                    div().flex().flex_none().mb(m.px(9.0)).child(
                        text_action("plugins-refresh", "Atualizar lista de plugins")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.plugin_reread(cx))),
                    ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(
                        // `.plugin-viewport.ui-scrollbar`: an 11px stable gutter.
                        geppui::scroll_area("plugin-viewport", &self.plugins.scroll)
                            .gutter(11.0, 5.0)
                            .arrows(true)
                            .child(
                                div()
                                    .pt(m.px(2.0))
                                    .pb(m.px(2.0))
                                    .pl(m.px(2.0))
                                    .pr(m.px(6.0))
                                    .flex()
                                    .flex_col()
                                    .children(cards)
                                    .child(div().flex().flex_col().gap(m.px(9.0)).children(grid))
                                    .when(empty, |el| {
                                        el.child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .items_center()
                                                .px(m.px(11.0))
                                                .py(m.px(28.0))
                                                .text_size(m.px(12.0))
                                                .text_color(t.text_muted)
                                                .child(div().mb(m.px(9.0)).child(tr.t(
                                                    "Nenhum plugin encontrado. Tente outra busca ou filtro.",
                                                )))
                                                .child(
                                                    div()
                                                        .id("plugins-clear-filters")
                                                        .role(gpui::Role::Button)
                                                        .aria_label(tr.t("Limpar filtros"))
                                                        .track_focus(&clear_focus)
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
                                                        // A bare `.ui-button`: no vertical
                                                        // padding, 9px under the message.
                                                        .px(m.px(6.0))
                                                        .rounded(m.px(6.0))
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.bg(t.control_hover).text_color(t.text)
                                                        })
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.panels.plugin_filter = "all";
                                                            this.panels.plugin_search.update(
                                                                cx,
                                                                |f, cx| f.set_text("", cx),
                                                            );
                                                            cx.notify();
                                                        }))
                                                        .child(tr.t("Limpar filtros")),
                                                ),
                                        )
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .gap(m.px(11.0))
                    .mt(m.px(9.0))
                    .pt(m.px(9.0))
                    .border_t(m.border(1.0))
                    .border_color(t.border)
                    .text_size(m.px(11.0))
                    .text_color(t.text_muted)
                    .child(
                        div()
                            .id("plugins-counts")
                            .role(gpui::Role::Status)
                            .flex()
                            .flex_col()
                            // `line-height: normal` of Segoe UI, rounded: 15px at
                            // 11px and 14px for the 10px `small` (a 32px block).
                            .child(div().line_height(m.px(15.0)).child(tr.f(
                                "{0} de {1} plugins",
                                &[&shown.len().to_string(), &total.to_string()],
                            )))
                            .child(
                                div()
                                    .mt(m.px(3.0))
                                    .text_size(m.px(10.0))
                                    .line_height(m.px(14.0))
                                    .child(tr.f("{0} plugins ativos", &[&active.to_string()])),
                            ),
                    )
                    .child(
                        text_action("plugins-manage", tr.t("Gerenciar widgets")).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.set_menu(None, None, Some(window), cx);
                                this.begin_edit(cx);
                            }),
                        ),
                    )
                    .child(
                        text_action("plugins-install", tr.t("Instalar arquivo assinado"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.plugin_install_signed(cx))),
                    )
                    .when(developer, |el| {
                        el.child(
                            text_action("plugins-load-folder", tr.t("Carregar pasta local"))
                                .disabled(
                                    busy || self.plugins.inventory.entries.len()
                                        >= geppio_core::plugins::limits::PLUGINS,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.plugin_load_folder(cx))),
                        )
                    }),
            )
            .into_any_element()
    }

    /// "Detalhes do plugin".
    pub(crate) fn plugin_details_dialog(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(plugin) = self
            .plugins
            .details
            .as_deref()
            .and_then(|id| self.plugins.installed(id))
            .cloned()
        else {
            return div().into_any_element();
        };
        let id = plugin.id().to_owned();
        let status = self.plugins.status(&id);
        let phase = self.plugins.phases.get(&id).cloned();
        let busy = self.plugins.busy;
        let developer = self.plugins.inventory.developer_mode;
        let external = matches!(plugin.source, Source::External { .. });
        let widgets: SharedString = if plugin.manifest.widgets.is_empty() {
            tr.t("Sem widgets")
        } else {
            plugin
                .manifest
                .widgets
                .iter()
                .map(|w| w.title.as_str())
                .collect::<Vec<_>>()
                .join(" · ")
                .into()
        };
        let rows: Vec<(SharedString, SharedString)> = vec![
            (tr.t("ID"), id.clone().into()),
            (tr.t("Versão"), plugin.manifest.version.clone().into()),
            (tr.t("Origem"), tr.t(plugin.source.label())),
            (tr.t("Widgets"), widgets),
        ];
        let events_key = format!("details:{id}");
        let events_open = self.plugins.events_open.contains(&events_key);
        let events = phase.as_ref().map(|p| p.events.clone()).unwrap_or_default();
        let detail = phase.as_ref().map(|p| p.detail.clone()).unwrap_or_default();
        let (reload_id, discard_id, remove_id, toggle_id) =
            (id.clone(), id.clone(), id.clone(), id.clone());
        let close = {
            let view = cx.entity().downgrade();
            move |window: &mut Window, cx: &mut gpui::App| {
                let _ = view.update(cx, |this, cx| {
                    this.plugins.details = None;
                    this.set_menu(None, None, Some(window), cx)
                });
            }
        };
        let done = close.clone();
        dialog("plugin-details", tr.t("Detalhes do plugin"))
            .close_label(tr.t("Fechar detalhes do plugin"))
            .on_dismiss(close)
            .child(
                div()
                    .mt(m.px(9.0))
                    .text_color(t.text_muted)
                    .line_height(m.px(13.0 * 1.6))
                    .child(tr.t("Conheça as ferramentas deste plugin.")),
            )
            .child(
                div()
                    .my(m.px(18.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(m.px(11.0))
                    .child(
                        div()
                            .text_size(m.px(16.0))
                            .line_height(m.px(21.0))
                            .font_weight(css_weight(600.0))
                            .child(plugin.manifest.name.clone()),
                    )
                    .child(state_chip(tr.t(status.label()), !plugin.enabled, m, t)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(rows.into_iter().map(|(k, v)| {
                        div()
                            .flex()
                            .gap(m.px(11.0))
                            .py(m.px(9.0))
                            .border_t(m.border(1.0))
                            .border_color(t.border)
                            .line_height(m.px(20.0))
                            .child(
                                div()
                                    .w(m.px(80.0))
                                    .flex_none()
                                    .text_color(t.text_muted)
                                    .child(k),
                            )
                            .child(div().flex_1().min_w_0().child(v))
                    })),
            )
            .child(
                div()
                    .mt(m.px(9.0))
                    .text_size(m.px(12.0))
                    .line_height(m.px(19.0))
                    .text_color(t.text_muted)
                    .child(tr.t(
                        "Desativar encerra a execução. Reativar reinicia as publicações do plugin.",
                    )),
            )
            .child(
                div()
                    .id("plugin-details-detail")
                    .role(gpui::Role::Status)
                    .mt(m.px(9.0))
                    .text_size(m.px(12.0))
                    .line_height(m.px(19.0))
                    .text_color(t.text_muted)
                    .child(tr.t(&detail)),
            )
            .child(
                div().mt(m.px(9.0)).child(
                    disclosure(
                        SharedString::from(format!("plugin-events-{id}")),
                        tr.t("Eventos desta sessão"),
                        events_open,
                    )
                    .text(12.0, 19.0)
                    .color(t.text_muted)
                    .on_toggle(cx.listener(move |this, open: &bool, _, cx| {
                        if *open {
                            this.plugins.events_open.insert(events_key.clone());
                        } else {
                            this.plugins.events_open.remove(&events_key);
                        }
                        cx.notify();
                    }))
                    .child(
                        // List reset: no marker and no indent.
                        div()
                            .text_size(m.px(12.0))
                            .line_height(m.px(19.0))
                            .text_color(t.text_muted)
                            .children(events.into_iter().map(|e| div().child(tr.t(&e)))),
                    ),
                ),
            )
            .when_some(plugin.unavailable, |el, text| {
                el.child(
                    div()
                        .id("plugin-details-unavailable")
                        .role(gpui::Role::Status)
                        // A bare `<p role=status>` right below the `details` (no margin).
                        .text_size(m.px(13.0))
                        .line_height(m.px(17.0))
                        .child(tr.t(text)),
                )
            })
            .child(
                div()
                    .mt(m.px(22.0))
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap(m.px(9.0))
                    .when(developer && external, |el| {
                        el.child(
                            dialog_button(
                                "plugin-reload",
                                if plugin.manifest.api_version == 3 {
                                    SharedString::from("Atualizar")
                                } else {
                                    tr.t("Recarregar")
                                },
                                DialogButtonKind::Secondary,
                            )
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.plugin_reload(reload_id.clone(), cx),
                            )),
                        )
                    })
                    .when(developer && external && status == Status::Error, |el| {
                        el.child(
                            dialog_button(
                                "plugin-reload-discard",
                                tr.t("Recarregar descartando rascunhos"),
                                DialogButtonKind::Secondary,
                            )
                            .shrink()
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.plugin_reload(discard_id.clone(), cx),
                            )),
                        )
                    })
                    .child(
                        dialog_button(
                            "plugin-remove",
                            tr.t("Remover"),
                            DialogButtonKind::SecondaryDestructive,
                        )
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.plugin_remove(remove_id.clone(), cx)
                        })),
                    )
                    .child(
                        dialog_button(
                            "plugin-toggle",
                            tr.t(if plugin.desired_enabled {
                                "Desativar plugin"
                            } else {
                                "Ativar plugin"
                            }),
                            DialogButtonKind::Secondary,
                        )
                        .shrink()
                        .disabled(busy || (external && !developer))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.plugin_toggle(toggle_id.clone(), cx)
                        })),
                    )
                    .child(
                        dialog_button("plugin-done", tr.t("Concluir"), DialogButtonKind::Primary)
                            .on_click(move |_, window, cx| done(window, cx)),
                    ),
            )
            .into_any_element()
    }

    /// The Settings "Plugins" section (`PluginSettings` without `SurfaceGrants`).
    pub(crate) fn plugin_settings_section(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.plugins.busy;
        let developer = self.plugins.inventory.developer_mode;
        let tool = |id: SharedString, label: SharedString| {
            geppui::button(id).label(label).text(13.0, 400.0)
        };
        let status: SharedString = if busy {
            tr.t("Processando plugins…")
        } else {
            tr.t(&self.plugins.message)
        };
        let mut items: Vec<AnyElement> = Vec::new();
        for plugin in &self.plugins.view.plugins {
            let id = plugin.id().to_owned();
            let phase = self.plugins.phases.get(&id).cloned();
            let status = phase.as_ref().map_or(Status::Disabled, |p| p.status);
            let external = matches!(plugin.source, Source::External { .. });
            let key = format!("settings:{id}");
            let open = self.plugins.events_open.contains(&key);
            let (toggle_id, retry_id, reload_id, discard_id, remove_id) =
                (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
            items.push(
                div()
                    .id(SharedString::from(format!("settings-plugin-{id}")))
                    // `.plugin-list > li`: block flow; each `small` is a 10.4px block with
                    // 6px margins (collapsed), `details` and `.plugin-actions` 12px.
                    .flex()
                    .flex_col()
                    .p(m.px(16.0))
                    .rounded(m.px(8.0))
                    .border(m.border(1.0))
                    .border_color(t.border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(css_weight(700.0))
                                    .child(plugin.manifest.name.clone()),
                            )
                            .child(
                                div()
                                    .mt(m.px(6.0))
                                    .text_size(m.px(10.4))
                                    .line_height(m.px(14.0))
                                    .text_color(t.text_muted)
                                    .child(format!(
                                        "{} · {} · {} widget(s)",
                                        id,
                                        plugin.manifest.version,
                                        plugin.manifest.widgets.len()
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .mt(m.px(6.0))
                            .text_size(m.px(10.4))
                            .line_height(m.px(14.0))
                            .text_color(t.text_muted)
                            .child(tr.t(plugin.source.label())),
                    )
                    .child(
                        div()
                            .mt(m.px(6.0))
                            .flex()
                            .flex_col()
                            .child(tr.t(status.label()))
                            .child(
                                div()
                                    .id(SharedString::from(format!("settings-plugin-detail-{id}")))
                                    .role(gpui::Role::Status)
                                    .child(tr.t(&phase.map(|p| p.detail).unwrap_or_default())),
                            ),
                    )
                    .when_some(plugin.unavailable, |el, text| {
                        el.child(
                            div()
                                .id(SharedString::from(format!(
                                    "settings-plugin-unavailable-{id}"
                                )))
                                .role(gpui::Role::Status)
                                .child(tr.t(text)),
                        )
                    })
                    .child(
                        div().mt(m.px(12.0)).child(
                            disclosure(
                                SharedString::from(format!("settings-plugin-events-{id}")),
                                tr.t("Eventos desta sessão"),
                                open,
                            )
                            .text(13.0, 17.0)
                            .color(t.text_muted)
                            .on_toggle(cx.listener(move |this, open: &bool, _, cx| {
                                if *open {
                                    this.plugins.events_open.insert(key.clone());
                                } else {
                                    this.plugins.events_open.remove(&key);
                                }
                                cx.notify();
                            }))
                            .children(
                                self.plugins
                                    .phases
                                    .get(&id)
                                    .map(|p| p.events.clone())
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|e| div().child(tr.t(&e))),
                            ),
                        ),
                    )
                    .child(
                        div()
                            .mt(m.px(12.0))
                            .flex()
                            .flex_wrap()
                            .gap(m.px(8.0))
                            .child(
                                tool(
                                    SharedString::from(format!("settings-plugin-toggle-{id}")),
                                    tr.t(if plugin.desired_enabled {
                                        "Desativar"
                                    } else {
                                        "Ativar"
                                    }),
                                )
                                .disabled(busy || (external && !developer))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.plugin_toggle(toggle_id.clone(), cx),
                                )),
                            )
                            .when(status == Status::Error, |el| {
                                el.child(
                                    tool(
                                        SharedString::from(format!("settings-plugin-retry-{id}")),
                                        tr.t("Tentar novamente"),
                                    )
                                    .disabled(busy)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.plugin_retry(retry_id.clone(), cx)
                                        },
                                    )),
                                )
                            })
                            .when(developer && external, |el| {
                                el.child(
                                    tool(
                                        SharedString::from(format!("settings-plugin-reload-{id}")),
                                        if plugin.manifest.api_version == 3 {
                                            SharedString::from("Atualizar")
                                        } else {
                                            tr.t("Recarregar")
                                        },
                                    )
                                    .disabled(busy)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.plugin_reload(reload_id.clone(), cx)
                                        },
                                    )),
                                )
                            })
                            .when(developer && external && status == Status::Error, |el| {
                                el.child(
                                    tool(
                                        SharedString::from(format!(
                                            "settings-plugin-reload-discard-{id}"
                                        )),
                                        tr.t("Recarregar descartando rascunhos"),
                                    )
                                    .disabled(busy)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.plugin_reload(discard_id.clone(), cx)
                                        },
                                    )),
                                )
                            })
                            .child(
                                tool(
                                    SharedString::from(format!("settings-plugin-remove-{id}")),
                                    tr.t("Remover"),
                                )
                                .disabled(busy)
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.plugin_remove(remove_id.clone(), cx),
                                )),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let mut errors: Vec<AnyElement> = Vec::new();
        for (i, error) in self.plugins.view.errors.iter().enumerate() {
            errors.push(self.plugin_error(100 + i, error, m, t, tr, cx));
        }
        div()
            .id("settings-plugins")
            .role(gpui::Role::Region)
            .aria_label("Plugins")
            .flex()
            .flex_col()
            .child(div().child("Plugins"))
            .child(div().child(tr.t(
                "Instale um arquivo .gpp assinado por uma chave autorizada para o plugin.",
            )))
            .child(
                div().flex().child(
                    tool("settings-plugins-install".into(), tr.t("Instalar arquivo assinado"))
                        .primary()
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.plugin_install_signed(cx))),
                ),
            )
            .child(
                div()
                    .id("settings-developer-row")
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(m.px(11.0))
                    .min_h(m.px(41.0))
                    .when(!busy, |el| {
                        el.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.plugin_set_developer(!developer, cx)
                            }))
                    })
                    .child(tr.t("Modo desenvolvedor"))
                    .child(
                        geppui::checkbox("settings-developer", developer)
                            .label(tr.t("Modo desenvolvedor"))
                            .disabled(busy)
                            .on_toggle(cx.listener(|this, on: &bool, _, cx| {
                                this.plugin_set_developer(*on, cx)
                            })),
                    ),
            )
            .child(div().child(tr.t(
                "As APIs 1 e 2 executam código local confiável. A API 3 usa superfícies isoladas com permissões de comunicação. Desligar o modo pausa as pastas e preserva seus dados e posições.",
            )))
            .when(developer, |el| {
                el.child(
                    div().flex().child(
                        tool("settings-plugins-folder".into(), tr.t("Carregar pasta local"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.plugin_load_folder(cx))),
                    ),
                )
            })
            .child(
                div()
                    .id("settings-plugins-status")
                    .role(gpui::Role::Status)
                    // An empty `<p role=status>` takes no height.
                    .when(!status.is_empty(), |el| el.child(status)),
            )
            .when(self.plugins.unconfirmed, |el| {
                el.child(
                    div().flex().child(
                        tool("settings-plugins-refresh".into(), "Atualizar lista de plugins".into())
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.plugin_reread(cx))),
                    ),
                )
            })
            .children(errors)
            .when(self.plugins.view.plugins.is_empty(), |el| {
                el.child(div().child(tr.t("Nenhum plugin instalado.")))
            })
            .child(div().flex().flex_col().gap(m.px(9.0)).children(items))
            .into_any_element()
    }

    /// "Modelos de plugins" (`usePortableCompositions` catalog dialog).
    pub(crate) fn plugin_templates_dialog(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let templates = self.plugin_templates();
        let names: Vec<(String, String, String, String, String)> = templates
            .into_iter()
            .filter_map(|(plugin, template, provider, version)| {
                let recipe = self
                    .plugins
                    .installed(&plugin)?
                    .manifest
                    .templates
                    .iter()
                    .find(|t| t.id == template)?
                    .composition
                    .name
                    .clone();
                Some((plugin, template, provider, version, recipe))
            })
            .collect();
        let empty = names.is_empty();
        dialog("plugin-templates", "Modelos de plugins")
            .on_dismiss(self.close_handler(cx))
            .child(
                // `.plugin-template-list` of `.workspace-command` buttons: 9px 11px padding,
                // 13/20 text and a 2px grid gap between the name and the `small` line.
                div()
                    .mt(m.px(2.0))
                    .flex()
                    .flex_col()
                    .children(names.into_iter().map(
                        |(plugin, template, provider, version, recipe)| {
                            let label: SharedString = format!("Ver modelo {recipe}").into();
                            let key = format!("plugin-template-{plugin}-{template}");
                            div()
                                .id(SharedString::from(key.clone()))
                                .role(gpui::Role::Button)
                                .aria_label(label)
                                .track_focus(&geppui::button::registered_focus(
                                    &SharedString::from(key),
                                    cx,
                                ))
                                .flex()
                                .flex_col()
                                .gap(m.px(2.0))
                                .px(m.px(11.0))
                                .py(m.px(9.0))
                                .rounded(m.px(7.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(t.control_hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.plugin_template_preview(&plugin, &template, window, cx)
                                }))
                                .child(
                                    div()
                                        .text_size(m.px(13.0))
                                        .line_height(m.px(20.0))
                                        .font_weight(css_weight(700.0))
                                        .child(recipe),
                                )
                                .child(
                                    div()
                                        .text_size(m.px(13.0 * 5.0 / 6.0))
                                        .line_height(m.px(20.0))
                                        .text_color(t.text_muted)
                                        .child(format!("{provider} · {version}")),
                                )
                        },
                    )),
            )
            .when(empty, |el| {
                el.child(
                    div()
                        .mt(m.px(9.0))
                        .child(tr.t("Nenhum modelo de plugin disponível.")),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::plugin_types;
    use geppio_core::workbench::View;
    use geppio_core::workbench::compositions::system_compositions;
    use geppio_core::workbench::model::initial_workbench;

    #[test]
    fn plugin_types_come_from_widget_type_fields_only() {
        let mut document = initial_workbench(false);
        let organization = &mut document.organization;
        organization
            .views
            .push(View::new("v-counter", "plugin:local.counter:counter"));
        organization.bars[0]
            .members
            .push("plugin:geppio.time-tracker:timer".to_owned());
        // A composition and a bar named like a plugin type are not references.
        let mut named = system_compositions(false)
            .into_iter()
            .next()
            .expect("a system composition");
        named.id = "composition:plugin-foo-bar".to_owned();
        named.name = "plugin:foo:bar".to_owned();
        named.system = false;
        organization.compositions.push(named.clone());
        organization.bars[0].name = "plugin:baz:qux".to_owned();
        assert_eq!(
            plugin_types(&document),
            [
                ("local.counter".to_owned(), "counter".to_owned()),
                ("geppio.time-tracker".to_owned(), "timer".to_owned()),
            ]
        );
        // A composition's saved view of a plugin type is one.
        named
            .views
            .push(View::new("v-pulse", "plugin:local.pulse:beat"));
        document.organization.compositions.push(named);
        assert!(plugin_types(&document).contains(&("local.pulse".to_owned(), "beat".to_owned())));
    }
}
