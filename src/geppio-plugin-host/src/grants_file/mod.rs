//! The grants file, `plugin-grants.json` in the data folder: format `geppio-plugin-grants`,
//! version 1 (`docs/architecture/data.md`). It holds the grants the person gave until revoked
//! and the installations whose advanced mode is on; grants for once or for the session are
//! never stored. No plugin can read it: no method of the protocol names a file, and a
//! plugin's own data lives elsewhere.
//!
//! It is read by the strict rules of `geppio-format` (size, syntax, unique keys, depth, kind
//! and version, then exactly the fields of the version, read back to the same value), then
//! by its own checks, in order: the lists' lengths; each installation's publisher (the
//! reserved official one refused), plugin id and installation id, each installation id naming
//! one plugin; each capability grant's name (a capability of tier 1 to 3: a built-in,
//! reserved, never or unknown name is refused), its scope (present exactly when the
//! capability has one, by its grammar), its purpose (the display rules), its source (only
//! `person`; the reserved `assembly` and anything else refused) and times; each edge grant's
//! two installations (not the same plugin), endpoint kind, name and version, whether the
//! person approved it protected, purposes, source and times; no grant or mode twice; and no
//! advanced grant of a plugin whose advanced mode is off. Any refusal makes the whole file
//! unreadable: it is kept as it is and never written over ([`GrantsFile`]). A time later than
//! the moment of the load is brought back to it ([`decode`]).
//!
//! The file is written compact, its fields in a fixed order, so writing what was read gives
//! the same bytes; and nothing is written that this reader would refuse ([`GrantsFile::save`]
//! reads its own bytes first).

mod disk;
mod problems;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use geppio_format::{Format, Plain};
use geppio_plugin_api::scope::ScopeKind;
use geppio_plugin_api::{
    Capability, EndpointKey, EndpointKind, EndpointVersion, LocalText, Lookup, Name, PluginId,
    PluginRef, Publisher, Scope, Tier, capability, limits,
};
use serde::{Deserialize, Serialize};

pub use disk::GrantsFile;
pub use problems::{FileProblem, Problems, Reported};

use crate::error::{HostError, Invalid};
use crate::grant::{Edge, Grant, GrantId, GrantStore, Lifetime, MAX_ADVANCED, MAX_GRANTS};
use crate::grant::{Source, Subject};
use crate::identity::{Installation, InstallationId};
use crate::time::{MAX_MILLIS, Time};

/// The format: its kind, version and size limit (`geppio_fs::limits::PLUGIN_GRANTS`).
pub const FORMAT: Format = Format {
    kind: "geppio-plugin-grants",
    version: 1,
    max_bytes: geppio_fs::limits::PLUGIN_GRANTS,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRecord {
    kind: String,
    version: u32,
    advanced: Vec<InstallationRecord>,
    capabilities: Vec<CapabilityRecord>,
    edges: Vec<EdgeRecord>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallationRecord {
    publisher: String,
    id: String,
    installation: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TextRecord {
    en: String,
    #[serde(
        rename = "pt-BR",
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    pt_br: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CapabilityRecord {
    holder: InstallationRecord,
    name: String,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    scope: Option<Plain>,
    purpose: TextRecord,
    source: String,
    given: u64,
    used: u64,
    waiting: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct EdgeRecord {
    holder: InstallationRecord,
    provider: InstallationRecord,
    kind: String,
    name: String,
    version: u64,
    protected: bool,
    purpose: TextRecord,
    exposure_purpose: TextRecord,
    source: String,
    given: u64,
    used: u64,
    waiting: bool,
}

/// The file's text for what `store` keeps until revoked.
pub fn encode(store: &GrantStore) -> Result<String, HostError> {
    let stored = || store.grants().filter(|grant| grant.lifetime().stored());
    let mut capabilities = Vec::new();
    let mut edges = Vec::new();
    for grant in stored() {
        match grant.subject() {
            Subject::Capability(capability) => capabilities.push(CapabilityRecord {
                holder: installation_record(grant.holder()),
                name: capability.name().to_owned(),
                scope: match grant.scope() {
                    Some(scope) => {
                        Some(Plain::from_host_value(scope.to_json()).map_err(HostError::Format)?)
                    }
                    None => None,
                },
                purpose: text_record(grant.purpose()),
                source: grant.source().name().to_owned(),
                given: grant.given().millis(),
                used: grant.used().millis(),
                waiting: grant.waiting(),
            }),
            Subject::Edge(edge) => edges.push(EdgeRecord {
                holder: installation_record(grant.holder()),
                provider: installation_record(&edge.provider),
                kind: edge.key.kind.name().to_owned(),
                name: edge.key.name.as_str().to_owned(),
                version: u64::from(edge.key.version.get()),
                protected: grant.approved_protected(),
                purpose: text_record(grant.purpose()),
                exposure_purpose: grant
                    .exposure_purpose()
                    .map(text_record)
                    .ok_or(HostError::Invalid(Invalid::Purpose))?,
                source: grant.source().name().to_owned(),
                given: grant.given().millis(),
                used: grant.used().millis(),
                waiting: grant.waiting(),
            }),
        }
    }
    let record = FileRecord {
        kind: FORMAT.kind.to_owned(),
        version: FORMAT.version,
        advanced: store.advanced_modes().map(installation_record).collect(),
        capabilities,
        edges,
    };
    geppio_format::write(&record).map_err(HostError::Format)
}

/// The store the file's `bytes` hold, read at `now` (see the module documentation for the
/// checks): a `given` or `used` later than `now` is brought back to `now`.
pub fn decode(bytes: &[u8], now: Time) -> Result<GrantStore, HostError> {
    let mut store = read(bytes)?;
    store.clamp_times(now);
    Ok(store)
}

/// The store `bytes` hold, every check made, its times as written.
fn read(bytes: &[u8]) -> Result<GrantStore, HostError> {
    let text = core::str::from_utf8(bytes).map_err(|_| {
        HostError::Format(geppio_format::FormatError::Malformed(
            "not UTF-8".to_owned(),
        ))
    })?;
    let record: FileRecord = geppio_format::read(text, &FORMAT).map_err(HostError::Format)?;
    check(record).map_err(HostError::Invalid)
}

fn check(record: FileRecord) -> Result<GrantStore, Invalid> {
    if record.advanced.len() > MAX_ADVANCED
        || record.capabilities.len().saturating_add(record.edges.len()) > MAX_GRANTS
    {
        return Err(Invalid::TooMany);
    }
    let mut known = Known::default();
    let mut advanced = BTreeSet::new();
    for each in &record.advanced {
        if !advanced.insert(known.installation(each)?) {
            return Err(Invalid::Duplicate);
        }
    }
    let mut grants = Grants::default();
    for each in &record.capabilities {
        let holder = known.installation(&each.holder)?;
        let capability = granted_capability(&each.name)?;
        if capability.tier() == Tier::Advanced && !advanced.contains(&holder) {
            return Err(Invalid::AdvancedOff);
        }
        grants.push(Read {
            scope: scope(capability, each.scope.as_ref())?,
            holder,
            subject: Subject::Capability(capability),
            purpose: &each.purpose,
            exposure: None,
            protected: false,
            source: &each.source,
            given: each.given,
            used: each.used,
            waiting: each.waiting,
        })?;
    }
    for each in &record.edges {
        let holder = known.installation(&each.holder)?;
        let provider = known.installation(&each.provider)?;
        if holder.id() == provider.id() || holder.plugin().id == provider.plugin().id {
            return Err(Invalid::SelfEdge);
        }
        let key = endpoint(&each.kind, &each.name, each.version)?;
        grants.push(Read {
            holder,
            subject: Subject::Edge(Edge { provider, key }),
            scope: None,
            purpose: &each.purpose,
            exposure: Some(&each.exposure_purpose),
            protected: each.protected,
            source: &each.source,
            given: each.given,
            used: each.used,
            waiting: each.waiting,
        })?;
    }
    Ok(GrantStore::restore(advanced, grants.list))
}

/// The installations read so far: each installation id names one plugin.
#[derive(Default)]
struct Known(BTreeMap<InstallationId, PluginRef>);

impl Known {
    fn installation(&mut self, record: &InstallationRecord) -> Result<Installation, Invalid> {
        let publisher = Publisher::parse(&record.publisher).map_err(|_| Invalid::Publisher)?;
        let id = PluginId::parse(&record.id).map_err(|_| Invalid::PluginId)?;
        let installation =
            InstallationId::parse(&record.installation).map_err(|_| Invalid::InstallationId)?;
        let plugin = PluginRef { publisher, id };
        match self.0.get(&installation) {
            Some(known) if *known != plugin => return Err(Invalid::InstallationId),
            Some(_) => {}
            None => {
                self.0.insert(installation, plugin.clone());
            }
        }
        Ok(Installation::new(plugin, installation))
    }
}

/// A capability a grant may hold: one of this build's, of tier 1 to 3.
fn granted_capability(name: &str) -> Result<Capability, Invalid> {
    match capability::lookup(name) {
        Lookup::Known(capability) if !capability.implicit() => Ok(capability),
        _ => Err(Invalid::Capability),
    }
}

fn scope(capability: Capability, value: Option<&Plain>) -> Result<Option<Scope>, Invalid> {
    match (capability.scope_kind(), value) {
        (ScopeKind::None, None) => Ok(None),
        (ScopeKind::None, Some(_)) | (_, None) => Err(Invalid::Scope),
        (kind, Some(value)) => Scope::parse(kind, value)
            .map(Some)
            .map_err(|_| Invalid::Scope),
    }
}

fn endpoint(kind: &str, name: &str, version: u64) -> Result<EndpointKey, Invalid> {
    let kind = match EndpointKind::lookup(kind) {
        geppio_plugin_api::endpoint::KindLookup::Known(kind) => kind,
        _ => return Err(Invalid::Endpoint),
    };
    let name = Name::parse_endpoint(name).map_err(|_| Invalid::Endpoint)?;
    let version = EndpointVersion::new(version).map_err(|_| Invalid::Endpoint)?;
    Ok(EndpointKey {
        kind,
        name,
        version,
    })
}

fn purpose(record: &TextRecord) -> Result<LocalText, Invalid> {
    LocalText::new(
        record.en.clone(),
        record.pt_br.clone(),
        limits::PURPOSE_UNITS,
    )
    .map_err(|_| Invalid::Purpose)
}

fn time(millis: u64) -> Result<Time, Invalid> {
    if millis > MAX_MILLIS {
        return Err(Invalid::Time);
    }
    Ok(Time::from_millis(millis))
}

/// A grant as the file holds it, its holder, subject and scope already checked.
struct Read<'a> {
    holder: Installation,
    subject: Subject,
    scope: Option<Scope>,
    purpose: &'a TextRecord,
    exposure: Option<&'a TextRecord>,
    protected: bool,
    source: &'a str,
    given: u64,
    used: u64,
    waiting: bool,
}

/// The grants read so far.
#[derive(Default)]
struct Grants {
    list: Vec<Grant>,
    seen: HashSet<(Installation, Subject)>,
}

impl Grants {
    /// Adds a grant, refusing a second one for the same holder and subject.
    fn push(&mut self, read: Read<'_>) -> Result<(), Invalid> {
        if !self
            .seen
            .insert((read.holder.clone(), read.subject.clone()))
        {
            return Err(Invalid::Duplicate);
        }
        let source = match read.source {
            "person" => Source::Person,
            _ => return Err(Invalid::Source),
        };
        let used = time(read.used)?;
        self.list.push(Grant {
            id: GrantId::UNSET,
            holder: read.holder,
            subject: read.subject,
            scope: read.scope,
            purpose: purpose(read.purpose)?,
            exposure: read.exposure.map(purpose).transpose()?,
            protected: read.protected,
            lifetime: Lifetime::UntilRevoked,
            source,
            given: time(read.given)?,
            used,
            noted: used,
            waiting: read.waiting,
        });
        Ok(())
    }
}

fn installation_record(installation: &Installation) -> InstallationRecord {
    InstallationRecord {
        publisher: installation.plugin().publisher.to_string(),
        id: installation.plugin().id.as_str().to_owned(),
        installation: installation.id().to_string(),
    }
}

fn text_record(text: &LocalText) -> TextRecord {
    TextRecord {
        en: text.en().to_owned(),
        pt_br: text.pt_br().map(str::to_owned),
    }
}

#[cfg(test)]
pub(crate) mod disk_tests;
#[cfg(test)]
mod tests;
