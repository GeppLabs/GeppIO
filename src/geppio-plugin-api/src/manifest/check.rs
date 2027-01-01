//! Steps 4, 5 and 7 of reading a manifest: the API level, the reserved and newer fields, and
//! every field of the record, then the checks across items.

use alloc::vec::Vec;

use serde_json::Value;

use super::record::{ConsumptionV1, DeclarationV1, ExposureV1, ManifestV1, TextV1};
use super::{
    Activation, Declaration, FIELDS, Manifest, NEVER_FIELDS, ONCE_RESERVED, RESERVED_FIELDS,
};
use crate::capability::{Lookup, lookup};
use crate::contribute;
use crate::endpoint::{Consumption, EndpointKey, EndpointKind, Exposure, KindLookup};
use crate::error::{ApiError, GrammarProblem, ManifestProblem, Pointer};
use crate::id::{DataPath, EntryPath, Name, PluginId, PluginRef, Publisher};
use crate::level::{ApiLevel, EndpointVersion, PluginVersion, available};
use crate::limits;
use crate::pinned::Pinned;
use crate::scope;
use crate::table::TextFiles;
use crate::text::{LocalText, reserved_name};

/// A manifest's `problem` at `path`.
pub(crate) fn at(path: Pointer, problem: ManifestProblem) -> ApiError {
    ApiError::Manifest { path, problem }
}

fn root() -> Pointer {
    Pointer::root()
}

/// Step 4: the level `api` declares, read before the record. A missing `api` or one of
/// another type is what the record would refuse, `Malformed`.
pub(super) fn level(value: &Value, host: ApiLevel) -> Result<ApiLevel, ApiError> {
    let path = root().key("api");
    let text = value
        .get("api")
        .and_then(Value::as_str)
        .ok_or_else(|| at(root(), ManifestProblem::Malformed))?;
    let level = ApiLevel::parse(text).map_err(|_| at(path.clone(), ManifestProblem::Grammar))?;
    if u32::from(level.major()) != crate::MANIFEST_FORMAT.version {
        return Err(at(path, ManifestProblem::UnsupportedVersion));
    }
    if level.minor() > host.minor() {
        return Err(at(
            path,
            ManifestProblem::ApiTooNew {
                required: level.minor(),
                supported: host.minor(),
            },
        ));
    }
    Ok(level)
}

/// Step 5: no top-level field a plugin may never write or that is reserved at the declared
/// minor (the first of them in the bytes' order of the names), then no field newer than that
/// minor.
pub(super) fn fields_present(value: &Value, level: ApiLevel) -> Result<(), ApiError> {
    let Some(object) = value.as_object() else {
        return Err(at(root(), ManifestProblem::Malformed));
    };
    let in_api = |key: &str| {
        FIELDS
            .iter()
            .any(|(field, since)| *field == key && available(*since, level))
    };
    let mut refused: Vec<(&str, ManifestProblem)> = object
        .keys()
        .map(|key| key.as_str())
        .filter_map(|key| {
            if NEVER_FIELDS.contains(&key) {
                Some((key, ManifestProblem::Never))
            } else if RESERVED_FIELDS.contains(&key)
                || (ONCE_RESERVED.contains(&key) && !in_api(key))
            {
                Some((key, ManifestProblem::Reserved))
            } else {
                None
            }
        })
        .collect();
    refused.sort_unstable_by(|a, b| a.0.cmp(b.0));
    if let Some((field, problem)) = refused.first() {
        return Err(at(root().key(field), *problem));
    }
    for (field, since) in FIELDS.iter().copied() {
        if object.contains_key(field) && !available(since, level) {
            return Err(at(root().key(field), ManifestProblem::NotInApi { since }));
        }
    }
    Ok(())
}

/// A display text at `path`, each language at most `units` long.
pub(crate) fn text(record: TextV1, units: usize, path: &Pointer) -> Result<LocalText, ApiError> {
    LocalText::new(record.en, record.pt_br, units)
        .map_err(|(locale, problem)| at(path.key(locale.name()), ManifestProblem::Text(problem)))
}

/// A plugin's name at `path`: a display text that never names the host, but for a plugin `own`
/// to it.
fn name(record: TextV1, own: bool, path: &Pointer) -> Result<LocalText, ApiError> {
    let name = text(record, limits::NAME_UNITS, path)?;
    let named = name.texts().find(|(_, text)| !own && reserved_name(text));
    if let Some((locale, _)) = named {
        return Err(at(path.key(locale.name()), ManifestProblem::Reserved));
    }
    Ok(name)
}

/// The problem of a value outside its grammar at `path`.
pub(crate) fn grammar(path: Pointer) -> impl Fn(GrammarProblem) -> ApiError {
    move |problem| at(path.clone(), problem.into())
}

/// A list's length against its limit.
pub(crate) fn length<T>(items: &[T], max: usize, path: &Pointer) -> Result<(), ApiError> {
    if items.len() > max {
        return Err(at(path.clone(), ManifestProblem::TooMany { max }));
    }
    Ok(())
}

/// An endpoint's kind, name and version at `path`.
fn key(
    kind: &str,
    name: &str,
    version: u64,
    level: ApiLevel,
    path: &Pointer,
) -> Result<EndpointKey, ApiError> {
    let kind = match EndpointKind::lookup(kind) {
        KindLookup::Known(kind) if available(kind.since(), level) => kind,
        KindLookup::Known(kind) => {
            let since = kind.since();
            return Err(at(path.key("kind"), ManifestProblem::NotInApi { since }));
        }
        KindLookup::Reserved => return Err(at(path.key("kind"), ManifestProblem::Reserved)),
        KindLookup::Unknown => return Err(at(path.key("kind"), ManifestProblem::Unknown)),
    };
    let name = Name::parse_endpoint(name).map_err(grammar(path.key("name")))?;
    let version = EndpointVersion::new(version).map_err(grammar(path.key("version")))?;
    Ok(EndpointKey {
        kind,
        name,
        version,
    })
}

fn declaration(
    record: DeclarationV1,
    level: ApiLevel,
    own: bool,
    path: &Pointer,
) -> Result<Declaration, ApiError> {
    let name_path = path.key("name");
    let capability = match lookup(&record.name) {
        Lookup::Known(capability) if capability.pinned_only() && !own => {
            return Err(at(name_path, ManifestProblem::Reserved));
        }
        Lookup::Known(capability) if !available(capability.since(), level) => {
            let since = capability.since();
            let problem = if capability.once_reserved() {
                ManifestProblem::Reserved
            } else {
                ManifestProblem::NotInApi { since }
            };
            return Err(at(name_path, problem));
        }
        Lookup::Known(capability) if capability.implicit() => {
            return Err(at(name_path, ManifestProblem::Implicit));
        }
        Lookup::Known(capability) => capability,
        Lookup::Reserved => return Err(at(name_path, ManifestProblem::Reserved)),
        Lookup::Never => return Err(at(name_path, ManifestProblem::Never)),
        Lookup::Unknown => return Err(at(name_path, ManifestProblem::Unknown)),
    };
    let scope_path = path.key("scope");
    let kind = capability.scope_kind();
    let scope = match (kind, &record.scope) {
        (scope::ScopeKind::None, None) => None,
        (scope::ScopeKind::None, Some(_)) => {
            return Err(at(scope_path, ManifestProblem::ScopeNotAllowed));
        }
        (_, None) => return Err(at(scope_path, ManifestProblem::ScopeMissing)),
        (kind, Some(value)) => Some(scope::parse_at(kind, value.value(), &scope_path)?),
    };
    let purpose = text(record.purpose, limits::PURPOSE_UNITS, &path.key("purpose"))?;
    Ok(Declaration {
        capability,
        scope,
        purpose,
    })
}

fn exposure(record: ExposureV1, level: ApiLevel, path: &Pointer) -> Result<Exposure, ApiError> {
    let key = key(&record.kind, &record.name, record.version, level, path)?;
    let purpose = text(record.purpose, limits::PURPOSE_UNITS, &path.key("purpose"))?;
    Ok(Exposure {
        key,
        protected: record.protected,
        purpose,
    })
}

fn consumption(
    record: ConsumptionV1,
    level: ApiLevel,
    path: &Pointer,
) -> Result<Consumption, ApiError> {
    let provider_path = path.key("provider");
    let publisher = Publisher::parse(&record.provider.publisher)
        .map_err(grammar(provider_path.key("publisher")))?;
    let id = PluginId::parse(&record.provider.id).map_err(grammar(provider_path.key("id")))?;
    let key = key(&record.kind, &record.name, record.version, level, path)?;
    let purpose = text(record.purpose, limits::PURPOSE_UNITS, &path.key("purpose"))?;
    Ok(Consumption {
        provider: PluginRef { publisher, id },
        key,
        purpose,
    })
}

/// The files of the text tables at `path`, one per language and never one file twice: two
/// languages in one file would show one of them to the readers of the other.
fn text_files(record: TextV1, path: &Pointer) -> Result<TextFiles, ApiError> {
    let en = DataPath::parse(&record.en).map_err(grammar(path.key("en")))?;
    let Some(pt_br) = record.pt_br else {
        return Ok(TextFiles { en, pt_br: None });
    };
    let path = path.key("pt-BR");
    let pt_br = DataPath::parse(&pt_br).map_err(grammar(path.clone()))?;
    if pt_br == en {
        return Err(at(path, ManifestProblem::Duplicate));
    }
    Ok(TextFiles {
        en,
        pt_br: Some(pt_br),
    })
}

/// Step 7: every field in order, then the checks across items. With a `table`, the manifest is
/// one of its plugins'.
pub(super) fn manifest(
    record: ManifestV1,
    level: ApiLevel,
    table: Option<Pinned>,
) -> Result<Manifest, ApiError> {
    let id = match table {
        None => PluginId::parse(&record.id),
        Some(table) => table.plugin(&record.id).map(|plugin| plugin.id),
    }
    .map_err(grammar(root().key("id")))?;
    let own = table.is_some();
    let name = name(record.name, own, &root().key("name"))?;
    let version = PluginVersion::parse(&record.plugin_version)
        .map_err(grammar(root().key("pluginVersion")))?;
    let entry = EntryPath::parse(&record.entry).map_err(grammar(root().key("entry")))?;
    let activation = match record.activation.as_str() {
        "onDemand" => Activation::OnDemand,
        "startup" => Activation::Startup,
        _ => return Err(at(root().key("activation"), ManifestProblem::Unknown)),
    };
    let list = root().key("capabilities");
    length(&record.capabilities, limits::DECLARATIONS, &list)?;
    let mut declarations = Vec::new();
    for (index, item) in record.capabilities.into_iter().enumerate() {
        declarations.push(declaration(item, level, own, &list.index(index))?);
    }
    let list = root().key("exposes");
    length(&record.exposes, limits::EXPOSURES, &list)?;
    let mut exposures = Vec::new();
    for (index, item) in record.exposes.into_iter().enumerate() {
        exposures.push(exposure(item, level, &list.index(index))?);
    }
    let list = root().key("consumes");
    length(&record.consumes, limits::CONSUMPTIONS, &list)?;
    let mut consumptions = Vec::new();
    for (index, item) in record.consumes.into_iter().enumerate() {
        consumptions.push(consumption(item, level, &list.index(index))?);
    }
    let texts = record
        .texts
        .map(|files| text_files(files, &root().key("texts")))
        .transpose()?;
    let contributions = record
        .contributes
        .map(|record| contribute::contributions(record, level, &root().key("contributes")))
        .transpose()?
        .unwrap_or_default();
    let manifest = Manifest {
        level,
        id,
        name,
        version,
        entry,
        activation,
        declarations,
        exposures,
        consumptions,
        texts,
        contributions,
    };
    across(&manifest)?;
    contribute::across(&manifest)?;
    Ok(manifest)
}

/// The checks across declarations, exposures and consumptions, each problem at the later item.
fn across(manifest: &Manifest) -> Result<(), ApiError> {
    let list = root().key("capabilities");
    for (index, item) in manifest.declarations.iter().enumerate() {
        let earlier = manifest.declarations.get(..index).unwrap_or_default();
        if earlier.iter().any(|d| d.capability == item.capability) {
            return Err(at(
                list.index(index).key("name"),
                ManifestProblem::Duplicate,
            ));
        }
    }
    let list = root().key("exposes");
    for (index, item) in manifest.exposures.iter().enumerate() {
        let earlier = manifest.exposures.get(..index).unwrap_or_default();
        if earlier.iter().any(|e| e.key == item.key) {
            return Err(at(list.index(index), ManifestProblem::Duplicate));
        }
        if earlier
            .iter()
            .any(|e| e.key.name == item.key.name && e.key.kind != item.key.kind)
        {
            return Err(at(list.index(index).key("kind"), ManifestProblem::Conflict));
        }
    }
    let list = root().key("consumes");
    for (index, item) in manifest.consumptions.iter().enumerate() {
        let path = list.index(index);
        if item.provider.id == manifest.id {
            return Err(at(
                path.key("provider").key("id"),
                ManifestProblem::SelfReference,
            ));
        }
        let earlier = manifest.consumptions.get(..index).unwrap_or_default();
        let same_provider = |c: &&Consumption| c.provider == item.provider;
        if earlier
            .iter()
            .filter(same_provider)
            .any(|c| c.key == item.key)
        {
            return Err(at(path, ManifestProblem::Duplicate));
        }
        if earlier
            .iter()
            .filter(same_provider)
            .any(|c| c.key.name == item.key.name && c.key.kind != item.key.kind)
        {
            return Err(at(path.key("kind"), ManifestProblem::Conflict));
        }
    }
    Ok(())
}
