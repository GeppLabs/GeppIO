//! The grants file, `plugin-grants.json` in the data folder: format `geppio-plugin-grants`,
//! version 2 (`docs/architecture/data.md`). It holds the grants the person gave until revoked
//! and the installations whose advanced mode is on; grants for once or for the session are
//! never stored. Version 1 had no programs and no folders and is not read: no plugin was ever
//! installed with it. No plugin can read it: no method of the protocol names a file, and a
//! plugin's own data lives elsewhere.
//!
//! It is read by the strict rules of `geppio-format` (size, syntax, unique keys, depth, kind
//! and version, then exactly the fields of the version, read back to the same value), then
//! by its own checks, in order: the lists' lengths; each installation's publisher (the
//! official one only with an id of GeppIO's own table), plugin id and installation id, each
//! installation id naming one plugin; each capability grant's name (a capability of tier 1 to 3
//! that is allowed as a whole: a built-in, reserved, never or unknown name is refused), its scope
//! (present exactly when the capability has one, by its grammar), its purpose (the display rules),
//! its source (only `person`; the reserved `assembly` and anything else refused) and times; each
//! edge grant's two installations (not the same plugin), endpoint kind, name and version, whether
//! the person approved it protected, purposes, source and times; each program's and each folder's
//! holder (an official plugin), what was asked for and what was found; no grant or mode twice; and
//! no advanced grant of a plugin whose advanced mode is off. Any refusal makes the whole file
//! unreadable: it is kept as it is and never written over ([`GrantsFile`]). One thing takes only
//! its own entry away: a program with a variable that is refused now, since that list grows; the
//! person is asked about that program again. A time later than the moment of the load is brought
//! back to it ([`decode`]).
//!
//! The file is written compact, its fields in a fixed order, so writing what was read gives
//! the same bytes, but for an entry left out; and nothing is written that this reader would
//! refuse ([`GrantsFile::save`] reads its own bytes first).

mod disk;
mod problems;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use geppio_format::{Format, FormatError, Plain};
use geppio_plugin_api::id::RESERVED_PUBLISHER;
use geppio_plugin_api::scope::ScopeKind;
use geppio_plugin_api::{
    ApiError, Capability, EndpointKey, EndpointKind, EndpointVersion, Fingerprint, LocalText,
    Lookup, ManifestProblem, Name, Pinned, PluginId, PluginRef, Program, Publisher, Scope, Tier,
    capability, limits,
};
use serde::{Deserialize, Serialize};

pub use disk::GrantsFile;
pub use problems::{FileProblem, Problems, Reported};

use crate::error::{HostError, Invalid};
use crate::grant::{Edge, Grant, GrantId, GrantStore, Lifetime, Source, Subject};
use crate::grant::{Folder, Found, FoundFile, Part, Shape, Signer, Thing, number};
use crate::grant::{MAX_ADVANCED, MAX_FOLDERS, MAX_GRANTS, MAX_PROGRAMS};
use crate::identity::{Installation, InstallationId};
use crate::time::{MAX_MILLIS, Time};

/// The format: its kind, version and size limit (`geppio_fs::limits::PLUGIN_GRANTS`).
pub const FORMAT: Format = Format {
    kind: "geppio-plugin-grants",
    version: 2,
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
    programs: Vec<ProgramRecord>,
    folders: Vec<FolderRecord>,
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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgramRecord {
    holder: InstallationRecord,
    /// As a manifest writes it: the name, the purpose and the variables.
    program: Plain,
    path: String,
    shape: String,
    files: Vec<FoundRecord>,
    given: u64,
    used: u64,
    waiting: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FoundRecord {
    part: String,
    path: String,
    identity: String,
    size: u64,
    /// In decimal: more than a number of JSON holds to the unit.
    changed: String,
    sha256: String,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    signer: Option<SignerRecord>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerRecord {
    name: String,
    subject: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderRecord {
    holder: InstallationRecord,
    name: String,
    purpose: TextRecord,
    path: String,
    identity: String,
    files: Vec<String>,
    depth: u8,
    given: u64,
    used: u64,
    waiting: bool,
}

/// The file's text for what `store` keeps until revoked.
pub fn encode(store: &GrantStore) -> Result<String, HostError> {
    let stored = || store.grants().filter(|grant| grant.lifetime().stored());
    let mut capabilities = Vec::new();
    let mut edges = Vec::new();
    let (mut programs, mut folders) = (Vec::new(), Vec::new());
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
            Subject::Program(_) => {
                let (program, found) = grant
                    .program()
                    .ok_or(HostError::Invalid(Invalid::Program))?;
                programs.push(ProgramRecord {
                    holder: installation_record(grant.holder()),
                    program: Plain::from_host_value(program.to_json())
                        .map_err(HostError::Format)?,
                    path: found.path().to_owned(),
                    shape: found.shape().name().to_owned(),
                    files: found.files().iter().map(found_record).collect(),
                    given: grant.given().millis(),
                    used: grant.used().millis(),
                    waiting: grant.waiting(),
                });
            }
            Subject::Folder(name) => {
                let folder = grant.folder().ok_or(HostError::Invalid(Invalid::Found))?;
                folders.push(FolderRecord {
                    holder: installation_record(grant.holder()),
                    name: name.as_str().to_owned(),
                    purpose: text_record(grant.purpose()),
                    path: folder.path().to_owned(),
                    identity: folder.identity().to_owned(),
                    files: folder.files().to_vec(),
                    depth: folder.depth(),
                    given: grant.given().millis(),
                    used: grant.used().millis(),
                    waiting: grant.waiting(),
                });
            }
        }
    }
    let record = FileRecord {
        kind: FORMAT.kind.to_owned(),
        version: FORMAT.version,
        advanced: store.advanced_modes().map(installation_record).collect(),
        capabilities,
        edges,
        programs,
        folders,
    };
    geppio_format::write(&record).map_err(HostError::Format)
}

/// The store the file's `bytes` hold, read at `now` (see the module documentation for the
/// checks), `table` saying which plugins are official: a `given` or `used` later than `now` is
/// brought back to `now`.
pub fn decode(bytes: &[u8], table: Pinned, now: Time) -> Result<GrantStore, HostError> {
    let mut store = read(bytes, table)?;
    store.clamp_times(now);
    Ok(store)
}

/// The store `bytes` hold, every check made, its times as written.
fn read(bytes: &[u8], table: Pinned) -> Result<GrantStore, HostError> {
    // Without the reader's description, which can quote the file: a path, or a name.
    let malformed = || HostError::Format(FormatError::Malformed(String::new()));
    let text = core::str::from_utf8(bytes).map_err(|_| malformed())?;
    let record: FileRecord = geppio_format::read(text, &FORMAT).map_err(|error| match error {
        FormatError::Malformed(_) => malformed(),
        other => HostError::Format(other),
    })?;
    check(record, table).map_err(HostError::Invalid)
}

fn check(record: FileRecord, table: Pinned) -> Result<GrantStore, Invalid> {
    if record.advanced.len() > MAX_ADVANCED
        || record.capabilities.len().saturating_add(record.edges.len()) > MAX_GRANTS
        || record.programs.len() > MAX_PROGRAMS
        || record.folders.len() > MAX_FOLDERS
    {
        return Err(Invalid::TooMany);
    }
    let mut known = Known {
        table,
        plugins: BTreeMap::new(),
    };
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
            thing: None,
            purpose: purpose(&each.purpose)?,
            exposure: None,
            protected: false,
            source: source(&each.source)?,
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
            thing: None,
            purpose: purpose(&each.purpose)?,
            exposure: Some(purpose(&each.exposure_purpose)?),
            protected: each.protected,
            source: source(&each.source)?,
            given: each.given,
            used: each.used,
            waiting: each.waiting,
        })?;
    }
    let mut one = |holder, subject, thing, purpose, (given, used, waiting)| {
        if !advanced.contains(&holder) {
            return Err(Invalid::AdvancedOff);
        }
        grants.push(Read {
            holder,
            subject,
            scope: None,
            thing: Some(Box::new(thing)),
            purpose,
            exposure: None,
            protected: false,
            source: Source::Person,
            given,
            used,
            waiting,
        })
    };
    let mut left_out = false;
    for each in &record.programs {
        let holder = known.official(&each.holder)?;
        let found = read_found(each)?;
        let program = match Program::parse(&each.program) {
            // Of a program, only a variable is reserved.
            Err(ApiError::Manifest {
                problem: ManifestProblem::Reserved,
                ..
            }) => {
                left_out = true;
                continue;
            }
            program => program.map_err(|_| Invalid::Program)?,
        };
        one(
            holder,
            Subject::Program(program.name().clone()),
            Thing::Program(program.clone(), found),
            program.purpose().clone(),
            (each.given, each.used, each.waiting),
        )?;
    }
    for each in &record.folders {
        let holder = known.official(&each.holder)?;
        let name = Name::parse(&each.name).map_err(|_| Invalid::Found)?;
        let (path, identity) = (each.path.clone(), each.identity.clone());
        one(
            holder,
            Subject::Folder(name),
            Thing::Folder(Folder::new(path, identity, each.files.clone(), each.depth)?),
            purpose(&each.purpose)?,
            (each.given, each.used, each.waiting),
        )?;
    }
    let mut store = GrantStore::restore(advanced, grants.list);
    if left_out {
        store.changed();
    }
    Ok(store)
}

/// What was found for a program, as its entry has it.
fn read_found(record: &ProgramRecord) -> Result<Found, Invalid> {
    let hash = |text: &str| Fingerprint::parse(text).ok();
    let file = |one: &FoundRecord| {
        let signer = match &one.signer {
            Some(by) => Some(Signer {
                name: by.name.clone(),
                subject: hash(&by.subject)?,
            }),
            None => None,
        };
        Some(FoundFile {
            part: Part::ALL.into_iter().find(|p| p.name() == one.part)?,
            path: one.path.clone(),
            identity: one.identity.clone(),
            size: one.size,
            changed: number(&one.changed)?,
            sha256: hash(&one.sha256)?,
            signer,
        })
    };
    let shape = Shape::ALL.into_iter().find(|s| s.name() == record.shape);
    let files: Option<Vec<FoundFile>> = record.files.iter().map(file).collect();
    let (Some(shape), Some(files)) = (shape, files) else {
        return Err(Invalid::Found);
    };
    Found::new(record.path.clone(), shape, files)
}

fn found_record(file: &FoundFile) -> FoundRecord {
    FoundRecord {
        part: file.part.name().to_owned(),
        path: file.path.clone(),
        identity: file.identity.clone(),
        size: file.size,
        changed: file.changed.to_string(),
        sha256: file.sha256.to_string(),
        signer: file.signer.as_ref().map(|by| SignerRecord {
            name: by.name.clone(),
            subject: by.subject.to_string(),
        }),
    }
}

/// The installations read so far: each installation id names one plugin.
struct Known {
    table: Pinned,
    plugins: BTreeMap<InstallationId, PluginRef>,
}

impl Known {
    /// The installation of a plugin that may ask for programs and folders.
    fn official(&mut self, record: &InstallationRecord) -> Result<Installation, Invalid> {
        let holder = self.installation(record)?;
        if holder.plugin().publisher.is_official() {
            Ok(holder)
        } else {
            Err(Invalid::Publisher)
        }
    }

    fn installation(&mut self, record: &InstallationRecord) -> Result<Installation, Invalid> {
        let plugin = if record.publisher == RESERVED_PUBLISHER {
            self.table
                .plugin(&record.id)
                .map_err(|_| Invalid::Publisher)?
        } else {
            PluginRef {
                publisher: Publisher::parse(&record.publisher).map_err(|_| Invalid::Publisher)?,
                id: PluginId::parse(&record.id).map_err(|_| Invalid::PluginId)?,
            }
        };
        let installation =
            InstallationId::parse(&record.installation).map_err(|_| Invalid::InstallationId)?;
        match self.plugins.get(&installation) {
            Some(known) if *known != plugin => return Err(Invalid::InstallationId),
            Some(_) => {}
            None => {
                self.plugins.insert(installation, plugin.clone());
            }
        }
        Ok(Installation::new(plugin, installation))
    }
}

/// A capability a grant may hold: one of this build's, of tier 1 to 3, allowed as a whole.
fn granted_capability(name: &str) -> Result<Capability, Invalid> {
    match capability::lookup(name) {
        Lookup::Known(one) if !one.implicit() && !one.one_by_one() => Ok(one),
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

fn source(name: &str) -> Result<Source, Invalid> {
    match name {
        "person" => Ok(Source::Person),
        _ => Err(Invalid::Source),
    }
}

fn time(millis: u64) -> Result<Time, Invalid> {
    if millis > MAX_MILLIS {
        return Err(Invalid::Time);
    }
    Ok(Time::from_millis(millis))
}

/// A grant as the file holds it, all but its times already checked.
struct Read {
    holder: Installation,
    subject: Subject,
    scope: Option<Scope>,
    thing: Option<Box<Thing>>,
    purpose: LocalText,
    exposure: Option<LocalText>,
    protected: bool,
    source: Source,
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
    fn push(&mut self, read: Read) -> Result<(), Invalid> {
        if !self
            .seen
            .insert((read.holder.clone(), read.subject.clone()))
        {
            return Err(Invalid::Duplicate);
        }
        let used = time(read.used)?;
        self.list.push(Grant {
            id: GrantId::UNSET,
            holder: read.holder,
            subject: read.subject,
            scope: read.scope,
            thing: read.thing,
            purpose: read.purpose,
            exposure: read.exposure,
            protected: read.protected,
            lifetime: Lifetime::UntilRevoked,
            source: read.source,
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
mod program_tests;
#[cfg(test)]
mod tests;
