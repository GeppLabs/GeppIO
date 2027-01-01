//! The manifest, `geppio-plugin.json`, version 1. Read in this order, stopping at the first
//! problem, each at a JSON pointer:
//!
//! 1. at most [`MANIFEST_BYTES`](crate::limits::MANIFEST_BYTES) (`TooLarge`); one leading
//!    byte-order mark skipped; UTF-8 (`Malformed`);
//! 2. the syntax: one JSON object, no repeated key (escapes decoded), at most 64 levels
//!    (`DuplicateKey`, `TooDeep`, `Malformed`);
//! 3. the envelope: `kind` is `geppio-plugin` (`WrongKind`), `version` is 1
//!    (`UnsupportedVersion`);
//! 4. `api`: its grammar (`Grammar`), its major equal to `version` (`UnsupportedVersion`), its
//!    minor at most the host's (`ApiTooNew`), before the record, so an older host always
//!    reports `ApiTooNew`;
//! 5. the top-level fields no plugin may write ([`NEVER_FIELDS`], `Never`) or that are reserved
//!    at the declared minor ([`RESERVED_FIELDS`], and [`ONCE_RESERVED`] below the minor that
//!    defined them, `Reserved`), at the field (the first of them in the bytes' order of their
//!    names), then a field newer than the declared minor (`NotInApi`), then the reserved
//!    members inside `contributes` ([`crate::contribute`], `Reserved`), each at its place;
//! 6. the typed record: exactly its fields, each of its type, read back to the same value
//!    (`Malformed`);
//! 7. each field in a fixed order (`id`, `name` (its display rules, then no text naming the
//!    host: `Reserved`), `pluginVersion`, `entry`, `activation`, `capabilities`, `exposes`,
//!    `consumes`, `texts`, `contributes`), a list's length before its items; then the
//!    checks across items: one declaration per capability, one exposure per endpoint, one
//!    kind per exposed name, no consumption of the plugin's own id, one consumption per
//!    endpoint and one kind per consumed name; one contribution per name, the capability of
//!    each kind of contribution declared (`CapabilityMissing`), and texts when there is a
//!    contribution (`TextMissing`).
//!
//! Every field but `texts` and `contributes` is required. A member that may be missing is
//! never `null` and has no default: missing means there is none, and the canonical form
//! leaves out what is missing or empty. No check depends on the order of an object's members.
//!
//! The files a manifest names ([`Manifest::files`]) are not read here: [`Texts`] reads the text
//! tables and [`Tree::parse_file`](crate::Tree::parse_file) the views.
//!
//! The size and depth limits of steps 1 and 2 belong to the major version, not to a minor:
//! they are checked before the API level is read, so a later minor cannot raise them; only a
//! new major (a new manifest `version`) can.

mod check;
mod diff;
mod record;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

pub(crate) use check::{at, grammar, length, text};
pub use diff::{Diff, Item, diff};
pub(crate) use record::TextV1;

use crate::MANIFEST_FORMAT;
use crate::capability::Capability;
use crate::contribute::{self, Contributions, Shown};
use crate::endpoint::{Consumption, EndpointKey, Exposure};
use crate::error::{ApiError, ManifestProblem, Pointer};
use crate::file;
use crate::id::{DataPath, EntryPath, PluginId, PluginRef, SurfaceName};
use crate::level::{ApiLevel, PluginVersion};
use crate::pinned::Pinned;
use crate::scope::{Program, ProgramName, Scope, ScopeView};
use crate::table::{TextFiles, Texts};
use crate::text::LocalText;
use record::{Canonical, CanonicalConsumption, CanonicalDeclaration, CanonicalExposure};

/// Top-level fields a later minor will define, refused as `Reserved`: a plugin's
/// description, icon, settings and apps, and the marker of the internal API class.
pub const RESERVED_FIELDS: &[&str] = &["apps", "description", "icon", "internal", "settings"];

/// Fields of [`FIELDS`] that were reserved before the minor that defined them. In a manifest
/// of an earlier minor they are still `Reserved`, as a host of that minor answers; `NotInApi`
/// is for a field never reserved, which that host does not know.
pub const ONCE_RESERVED: &[&str] = &["contributes", "texts"];

/// Top-level fields no plugin manifest may ever hold, refused as `Never`: every spelling of a
/// distribution level, which the assembly decides and a plugin never claims.
pub const NEVER_FIELDS: &[&str] = &[
    "essential",
    "included",
    "installable",
    "level",
    "uninstallable",
];

/// The fields of version 1, each with the minor that introduced it.
pub const FIELDS: &[(&str, u16)] = &[
    ("kind", 0),
    ("version", 0),
    ("api", 0),
    ("id", 0),
    ("name", 0),
    ("pluginVersion", 0),
    ("entry", 0),
    ("activation", 0),
    ("capabilities", 0),
    ("exposes", 0),
    ("consumes", 0),
    ("texts", 1),
    ("contributes", 1),
];

/// When the host creates an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Activation {
    /// `onDemand`: when something targets it (a call, an event it consumes, a timer it set).
    OnDemand,
    /// `startup`: also when the application starts with the plugin enabled.
    Startup,
}

impl Activation {
    /// Its name in a manifest.
    pub fn name(self) -> &'static str {
        match self {
            Activation::OnDemand => "onDemand",
            Activation::Startup => "startup",
        }
    }
}

/// A capability a manifest declares: with its scope when the capability has one, and why the
/// plugin needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub(crate) capability: Capability,
    pub(crate) scope: Option<Scope>,
    pub(crate) purpose: LocalText,
}

impl Declaration {
    /// The capability.
    pub fn capability(&self) -> Capability {
        self.capability
    }

    /// Its scope, for a capability with a scope grammar.
    pub fn scope(&self) -> Option<&Scope> {
        self.scope.as_ref()
    }

    /// Why the plugin needs it.
    pub fn purpose(&self) -> &LocalText {
        &self.purpose
    }
}

/// A checked manifest. Only [`parse`], [`parse_at`] and [`parse_pinned`] build one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub(crate) level: ApiLevel,
    pub(crate) id: PluginId,
    pub(crate) name: LocalText,
    pub(crate) version: PluginVersion,
    pub(crate) entry: EntryPath,
    pub(crate) activation: Activation,
    pub(crate) declarations: Vec<Declaration>,
    pub(crate) exposures: Vec<Exposure>,
    pub(crate) consumptions: Vec<Consumption>,
    pub(crate) texts: Option<TextFiles>,
    pub(crate) contributions: Contributions,
}

impl Manifest {
    /// The plugin's id.
    pub fn id(&self) -> &PluginId {
        &self.id
    }

    /// The API level it is written for.
    pub fn level(&self) -> ApiLevel {
        self.level
    }

    /// Its name.
    pub fn name(&self) -> &LocalText {
        &self.name
    }

    /// Its version.
    pub fn plugin_version(&self) -> PluginVersion {
        self.version
    }

    /// Its entry file.
    pub fn entry(&self) -> &EntryPath {
        &self.entry
    }

    /// When the host creates an instance.
    pub fn activation(&self) -> Activation {
        self.activation
    }

    /// The capabilities it declares, in its order.
    pub fn declarations(&self) -> &[Declaration] {
        &self.declarations
    }

    /// The endpoints it offers, in its order.
    pub fn exposures(&self) -> &[Exposure] {
        &self.exposures
    }

    /// The endpoints of other plugins it uses, in its order.
    pub fn consumptions(&self) -> &[Consumption] {
        &self.consumptions
    }

    /// The files of its text tables, if it has any.
    pub fn texts(&self) -> Option<&TextFiles> {
        self.texts.as_ref()
    }

    /// What it adds to the interface.
    pub fn contributions(&self) -> &Contributions {
        &self.contributions
    }

    /// Every data file it names, each once: the text tables, then the views. With the manifest
    /// and the entry file, these are all the files a plugin's folder is read for.
    pub fn files(&self) -> Vec<&DataPath> {
        let tables = self.texts.iter().flat_map(|t| [Some(t.en()), t.pt_br()]);
        let mut files = Vec::new();
        for path in tables.flatten().chain(self.contributions.views()) {
            if !files.contains(&path) {
                files.push(path);
            }
        }
        files
    }

    /// The texts of its contributions as the host's own screens show them, by the name of the
    /// contribution, from `texts`, which must be the tables this manifest names: nothing here
    /// can tell another plugin's. Checked against the display rules here and nowhere else: a
    /// title and a status text within [`NAME_UNITS`](crate::limits::NAME_UNITS) that never name
    /// the host, a description within [`PURPOSE_UNITS`](crate::limits::PURPOSE_UNITS).
    ///
    /// Whoever accepts a plugin calls this too: a manifest and tables that each read may still
    /// break these rules together.
    pub fn shown(&self, texts: &Texts) -> Result<BTreeMap<SurfaceName, Shown>, ApiError> {
        contribute::shown(&self.contributions, texts)
    }

    /// The declaration of `capability`, if it declares it.
    pub fn declaration(&self, capability: Capability) -> Option<&Declaration> {
        self.declarations
            .iter()
            .find(|declaration| declaration.capability == capability)
    }

    /// The programs it asks for, in its order: the scope of `programs.run`.
    pub fn programs(&self) -> &[Program] {
        let declared = self.declaration(Capability::ProgramsRun);
        match declared.and_then(Declaration::scope).map(Scope::view) {
            Some(ScopeView::Programs(programs)) => programs,
            _ => &[],
        }
    }

    /// The program `name`, if it asks for it.
    pub fn program(&self, name: &ProgramName) -> Option<&Program> {
        self.programs().iter().find(|one| one.name() == name)
    }

    /// The exposure of `key`, if it offers it.
    pub fn exposure(&self, key: &EndpointKey) -> Option<&Exposure> {
        self.exposures.iter().find(|exposure| exposure.key == *key)
    }

    /// The consumption of `key` of `provider`, if it declares it.
    pub fn consumption(&self, provider: &PluginRef, key: &EndpointKey) -> Option<&Consumption> {
        self.consumptions
            .iter()
            .find(|c| c.provider == *provider && c.key == *key)
    }

    /// Its canonical text: the fields in the record's order, compact, the texts and scopes as
    /// checked. Reading it gives an equal manifest. The recorded results take it. It names the
    /// plugin's files and says nothing of what they hold, so the hash of an installation record
    /// is to take it with the bytes of the entry file and of every file of [`Manifest::files`].
    pub fn canonical_json(&self) -> String {
        let canonical = Canonical {
            kind: MANIFEST_FORMAT.kind,
            version: MANIFEST_FORMAT.version,
            api: self.level,
            id: &self.id,
            name: &self.name,
            plugin_version: self.version,
            entry: &self.entry,
            activation: self.activation.name(),
            capabilities: self
                .declarations
                .iter()
                .map(|d| CanonicalDeclaration {
                    name: d.capability.name(),
                    scope: d.scope.as_ref(),
                    purpose: &d.purpose,
                })
                .collect(),
            exposes: self.exposures.iter().map(CanonicalExposure::of).collect(),
            consumes: self
                .consumptions
                .iter()
                .map(|c| CanonicalConsumption {
                    provider: &c.provider,
                    kind: c.key.kind,
                    name: c.key.name.as_str(),
                    version: c.key.version,
                    purpose: &c.purpose,
                })
                .collect(),
            texts: self.texts.as_ref(),
            contributes: (!self.contributions.is_empty()).then_some(&self.contributions),
        };
        // A manifest holds no number that is not finite, so writing it cannot fail.
        geppio_format::write(&canonical).unwrap_or_default()
    }
}

/// Reads a manifest at the level this build implements.
pub fn parse(bytes: &[u8]) -> Result<Manifest, ApiError> {
    parse_at(bytes, ApiLevel::CURRENT)
}

/// Reads the manifest of a plugin of `table`, GeppIO's own, at the level this build implements.
/// It may have what stays `Reserved` in every other manifest: an id that starts with `gepplabs`, a
/// name that names GeppIO and a capability only those plugins may ask for
/// ([`Capability::pinned_only`]). An id that is not in the table is `Reserved`.
///
/// For a manifest that came with GeppIO. The one of a folder or a package is read with [`parse`],
/// whatever it says of itself.
pub fn parse_pinned(bytes: &[u8], table: Pinned) -> Result<Manifest, ApiError> {
    read(bytes, ApiLevel::CURRENT, Some(table))
}

/// Reads a manifest for a host that implements `host` (a level of major 1).
pub fn parse_at(bytes: &[u8], host: ApiLevel) -> Result<Manifest, ApiError> {
    read(bytes, host, None)
}

fn read(bytes: &[u8], host: ApiLevel, table: Option<Pinned>) -> Result<Manifest, ApiError> {
    let document =
        file::value(bytes, &MANIFEST_FORMAT).map_err(|problem| at(Pointer::root(), problem))?;
    let value = document.value();
    let level = check::level(value, host)?;
    check::fields_present(value, level)?;
    if let Some(contributes) = value.get("contributes") {
        contribute::reserved(contributes)?;
    }
    let record = geppio_format::read_record(&document)
        .map_err(|_| at(Pointer::root(), ManifestProblem::Malformed))?;
    check::manifest(record, level, table)
}

#[cfg(test)]
mod pinned_tests;
#[cfg(test)]
mod tests;
