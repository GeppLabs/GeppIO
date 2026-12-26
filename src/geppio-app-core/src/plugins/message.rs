//! What the application asks the plugins' thread, and what it is answered: plain values, so
//! nothing of the host crosses to another thread.

use std::sync::Arc;
use std::time::Duration;

use geppio_fs::Disk;
use geppio_plugin_api::protocol::UiEvent;
use geppio_plugin_api::{Locale, Manifest, SurfaceName, Texts};
use geppio_plugin_host::authority::Trust;
use geppio_plugin_host::broker::{
    Act, Broker, DataChoice, Edition, InstanceEnd, Placement, Run, Saved,
};
use geppio_plugin_host::{Control, HostError, Installation, InstallationId, LogRecord, Now};

/// A plugin the application has, with what the host runs it from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// Its identity on this machine.
    pub installation: Installation,
    /// Its manifest, checked.
    pub manifest: Manifest,
    /// Its entry file's bytes, shared: they may be megabytes, and nothing copies them.
    pub code: Arc<[u8]>,
    /// Whether the person left it enabled. A disabled one is there, with what it was granted, and
    /// nothing starts it until [`Message::Resume`]. The host stores nothing of this. Whoever sends
    /// the two keeps it for the next start: [`Message::Disable`] as it is sent, since the end may
    /// come before it is read, and [`Message::Resume`] once it is answered.
    pub enabled: bool,
}

impl Installed {
    /// Installs it the way `by` does, and keeps it from starting when it is disabled.
    pub(super) fn install<'a, D: Disk>(
        self,
        control: &mut Control<'a, D>,
        by: impl FnOnce(
            &mut Control<'a, D>,
            Installation,
            Manifest,
            Arc<[u8]>,
        ) -> Result<Saved, HostError>,
    ) -> Result<Saved, HostError> {
        let id = self.installation.id();
        let saved = by(control, self.installation, self.manifest, self.code)?;
        if !self.enabled {
            control.disable(id)?;
        }
        Ok(saved)
    }
}

/// The number of a message, for telling its answer from the others'.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestNo(pub(super) u64);

/// What the person did in a surface of a plugin, or on its status item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Did {
    /// Where, and what.
    pub event: UiEvent,
    /// Which act of theirs it is, and on what they did it. [`Act::ago_ms`] is how long ago it was
    /// when this was sent: the thread adds the time it waited.
    pub act: Act,
}

/// What a message is about. Those about the same are done in the order they were sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum About {
    /// One plugin.
    Plugin(InstallationId),
    /// The open workspace.
    Workspace,
    /// The interface itself.
    Interface,
}

/// What the person, or the application for them, asks of the host.
#[derive(Clone, Debug)]
pub enum Message {
    /// Install a plugin (it runs once something needs it). It starts with no grant, whatever was
    /// left of one with its id; its answer says whether the file still holds any
    /// ([`Start::known`](super::Start::known)).
    Install(Box<Installed>),
    /// Uninstall one, keeping or removing its own data; also one that is only among those that
    /// were installed before ([`Start::known`](super::Start::known)).
    Uninstall(InstallationId, DataChoice),
    /// Stop its instance; the next event starts another.
    Stop(InstallationId),
    /// Stop it and keep it from starting, for this run.
    Pause(InstallationId),
    /// Stop it and keep it from starting.
    Disable(InstallationId),
    /// Let it run again.
    Resume(InstallationId),
    /// The open workspace is trusted, or not.
    Trust(Trust),
    /// The interface's language: the plugins that start from here on are told it. Those that run go
    /// on as they are.
    Locale(Locale),
    /// Copy what a screen shows of it.
    Show(InstallationId),
    /// Its text tables, read from the files that the manifest of this edition of it names.
    Texts(InstallationId, Edition, Arc<Texts>),
    /// Where one of its widgets or panels is now.
    Place(InstallationId, SurfaceName, Placement),
    /// The person did something in what it shows. It has no answer: what the plugin does about it
    /// is told as whatever else it does, and nobody is woken for a key that changes nothing.
    Happened(InstallationId, Box<Did>),
}

/// What became of a [`Message`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Done, and what became of it on disk.
    Saved(Saved),
    /// Done; nothing of it is stored.
    Done,
    /// Refused, with nothing changed.
    Refused(HostError),
    /// What [`Message::Show`] asked for.
    Shown(Box<Shown>),
}

/// What a screen shows of one plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Whether it may run.
    pub run: Run,
    /// Whether an instance of it runs now.
    pub running: bool,
    /// Its own log, the oldest line first.
    pub log: Vec<LogRecord>,
    /// How many of its lines were dropped.
    pub log_dropped: u64,
    /// Its instances that ended lately, the oldest first.
    pub ends: Vec<InstanceEnd>,
    /// What it computed in the last minute, in microseconds.
    pub computed_us: u64,
}

impl Message {
    /// What it is about.
    pub(super) fn about(&self) -> About {
        match self {
            Message::Install(plugin) => About::Plugin(plugin.installation.id()),
            Message::Uninstall(id, _)
            | Message::Stop(id)
            | Message::Pause(id)
            | Message::Disable(id)
            | Message::Resume(id)
            | Message::Show(id)
            | Message::Texts(id, ..)
            | Message::Place(id, ..)
            | Message::Happened(id, _) => About::Plugin(*id),
            Message::Trust(_) => About::Workspace,
            Message::Locale(_) => About::Interface,
        }
    }

    /// Whether it takes away what a plugin may do: such a message goes before those about anything
    /// else (`waiting.rs`), and has places of its own ([`RESERVED`](super::RESERVED)).
    pub(super) fn takes_away(&self) -> bool {
        match self {
            Message::Uninstall(..)
            | Message::Stop(_)
            | Message::Pause(_)
            | Message::Disable(_)
            | Message::Trust(Trust::NotTrusted) => true,
            Message::Install(_)
            | Message::Resume(_)
            | Message::Trust(Trust::Trusted)
            | Message::Locale(_)
            | Message::Show(_)
            | Message::Texts(..)
            | Message::Place(..)
            | Message::Happened(..) => false,
        }
    }

    /// Whether it changes for good what is stored: such a message is applied even when the end
    /// was asked before it was read, or what the person did just before leaving is undone at
    /// the next start.
    pub(super) fn lasts(&self) -> bool {
        match self {
            Message::Uninstall(..) => true,
            Message::Install(_)
            | Message::Stop(_)
            | Message::Pause(_)
            | Message::Disable(_)
            | Message::Resume(_)
            | Message::Trust(_)
            | Message::Locale(_)
            | Message::Show(_)
            | Message::Texts(..)
            | Message::Place(..)
            | Message::Happened(..) => false,
        }
    }

    /// The same, read `waited` after it was sent: what the person did is that much longer ago.
    pub(super) fn after(mut self, waited: Duration) -> Message {
        if let Message::Happened(_, did) = &mut self {
            let waited = u64::try_from(waited.as_millis()).unwrap_or(u64::MAX);
            did.act.ago_ms = did.act.ago_ms.saturating_add(waited);
        }
        self
    }

    /// Does it, at `now`; `None` for one that has no answer.
    pub(super) fn apply<D: Disk>(self, control: &mut Control<'_, D>, now: Now) -> Option<Answer> {
        Some(match self {
            Message::Install(plugin) => saved(plugin.install(control, Control::install_new)),
            Message::Uninstall(id, data) => saved(control.uninstall(id, data)),
            Message::Stop(id) => done(control.stop(id)),
            Message::Pause(id) => done(control.pause(id)),
            Message::Disable(id) => done(control.disable(id)),
            Message::Resume(id) => done(control.resume(id)),
            Message::Trust(trust) => {
                control.set_trust(trust);
                Answer::Done
            }
            Message::Locale(locale) => {
                control.set_locale(locale);
                Answer::Done
            }
            Message::Show(id) => shown(control, id, now),
            Message::Texts(id, edition, texts) => done(control.set_texts(id, edition, texts)),
            Message::Place(id, surface, placement) => done(control.place(id, &surface, placement)),
            Message::Happened(id, did) => {
                control.happened(id, did.event, did.act);
                return None;
            }
        })
    }
}

fn saved(outcome: Result<Saved, HostError>) -> Answer {
    outcome.map_or_else(Answer::Refused, Answer::Saved)
}

fn done(outcome: Result<(), HostError>) -> Answer {
    outcome.map_or_else(Answer::Refused, |()| Answer::Done)
}

fn shown<D: Disk>(broker: &Broker<D>, id: InstallationId, now: Now) -> Answer {
    let Some(run) = broker.run_state(id) else {
        return Answer::Refused(HostError::Unknown);
    };
    Answer::Shown(Box::new(Shown {
        run,
        running: broker.instance_of(id).is_some(),
        log: broker.log(id).cloned().collect(),
        log_dropped: broker.log_dropped(id),
        ends: broker.ends(id).cloned().collect(),
        computed_us: broker.computed_us(id, now),
    }))
}
