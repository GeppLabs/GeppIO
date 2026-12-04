//! The plugin inventory of the application, without a plugin runtime.
//!
//! The owner decided (2026-12-03) that plugins only need to look right: no
//! plugin code is ever read, imported, evaluated or run, there is no WebView and no API 3
//! surface. This module holds the parts that need no code:
//!
//! - the manifest rules (manifest, plugin id and package path)
//!   and the API 3 surface contract, with their error texts;
//! - the persisted inventory (`plugins.v1.json` in the native profile): Developer Mode and,
//!   per plugin, its source (an external folder or a signed package), its enabled
//!   preference, its order, the accepted `plugin.json` bytes and the widget history;
//! - what the managers show: effective activation, the paused and
//!   unavailable texts, the recovery widgets and the error cards;
//! - the visible activation phases: Ativando → Ativo and
//!   Desativando → Desativado, driven by the host's timers;
//! - the notification diff.
//!
//! The file system side (the folder identity, the bounded reads, the exclusive write and the
//! readback) belongs to the app.
#![warn(missing_docs)]
use crate::digest::sha256_hex;
use crate::json::{Json, JsonObject, ObjectWriter, write_array};
use crate::workbench::portable::{
    PortableLayout, assert_unique_json_keys, parse_portable_layout, plugin_id,
};
use crate::workbench::{InstalledPlugin, PluginWidget};

/// Size and count limits (`PLUGIN_LIMITS`).
pub mod limits {
    /// `plugin.json` bytes.
    pub const MANIFEST_BYTES: usize = 16 * 1024;
    /// Installed plugins.
    pub const PLUGINS: usize = 32;
    /// Widgets per manifest.
    pub const WIDGETS: usize = 8;
    /// Composition templates per manifest.
    pub const COMPOSITION_TEMPLATES: usize = 4;
    /// Historical widget identities per plugin.
    pub const WIDGET_HISTORY: usize = 64;
    /// The inventory file (`STATE_BYTES`).
    pub const STATE_BYTES: usize = 1024 * 1024;
    /// Events kept per plugin in this session (`events.slice(-7)` plus the new one).
    pub const EVENTS: usize = 8;
}

/// The user-visible texts, pt-BR keys unless marked native.
pub mod texts {
    /// Oversized manifest.
    pub const MANIFEST_TOO_LARGE: &str = "Manifesto maior que 16 KiB.";
    /// Not JSON.
    pub const MANIFEST_JSON: &str = "Manifesto JSON inválido.";
    /// Top-level rules.
    pub const MANIFEST_INVALID: &str = "Manifesto inválido ou API incompatível.";
    /// API 3 surface contract.
    pub const SURFACE_INVALID: &str = "Contrato de superfície inválido.";
    /// A surface without API 3.
    pub const SURFACE_NEEDS_API3: &str = "Superfície exige API 3.";
    /// Widget rules.
    pub const WIDGET_INVALID: &str = "Contribuição de widget inválida ou duplicada.";
    /// Template list rules.
    pub const TEMPLATES_INVALID: &str =
        "Lista de modelos de composição inválida ou acima do limite.";
    /// Template item rules.
    pub const TEMPLATE_INVALID: &str = "Modelo de composição inválido ou duplicado.";
    /// No `plugin.json`.
    pub const MANIFEST_MISSING: &str = "plugin.json não encontrado.";
    /// Not a plain folder.
    pub const REGULAR_FOLDER: &str = "Escolha uma pasta de plugin regular.";
    /// Duplicate identity.
    pub const CONFLICT: &str = "Já existe uma instalação conflitante com esse ID.";
    /// The 32-plugin limit.
    pub const LIMIT: &str = "Limite de 32 plugins atingido.";
    /// The fallback for OS errors.
    pub const UNREADABLE: &str =
        "Não foi possível ler ou alterar o pacote. Verifique o manifesto e os arquivos locais.";
    /// `install`/`link` without Developer Mode.
    pub const FOLDERS_NEED_DEVELOPER: &str =
        "Ative Modo desenvolvedor para selecionar pastas externas confiáveis.";
    /// Loading, linking or reloading an external folder without Developer Mode.
    pub const REQUIRE_DEVELOPER: &str = "Ative Modo desenvolvedor para carregar, vincular ou recarregar pastas externas confiáveis.";
    /// `reload` of a non-external plugin.
    pub const RELOAD_EXTERNAL_ONLY: &str = "Somente uma fonte externa pode ser recarregada.";
    /// `reload` with another manifest ID.
    pub const RELOAD_SAME_ID: &str =
        "A pasta recompilada deve manter o ID do plugin. Código anterior preservado.";
    /// `reload` across API 3.
    pub const RELOAD_SURFACE: &str =
        "A atualização deve preservar a superfície isolada da API 3. Código anterior preservado.";
    /// `reload` beyond the widget history.
    pub const RELOAD_HISTORY: &str =
        "Limite de 64 identidades históricas de widgets atingido. Referências preservadas.";
    /// Enabling an external source that changed.
    pub const SOURCE_CHANGED: &str =
        "Fonte mudou. Use Recarregar para aceitar novas versões; dados preservados.";
    /// Enabling or removing an unknown plugin.
    pub const INVALID_OPERATION: &str = "Plugin ou operação inválida.";
    /// Unreadable inventory file: management is blocked and the file is kept.
    pub const STATE_UNREADABLE: &str =
        "Estado de plugins ilegível. Os dados foram preservados; gerenciamento bloqueado.";
    /// Inventory file over 1 MiB.
    pub const STATE_TOO_LARGE: &str = "Estado de plugins excede 1 MiB. Dados preservados.";
    /// The written file could not be confirmed.
    pub const STATE_UNCONFIRMED: &str = "Resultado das preferências não confirmado. Confira a instalação e os arquivos de recuperação.";
    /// A moved, missing or changed external folder.
    pub const SOURCE_UNAVAILABLE: &str = "Fonte ausente, inválida ou alterada. Verifique a pasta e clique Recarregar em Modo desenvolvedor.";
    /// External folders while Developer Mode is off.
    pub const PAUSED: &str =
        "Pausado: ative Modo desenvolvedor para verificar e retomar a fonte aceita.";
    /// A disabled plugin's detail.
    pub const INSTALLED: &str = "Instalado; não executado.";
    /// Native: the Ativando phase (the host checks the accepted folder; no code loads).
    pub const STARTING: &str = "Verificando a fonte aceita…";
    /// Native: an enabled plugin. No plugin code runs in this version.
    pub const NOT_RUNNING: &str = "Execução de plugins indisponível nesta versão.";
    /// Native: the Desativando phase ended.
    pub const STOPPED: &str = "Desativação concluída.";
    /// Native: the accepted folder failed the activation check.
    pub const FAILED: &str = "Falha: fonte ausente, inválida ou alterada.";
    /// Native: signed packages are refused before any byte is read.
    pub const SIGNED_REFUSED: &str =
        "Pacotes assinados chegam com a nova linguagem de plugins. Nada foi instalado.";
    /// Native: a signed record in the inventory (none is created by this version).
    pub const SIGNED_UNAVAILABLE: &str =
        "Pacotes assinados chegam com a nova linguagem de plugins.";
    /// The error card of an unreadable record.
    pub const RECORD_INVALID: &str = "Pacote ilegível ou inválido.";
    /// An error card without a valid identity.
    pub const INVALID_ID: &str = "Pasta de plugin com ID inválido.";
    /// The inventory error of a record whose manifest ID differs.
    pub const ID_MISMATCH: &str = "ID do manifesto não corresponde à pasta instalada.";
}

/// One declared widget (`manifest.widgets[n]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestWidget {
    /// Widget identity.
    pub id: String,
    /// Catalog title.
    pub title: String,
}

/// One composition template (`compositionTemplates[n]`).
#[derive(Clone, Debug, PartialEq)]
pub struct CompositionTemplate {
    /// Template identity.
    pub id: String,
    /// The validated recipe.
    pub composition: PortableLayout,
}

/// A validated `plugin.json` (`PluginManifest`). `entry` is validated text only: no
/// module is ever looked up or read.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    /// 1, 2 or 3.
    pub api_version: u8,
    /// Plugin identity.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Semantic version.
    pub version: String,
    /// Entry module path (never opened).
    pub entry: String,
    /// Declared widgets.
    pub widgets: Vec<ManifestWidget>,
    /// Declared composition templates.
    pub templates: Vec<CompositionTemplate>,
}

fn js_length(value: &str) -> usize {
    value.encode_utf16().count()
}

/// A non-empty string of at most `max` UTF-16 units.
fn bounded_text(value: Option<&Json>, max: usize) -> Option<&str> {
    value
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty() && js_length(s) <= max)
}

/// `exact`: every key is one of `keys` (a subset).
fn keys_within(value: &JsonObject, keys: &[&str]) -> bool {
    value.keys().all(|key| keys.contains(&key))
}

fn reserved_device(part: &str) -> bool {
    let lower = part.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or("");
    matches!(stem, "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

/// At most 160 units of `/`-separated portable names, none ending in `.`
/// and none a DOS device name.
pub fn package_path(value: &str) -> bool {
    js_length(value) <= 160
        && value.split('/').all(|part| {
            let bytes = part.as_bytes();
            !bytes.is_empty()
                && (bytes[0].is_ascii_alphanumeric() || bytes[0] == b'_' || bytes[0] == b'-')
                && bytes
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
                && !part.ends_with('.')
                && !reserved_device(part)
        })
}

/// The semantic-version rule of the manifest (ASCII digits only).
fn semver(value: &str) -> bool {
    fn numeric(s: &str) -> bool {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
    }
    fn prerelease(s: &str) -> bool {
        // 0|[1-9]\d*|\d*[a-zA-Z-][a-zA-Z0-9-]*
        numeric(s)
            || (!s.is_empty()
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && s.bytes().any(|b| b.is_ascii_alphabetic() || b == b'-'))
    }
    let (rest, build) = match value.split_once('+') {
        Some((rest, build)) => (rest, Some(build)),
        None => (value, None),
    };
    if let Some(build) = build
        && !build.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return false;
    }
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| numeric(p))
        && pre.is_none_or(|pre| pre.split('.').all(prerelease))
}

/// The identity grammar without the device-name rule.
fn valid_name(value: Option<&Json>) -> bool {
    value.and_then(Json::as_str).is_some_and(|s| {
        // `plugin_id` adds the DOS device rule; a device name is still a valid name here.
        plugin_id(s) || (reserved_device(s) && plugin_id(&format!("x{s}")) && s.len() <= 64)
    })
}

fn valid_endpoint(value: &Json, peer: bool) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    if object.len() != if peer { 4 } else { 3 } {
        return false;
    }
    let kind = object.get("kind").and_then(Json::as_str);
    let version = object.get("version").and_then(Json::finite);
    kind.is_some_and(|k| ["command", "service", "event", "slot"].contains(&k))
        && valid_name(object.get("name"))
        && version.is_some_and(|v| v.fract() == 0.0 && (1.0..=255.0).contains(&v))
        && (!peer || valid_name(object.get("provider")))
}

/// The surface contract plus the manifest's own surface checks.
fn valid_surface(value: Option<&Json>) -> bool {
    let Some(object) = value.and_then(Json::as_object) else {
        return false;
    };
    let (Some(html), Some(css)) = (
        object.get("html").and_then(Json::as_str),
        object.get("css").and_then(Json::as_str),
    ) else {
        return false;
    };
    if object.len() != 4 {
        return false;
    }
    let lists = [("offers", false), ("uses", true)]
        .into_iter()
        .all(|(field, peer)| {
            let Some(list) = object.get(field).and_then(Json::as_array) else {
                return false;
            };
            if list.len() > 16 || !list.iter().all(|item| valid_endpoint(item, peer)) {
                return false;
            }
            let key = |item: &Json| {
                ["provider", "kind", "name", "version"]
                    .map(|k| item.get(k).map(Json::stringify).unwrap_or_default())
                    .join("/")
            };
            let keys: Vec<String> = list.iter().map(key).collect();
            keys.iter().enumerate().all(|(i, k)| !keys[..i].contains(k))
        });
    lists
        && package_path(html)
        && html.ends_with(".html")
        && package_path(css)
        && css.ends_with(".css")
}

/// Parses a manifest: its rules and error texts, in a fixed order.
pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    if text.len() > limits::MANIFEST_BYTES {
        return Err(texts::MANIFEST_TOO_LARGE.to_owned());
    }
    let value = crate::json::parse(text).map_err(|_| texts::MANIFEST_JSON.to_owned())?;
    let invalid = || texts::MANIFEST_INVALID.to_owned();
    let object = value.as_object().ok_or_else(invalid)?;
    const TOP: [&str; 9] = [
        "schemaVersion",
        "apiVersion",
        "id",
        "name",
        "version",
        "entry",
        "widgets",
        "compositionTemplates",
        "surface",
    ];
    if !keys_within(object, &TOP) || object.get("schemaVersion").and_then(Json::as_f64) != Some(1.0)
    {
        return Err(invalid());
    }
    let api = match object.get("apiVersion").and_then(Json::as_f64) {
        Some(1.0) => 1,
        Some(2.0) => 2,
        Some(3.0) => 3,
        _ => return Err(invalid()),
    };
    let id = object
        .get("id")
        .and_then(Json::as_str)
        .filter(|s| plugin_id(s))
        .ok_or_else(invalid)?;
    let name = bounded_text(object.get("name"), 80).ok_or_else(invalid)?;
    let version = bounded_text(object.get("version"), 64)
        .filter(|v| semver(v))
        .ok_or_else(invalid)?;
    let entry = object
        .get("entry")
        .and_then(Json::as_str)
        .filter(|e| package_path(e))
        .filter(|e| {
            if api == 3 {
                [".js", ".ts", ".tsx", ".jsx"]
                    .iter()
                    .any(|x| e.ends_with(x))
            } else {
                e.ends_with(".js")
            }
        })
        .ok_or_else(invalid)?;
    let widgets = object
        .get("widgets")
        .and_then(Json::as_array)
        .filter(|w| w.len() <= limits::WIDGETS)
        .ok_or_else(invalid)?;
    if api == 3 {
        assert_unique_json_keys(text).map_err(|e| e.message().to_owned())?;
        if !valid_surface(object.get("surface")) || widgets.len() != 1 {
            return Err(texts::SURFACE_INVALID.to_owned());
        }
    } else if object.has("surface") {
        return Err(texts::SURFACE_NEEDS_API3.to_owned());
    }
    let mut declared: Vec<ManifestWidget> = Vec::new();
    for widget in widgets {
        let entry = widget
            .as_object()
            .filter(|w| keys_within(w, &["id", "title", "surface"]));
        let parsed = entry.and_then(|w| {
            let id = w
                .get("id")
                .and_then(Json::as_str)
                .filter(|s| plugin_id(s))?;
            let title = bounded_text(w.get("title"), 80)?;
            let surface = w.get("surface").and_then(Json::as_str)?;
            (surface == if api == 3 { "web" } else { "declarative" }
                && !declared.iter().any(|d| d.id == id))
            .then(|| ManifestWidget {
                id: id.to_owned(),
                title: title.to_owned(),
            })
        });
        declared.push(parsed.ok_or_else(|| texts::WIDGET_INVALID.to_owned())?);
    }
    let mut templates: Vec<CompositionTemplate> = Vec::new();
    if let Some(list) = object.get("compositionTemplates") {
        assert_unique_json_keys(text).map_err(|e| e.message().to_owned())?;
        let list = list
            .as_array()
            .filter(|l| l.len() <= limits::COMPOSITION_TEMPLATES)
            .ok_or_else(|| texts::TEMPLATES_INVALID.to_owned())?;
        for item in list {
            let template_id = item
                .as_object()
                .filter(|o| keys_within(o, &["id", "composition"]))
                .and_then(|o| o.get("id").and_then(Json::as_str))
                .filter(|s| plugin_id(s) && !templates.iter().any(|t| t.id == *s))
                .ok_or_else(|| texts::TEMPLATE_INVALID.to_owned())?;
            let composition = parse_portable_layout(item.get("composition"))
                .map_err(|e| e.message().to_owned())?;
            templates.push(CompositionTemplate {
                id: template_id.to_owned(),
                composition,
            });
        }
    }
    Ok(Manifest {
        api_version: api,
        id: id.to_owned(),
        name: name.to_owned(),
        version: version.to_owned(),
        entry: entry.to_owned(),
        widgets: declared,
        templates,
    })
}

/// Where an installation comes from (`InstalledPlugin.source`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A trusted external folder: its absolute path and the identity chain the Explorer's
    /// inspection gives it (volume, file index and creation time of it and its ancestors).
    External {
        /// Absolute folder path.
        path: String,
        /// Identity chain of the folder and its ancestors.
        chain: String,
    },
    /// A signed package. This version creates none and treats one as an error card.
    Signed,
}

impl Source {
    /// The source label (`Origem`).
    pub fn label(&self) -> &'static str {
        match self {
            Source::External { .. } => "Pasta externa",
            Source::Signed => "Pacote assinado",
        }
    }
}

/// One accepted installation, as persisted.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// Plugin identity.
    pub id: String,
    /// Where it comes from.
    pub source: Source,
    /// The enabled preference.
    pub enabled: bool,
    /// The accepted `plugin.json` text.
    pub manifest_text: String,
    /// SHA-256 of the accepted `plugin.json` bytes.
    pub digest: String,
    /// Every widget identity the plugin ever declared (`external.widgets`), at most 64.
    pub widgets: Vec<ManifestWidget>,
    /// The parsed accepted manifest.
    pub manifest: Manifest,
}

/// One entry of the persisted list: an accepted record, or one this version cannot use. An
/// unusable entry is kept byte-for-byte until "Remover instalação inválida".
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A valid record.
    Valid(Box<Record>),
    /// An unusable record: its identity (when valid), its JSON and the card text.
    Invalid {
        /// The record's identity, when it has a valid one.
        id: Option<String>,
        /// The stored JSON, written back unchanged.
        raw: Json,
        /// The error card text (`<id>: <message>`).
        error: String,
    },
}

impl Entry {
    /// The identity, when valid.
    pub fn id(&self) -> Option<&str> {
        match self {
            Entry::Valid(r) => Some(&r.id),
            Entry::Invalid { id, .. } => id.as_deref(),
        }
    }
}

/// The persisted inventory (`plugins.v1.json`): Developer Mode and the ordered entries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inventory {
    /// Developer Mode (per profile, off by default).
    pub developer_mode: bool,
    /// Installations in order (identity order).
    pub entries: Vec<Entry>,
}

/// The file's `kind`.
pub const FILE_KIND: &str = "geppio-plugins";
/// The file's name in the native profile.
pub const FILE_NAME: &str = "plugins.v1.json";

fn parse_widget_history(value: Option<&Json>) -> Option<Vec<ManifestWidget>> {
    let list = value?.as_array()?;
    if list.len() > limits::WIDGET_HISTORY {
        return None;
    }
    let mut out: Vec<ManifestWidget> = Vec::new();
    for item in list {
        let object = item.as_object()?;
        if object.len() != 2 {
            return None;
        }
        let id = object
            .get("id")
            .and_then(Json::as_str)
            .filter(|s| plugin_id(s))?;
        let title = bounded_text(object.get("title"), 80)?;
        if out.iter().any(|w| w.id == id) {
            return None;
        }
        out.push(ManifestWidget {
            id: id.to_owned(),
            title: title.to_owned(),
        });
    }
    Some(out)
}

fn external_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    let absolute = (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || value.starts_with("\\\\")
        || value.starts_with('/');
    absolute && js_length(value) <= 4096 && !value.chars().any(|c| (c as u32) < 32)
}

/// Reads one record; `Err` carries the error card text.
fn parse_record(value: &Json) -> Result<Record, (Option<String>, String)> {
    let object = value
        .as_object()
        .ok_or((None, texts::INVALID_ID.to_owned()))?;
    let id = object
        .get("id")
        .and_then(Json::as_str)
        .filter(|s| plugin_id(s))
        .ok_or((None, texts::INVALID_ID.to_owned()))?;
    let fail = |message: &str| (Some(id.to_owned()), format!("{id}: {message}"));
    let source = object.get("source").and_then(Json::as_str);
    let external = source == Some("external");
    let expected: &[&str] = if external {
        &[
            "id", "source", "enabled", "path", "chain", "manifest", "sha256", "widgets",
        ]
    } else {
        &["id", "source", "enabled", "manifest", "sha256", "widgets"]
    };
    if object.len() != expected.len() || !keys_within(object, expected) {
        return Err(fail(texts::RECORD_INVALID));
    }
    let (Some(enabled), Some(manifest_text), Some(digest)) = (
        object.get("enabled").and_then(Json::as_bool),
        object.get("manifest").and_then(Json::as_str),
        object.get("sha256").and_then(Json::as_str),
    ) else {
        return Err(fail(texts::RECORD_INVALID));
    };
    let source = match source {
        Some("external") => {
            let path = object.get("path").and_then(Json::as_str);
            let chain = object.get("chain").and_then(Json::as_str);
            match (path, chain) {
                (Some(path), Some(chain))
                    if external_path(path) && !chain.is_empty() && chain.len() <= 16 * 1024 =>
                {
                    Source::External {
                        path: path.to_owned(),
                        chain: chain.to_owned(),
                    }
                }
                _ => return Err(fail(texts::RECORD_INVALID)),
            }
        }
        Some("signed") => Source::Signed,
        _ => return Err(fail(texts::RECORD_INVALID)),
    };
    if sha256_hex(manifest_text.as_bytes()) != digest {
        return Err(fail(texts::RECORD_INVALID));
    }
    let manifest = parse_manifest(manifest_text).map_err(|e| fail(&e))?;
    if manifest.id != id {
        return Err(fail(texts::ID_MISMATCH));
    }
    let widgets = parse_widget_history(object.get("widgets"))
        .filter(|history| {
            manifest
                .widgets
                .iter()
                .all(|w| history.iter().any(|h| h.id == w.id))
        })
        .ok_or_else(|| fail(texts::RECORD_INVALID))?;
    if source == Source::Signed {
        return Err(fail(texts::SIGNED_UNAVAILABLE));
    }
    Ok(Record {
        id: id.to_owned(),
        source,
        enabled,
        manifest_text: manifest_text.to_owned(),
        digest: digest.to_owned(),
        widgets,
        manifest,
    })
}

/// Reads the inventory file. The envelope is strict (an unreadable file blocks management
/// and is kept); an unusable record becomes an error card and is kept.
pub fn parse_inventory(text: &str) -> Result<Inventory, String> {
    if text.len() > limits::STATE_BYTES {
        return Err(texts::STATE_UNREADABLE.to_owned());
    }
    let unreadable = || texts::STATE_UNREADABLE.to_owned();
    let value = crate::json::parse_unique(text).map_err(|_| unreadable())?;
    let object = value.as_object().ok_or_else(unreadable)?;
    if object.len() != 4
        || object.get("kind").and_then(Json::as_str) != Some(FILE_KIND)
        || object.get("version").and_then(Json::as_f64) != Some(1.0)
    {
        return Err(unreadable());
    }
    let developer_mode = object
        .get("developerMode")
        .and_then(Json::as_bool)
        .ok_or_else(unreadable)?;
    let list = object
        .get("plugins")
        .and_then(Json::as_array)
        .filter(|l| l.len() <= limits::PLUGINS)
        .ok_or_else(unreadable)?;
    let mut entries: Vec<Entry> = Vec::new();
    for item in list {
        let entry = match parse_record(item) {
            Ok(record) => Entry::Valid(Box::new(record)),
            Err((id, error)) => Entry::Invalid {
                id,
                raw: item.clone(),
                error,
            },
        };
        if let Some(id) = entry.id()
            && entries.iter().any(|e| e.id() == Some(id))
        {
            return Err(unreadable());
        }
        entries.push(entry);
    }
    Ok(Inventory {
        developer_mode,
        entries,
    })
}

fn write_record(out: &mut String, record: &Record) {
    let mut w = ObjectWriter::new(out);
    w.string("id", &record.id);
    match &record.source {
        Source::External { path, chain } => {
            w.string("source", "external");
            w.bool("enabled", record.enabled);
            w.string("path", path);
            w.string("chain", chain);
        }
        Source::Signed => {
            w.string("source", "signed");
            w.bool("enabled", record.enabled);
        }
    }
    w.string("manifest", &record.manifest_text);
    w.string("sha256", &record.digest);
    w.raw("widgets", |out| {
        write_array(out, &record.widgets, |out, widget| {
            let mut w = ObjectWriter::new(out);
            w.string("id", &widget.id).string("title", &widget.title);
            w.end();
        })
    });
    w.end();
}

/// The file bytes of an inventory (one line of JSON).
pub fn serialize_inventory(inventory: &Inventory) -> String {
    let mut out = String::new();
    let mut w = ObjectWriter::new(&mut out);
    w.string("kind", FILE_KIND);
    w.number("version", 1.0);
    w.bool("developerMode", inventory.developer_mode);
    w.raw("plugins", |out| {
        write_array(out, &inventory.entries, |out, entry| match entry {
            Entry::Valid(record) => write_record(out, record),
            Entry::Invalid { raw, .. } => raw.write(out),
        })
    });
    w.end();
    out
}

/// What the app found when it checked an external folder against its record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    /// The folder has the recorded identity chain and the accepted `plugin.json` bytes.
    Verified,
    /// Missing, moved, replaced or changed since its acceptance.
    Unavailable,
}

/// One installation as the managers show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    /// The accepted manifest (without templates while paused or unavailable).
    pub manifest: Manifest,
    /// Effective activation (`enabled`).
    pub enabled: bool,
    /// The stored preference.
    pub desired_enabled: bool,
    /// Where it comes from.
    pub source: Source,
    /// Paused or unavailable text.
    pub unavailable: Option<&'static str>,
    /// Historical widgets the manifest no longer declares.
    pub recovery_widgets: Vec<ManifestWidget>,
}

impl Installed {
    /// The plugin identity.
    pub fn id(&self) -> &str {
        &self.manifest.id
    }
    /// What the widget registry reads.
    pub fn registry_entry(&self) -> InstalledPlugin {
        let widget = |w: &ManifestWidget| PluginWidget {
            id: w.id.clone(),
            title: w.title.clone(),
        };
        InstalledPlugin {
            id: self.manifest.id.clone(),
            name: self.manifest.name.clone(),
            api_version: u32::from(self.manifest.api_version),
            widgets: self.manifest.widgets.iter().map(widget).collect(),
            recovery_widgets: self.recovery_widgets.iter().map(widget).collect(),
        }
    }
}

/// The managers' inventory (`PluginInventory`): the usable plugins and the error cards.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    /// Usable installations in order.
    pub plugins: Vec<Installed>,
    /// Error card texts (`<id>: <message>`).
    pub errors: Vec<String>,
    /// Developer Mode.
    pub developer_mode: bool,
}

impl Inventory {
    /// The valid records.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.entries.iter().filter_map(|e| match e {
            Entry::Valid(r) => Some(r.as_ref()),
            Entry::Invalid { .. } => None,
        })
    }

    /// The valid record with an identity.
    pub fn record(&self, id: &str) -> Option<&Record> {
        self.records().find(|r| r.id == id)
    }

    fn record_mut(&mut self, id: &str) -> Option<&mut Record> {
        self.entries.iter_mut().find_map(|e| match e {
            Entry::Valid(r) if r.id == id => Some(r.as_mut()),
            _ => None,
        })
    }

    /// What the managers show, given each external folder's check (a missing check counts
    /// as unavailable, as a folder that could not be inspected).
    pub fn view(&self, checks: &dyn Fn(&str) -> Option<Check>) -> View {
        let mut plugins = Vec::new();
        let mut errors = Vec::new();
        for entry in &self.entries {
            match entry {
                Entry::Invalid { error, .. } => errors.push(error.clone()),
                Entry::Valid(record) => {
                    let unavailable = checks(&record.id) != Some(Check::Verified);
                    let paused = !self.developer_mode;
                    let text = if unavailable {
                        Some(texts::SOURCE_UNAVAILABLE)
                    } else if paused {
                        Some(texts::PAUSED)
                    } else {
                        None
                    };
                    let mut manifest = record.manifest.clone();
                    if text.is_some() {
                        manifest.templates.clear();
                    }
                    let recovery_widgets = record
                        .widgets
                        .iter()
                        .filter(|w| !manifest.widgets.iter().any(|m| m.id == w.id))
                        .cloned()
                        .collect();
                    plugins.push(Installed {
                        manifest,
                        enabled: record.enabled && text.is_none(),
                        desired_enabled: record.enabled,
                        source: record.source.clone(),
                        unavailable: text,
                        recovery_widgets,
                    });
                }
            }
        }
        View {
            plugins,
            errors,
            developer_mode: self.developer_mode,
        }
    }

    /// Loads an external plugin after the folder was inspected and its manifest accepted: a new
    /// record, kept in identity order. Loading starts disabled
    /// ("Carregar desativado").
    pub fn add_external(
        &mut self,
        manifest_text: &str,
        path: &str,
        chain: &str,
    ) -> Result<String, String> {
        if !self.developer_mode {
            return Err(texts::REQUIRE_DEVELOPER.to_owned());
        }
        let manifest = parse_manifest(manifest_text)?;
        if self.entries.iter().any(|e| e.id() == Some(&manifest.id)) {
            return Err(texts::CONFLICT.to_owned());
        }
        if self.entries.len() >= limits::PLUGINS {
            return Err(texts::LIMIT.to_owned());
        }
        if !external_path(path) || chain.is_empty() {
            return Err(texts::UNREADABLE.to_owned());
        }
        let id = manifest.id.clone();
        let record = Record {
            id: id.clone(),
            source: Source::External {
                path: path.to_owned(),
                chain: chain.to_owned(),
            },
            enabled: false,
            manifest_text: manifest_text.to_owned(),
            digest: sha256_hex(manifest_text.as_bytes()),
            widgets: manifest.widgets.clone(),
            manifest,
        };
        let at = self
            .entries
            .iter()
            .position(|e| e.id().is_some_and(|other| other > id.as_str()))
            .unwrap_or(self.entries.len());
        self.entries.insert(at, Entry::Valid(Box::new(record)));
        Ok(id)
    }

    /// `reload`: accept the folder's current manifest for an external record (same ID, same
    /// API 3 side), extending the widget history.
    pub fn reload(&mut self, id: &str, manifest_text: &str) -> Result<(), String> {
        if !self.developer_mode {
            return Err(texts::REQUIRE_DEVELOPER.to_owned());
        }
        let Some(record) = self.record_mut(id) else {
            return Err(texts::RELOAD_EXTERNAL_ONLY.to_owned());
        };
        if !matches!(record.source, Source::External { .. }) {
            return Err(texts::RELOAD_EXTERNAL_ONLY.to_owned());
        }
        let manifest = parse_manifest(manifest_text)?;
        if manifest.id != id {
            return Err(texts::RELOAD_SAME_ID.to_owned());
        }
        if (record.manifest.api_version == 3) != (manifest.api_version == 3) {
            return Err(texts::RELOAD_SURFACE.to_owned());
        }
        let mut widgets = record.widgets.clone();
        for w in &manifest.widgets {
            match widgets.iter_mut().find(|h| h.id == w.id) {
                Some(h) => h.title = w.title.clone(),
                None => widgets.push(w.clone()),
            }
        }
        if widgets.len() > limits::WIDGET_HISTORY {
            return Err(texts::RELOAD_HISTORY.to_owned());
        }
        record.widgets = widgets;
        record.manifest_text = manifest_text.to_owned();
        record.digest = sha256_hex(manifest_text.as_bytes());
        record.manifest = manifest;
        Ok(())
    }

    /// Sets the stored preference.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let developer = self.developer_mode;
        let record = self
            .record_mut(id)
            .ok_or_else(|| texts::INVALID_OPERATION.to_owned())?;
        if enabled && matches!(record.source, Source::External { .. }) && !developer {
            return Err(texts::REQUIRE_DEVELOPER.to_owned());
        }
        record.enabled = enabled;
        Ok(())
    }

    /// `remove`: the registration only (an external folder is never written or deleted).
    /// Also removes an invalid entry by its identity ("Remover instalação inválida").
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let before = self.entries.len();
        self.entries.retain(|e| e.id() != Some(id));
        if self.entries.len() == before {
            return Err(texts::INVALID_OPERATION.to_owned());
        }
        Ok(())
    }
}

/// The verification of an external folder at boot, after Developer Mode is turned on, on
/// enable and on reload: the folder's identity chain and its `plugin.json` digest.
pub fn check_folder(record: &Record, chain: Option<&str>, manifest: Option<&[u8]>) -> Check {
    let Source::External {
        chain: accepted, ..
    } = &record.source
    else {
        return Check::Unavailable;
    };
    if chain == Some(accepted.as_str())
        && manifest.is_some_and(|bytes| sha256_hex(bytes) == record.digest)
    {
        Check::Verified
    } else {
        Check::Unavailable
    }
}

/// A plugin's visible phase (`RuntimePlugin.status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// "Ativando".
    Starting,
    /// "Ativo".
    Active,
    /// "Desativando".
    Stopping,
    /// "Desativado".
    Disabled,
    /// "Falha".
    Error,
}

impl Status {
    /// The chip text (`statuses`).
    pub fn label(self) -> &'static str {
        match self {
            Status::Starting => "Ativando",
            Status::Active => "Ativo",
            Status::Stopping => "Desativando",
            Status::Disabled => "Desativado",
            Status::Error => "Falha",
        }
    }
    /// The `data-status` value.
    pub fn key(self) -> &'static str {
        match self {
            Status::Starting => "starting",
            Status::Active => "active",
            Status::Stopping => "stopping",
            Status::Disabled => "disabled",
            Status::Error => "error",
        }
    }
}

/// One plugin's phase, detail line and session events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phase {
    /// The phase.
    pub status: Status,
    /// The detail line (the last event or the paused/unavailable text).
    pub detail: String,
    /// This session's events, oldest first, at most [`limits::EVENTS`].
    pub events: Vec<String>,
}

/// The visible activation phases of every plugin (no plugin runtime). The
/// host advances `Starting` and `Stopping` with its own timers; nothing runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phases {
    entries: Vec<(String, Phase)>,
}

/// What the host must do after [`Phases::sync`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Steps {
    /// Plugins now in `Starting`: check the folder, then [`Phases::activated`].
    pub start: Vec<String>,
    /// Plugins now in `Stopping`: then [`Phases::stopped`].
    pub stop: Vec<String>,
}

impl Phases {
    /// A plugin's phase.
    pub fn get(&self, id: &str) -> Option<&Phase> {
        self.entries.iter().find(|(i, _)| i == id).map(|(_, p)| p)
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Phase> {
        self.entries
            .iter_mut()
            .find(|(i, _)| i == id)
            .map(|(_, p)| p)
    }

    fn event(phase: &mut Phase, message: &str) {
        if phase.events.len() >= limits::EVENTS {
            phase.events.remove(0);
        }
        phase.events.push(message.to_owned());
        phase.detail = message.to_owned();
    }

    /// Follows the inventory. A removed plugin is forgotten; a newly enabled one
    /// starts; a disabled one stops; a new disabled one shows the paused, unavailable or
    /// "installed" detail.
    pub fn sync(&mut self, plugins: &[Installed]) -> Steps {
        let mut steps = Steps::default();
        self.entries
            .retain(|(id, _)| plugins.iter().any(|p| p.id() == id.as_str()));
        for plugin in plugins {
            let id = plugin.id().to_owned();
            match self.get_mut(&id) {
                None => {
                    let phase = if plugin.enabled {
                        steps.start.push(id.clone());
                        Phase {
                            status: Status::Starting,
                            detail: texts::STARTING.to_owned(),
                            events: Vec::new(),
                        }
                    } else {
                        Phase {
                            status: Status::Disabled,
                            detail: plugin.unavailable.unwrap_or(texts::INSTALLED).to_owned(),
                            events: Vec::new(),
                        }
                    };
                    self.entries.push((id, phase));
                }
                Some(phase) => match (plugin.enabled, phase.status) {
                    (true, Status::Disabled) => {
                        phase.status = Status::Starting;
                        phase.detail = texts::STARTING.to_owned();
                        steps.start.push(id);
                    }
                    (false, Status::Starting | Status::Active) => {
                        phase.status = Status::Stopping;
                        steps.stop.push(id);
                    }
                    (false, Status::Error) => {
                        phase.status = Status::Disabled;
                    }
                    (false, Status::Disabled) => {
                        if let Some(text) = plugin.unavailable {
                            phase.detail = text.to_owned();
                        }
                    }
                    _ => {}
                },
            }
        }
        self.entries.sort_by_key(|(id, _)| {
            plugins
                .iter()
                .position(|p| p.id() == id.as_str())
                .unwrap_or(usize::MAX)
        });
        steps
    }

    /// The Ativando phase ended: the folder check passed (Ativo) or failed (Falha).
    pub fn activated(&mut self, id: &str, verified: bool) -> bool {
        let Some(phase) = self.get_mut(id).filter(|p| p.status == Status::Starting) else {
            return false;
        };
        if verified {
            phase.status = Status::Active;
            Self::event(phase, texts::NOT_RUNNING);
        } else {
            phase.status = Status::Error;
            Self::event(phase, texts::FAILED);
        }
        true
    }

    /// The Desativando phase ended.
    pub fn stopped(&mut self, id: &str) -> bool {
        let Some(phase) = self.get_mut(id).filter(|p| p.status == Status::Stopping) else {
            return false;
        };
        phase.status = Status::Disabled;
        Self::event(phase, texts::STOPPED);
        true
    }

    /// "Recarregar" of an enabled plugin: its new accepted manifest starts again.
    pub fn restart(&mut self, id: &str) -> bool {
        let Some(phase) = self
            .get_mut(id)
            .filter(|p| matches!(p.status, Status::Active | Status::Error))
        else {
            return false;
        };
        phase.status = Status::Starting;
        phase.detail = texts::STARTING.to_owned();
        true
    }

    /// "Tentar novamente": a failed plugin starts again.
    pub fn retry(&mut self, id: &str) -> bool {
        let Some(phase) = self.get_mut(id).filter(|p| p.status == Status::Error) else {
            return false;
        };
        phase.status = Status::Starting;
        phase.detail = texts::STARTING.to_owned();
        true
    }

    /// Owners whose widgets are paused (`plugin:<id>` of every plugin
    /// that is not enabled and active).
    pub fn disabled_owners(&self, plugins: &[Installed]) -> Vec<String> {
        plugins
            .iter()
            .filter(|p| {
                !p.enabled
                    || self
                        .get(p.id())
                        .is_none_or(|ph| ph.status != Status::Active)
            })
            .map(|p| format!("plugin:{}", p.id()))
            .collect()
    }
}

/// A notification the inventory diff produces: title and message
/// keys and the plugin name for `{0}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Title key.
    pub title: &'static str,
    /// Message key.
    pub message: &'static str,
    /// The plugin name.
    pub name: String,
}

/// The inventory diff: installed, enabled/disabled (effective) and
/// removed plugins, in that order.
pub fn inventory_notices(previous: &[Installed], next: &[Installed]) -> Vec<Notice> {
    let mut out = Vec::new();
    for plugin in next {
        match previous.iter().find(|p| p.id() == plugin.id()) {
            None => out.push(Notice {
                title: "Plugin instalado",
                message: "“{0}” foi instalado. Ative quando quiser usar.",
                name: plugin.manifest.name.clone(),
            }),
            Some(old) if old.enabled != plugin.enabled => out.push(Notice {
                title: if plugin.enabled {
                    "Plugin habilitado"
                } else {
                    "Plugin desativado"
                },
                message: if plugin.enabled {
                    "A ativação de “{0}” foi solicitada."
                } else {
                    "A execução de “{0}” foi encerrada."
                },
                name: plugin.manifest.name.clone(),
            }),
            Some(_) => {}
        }
    }
    for plugin in previous {
        if !next.iter().any(|p| p.id() == plugin.id()) {
            out.push(Notice {
                title: "Plugin removido",
                message: "“{0}” foi removido do inventário.",
                name: plugin.manifest.name.clone(),
            });
        }
    }
    out
}

/// The failure notification (`Falha no plugin`) for a plugin that just failed.
pub fn failure_notice(name: &str) -> Notice {
    Notice {
        title: "Falha no plugin",
        message: "“{0}” precisa de atenção.",
        name: name.to_owned(),
    }
}

/// The templates of every plugin that is not paused or unavailable.
pub fn composition_templates(plugins: &[Installed]) -> Vec<(&Installed, &CompositionTemplate)> {
    plugins
        .iter()
        .filter(|p| p.unavailable.is_none())
        .flat_map(|p| p.manifest.templates.iter().map(move |t| (p, t)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNTER: &str = r#"{
  "schemaVersion": 1,
  "apiVersion": 1,
  "id": "local.counter",
  "name": "Contador local",
  "version": "1.0.0",
  "entry": "entry.js",
  "widgets": [{ "id": "counter", "title": "Contador do plugin", "surface": "declarative" }]
}"#;

    fn manifest(patch: &str) -> String {
        format!(
            r#"{{"schemaVersion":1,"apiVersion":1,"id":"local.x","name":"X","version":"1.0.0","entry":"entry.js","widgets":[]{patch}}}"#
        )
    }

    fn error(text: &str) -> String {
        parse_manifest(text).unwrap_err()
    }

    #[test]
    fn the_example_manifests_parse() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plugins");
        let mut seen = 0;
        for name in [
            "counter",
            "pulse",
            "time-tracker",
            "workspace-essentials",
            "composition-templates",
        ] {
            let text = std::fs::read_to_string(root.join(name).join("plugin.json")).unwrap();
            let m = parse_manifest(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(m.id.ends_with(name), "{name}");
            seen += 1;
            if name == "composition-templates" {
                assert_eq!(m.templates.len(), 1);
                assert_eq!(m.templates[0].composition.name, "Edição com anotações");
            }
            if name == "workspace-essentials" {
                assert_eq!(m.api_version, 2);
                assert_eq!(m.widgets.len(), 4);
            }
        }
        assert_eq!(seen, 5);
        let counter = parse_manifest(COUNTER).unwrap();
        assert_eq!(counter.widgets[0].title, "Contador do plugin");
    }

    #[test]
    fn size_json_and_top_level_rules() {
        let big = format!("{}{}", manifest(""), " ".repeat(16 * 1024));
        assert_eq!(error(&big), texts::MANIFEST_TOO_LARGE);
        assert_eq!(error("{"), texts::MANIFEST_JSON);
        assert_eq!(error("[]"), texts::MANIFEST_INVALID);
        assert_eq!(error(&manifest(r#","extra":1"#)), texts::MANIFEST_INVALID);
        for (from, to) in [
            (r#""schemaVersion":1"#, r#""schemaVersion":2"#),
            (r#""apiVersion":1"#, r#""apiVersion":4"#),
            (r#""apiVersion":1"#, r#""apiVersion":"1""#),
            (r#""id":"local.x""#, r#""id":"Local.x""#),
            (r#""id":"local.x""#, r#""id":"local..x""#),
            (r#""id":"local.x""#, r#""id":"con""#),
            (r#""id":"local.x""#, r#""id":"constructor""#),
            (r#""name":"X""#, r#""name":"""#),
            (r#""version":"1.0.0""#, r#""version":"1.0""#),
            (r#""version":"1.0.0""#, r#""version":"01.0.0""#),
            (r#""entry":"entry.js""#, r#""entry":"entry.ts""#),
            (r#""entry":"entry.js""#, r#""entry":"../entry.js""#),
            (r#""entry":"entry.js""#, r#""entry":"nul.js""#),
            (r#""widgets":[]"#, r#""widgets":{}"#),
        ] {
            let text = manifest("").replace(from, to);
            assert_eq!(error(&text), texts::MANIFEST_INVALID, "{to}");
        }
        let long =
            manifest("").replace(r#""name":"X""#, &format!(r#""name":"{}""#, "a".repeat(81)));
        assert_eq!(error(&long), texts::MANIFEST_INVALID);
        let nine = (0..9)
            .map(|i| format!(r#"{{"id":"w{i}","title":"W","surface":"declarative"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let text = manifest("").replace(r#""widgets":[]"#, &format!(r#""widgets":[{nine}]"#));
        assert_eq!(error(&text), texts::MANIFEST_INVALID);
        // Valid versions and entries.
        for version in [
            "0.0.1",
            "1.2.3-alpha.1",
            "1.2.3-0a",
            "1.2.3+build.5",
            "10.20.30-rc.1+x",
        ] {
            let text = manifest("").replace("1.0.0", version);
            assert!(parse_manifest(&text).is_ok(), "{version}");
        }
        assert!(!semver("1.2.3-01"));
        assert!(!semver("1.2.3+"));
    }

    #[test]
    fn widget_surface_and_template_rules() {
        let w = |items: &str| {
            manifest("").replace(r#""widgets":[]"#, &format!(r#""widgets":[{items}]"#))
        };
        assert_eq!(
            error(&w(r#"{"id":"a","title":"A","surface":"web"}"#)),
            texts::WIDGET_INVALID
        );
        assert_eq!(
            error(&w(
                r#"{"id":"a","title":"A","surface":"declarative","x":1}"#
            )),
            texts::WIDGET_INVALID
        );
        assert_eq!(
            error(&w(
                r#"{"id":"a","title":"A","surface":"declarative"},{"id":"a","title":"B","surface":"declarative"}"#
            )),
            texts::WIDGET_INVALID
        );
        assert_eq!(
            error(&w(r#"{"id":"a","title":"","surface":"declarative"}"#)),
            texts::WIDGET_INVALID
        );
        assert_eq!(
            error(&manifest(r#","surface":null"#)),
            texts::SURFACE_NEEDS_API3
        );
        let api3 = |surface: &str, widgets: &str| {
            manifest(&format!(r#","surface":{surface}"#))
                .replace(r#""apiVersion":1"#, r#""apiVersion":3"#)
                .replace(r#""entry":"entry.js""#, r#""entry":"main.tsx""#)
                .replace(r#""widgets":[]"#, &format!(r#""widgets":[{widgets}]"#))
        };
        let web = r#"{"id":"a","title":"A","surface":"web"}"#;
        let good = r#"{"html":"index.html","css":"style.css","offers":[{"kind":"command","name":"open","version":1}],"uses":[{"provider":"local.y","kind":"event","name":"tick","version":2}]}"#;
        let parsed = parse_manifest(&api3(good, web)).unwrap();
        assert_eq!(parsed.api_version, 3);
        assert_eq!(error(&api3(good, "")), texts::SURFACE_INVALID);
        let bad_css = good.replace("style.css", "style.txt");
        assert_eq!(error(&api3(&bad_css, web)), texts::SURFACE_INVALID);
        let bad_version = good.replace(r#""version":2"#, r#""version":256"#);
        assert_eq!(error(&api3(&bad_version, web)), texts::SURFACE_INVALID);
        let duplicate = good.replace(
            r#""offers":[{"kind":"command","name":"open","version":1}]"#,
            r#""offers":[{"kind":"command","name":"open","version":1},{"kind":"command","name":"open","version":1}]"#,
        );
        assert_eq!(error(&api3(&duplicate, web)), texts::SURFACE_INVALID);
        let repeated = api3(good, web).replace(r#""name":"X""#, r#""name":"X","name":"Y""#);
        assert_eq!(error(&repeated), "Campo JSON duplicado.");
        // Templates.
        let templates = |list: &str| manifest(&format!(r#","compositionTemplates":{list}"#));
        assert_eq!(error(&templates("{}")), texts::TEMPLATES_INVALID);
        assert_eq!(error(&templates("[1,2,3,4,5]")), texts::TEMPLATES_INVALID);
        assert_eq!(
            error(&templates(r#"[{"id":"a"}]"#)),
            "Arquivo de composição inválido ou incompatível."
        );
        assert_eq!(
            error(&templates(r#"[{"id":"A","composition":{}}]"#)),
            texts::TEMPLATE_INVALID
        );
        assert_eq!(
            error(&templates(r#"[{"id":"a","composition":{},"x":1}]"#)),
            texts::TEMPLATE_INVALID
        );
    }

    #[test]
    fn package_paths() {
        assert!(package_path("entry.js") && package_path("src/a-b_c.js"));
        assert!(!package_path("") && !package_path("a//b") && !package_path(".hidden"));
        assert!(!package_path("a.") && !package_path("COM1.js") && !package_path("lpt9"));
        assert!(package_path("com10.js") && package_path("console.js"));
        assert!(!package_path(&"a".repeat(161)));
    }

    fn loaded() -> Inventory {
        let mut inventory = Inventory {
            developer_mode: true,
            entries: Vec::new(),
        };
        let pulse = COUNTER.replace("local.counter", "local.pulse").replace(
            r#"[{ "id": "counter", "title": "Contador do plugin", "surface": "declarative" }]"#,
            "[]",
        );
        inventory
            .add_external(&pulse, r"C:\p\pulse", "1:2:3/4:5:6")
            .unwrap();
        inventory
            .add_external(COUNTER, r"C:\p\counter", "1:2:9/4:5:6")
            .unwrap();
        inventory
    }

    #[test]
    fn the_inventory_round_trips_in_identity_order() {
        let mut inventory = loaded();
        assert_eq!(
            inventory
                .records()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            ["local.counter", "local.pulse"]
        );
        assert!(!inventory.record("local.counter").unwrap().enabled);
        inventory.set_enabled("local.counter", true).unwrap();
        let text = serialize_inventory(&inventory);
        let back = parse_inventory(&text).unwrap();
        assert_eq!(back, inventory);
        assert_eq!(serialize_inventory(&back), text);
        assert_eq!(
            inventory.add_external(COUNTER, r"C:\p\other", "x"),
            Err(texts::CONFLICT.to_owned())
        );
        inventory.developer_mode = false;
        assert_eq!(
            inventory.add_external(COUNTER, r"C:\p\other", "x"),
            Err(texts::REQUIRE_DEVELOPER.to_owned())
        );
    }

    #[test]
    fn corrupt_files_block_management_and_bad_records_become_cards() {
        for text in [
            "",
            "{",
            "[]",
            r#"{"kind":"geppio-plugins","version":2,"developerMode":false,"plugins":[]}"#,
            r#"{"kind":"other","version":1,"developerMode":false,"plugins":[]}"#,
            r#"{"kind":"geppio-plugins","version":1,"developerMode":0,"plugins":[]}"#,
            r#"{"kind":"geppio-plugins","version":1,"developerMode":false,"plugins":[],"x":1}"#,
            r#"{"kind":"geppio-plugins","version":1,"version":1,"developerMode":false,"plugins":[]}"#,
        ] {
            assert_eq!(
                parse_inventory(text),
                Err(texts::STATE_UNREADABLE.to_owned()),
                "{text}"
            );
        }
        let inventory = loaded();
        let text = serialize_inventory(&inventory);
        // A tampered manifest digest makes a card; the rest stays usable and the bytes stay.
        let tampered = text.replacen("Contador local", "Contador falso", 1);
        let read = parse_inventory(&tampered).unwrap();
        let view = read.view(&|_| Some(Check::Verified));
        assert_eq!(view.plugins.len(), 1);
        assert_eq!(view.errors, ["local.counter: Pacote ilegível ou inválido."]);
        assert_eq!(serialize_inventory(&read), tampered);
        // Removing the invalid record by identity.
        let mut read = read;
        read.remove("local.counter").unwrap();
        assert_eq!(read.entries.len(), 1);
        // Duplicate identities are unreadable.
        let dup = text.replace("local.pulse", "local.counter");
        assert!(parse_inventory(&dup).is_err());
        // A signed record is shown as an error card.
        let signed = r#"{"kind":"geppio-plugins","version":1,"developerMode":false,"plugins":[{"id":"local.s","source":"signed","enabled":false,"manifest":"{}","sha256":"x","widgets":[]}]}"#;
        let read = parse_inventory(signed).unwrap();
        assert_eq!(read.view(&|_| None).errors.len(), 1);
        // Oversized.
        assert!(parse_inventory(&" ".repeat(limits::STATE_BYTES + 1)).is_err());
    }

    #[test]
    fn folder_checks_pause_and_unavailable_texts() {
        let mut inventory = loaded();
        inventory.set_enabled("local.counter", true).unwrap();
        let record = inventory.record("local.counter").unwrap().clone();
        assert_eq!(
            check_folder(&record, Some("1:2:9/4:5:6"), Some(COUNTER.as_bytes())),
            Check::Verified
        );
        assert_eq!(
            check_folder(&record, Some("1:2:10/4:5:6"), Some(COUNTER.as_bytes())),
            Check::Unavailable,
            "a moved or replaced folder"
        );
        assert_eq!(check_folder(&record, None, None), Check::Unavailable);
        let changed = COUNTER.replace("1.0.0", "1.0.1");
        assert_eq!(
            check_folder(&record, Some("1:2:9/4:5:6"), Some(changed.as_bytes())),
            Check::Unavailable
        );
        let view = inventory.view(&|id| (id == "local.counter").then_some(Check::Verified));
        let counter = &view.plugins[0];
        assert!(counter.enabled && counter.unavailable.is_none());
        assert_eq!(view.plugins[1].unavailable, Some(texts::SOURCE_UNAVAILABLE));
        inventory.developer_mode = false;
        let view = inventory.view(&|_| Some(Check::Verified));
        assert!(!view.plugins[0].enabled && view.plugins[0].desired_enabled);
        assert_eq!(view.plugins[0].unavailable, Some(texts::PAUSED));
        assert_eq!(
            inventory.set_enabled("local.counter", true),
            Err(texts::REQUIRE_DEVELOPER.to_owned())
        );
        // Disabling stays allowed while paused (only enabling is checked).
        inventory.set_enabled("local.counter", false).unwrap();
    }

    #[test]
    fn reload_keeps_identity_and_history() {
        let mut inventory = loaded();
        let next = COUNTER.replace(
            r#"[{ "id": "counter", "title": "Contador do plugin", "surface": "declarative" }]"#,
            r#"[{ "id": "other", "title": "Outro", "surface": "declarative" }]"#,
        );
        inventory.reload("local.counter", &next).unwrap();
        let record = inventory.record("local.counter").unwrap();
        assert_eq!(record.widgets.len(), 2);
        let view = inventory.view(&|_| Some(Check::Verified));
        assert_eq!(view.plugins[0].recovery_widgets[0].id, "counter");
        assert_eq!(
            inventory.reload("local.counter", &next.replace("local.counter", "local.z")),
            Err(texts::RELOAD_SAME_ID.to_owned())
        );
        assert_eq!(
            inventory.reload("local.none", &next),
            Err(texts::RELOAD_EXTERNAL_ONLY.to_owned())
        );
        assert_eq!(
            inventory.reload("local.counter", "{"),
            Err(texts::MANIFEST_JSON.to_owned())
        );
        let back = parse_inventory(&serialize_inventory(&inventory)).unwrap();
        assert_eq!(back, inventory);
    }

    #[test]
    fn phases_move_through_the_expected_states() {
        let mut inventory = loaded();
        let checks = |_: &str| Some(Check::Verified);
        let mut phases = Phases::default();
        let steps = phases.sync(&inventory.view(&checks).plugins);
        assert_eq!(steps, Steps::default());
        let counter = phases.get("local.counter").unwrap();
        assert_eq!(
            (counter.status, counter.detail.as_str()),
            (Status::Disabled, texts::INSTALLED)
        );
        inventory.set_enabled("local.counter", true).unwrap();
        let plugins = inventory.view(&checks).plugins;
        let steps = phases.sync(&plugins);
        assert_eq!(steps.start, ["local.counter"]);
        assert_eq!(
            phases.get("local.counter").unwrap().status,
            Status::Starting
        );
        assert_eq!(
            phases.disabled_owners(&plugins),
            ["plugin:local.counter", "plugin:local.pulse"]
        );
        assert!(phases.activated("local.counter", true));
        let counter = phases.get("local.counter").unwrap();
        assert_eq!(counter.status, Status::Active);
        assert_eq!(counter.detail, texts::NOT_RUNNING);
        assert_eq!(phases.disabled_owners(&plugins), ["plugin:local.pulse"]);
        assert!(
            !phases.activated("local.counter", true),
            "only from Starting"
        );
        inventory.set_enabled("local.counter", false).unwrap();
        let steps = phases.sync(&inventory.view(&checks).plugins);
        assert_eq!(steps.stop, ["local.counter"]);
        assert_eq!(
            phases.get("local.counter").unwrap().status,
            Status::Stopping
        );
        assert!(phases.stopped("local.counter"));
        let counter = phases.get("local.counter").unwrap();
        assert_eq!(counter.status, Status::Disabled);
        assert_eq!(counter.events, [texts::NOT_RUNNING, texts::STOPPED]);
        // A failed check, then "Tentar novamente".
        inventory.set_enabled("local.counter", true).unwrap();
        phases.sync(&inventory.view(&checks).plugins);
        assert!(phases.activated("local.counter", false));
        assert_eq!(phases.get("local.counter").unwrap().status, Status::Error);
        assert!(phases.retry("local.counter"));
        assert_eq!(
            phases.get("local.counter").unwrap().status,
            Status::Starting
        );
        assert!(phases.activated("local.counter", true));
        // "Recarregar" of an active plugin starts it again; a disabled one does not.
        assert!(phases.restart("local.counter"));
        assert_eq!(
            phases.get("local.counter").unwrap().status,
            Status::Starting
        );
        assert!(!phases.restart("local.counter"), "not while starting");
        assert!(!phases.restart("local.pulse"), "not while disabled");
        assert!(phases.activated("local.counter", true));
        // Paused: Developer Mode off stops it and shows the paused text.
        inventory.developer_mode = false;
        let steps = phases.sync(&inventory.view(&checks).plugins);
        assert_eq!(steps.stop, ["local.counter"]);
        phases.stopped("local.counter");
        phases.sync(&inventory.view(&checks).plugins);
        assert_eq!(phases.get("local.counter").unwrap().detail, texts::PAUSED);
        // Removal forgets the phase.
        inventory.remove("local.counter").unwrap();
        phases.sync(&inventory.view(&checks).plugins);
        assert!(phases.get("local.counter").is_none());
        // Events stay bounded.
        let mut phase = Phase {
            status: Status::Active,
            detail: String::new(),
            events: Vec::new(),
        };
        for i in 0..20 {
            Phases::event(&mut phase, &i.to_string());
        }
        assert_eq!(phase.events.len(), limits::EVENTS);
        assert_eq!(phase.events[0], "12");
    }

    #[test]
    fn notifications_follow_the_inventory_diff() {
        let mut inventory = loaded();
        let checks = |_: &str| Some(Check::Verified);
        let before = inventory.view(&checks).plugins;
        let notices = inventory_notices(&[], &before);
        assert_eq!(notices.len(), 2);
        assert_eq!(notices[0].title, "Plugin instalado");
        inventory.set_enabled("local.counter", true).unwrap();
        let after = inventory.view(&checks).plugins;
        let notices = inventory_notices(&before, &after);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].title, "Plugin habilitado");
        assert_eq!(notices[0].name, "Contador local");
        inventory.remove("local.pulse").unwrap();
        let removed = inventory.view(&checks).plugins;
        assert_eq!(
            inventory_notices(&after, &removed)[0].title,
            "Plugin removido"
        );
        assert_eq!(failure_notice("X").message, "“{0}” precisa de atenção.");
    }

    #[test]
    fn templates_and_registry_entries() {
        let mut inventory = loaded();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plugins");
        let text = std::fs::read_to_string(root.join("composition-templates").join("plugin.json"))
            .unwrap();
        inventory.add_external(&text, r"C:\p\t", "c").unwrap();
        let view = inventory.view(&|_| Some(Check::Verified));
        assert_eq!(composition_templates(&view.plugins).len(), 1);
        inventory.developer_mode = false;
        let paused = inventory.view(&|_| Some(Check::Verified));
        assert!(composition_templates(&paused.plugins).is_empty());
        let entry = view.plugins[0].registry_entry();
        assert_eq!(entry.id, "local.composition-templates");
        let registry = crate::workbench::widget_registry(
            &view
                .plugins
                .iter()
                .map(Installed::registry_entry)
                .collect::<Vec<_>>(),
            false,
        );
        assert!(registry.has("plugin:local.counter:counter"));
    }
}
