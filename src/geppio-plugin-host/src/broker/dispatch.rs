//! [`Broker::dispatch`]: one frame of one instance, read by that instance's channel and acted
//! on (see the broker's documentation for the order of the checks).

use geppio_fs::Disk;
use geppio_plugin_api::protocol::{
    Failure, GuestError, LogLevel, MethodCall, Opened, Received, ReplyError, RequestId, ToHost,
};
use geppio_plugin_api::{Budget, Capability, EndpointKey, EndpointKind, Json, PluginText, limits};

use super::calls::Outgoing;
use super::instance::InstanceId;
use super::{Broker, Dispatched, EndCause};
use crate::activity::{About, Verdict};
use crate::authority::{Conditions, Need, Permit, Provider, Question, authorize, decide};
use crate::error::HostError;
use crate::service::Wait;
use crate::time::Now;

/// The line in a plugin's log for an answer of its own that was too large: only the caller is told by
/// the protocol, and the provider's handler ended well.
const TOO_LARGE: &str = "endpoints.handle: an answer was too large or too heavy for another \
                         plugin, so its caller got nothing of it";

/// What the activity log records for a refusal.
fn verdict_of(error: &ReplyError) -> Verdict {
    match error {
        ReplyError::Denied(reason) => Verdict::Denied(*reason),
        ReplyError::BudgetExceeded(budget) => Verdict::Refused(*budget),
        ReplyError::Invalid { .. } => Verdict::Invalid,
        _ => Verdict::Unavailable,
    }
}

/// A capability need without a scope.
fn capability(capability: Capability) -> Need {
    Need::Capability {
        capability,
        scope: None,
    }
}

/// The need of a capability without a scope, and what its decision is recorded about.
pub(super) fn need_of(which: Capability) -> (Need, About) {
    (capability(which), About::Capability(which))
}

impl<D: Disk> Broker<D> {
    /// Reads one frame `bytes` that `instance` sent and acts on it, at `now`: the one way
    /// anything an instance sends reaches the host. The frame is read by the instance's own
    /// channel, so only a frame that channel accepted is acted on, in that instance's
    /// sequence; the caller is the instance's installation, never anything in the frame. A
    /// frame the shipped prelude never sends ends the instance ([`Dispatched::Ended`]), with
    /// no effect; so does a request that leaves more owed to it than may wait
    /// ([`EndCause::Owed`]), once it was answered. `Unknown` for an instance this broker does
    /// not hold.
    ///
    /// It takes bytes, never a typed frame, so nothing reaches the host around the channel,
    /// and only the runtime's driver ([`PluginHost`](crate::PluginHost)) calls it, with the
    /// instance it delivered to: neither a runtime nor the code that embeds the host can hand
    /// it a frame as some instance's:
    ///
    /// ```compile_fail
    /// use geppio_plugin_host::{Monotonic, Now, Time};
    /// fn around<D: geppio_fs::Disk>(broker: &mut geppio_plugin_host::broker::Broker<D>,
    ///                               instance: geppio_plugin_host::broker::InstanceId) {
    ///     let now = Now { monotonic: Monotonic::ORIGIN, wall: Time::EPOCH };
    ///     let _ = broker.dispatch(instance, b"{}", now);
    /// }
    /// ```
    pub(crate) fn dispatch(
        &mut self,
        instance: InstanceId,
        bytes: &[u8],
        now: Now,
    ) -> Result<Dispatched, HostError> {
        let current = self
            .instances
            .get_mut(&instance)
            .ok_or(HostError::Unknown)?;
        let received = match current.channel.open(bytes) {
            Err(problem) => {
                self.end(instance, EndCause::Frame(problem), now);
                return Ok(Dispatched::Ended);
            }
            Ok(Opened::Render(render)) => {
                let bytes = bytes.len();
                return Ok(self.asks(instance, render.id(), now, |broker| {
                    Some(broker.ui_render(instance, &render, bytes, now))
                }));
            }
            Ok(Opened::Read(received)) => received,
        };
        match received {
            Received::Refused { id, error, .. } => {
                let error = if self.within_rate(instance, now) {
                    error
                } else {
                    ReplyError::BudgetExceeded(Budget::Rate)
                };
                self.decided(instance, About::Request, verdict_of(&error), now);
                self.reply(instance, id, Err(error));
                Ok(self.asked(instance, now))
            }
            Received::ReplyTooLarge { id } => {
                self.told_too_large(instance, now);
                self.served(
                    instance,
                    id,
                    Err(ReplyError::BudgetExceeded(Budget::MessageSize)),
                );
                Ok(Dispatched::Read)
            }
            Received::Frame(frame) => Ok(self.frame(instance, frame.into_frame(), now)),
        }
    }

    /// Tells the author of `instance`'s plugin that an answer of it was too large, unless its log
    /// ends with that very line: who asks again and again for such an answer does not push out of
    /// the log what the plugin wrote there.
    fn told_too_large(&mut self, instance: InstanceId, now: Now) {
        let owner = self.instances.get(&instance).map(|it| &it.installation);
        let last = owner.and_then(|owner| self.logs.last(owner));
        if last.is_some_and(|line| line.raw() == TOO_LARGE) {
            return;
        }
        if let Some(line) = PluginText::new(TOO_LARGE, limits::LOG_UNITS) {
            self.log_line(instance, LogLevel::Warn, line, now);
        }
    }

    /// `instance` made a request: it goes on, unless more is owed to it than may wait. Only a
    /// request of its own ends it so; what another plugin or the clock brings it never does.
    fn asked(&mut self, instance: InstanceId, now: Now) -> Dispatched {
        if !self.over_owed(instance) {
            return Dispatched::Read;
        }
        self.end(instance, EndCause::Owed, now);
        Dispatched::Ended
    }

    /// Whether `instance`'s next request is within its rate: every request takes one, a
    /// refused one included, and the rate is answered before any other refusal.
    fn within_rate(&mut self, instance: InstanceId, now: Now) -> bool {
        self.instances
            .get_mut(&instance)
            .is_some_and(|current| current.rate.take(now.monotonic))
    }

    /// The request `id` of `instance`: `act` does what it asks and gives the answer, or none when
    /// that comes later. The rate comes first; then an instance with more waiting for it than its
    /// share asks nothing more until it took some.
    fn asks(
        &mut self,
        instance: InstanceId,
        id: RequestId,
        now: Now,
        act: impl FnOnce(&mut Self) -> Option<Result<Json, ReplyError>>,
    ) -> Dispatched {
        let refused = if !self.within_rate(instance, now) {
            Some(Budget::Rate)
        } else if self.over_queued(instance) {
            Some(Budget::MessageSize)
        } else {
            None
        };
        let outcome = match refused {
            None => act(self),
            Some(budget) => {
                let error = ReplyError::BudgetExceeded(budget);
                self.decided(instance, About::Request, verdict_of(&error), now);
                Some(Err(error))
            }
        };
        if let Some(outcome) = outcome {
            self.reply(instance, id, outcome);
        }
        self.asked(instance, now)
    }

    fn frame(&mut self, instance: InstanceId, frame: ToHost, now: Now) -> Dispatched {
        match frame {
            ToHost::Request { id, call } => {
                return self.asks(instance, id, now, |broker| {
                    broker.request(instance, id, call, now)
                });
            }
            ToHost::Reply { id, outcome } => {
                let outcome = outcome.map_err(|error| match error {
                    GuestError::Failed { message } => {
                        ReplyError::Failed(Failure::Provider { message })
                    }
                    GuestError::Unavailable => ReplyError::Unavailable,
                });
                self.served(instance, id, outcome);
            }
            ToHost::Cancel(id) => self.cancel(instance, id),
            ToHost::Log { level, message } => self.log_line(instance, level, message, now),
            ToHost::Started => {}
            ToHost::StartFailed(text) => {
                self.end(instance, EndCause::StartFailed(text), now);
                return Dispatched::Ended;
            }
        }
        Dispatched::Read
    }

    /// One request within the rate. Every method of the API is here, and none gives, changes
    /// or confirms a grant or a mode: the host's own methods are not reachable from a frame.
    /// `None` when its answer comes later.
    fn request(
        &mut self,
        instance: InstanceId,
        id: RequestId,
        call: MethodCall,
        now: Now,
    ) -> Option<Result<Json, ReplyError>> {
        let caller = self.instances.get(&instance)?.installation.clone();
        let outcome = match call {
            MethodCall::StorageGet { key } => {
                let (need, about) = need_of(Capability::Storage);
                self.gate(instance, need, about, now, |_| Ok(()))
                    .and_then(|permit| self.storage.get(permit, &key))
            }
            MethodCall::StorageSet { key, value } => {
                let (need, about) = need_of(Capability::Storage);
                let permit = self.gate(instance, need, about, now, |broker| {
                    broker.storage.fits(&caller, &key, &value)
                });
                permit.and_then(|permit| self.storage.set(permit, key, value))
            }
            MethodCall::StorageDelete { key } => {
                let (need, about) = need_of(Capability::Storage);
                self.gate(instance, need, about, now, |_| Ok(()))
                    .and_then(|permit| self.storage.delete(permit, &key))
            }
            MethodCall::StorageKeys => {
                let (need, about) = need_of(Capability::Storage);
                self.gate(instance, need, about, now, |_| Ok(()))
                    .and_then(|permit| self.storage.keys(permit))
            }
            MethodCall::TimerSet {
                name,
                after_ms,
                every_ms,
            } => {
                let wait = Wait { after_ms, every_ms };
                self.timer_set(instance, &caller, name, wait, now)
            }
            MethodCall::TimerClear { name } => self.timer_clear(instance, &name, now),
            MethodCall::EndpointsCall {
                provider,
                kind,
                name,
                version,
                input,
                timeout_ms,
            } => {
                let key = EndpointKey {
                    kind: kind.kind(),
                    name,
                    version,
                };
                let outgoing = Outgoing {
                    provider,
                    kind,
                    key,
                    input,
                    timeout_ms,
                };
                // Once accepted, the provider's answer, a timeout or a revocation replies later.
                return self.call(instance, id, outgoing, now);
            }
            MethodCall::EndpointsEmit {
                name,
                version,
                payload,
            } => {
                let key = EndpointKey {
                    kind: EndpointKind::Event,
                    name,
                    version,
                };
                self.emit(instance, key, payload, now)
            }
            // Its channel leaves the tree of every one unread, so none comes here.
            MethodCall::UiRender { .. } => Err(ReplyError::Unavailable),
            MethodCall::UiValues { source, values } => {
                self.ui_values(instance, &source, values, now)
            }
            MethodCall::UiFocus { surface, target } => {
                self.ui_focus(instance, surface, target, now)
            }
            MethodCall::UiShow { surface } => self.ui_show(instance, surface, now),
        };
        Some(outcome)
    }

    /// Answers `instance`'s request `id`.
    pub(super) fn reply(
        &mut self,
        instance: InstanceId,
        id: RequestId,
        outcome: Result<Json, ReplyError>,
    ) {
        if let Some(current) = self.instances.get_mut(&instance) {
            let slice = current.slice_now();
            current.answer(id, outcome, slice);
        }
    }

    /// Records a decision about `instance`'s request in its installation's activity log.
    pub(super) fn decided(
        &mut self,
        instance: InstanceId,
        about: About,
        verdict: Verdict,
        now: Now,
    ) {
        if let Some(caller) = self.instances.get(&instance).map(|i| i.installation.id()) {
            self.grants
                .record_decision(caller, about, verdict, now.wall);
        }
    }

    /// The gate every request with an effect passes: the effective authority for `need`
    /// (decided first, so a refusal spends nothing), then `more` (the checks the design puts
    /// after authority: the chain, the budgets, whether the target is available), then
    /// [`authorize`], whose [`Permit`] is the only value the services act on. The decision
    /// is recorded about `about`.
    pub(super) fn gate(
        &mut self,
        instance: InstanceId,
        need: Need,
        about: About,
        now: Now,
        more: impl FnOnce(&Self) -> Result<(), ReplyError>,
    ) -> Result<Permit, ReplyError> {
        let permit = self.permit(instance, &need, now, more);
        let verdict = match &permit {
            Ok(_) => Verdict::Allowed,
            Err(error) => verdict_of(error),
        };
        self.decided(instance, about, verdict, now);
        permit
    }

    fn permit(
        &mut self,
        instance: InstanceId,
        need: &Need,
        now: Now,
        more: impl FnOnce(&Self) -> Result<(), ReplyError>,
    ) -> Result<Permit, ReplyError> {
        self.worked();
        let caller = self
            .instances
            .get(&instance)
            .ok_or(ReplyError::Unavailable)?
            .installation
            .clone();
        let plugin = self
            .registry
            .get(caller.id())
            .ok_or(ReplyError::Unavailable)?;
        let provider = match need {
            Need::Edge { provider, .. } => self.registry.by_ref(provider).map(|p| Provider {
                installation: &p.installation,
                manifest: &p.manifest,
            }),
            _ => None,
        };
        let question = Question {
            caller: &caller,
            manifest: &plugin.manifest,
            need,
            provider,
        };
        let conditions = Conditions {
            trust: self.trust,
            policy: &self.policy,
            now: now.wall,
        };
        if let Some(reason) = decide(&self.grants, &question, &conditions).denied() {
            return Err(ReplyError::Denied(reason));
        }
        more(self)?;
        authorize(&mut self.grants, &question, &conditions).map_err(ReplyError::Denied)
    }

    /// A log line: one way, never counted in the rate. The plugin's text is kept as it wrote
    /// it in its log (shown only escaped). Under a policy that refuses `log` it is dropped,
    /// and that refusal recorded.
    pub(super) fn log_line(
        &mut self,
        instance: InstanceId,
        level: LogLevel,
        text: PluginText,
        now: Now,
    ) {
        match self.permit(instance, &capability(Capability::Log), now, |_| Ok(())) {
            Ok(permit) => {
                let _ = self.logs.append(permit, level, text, now);
            }
            Err(error) => {
                let about = About::Capability(Capability::Log);
                self.decided(instance, about, verdict_of(&error), now);
            }
        }
    }
}
