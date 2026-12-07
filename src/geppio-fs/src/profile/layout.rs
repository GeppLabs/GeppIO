//! The data folder's layout: every file and folder the application keeps there, by name.
use crate::atomic::Staging;
use crate::error::FsError;
use crate::name::FileName;

/// The files directly inside the data folder.
///
/// Documents: [`ProfileFile::Workbench`], [`ProfileFile::Preferences`] and
/// [`ProfileFile::WorkspaceSession`] (with its one fixed staging file). Drafts: the copies of
/// unsaved drafts in three slots, [`ProfileFile::DraftRecovery`] and its rotation's
/// [`ProfileFile::DraftRecoveryPrevious`] and [`ProfileFile::DraftRecoveryStaging`]. Plugins:
/// the grants the person gave them and their advanced modes, [`ProfileFile::PluginGrants`],
/// which no plugin can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProfileFile {
    /// `workbench.json`: the layout and its organization.
    Workbench,
    /// `preferences.json`: the interface preferences.
    Preferences,
    /// `workspace-session.json`: the remembered project.
    WorkspaceSession,
    /// `.workspace-session.tmp`: the remembered project's one staging slot, so an
    /// interrupted write never multiplies.
    WorkspaceSessionStaging,
    /// `draft-recovery`: the copies of unsaved drafts.
    DraftRecovery,
    /// `draft-recovery.previous`: the backup a rotation keeps while it runs.
    DraftRecoveryPrevious,
    /// `draft-recovery.tmp`: the staging slot of a rotation.
    DraftRecoveryStaging,
    /// `plugin-grants.json`: the grants the person gave plugins and the plugins whose
    /// advanced mode is on (`geppio-plugin-host`).
    PluginGrants,
}

impl ProfileFile {
    pub const ALL: [ProfileFile; 8] = [
        ProfileFile::Workbench,
        ProfileFile::Preferences,
        ProfileFile::WorkspaceSession,
        ProfileFile::WorkspaceSessionStaging,
        ProfileFile::DraftRecovery,
        ProfileFile::DraftRecoveryPrevious,
        ProfileFile::DraftRecoveryStaging,
        ProfileFile::PluginGrants,
    ];

    /// The file's name.
    pub const fn name(self) -> &'static str {
        match self {
            ProfileFile::Workbench => "workbench.json",
            ProfileFile::Preferences => "preferences.json",
            ProfileFile::WorkspaceSession => "workspace-session.json",
            ProfileFile::WorkspaceSessionStaging => ".workspace-session.tmp",
            ProfileFile::DraftRecovery => "draft-recovery",
            ProfileFile::DraftRecoveryPrevious => "draft-recovery.previous",
            ProfileFile::DraftRecoveryStaging => "draft-recovery.tmp",
            ProfileFile::PluginGrants => "plugin-grants.json",
        }
    }

    pub fn file_name(self) -> Result<FileName, FsError> {
        Ok(FileName::new(self.name())?)
    }

    /// How an atomic write of this file stages its bytes: the remembered project in its fixed
    /// slot, every other file under a new name each time.
    pub fn staging(self) -> Result<Staging, FsError> {
        Ok(match self {
            ProfileFile::WorkspaceSession => {
                Staging::Fixed(ProfileFile::WorkspaceSessionStaging.file_name()?)
            }
            _ => Staging::Unique,
        })
    }
}

/// The folders directly inside the data folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProfileFolder {
    /// `diagnostics`: the crash reports.
    Diagnostics,
    /// `plugin-data`: data plugins keep, one folder per plugin; reserved, nothing creates it
    /// yet.
    PluginData,
}

impl ProfileFolder {
    pub const fn name(self) -> &'static str {
        match self {
            ProfileFolder::Diagnostics => "diagnostics",
            ProfileFolder::PluginData => "plugin-data",
        }
    }

    pub fn file_name(self) -> Result<FileName, FsError> {
        Ok(FileName::new(self.name())?)
    }
}
