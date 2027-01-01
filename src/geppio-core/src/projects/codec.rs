//! `projects.json`: format `geppio-projects`, version 2 (`docs/architecture/data.md`).
//!
//! Version 1 has the same fields and no plugin of the publisher `official`. It is read too, so
//! that nobody loses a list and the trust in it, and the next change writes version 2.
//!
//! It is read by the strict rules of every stored file ([`stored::read_value_within`]: size,
//! syntax, unique keys, depth, number of values, kind and version; then [`stored::read_record`]:
//! exactly the fields of the version, none `null`), then by the rules of the list, in order: the
//! number of projects; for each one its id, its name when it has one, its one folder (path, then
//! chain), its creator, who may see it, its moments, and that no project before it has its id,
//! its folder or one of its installation ids with another plugin. The first breach refuses the
//! whole file ([`IndexError`]): the caller keeps it as it is and never writes over it.
//!
//! How many of the projects plugins created is no rule of the file: [`Index::register`] keeps
//! that, and a file with more is read.
//!
//! It is written compact, its fields in a fixed order, so writing what was read gives the bytes
//! the application wrote. Every value of an [`Index`] passed the same rules when it was made,
//! so what is written is read back.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{
    Chosen, Creator, Folder, Index, IndexError, Invalid, LATEST_MS, Name, PROJECTS,
    PluginInstallation, Project, ProjectId, Trust, Visibility,
};
use crate::stored::{self, Format, FormatError};

/// The format: its kind, version and size limit.
pub const FORMAT: Format = Format {
    kind: "geppio-projects",
    version: 2,
    max_bytes: geppio_fs::limits::PROJECTS,
};
/// The first version of the format.
const FIRST: Format = Format {
    version: 1,
    ..FORMAT
};

/// The most values a file may hold ([`stored::ShapeLimits`] says what counts): above the 20,740
/// of the largest list, and few enough that a file of nothing but values is refused early.
pub const VALUES: usize = 24_000;

/// The file: versions 1 and 2 have the same fields.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileV1 {
    kind: String,
    version: u32,
    projects: Vec<ProjectV1>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectV1 {
    id: String,
    /// The name the person gave, left out until they give one.
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    name: Option<String>,
    /// A list, of which this version holds exactly one.
    folders: Vec<FolderV1>,
    creator: CreatorV1,
    visibility: VisibilityV1,
    trust: TrustV1,
    created: u64,
    /// Left out while the person never opened the folder.
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    opened: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderV1 {
    path: String,
    chain: String,
}

/// `{"app":"geppio-code"}` or `{"plugin":{...}}`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CreatorV1 {
    App(AppV1),
    Plugin(InstallationV1),
}

#[derive(Serialize, Deserialize)]
enum AppV1 {
    #[serde(rename = "geppio-code")]
    GeppioCode,
}

/// `"core"`, `"creator"`, `"all"` or `{"plugins":[...]}`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum VisibilityV1 {
    Core,
    Creator,
    All,
    Plugins(Vec<InstallationV1>),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TrustV1 {
    Restricted,
    Trusted,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallationV1 {
    publisher: String,
    id: String,
    installation: String,
}

impl Index {
    /// The list the file's `bytes` hold (see the module documentation for the checks).
    pub fn read(bytes: &[u8]) -> Result<Self, IndexError> {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| IndexError::Format(FormatError::Malformed(String::new())))?;
        let file = match stored::read_value_within(text, &FORMAT, VALUES) {
            Err(FormatError::UnsupportedVersion) => stored::read_value_within(text, &FIRST, VALUES),
            read => read,
        }
        .map_err(unquoted)?;
        let file: FileV1 = stored::read_record(&file).map_err(unquoted)?;
        let first = file.version == FIRST.version;
        let index = index_of(file).map_err(IndexError::Invalid)?;
        let named = || index.projects.iter().flat_map(Project::installations);
        if first && named().any(PluginInstallation::official) {
            return Err(IndexError::Invalid(Invalid::Installation));
        }
        Ok(index)
    }

    /// The file's text.
    pub fn serialize(&self) -> Result<String, IndexError> {
        stored::write(&FileV1 {
            kind: FORMAT.kind.to_owned(),
            version: FORMAT.version,
            projects: self.projects.iter().map(stored_project).collect(),
        })
        .map_err(unquoted)
    }
}

/// The error of the common rules without the description of a malformed file, which can quote
/// it: an unknown field's name, or a path where another value belongs.
fn unquoted(error: FormatError) -> IndexError {
    IndexError::Format(match error {
        FormatError::Malformed(_) => FormatError::Malformed(String::new()),
        other => other,
    })
}

fn index_of(file: FileV1) -> Result<Index, Invalid> {
    if file.projects.len() > PROJECTS {
        return Err(Invalid::TooMany);
    }
    let mut ids = HashSet::new();
    let mut folders = HashSet::new();
    let mut installations = HashMap::new();
    let mut projects = Vec::with_capacity(file.projects.len());
    for record in file.projects {
        let project = project_of(record)?;
        if !ids.insert(project.id.clone()) {
            return Err(Invalid::DuplicateId);
        }
        if !folders.insert(project.folder.identity()) {
            return Err(Invalid::DuplicateFolder);
        }
        for named in project.installations() {
            let known = installations
                .entry(named.installation().to_owned())
                .or_insert_with(|| named.clone());
            if known.clashes(named) {
                return Err(Invalid::DuplicateInstallation);
            }
        }
        projects.push(project);
    }
    Ok(Index { projects })
}

fn project_of(record: ProjectV1) -> Result<Project, Invalid> {
    let id = ProjectId::parse(&record.id)?;
    let given_name = record.name.as_deref().map(Name::new).transpose()?;
    let [folder] = <[FolderV1; 1]>::try_from(record.folders).map_err(|_| Invalid::Folders)?;
    let folder = Folder::new(&folder.path, &folder.chain)?;
    let creator = match record.creator {
        CreatorV1::App(AppV1::GeppioCode) => Creator::GeppioCode,
        CreatorV1::Plugin(plugin) => Creator::Plugin(installation_of(&plugin)?),
    };
    let visibility = match record.visibility {
        VisibilityV1::Core => Visibility::Core,
        VisibilityV1::Creator if creator == Creator::GeppioCode => {
            return Err(Invalid::Visibility);
        }
        VisibilityV1::Creator => Visibility::Creator,
        VisibilityV1::All => Visibility::All,
        VisibilityV1::Plugins(list) => Visibility::Chosen(chosen(&list)?),
    };
    if record.created > LATEST_MS {
        return Err(Invalid::Created);
    }
    if record.opened.is_some_and(|opened| opened > LATEST_MS) {
        return Err(Invalid::Opened);
    }
    Ok(Project {
        id,
        given_name,
        folder,
        creator,
        visibility,
        trust: match record.trust {
            TrustV1::Restricted => Trust::Restricted,
            TrustV1::Trusted => Trust::Trusted,
        },
        created_ms: record.created,
        opened_ms: record.opened,
    })
}

fn installation_of(record: &InstallationV1) -> Result<PluginInstallation, Invalid> {
    PluginInstallation::new(&record.publisher, &record.id, &record.installation)
}

fn chosen(list: &[InstallationV1]) -> Result<Chosen, Invalid> {
    let list = list.iter().map(installation_of);
    Chosen::new(list.collect::<Result<_, _>>()?)
}

fn stored_project(project: &Project) -> ProjectV1 {
    ProjectV1 {
        id: project.id.as_str().to_owned(),
        name: project
            .given_name
            .as_ref()
            .map(|name| name.as_str().to_owned()),
        folders: vec![FolderV1 {
            path: project.folder.path().to_owned(),
            chain: project.folder.chain().to_owned(),
        }],
        creator: match &project.creator {
            Creator::GeppioCode => CreatorV1::App(AppV1::GeppioCode),
            Creator::Plugin(plugin) => CreatorV1::Plugin(stored_installation(plugin)),
        },
        visibility: match &project.visibility {
            Visibility::Core => VisibilityV1::Core,
            Visibility::Creator => VisibilityV1::Creator,
            Visibility::All => VisibilityV1::All,
            Visibility::Chosen(list) => VisibilityV1::Plugins(
                list.installations()
                    .iter()
                    .map(stored_installation)
                    .collect(),
            ),
        },
        trust: match project.trust {
            Trust::Restricted => TrustV1::Restricted,
            Trust::Trusted => TrustV1::Trusted,
        },
        created: project.created_ms,
        opened: project.opened_ms,
    }
}

fn stored_installation(installation: &PluginInstallation) -> InstallationV1 {
    InstallationV1 {
        publisher: installation.publisher().to_owned(),
        id: installation.plugin().to_owned(),
        installation: installation.installation().to_owned(),
    }
}
