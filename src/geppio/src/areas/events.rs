//! What the person does in an area, on its way to the plugin.

use geppio_app_core::plugins::{Did, Message};
use geppio_plugin_api::protocol::{UiEvent, UiHappened, UiSeen, UiValue};
use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_host::broker::{Act, Edition};
use geppio_plugin_ui::{Application, Happened, Surface};
use gpui::{App, Context, SharedString};

use super::record::Saw;
use super::{AreaKey, Areas, acts, pace};
use crate::i18n::{Msg, tr};

/// What draws the area `key`, whose element is `id`, of the plugin that the person knows as `plugin`,
/// `edition` of it, and says what they do there.
pub(super) fn surface(
    (id, plugin): (SharedString, String),
    key: AreaKey,
    edition: Edition,
    cx: &mut Context<Areas>,
) -> Surface {
    let areas = cx.weak_entity();
    let tell = move |happened: &Happened, cx: &mut App| {
        let _ = areas.update(cx, |areas, cx| areas.happened(&key, edition, happened, cx));
    };
    Surface::new(id, plugin, application(), tell, cx)
}

/// What an area asks of the application.
fn application() -> Application {
    Application {
        area: |plugin, cx| tr(cx).f(Msg::PluginsAreaOf, &[&**plugin]),
        loading: |cx| tr(cx).t(Msg::PluginsLoading),
        kind: |kind, cx| called(kind).map_or_else(SharedString::default, |msg| tr(cx).t(msg)),
        act: acts::count,
        last: acts::last,
    }
}

/// What a control without a text to see is called. Nothing else is ever called by its kind.
fn called(kind: Kind) -> Option<Msg> {
    Some(match kind {
        Kind::Button => Msg::PluginsControlButton,
        Kind::CopyButton => Msg::PluginsControlCopyWhole,
        Kind::Toggle => Msg::PluginsControlSwitch,
        Kind::Checkbox => Msg::PluginsControlCheckbox,
        Kind::TextField => Msg::PluginsControlTextField,
        Kind::Select => Msg::PluginsControlSelection,
        Kind::Segmented => Msg::PluginsControlOptions,
        Kind::List => Msg::PluginsControlList,
        Kind::ListItem => Msg::PluginsControlItem,
        Kind::Scroll => Msg::PluginsControlScroll,
        Kind::Tabs => Msg::PluginsControlTabs,
        Kind::Tab => Msg::PluginsControlTab,
        Kind::Column
        | Kind::Row
        | Kind::Divider
        | Kind::Text
        | Kind::RichText
        | Kind::CodeBlock
        | Kind::Icon
        | Kind::Badge
        | Kind::Empty => return None,
    })
}

impl Areas {
    /// The person did something in the area `key`, which shows `edition` of its plugin. What the lock
    /// holds back is as if it was not done: it gives nothing back either.
    pub(super) fn happened(
        &mut self,
        key: &AreaKey,
        edition: Edition,
        happened: &Happened,
        cx: &mut Context<Self>,
    ) {
        // The area lets nothing through while it is locked, but for the word that was being composed
        // in a field as the lock came: it is in the field already, and the host drops it if nothing
        // is to hear of it.
        let typed = matches!(
            happened.what,
            UiHappened::Change {
                value: UiValue::Text(_),
                ..
            }
        );
        if self.answers(key) || typed {
            self.passes_on(key, edition, happened);
            self.gives_back(key.0, pace::given_by(&happened.what), cx);
        }
    }

    /// Tells the plugin of it at once: the plugins' thread keeps the last of what says the same again.
    /// What does not go is counted, and the next one that does says how many: nothing is told as done
    /// on another tree than the one that the person saw.
    fn passes_on(&mut self, key: &AreaKey, edition: Edition, happened: &Happened) {
        let (installation, surface) = key;
        let owner = self.owners.get_mut(installation);
        let Some(area) = owner.and_then(|owner| owner.areas.get_mut(surface)) else {
            return;
        };
        self.acted = Some(key.clone());
        let run = match area.saw(happened.seen.run) {
            Saw::File => None,
            Saw::Run(run) => Some(run),
            Saw::Earlier => {
                area.lost += 1;
                return;
            }
        };
        let act = Act {
            number: happened.act,
            // It is told in the same step as it is done.
            ago_ms: 0,
            seen: Some(UiSeen::new(happened.seen.kind, happened.seen.revision)),
            run,
            edition,
        };
        let event = UiEvent {
            surface: surface.clone(),
            what: happened.what.clone(),
            dropped: area.lost,
        };
        let did = Box::new(Did { event, act });
        match self.speaker.say(Message::Happened(*installation, did)) {
            Ok(_) => area.lost = 0,
            Err(_) => area.lost += 1,
        }
    }
}
