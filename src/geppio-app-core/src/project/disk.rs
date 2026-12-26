//! What the application changed on the disk, for whoever shows it: Git's rows.
use geppio_core::git::left_out::rules;

/// What changed on the disk through the application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiskChange {
    /// These files, by their names from the project's folder joined by `/`; `written`: by the
    /// Explorer, whose writes renew the history too.
    Paths { names: Vec<String>, written: bool },
    /// Anything may have: an Explorer refresh.
    Everything,
}

impl DiskChange {
    /// What an operation of the Explorer changed: the files it `written`, or whatever it
    /// found when it `refreshed`. A new folder names no file: Git shows none in it.
    pub fn by_explorer(written: Option<Vec<String>>, refreshed: bool) -> Option<Self> {
        let names = written.filter(|names| !names.is_empty());
        match names {
            Some(names) => Some(Self::Paths {
                names,
                written: true,
            }),
            None => refreshed.then_some(Self::Everything),
        }
    }

    /// Whether a project that did not fit may fit after it: somebody asked for all of it again,
    /// or the application wrote rules of what Git leaves out.
    pub fn can_fit(&self) -> bool {
        match self {
            Self::Paths { names, .. } => names.iter().any(|name| rules(name)),
            Self::Everything => true,
        }
    }
}
