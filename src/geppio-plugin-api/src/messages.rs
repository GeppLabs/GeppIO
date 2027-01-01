//! The ids of the owner-visible texts the contract names: a capability's display name and the
//! sentence of its grant, the shared feature, the protected acknowledgement, the provenance of
//! a folder plugin and the quotation of a purpose. The texts live in the interface's catalogs
//! (`geppio-i18n`), in English and pt-BR; `xtask check i18n` requires every id here in both.
//!
//! Placeholders, the same in every sentence: `{0}` the plugin's name, `{1}` a value or the
//! provider's name, `{2}` the plugin's own purpose, quoted.

/// `storage`: its display name.
pub const STORAGE: &str = "plugins.capability_storage";
/// `storage`: what the grant allows.
pub const STORAGE_GRANT: &str = "plugins.capability_storage_grant";
/// `log`: its display name.
pub const LOG: &str = "plugins.capability_log";
/// `log`: what the grant allows.
pub const LOG_GRANT: &str = "plugins.capability_log_grant";
/// `timer`: its display name.
pub const TIMER: &str = "plugins.capability_timer";
/// `timer`: what the grant allows.
pub const TIMER_GRANT: &str = "plugins.capability_timer_grant";
/// `background.persistent`: its display name.
pub const BACKGROUND: &str = "plugins.capability_background";
/// `background.persistent`: what the grant allows.
pub const BACKGROUND_GRANT: &str = "plugins.capability_background_grant";
/// `budget.memory`: its display name.
pub const MEMORY: &str = "plugins.capability_memory";
/// `budget.memory`: what the grant allows (`{1}`: the MiB).
pub const MEMORY_GRANT: &str = "plugins.capability_memory_grant";
/// `budget.time`: its display name.
pub const TIME: &str = "plugins.capability_time";
/// `budget.time`: what the grant allows (`{1}`: the seconds).
pub const TIME_GRANT: &str = "plugins.capability_time_grant";
/// `ui.surface`: its display name.
pub const SURFACE: &str = "plugins.capability_surface";
/// `ui.surface`: what the grant allows.
pub const SURFACE_GRANT: &str = "plugins.capability_surface_grant";
/// `ui.widget`: its display name.
pub const WIDGET: &str = "plugins.capability_widget";
/// `ui.widget`: what the grant allows.
pub const WIDGET_GRANT: &str = "plugins.capability_widget_grant";
/// `ui.panel`: its display name.
pub const PANEL: &str = "plugins.capability_panel";
/// `ui.panel`: what the grant allows.
pub const PANEL_GRANT: &str = "plugins.capability_panel_grant";
/// `status.item`: its display name.
pub const STATUS_ITEM: &str = "plugins.capability_status_item";
/// `status.item`: what the grant allows.
pub const STATUS_ITEM_GRANT: &str = "plugins.capability_status_item_grant";
/// `projects.read`: its display name.
pub const PROJECTS: &str = "plugins.capability_projects";
/// `projects.read`: what the grant allows.
pub const PROJECTS_GRANT: &str = "plugins.capability_projects_grant";
/// `programs.run`: its display name.
pub const PROGRAMS: &str = "plugins.capability_programs";
/// `programs.run`: what the grant allows.
pub const PROGRAMS_GRANT: &str = "plugins.capability_programs_grant";
/// Consuming another plugin's exposure: its display name.
pub const SHARED: &str = "plugins.capability_shared";
/// Consuming another plugin's exposure: what the grant allows (`{1}`: the provider's name),
/// followed by the provider's purpose quoted with [`PURPOSE_QUOTE`].
pub const SHARED_GRANT: &str = "plugins.capability_shared_grant";
/// The acknowledgement before granting a protected exposure (`{0}`: the plugin being granted,
/// which consumes it; `{1}`: its provider): even with that grant, other plugins do not reach
/// the exposure through `{0}` unless each is allowed.
pub const PROTECTED_NOTICE: &str = "plugins.protected_notice";
/// The provenance of a plugin loaded from a folder.
pub const PROVENANCE_FOLDER: &str = "plugins.provenance_folder";
/// A purpose, quoted after the host's sentence and attributed (`{0}`: the plugin's name,
/// `{2}`: its purpose).
pub const PURPOSE_QUOTE: &str = "plugins.purpose_quote";

/// Every id above.
pub const ALL: &[&str] = &[
    STORAGE,
    STORAGE_GRANT,
    LOG,
    LOG_GRANT,
    TIMER,
    TIMER_GRANT,
    BACKGROUND,
    BACKGROUND_GRANT,
    MEMORY,
    MEMORY_GRANT,
    TIME,
    TIME_GRANT,
    SURFACE,
    SURFACE_GRANT,
    WIDGET,
    WIDGET_GRANT,
    PANEL,
    PANEL_GRANT,
    STATUS_ITEM,
    STATUS_ITEM_GRANT,
    PROJECTS,
    PROJECTS_GRANT,
    PROGRAMS,
    PROGRAMS_GRANT,
    SHARED,
    SHARED_GRANT,
    PROTECTED_NOTICE,
    PROVENANCE_FOLDER,
    PURPOSE_QUOTE,
];
