//! The manifest as JSON: version 1's record, read strictly (every field required unless
//! marked, no unknown field, no `null` where none is allowed, read back to the same value),
//! and the canonical form written back. Enum-like members are strings and integers are `u64`,
//! so the checks after the record report typed problems at their pointers instead of the
//! parser's messages.

use alloc::string::String;
use alloc::vec::Vec;

use geppio_format::Plain;
use serde::{Deserialize, Serialize};

use crate::contribute::{ContributesV1, Contributions};
use crate::endpoint::{EndpointKind, Exposure};
use crate::id::{EntryPath, PluginId, PluginRef};
use crate::level::{ApiLevel, EndpointVersion, PluginVersion};
use crate::scope::Scope;
use crate::table::TextFiles;
use crate::text::LocalText;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ManifestV1 {
    pub kind: String,
    pub version: u64,
    pub api: String,
    pub id: String,
    pub name: TextV1,
    pub plugin_version: String,
    pub entry: String,
    pub activation: String,
    pub capabilities: Vec<DeclarationV1>,
    pub exposes: Vec<ExposureV1>,
    pub consumes: Vec<ConsumptionV1>,
    /// One file per language, in the form of a text per language.
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub texts: Option<TextV1>,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub contributes: Option<ContributesV1>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextV1 {
    pub en: String,
    #[serde(
        rename = "pt-BR",
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pt_br: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeclarationV1 {
    pub name: String,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub scope: Option<Plain>,
    pub purpose: TextV1,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExposureV1 {
    pub kind: String,
    pub name: String,
    pub version: u64,
    pub protected: bool,
    pub purpose: TextV1,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConsumptionV1 {
    pub provider: ProviderV1,
    pub kind: String,
    pub name: String,
    pub version: u64,
    pub purpose: TextV1,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProviderV1 {
    pub publisher: String,
    pub id: String,
}

/// The canonical form of a checked manifest: the record's fields in its order, compact.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Canonical<'a> {
    pub kind: &'static str,
    pub version: u32,
    pub api: ApiLevel,
    pub id: &'a PluginId,
    pub name: &'a LocalText,
    pub plugin_version: PluginVersion,
    pub entry: &'a EntryPath,
    pub activation: &'static str,
    pub capabilities: Vec<CanonicalDeclaration<'a>>,
    pub exposes: Vec<CanonicalExposure<'a>>,
    pub consumes: Vec<CanonicalConsumption<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texts: Option<&'a TextFiles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contributes: Option<&'a Contributions>,
}

#[derive(Serialize)]
pub(crate) struct CanonicalDeclaration<'a> {
    pub name: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<&'a Scope>,
    pub purpose: &'a LocalText,
}

#[derive(Serialize)]
pub(crate) struct CanonicalExposure<'a> {
    pub kind: EndpointKind,
    pub name: &'a str,
    pub version: EndpointVersion,
    pub protected: bool,
    pub purpose: &'a LocalText,
}

impl<'a> CanonicalExposure<'a> {
    pub fn of(exposure: &'a Exposure) -> CanonicalExposure<'a> {
        CanonicalExposure {
            kind: exposure.key.kind,
            name: exposure.key.name.as_str(),
            version: exposure.key.version,
            protected: exposure.protected,
            purpose: &exposure.purpose,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct CanonicalConsumption<'a> {
    pub provider: &'a PluginRef,
    pub kind: EndpointKind,
    pub name: &'a str,
    pub version: EndpointVersion,
    pub purpose: &'a LocalText,
}
