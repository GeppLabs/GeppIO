//! What the person is told of the plugins that nothing else on screen says ([`PluginsBell`]): that
//! none runs, that one was refused, and that their permissions or their data could not be read or
//! saved.
//!
//! It goes to the list behind the bell and never to a dialog, one entry for each thing, and each
//! stands exactly as long as it is so: what is solved goes by itself, and what the person dismissed
//! comes back only once it began again. What was not saved is also said in a toast, since its loss
//! can still be avoided: one at a time, the permissions first, and no file twice. No words of a
//! plugin are here but its name, and none of a file but where it is; the causes are in the notes
//! ([`crate::plugins_told`]).

use std::collections::{BTreeMap, BTreeSet};

use geppio_app_core::notifications::{Level, Notification, Notifications, Owner};
use geppio_app_core::plugins::{Over, Report};
use geppio_app_core::toasts::Toasts;
use geppio_fs::{ProfileFile, ProfileFolder};
use geppio_plugin_api::{LocalText, Locale};
use geppio_plugin_host::{FileState, InstallationId, OwnFile, data_file};

use crate::i18n::{Msg, Text};
use crate::plugins_start::Had;

/// The subject of what is said of all plugins, among the notifications of GeppIO.
const EVERY_PLUGIN: &str = "plugins-start";

/// What is said of one plugin.
struct Named {
    name: LocalText,
    /// Where its data is in the data folder.
    file: Option<String>,
}

/// The plugins as what is told of them names them, and what was said already.
#[derive(Default)]
pub(crate) struct PluginsBell {
    plugins: BTreeMap<InstallationId, Named>,
    /// The files that are not saved and that no toast said yet, in the order they are said in.
    unsaid: BTreeSet<OwnFile>,
    /// Those that a toast said.
    said: BTreeSet<OwnFile>,
    /// What the last of these toasts says.
    toast: Option<Text>,
}

impl PluginsBell {
    /// What there is to tell of the plugins of `had`.
    pub(crate) fn of(had: &Had) -> PluginsBell {
        let named = had.installed.iter().map(|one| {
            let file = data_file::file_name(&one.installation).ok();
            let file = file.map(|file| {
                let folder = ProfileFolder::PluginData.name();
                format!("{folder}/{}", file.as_str())
            });
            let name = one.manifest.name().clone();
            (one.installation.id(), Named { name, file })
        });
        PluginsBell {
            plugins: named.collect(),
            ..PluginsBell::default()
        }
    }

    /// Whether `report` has anything for the list: most have not, and draw no frame for it.
    pub(crate) fn is_for(report: &Report) -> bool {
        !report.refused.is_empty() || !report.files.is_empty() || report.over.is_some()
    }

    /// Has `list` hold what `report` says that came, at `at`, and no longer what it says is over.
    pub(crate) fn follow(
        &mut self,
        report: &Report,
        list: &mut Notifications,
        locale: Locale,
        at: f64,
    ) {
        let tells = |subject: String, text: Text| {
            Notification::own(subject, Level::Warning, Msg::PluginsTitle, text, at)
        };
        for (id, _) in &report.refused {
            if let Some(plugin) = self.plugins.get(id) {
                let text = Text::with(Msg::PluginsRefused, [plugin.name.get(locale)]);
                list.post(tells(format!("plugin-refused-{id}"), text));
            }
        }
        for (file, state) in &report.files {
            // Of one that is not among them there is no name to tell it by.
            let Some((subject, place, words)) = self.words(*file, *state, locale) else {
                continue;
            };
            if *state != FileState::Unsaved {
                self.unsaid.remove(file);
            } else if !self.said.contains(file) {
                self.unsaid.insert(*file);
            }
            let Some(text) = words else {
                list.remove(&Owner::Geppio, &subject);
                continue;
            };
            let mut told = tells(subject, text);
            if let Some(place) = place {
                told = told.detailed(place);
            }
            // A permission that comes back is worse than anything that others lose.
            if *file == OwnFile::Grants {
                told = told.staying();
            }
            list.post(told);
        }
        let ended = match report.over {
            None | Some(Over::Ended) => None,
            Some(Over::NoRuntime(_) | Over::WritesLate) => Some(Msg::PluginsNotStarted),
            Some(Over::Panicked) => Some(Msg::PluginsEndedByError),
        };
        if let Some(ended) = ended {
            list.post(tells(EVERY_PLUGIN.to_owned(), ended.into()));
        }
    }

    /// Shows in `toasts` the first of what is not saved and was not said yet; whether there was
    /// one. While the toast of another file shows, a plugin's data waits for a later report, since
    /// a toast takes the place of the one before it. The permissions wait for nothing.
    pub(crate) fn says(&mut self, toasts: &mut Toasts, locale: Locale, now: f64) -> bool {
        let Some(&file) = self.unsaid.first() else {
            return false;
        };
        let latest = toasts.latest().and_then(|(text, _)| text);
        let shows = latest.is_some() && latest == self.toast.as_ref() && toasts.lives(now);
        if shows && file != OwnFile::Grants {
            return false;
        }
        self.unsaid.remove(&file);
        let Some((_, _, Some(text))) = self.words(file, FileState::Unsaved, locale) else {
            return false;
        };
        // Two plugins may have one name: the words of the second are another toast.
        toasts.show_again(&text, now);
        self.said.insert(file);
        self.toast = Some(text);
        true
    }

    /// The subject of what is told of `file`, where it is, and what is said while it stands so;
    /// nothing while it is well.
    fn words(
        &self,
        file: OwnFile,
        state: FileState,
        locale: Locale,
    ) -> Option<(String, Option<String>, Option<Text>)> {
        let (subject, place, unread, unsaved) = match file {
            OwnFile::Grants => (
                "plugin-grants".to_owned(),
                Some(ProfileFile::PluginGrants.name().to_owned()),
                Msg::PluginsPermissionsUnread.into(),
                Msg::PluginsPermissionsUnsaved.into(),
            ),
            OwnFile::Data(id) => {
                let plugin = self.plugins.get(&id)?;
                let of = |msg| Text::with(msg, [plugin.name.get(locale)]);
                (
                    format!("plugin-data-{id}"),
                    plugin.file.clone(),
                    of(Msg::PluginsDataUnread),
                    of(Msg::PluginsDataUnsaved),
                )
            }
        };
        let words = match state {
            FileState::Well => None,
            FileState::Unread => Some(unread),
            FileState::Unsaved => Some(unsaved),
        };
        Some((subject, place, words))
    }
}

#[cfg(test)]
mod tests;
