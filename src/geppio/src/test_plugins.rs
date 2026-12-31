//! The plugins of the test build (`GEPPIO_TEST_PLUGINS`): some of those that the engine's tests run,
//! their files in the executable, each allowed its widgets and nothing else. They are there before
//! the installer is, so that the areas of plugins are seen and tried in the application itself. Only
//! a build with the `automation` feature has this module, and only over a disposable data folder is
//! anything here done.
//!
//! No message to the plugins' thread gives a permission, here either: what these may have is in the
//! grants file of that folder before the thread starts, written by the host's own store of them.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use geppio_app_core::plugins::{Installed, Known};
use geppio_fs::ProfileKind;
use geppio_plugin_api::{ApiError, Capability, DataPath, PluginRef, Publisher, manifest};
use geppio_plugin_host::grant::Ask;
use geppio_plugin_host::{
    GrantStore, GrantsFile, HostError, Installation, InstallationId, Lifetime, Time,
};

use crate::options::Options;
use crate::plugins_start::{self, DataFiles, Had};

/// How long the start waits for the permissions to be on the disk.
const LIMIT: Duration = Duration::from_secs(20);

/// That widgets are allowed, whatever the application allows. This module alone can make it, so a
/// build without the feature has nothing to give [`plugins_start`] in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Allowed(());

/// One of the plugins, as its folder has it.
struct TestPlugin {
    /// What `GEPPIO_TEST_PLUGINS` calls it: its folder's name.
    name: &'static str,
    /// Every byte of its installation id, the same in each start, so what the layout and the files
    /// of a disposable data folder say of it holds in the next one.
    id: u8,
    manifest: &'static [u8],
    code: &'static [u8],
    files: &'static [(&'static str, &'static [u8])],
}

macro_rules! file {
    ($folder:literal, $file:literal) => {
        include_bytes!(concat!(
            "../../geppio-plugin-engine/tests/plugins/",
            $folder,
            "/",
            $file
        ))
    };
}

macro_rules! plugin {
    ($folder:literal, $id:literal, [$($file:literal),*]) => {
        TestPlugin {
            name: $folder,
            id: $id,
            manifest: file!($folder, "geppio-plugin.json"),
            code: file!($folder, "main.js"),
            files: &[$(($file, file!($folder, $file))),*],
        }
    };
}

const PLUGINS: &[TestPlugin] = &[
    plugin!(
        "panel-form",
        0xf1,
        ["texts/en.json", "texts/pt-br.json", "views/form.json"]
    ),
    plugin!("long-names", 0xf2, ["texts/en.json", "texts/pt-br.json"]),
    plugin!(
        "stops",
        0xf3,
        ["texts/en.json", "texts/pt-br.json", "views/stops.json"]
    ),
    plugin!("panel-answer", 0xf4, ["texts/en.json", "texts/pt-br.json"]),
];

/// Why a start with test plugins ends before its window.
#[derive(Debug, PartialEq)]
pub(crate) enum Problem {
    /// There is none of this name, or it was named twice.
    Name(String),
    /// The data folder is the person's own.
    Owned,
    /// Nothing can be written in the data folder.
    Folder,
    /// A file of it is not as the contract has it.
    File(ApiError),
    /// Its permissions could not be read or written.
    Permissions(HostError),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Name(name) => write!(f, "`{name}` is no test plugin, or was named twice"),
            Problem::Owned => write!(f, "the data folder is not a disposable one"),
            Problem::Folder => write!(f, "nothing can be written in the data folder"),
            Problem::File(error) => write!(f, "a file of a test plugin: {error}"),
            Problem::Permissions(error) => write!(f, "the permissions: {error}"),
        }
    }
}

/// Gives `options` the plugins that they name, and these their permissions. Nothing without
/// `GEPPIO_TEST_PLUGINS`, which counts only with a disposable data folder: no permission is written
/// in another, whoever asks.
pub(crate) fn start(options: &mut Options) -> Result<(), Problem> {
    let Some(names) = &options.test_plugins else {
        return Ok(());
    };
    let had = had(names)?;
    let (profile, writer) = options.folder();
    if profile
        .as_ref()
        .is_some_and(|own| own.kind() != ProfileKind::Test)
    {
        return Err(Problem::Owned);
    }
    let (profile, writer) = profile.zip(writer).ok_or(Problem::Folder)?;
    let file = GrantsFile::new(profile, Some(writer));
    allow(&had, &file).map_err(Problem::Permissions)?;
    options.plugins = had;
    Ok(())
}

/// The plugins of `names`, which commas divide, in that order.
pub(crate) fn had(names: &str) -> Result<Had, Problem> {
    let mut had = Had {
        widgets: Some(Allowed(())),
        ..Had::default()
    };
    let mut known: Vec<Installation> = Vec::new();
    for name in names.split(',') {
        let own = PLUGINS.iter().find(|one| one.name == name);
        let own = own.filter(|one| {
            let id = InstallationId::from_bytes([one.id; 16]);
            known.iter().all(|known| known.id() != id)
        });
        let own = own.ok_or_else(|| Problem::Name(name.to_owned()))?;
        let (installed, files) = own.read().map_err(Problem::File)?;
        had.files.insert(installed.installation.id(), files);
        known.push(installed.installation.clone());
        had.installed.push(installed);
    }
    had.known = Known::All(known);
    Ok(had)
}

impl TestPlugin {
    /// It as an installed one, and its files by their paths.
    fn read(&self) -> Result<(Installed, DataFiles), ApiError> {
        let manifest = manifest::parse(self.manifest)?;
        let plugin = PluginRef {
            publisher: Publisher::Local,
            id: manifest.id().clone(),
        };
        let mut files = BTreeMap::new();
        for (path, bytes) in self.files {
            files.insert(DataPath::parse(path)?, bytes.to_vec());
        }
        let installed = Installed {
            installation: Installation::new(plugin, InstallationId::from_bytes([self.id; 16])),
            manifest,
            code: Arc::from(self.code),
            enabled: true,
        };
        Ok((installed, Arc::new(files)))
    }
}

/// Has `file` say that each plugin of `had` may have its widgets, if it declares any.
fn allow<D: geppio_fs::Disk>(had: &Had, file: &GrantsFile<D>) -> Result<(), HostError> {
    let now = Time::from_millis(crate::crash::now_seconds().saturating_mul(1_000));
    let known = had.known.all().ok_or(HostError::Unknown)?;
    let mut store: GrantStore = file.load(known, &plugins_start::policy(had), now)?;
    for one in &had.installed {
        if one.manifest.declaration(Capability::Widget).is_some() {
            let ask = Ask::Capability {
                capability: Capability::Widget,
                scope: None,
                lifetime: Lifetime::UntilRevoked,
            };
            store.give(&one.installation, &one.manifest, ask, now)?;
        }
    }
    file.save_waited(&store, LIMIT)
}

#[cfg(test)]
mod tests;
