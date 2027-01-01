//! A plugin installation as the list of projects records it.

use std::collections::HashSet;

use super::Invalid;
use crate::stored::lower_hex;

/// The most plugin installations one project is shared with by choice.
pub const CHOSEN: usize = 16;

/// Who published a plugin loaded from a folder of this computer.
const LOCAL: &str = "local";
/// What comes before the digits of a publisher's key.
const KEY: &str = "key:";
/// Who published GeppIO's own plugins, and how their ids start.
const OFFICIAL: (&str, &str) = ("official", "gepplabs.");

/// A plugin installation: its publisher, the plugin's id and the installation's id.
///
/// The three are checked by form alone, and the form of a plugin's id is looser than the plugin
/// contract's grammar, which the model does not know. The plugin host, which gives an
/// installation its identity, compares all three with one it has before they mean anything. That
/// is not enough by itself after an uninstall: a plugin installed again may receive the id its
/// installation had, and the three are the same again. So the host also takes an installation it
/// does not have out of the list, at the uninstall and when the list is loaded: what is shared
/// with it and what it sees as a creator.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PluginInstallation {
    publisher: String,
    plugin: String,
    installation: String,
}

impl PluginInstallation {
    /// The installation, when `publisher` is `local`, `key:` and 64 hexadecimal digits, or
    /// `official` with an id that starts with `gepplabs.`; `plugin` has 3 to 64 letters, digits,
    /// `.` and `-`, and `installation` 32 hexadecimal digits, all in lowercase.
    pub fn new(publisher: &str, plugin: &str, installation: &str) -> Result<Self, Invalid> {
        let published = publisher == LOCAL
            || (publisher == OFFICIAL.0 && plugin.starts_with(OFFICIAL.1))
            || publisher
                .strip_prefix(KEY)
                .is_some_and(|key| lower_hex(key, 64));
        let named = (3..=64).contains(&plugin.len())
            && plugin
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-'));
        if !published || !named || !lower_hex(installation, 32) {
            return Err(Invalid::Installation);
        }
        Ok(Self {
            publisher: publisher.to_owned(),
            plugin: plugin.to_owned(),
            installation: installation.to_owned(),
        })
    }

    pub fn publisher(&self) -> &str {
        &self.publisher
    }

    /// The plugin's id.
    pub fn plugin(&self) -> &str {
        &self.plugin
    }

    /// The installation's id.
    pub fn installation(&self) -> &str {
        &self.installation
    }

    /// Whether it is of a plugin that GeppIO published.
    pub(super) fn official(&self) -> bool {
        self.publisher == OFFICIAL.0
    }

    /// Whether the two give one installation id to two plugins, which no list may hold.
    pub(super) fn clashes(&self, other: &Self) -> bool {
        self.installation == other.installation && self != other
    }
}

/// The installations a project is shared with by choice: 1 to [`CHOSEN`], each once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen(Vec<PluginInstallation>);

impl Chosen {
    /// The choice `list` is; [`Invalid::Chosen`] when it has none, too many or one twice.
    pub fn new(list: Vec<PluginInstallation>) -> Result<Self, Invalid> {
        let bounded = (1..=CHOSEN).contains(&list.len());
        if bounded && list.iter().collect::<HashSet<_>>().len() == list.len() {
            Ok(Self(list))
        } else {
            Err(Invalid::Chosen)
        }
    }

    pub fn installations(&self) -> &[PluginInstallation] {
        &self.0
    }
}
