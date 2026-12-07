//! The broker driven by [`PluginHost`] with the in-memory runtime: each plugin is a script,
//! every time comes from the test, and what each plugin received is read back decoded.

use geppio_plugin_api::protocol::{
    LogLevel, MethodCall, ReplyError, RequestId, StartReason, ToGuest, ToHost,
};
use geppio_plugin_api::{Name, PluginText};
use serde_json::Value;

use super::*;
use crate::plugin_host::PluginHost;
use crate::testing::{self, MemoryRuntime, Script};

pub(super) type Host = PluginHost<MemoryRuntime, MemoryDisk>;

/// `now()` plus `ms`.
pub(super) fn at(ms: u64) -> Time {
    now().after(ms)
}

/// A script that sends what `first` sends, then `started`, when its instance starts, and
/// gives every other frame to `then`.
pub(super) fn on_start(
    first: impl Fn(&mut testing::Guest<'_>) + 'static,
    mut then: impl FnMut(&ToGuest, &mut testing::Guest<'_>) + 'static,
) -> Script {
    Box::new(move |frame, guest| match frame {
        ToGuest::Init(_) => {
            first(guest);
            guest.started();
        }
        other => then(other, guest),
    })
}

/// A store that answers every call with what it was given.
pub(super) fn echo() -> Script {
    testing::starting(|frame, guest| {
        if let ToGuest::Call(call) = frame {
            guest.reply(call.id, call.input.clone());
        }
    })
}

/// `storage.set` of `key` to `value`.
pub(super) fn keep(key: &str, value: Value) -> MethodCall {
    MethodCall::StorageSet {
        key: skey(key),
        value: json(value),
    }
}

/// `storage.get` of `key`.
pub(super) fn read(key: &str) -> MethodCall {
    MethodCall::StorageGet { key: skey(key) }
}

/// `timer.set` of `name`, due after `after_ms`, repeating every `every_ms`.
pub(super) fn timer(name: &str, after_ms: u64, every_ms: Option<u64>) -> MethodCall {
    MethodCall::TimerSet {
        name: Name::parse(name).unwrap(),
        after_ms,
        every_ms,
    }
}

/// A log line.
pub(super) fn line(text: &str) -> ToHost {
    ToHost::Log {
        level: LogLevel::Info,
        message: PluginText::new(text, 2_000).unwrap(),
    }
}

/// The reply to request `n` among `frames`.
pub(super) fn reply_to(frames: &[ToGuest], n: u64) -> Option<Result<Value, ReplyError>> {
    let id = RequestId::new(n).unwrap();
    frames.iter().find_map(|frame| match frame {
        ToGuest::Reply { id: got, outcome } if *got == id => {
            Some(outcome.clone().map(|value| value.value().clone()))
        }
        _ => None,
    })
}

/// How many timer events of `name` are among `frames`.
pub(super) fn timer_events(frames: &[ToGuest], name: &str) -> usize {
    frames
        .iter()
        .filter(|frame| {
            matches!(frame, ToGuest::Event(geppio_plugin_api::protocol::Event::Timer { name: n })
                if n.as_str() == name)
        })
        .count()
}

/// The usual three plugins, driven by a host.
pub(super) struct Lab {
    pub(super) host: Host,
    pub(super) reader: InstallationId,
    pub(super) store: InstallationId,
    seen: Vec<(String, ToGuest)>,
}

impl Lab {
    pub(super) fn new(w: World<MemoryDisk>) -> Lab {
        Lab {
            host: PluginHost::new(w.broker, MemoryRuntime::new()),
            reader: w.reader,
            store: w.store,
            seen: Vec::new(),
        }
    }

    /// Every instance of `plugin` runs a script `make` makes.
    pub(super) fn script(&mut self, plugin: &str, make: impl Fn() -> Script + 'static) {
        self.host.runtime().script(plugin, make);
    }

    /// Starts an instance of `installation` on demand at `at`, and runs what waits.
    pub(super) fn wake(&mut self, installation: InstallationId, at: Time) -> InstanceId {
        let id = self
            .host
            .broker_mut()
            .activate(installation, StartReason::Demand, at)
            .unwrap();
        self.host.pump(at);
        id
    }

    /// The frames the instances of `plugin` received since the last look.
    pub(super) fn seen(&mut self, plugin: &str) -> Vec<ToGuest> {
        self.seen.extend(self.host.runtime().take_received());
        let (mine, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.seen)
            .into_iter()
            .partition(|(id, _)| id == plugin);
        self.seen = others;
        mine.into_iter().map(|(_, frame)| frame).collect()
    }

    /// How `installation`'s last instance ended.
    pub(super) fn ended(&self, installation: InstallationId) -> Option<super::super::EndCause> {
        self.host
            .broker()
            .ends(installation)
            .last()
            .map(|end| end.cause.clone())
    }
}
