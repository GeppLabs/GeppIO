//! Calls between plugins (the plugin API's design, §5 and §6.8). A consumer's
//! `endpoints.call` reaches the provider's running instance only once the gate let it
//! through: the consumer's own edge (authority), the chain, its pending budgets, and a
//! provider instance that is running and not busy. The provider sees the true immediate
//! caller (from the broker) and a call id its own channel gives when it takes the call; the
//! consumer sees only its request id. Neither sees the other's numbers or the chain.
//!
//! A call ends for its caller exactly once: answered by the provider, answered
//! `budgetExceeded`/`messageSize` for a reply too large (which counts as answered and failed),
//! cancelled by the caller, timed out, revoked, or ended with its provider (the caller gets
//! `unavailable`). A command returns no data in either direction: its caller gets `null`, or,
//! when the provider failed, `failed` without the provider's message. A call withdrawn before
//! the provider took it never reaches it; one it took gets `cancel`, and stays in its chain
//! until the provider answers it or ends (`instance.rs`). An answer after the call ended for
//! its caller is dropped.
//!
//! **Revocation is immediate:** after any change of grants, modes, the policy, trust or the
//! installed plugins, every call in flight is decided again as if it were made now: the
//! caller's edge (for a call made with a grant for once, every step but the grant itself,
//! which the call spent, and the call also ends when any grant of the caller for that edge
//! ends) and, for a protected endpoint, every plugin of its chain. A call that no longer
//! counts ends with `revoked`; its provider gets `cancel` and a late reply is dropped.

use geppio_fs::Disk;
use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{
    Call, CallId, DenyReason, Failure, ReplyError, RequestId, ToGuest,
};
use geppio_plugin_api::{Budget, CallKind, EndpointKey, Json, PluginRef};

use super::chain;
use super::instance::{Inbound, Instance, InstanceId, Outbound, Ticket, Undelivered, Waiting};
use super::{Broker, EndCause};
use crate::activity::About;
use crate::authority::{Need, Permit, Provider, Question, counts_without_grant, decide};
use crate::grant::{Ended, Subject};
use crate::time::Time;

/// The most calls a provider's instance serves or has waiting at once; the next caller gets
/// `unavailable`.
pub const PROVIDER_CALLS: usize = 64;

/// A call a consumer asked for.
#[derive(Debug)]
pub(super) struct Outgoing {
    pub(super) provider: PluginRef,
    pub(super) kind: CallKind,
    pub(super) key: EndpointKey,
    pub(super) input: Json,
    pub(super) timeout_ms: Option<u64>,
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

impl<D: Disk> Broker<D> {
    /// `endpoints.call` from `instance`: `None` when the call went to its provider (it is
    /// answered later), or the refusal.
    pub(super) fn call(
        &mut self,
        instance: InstanceId,
        id: RequestId,
        outgoing: Outgoing,
        now: Time,
    ) -> Option<Result<Json, ReplyError>> {
        let need = Need::Edge {
            provider: outgoing.provider.clone(),
            key: outgoing.key.clone(),
        };
        let about = About::Edge {
            provider: outgoing.provider.clone(),
            key: outgoing.key.clone(),
        };
        let (provider, key) = (outgoing.provider.clone(), outgoing.key.clone());
        let permit = self.gate(instance, need, about, now, |broker| {
            broker
                .call_checks(instance, &provider, &key, now)
                .map(|_| ())
        });
        match permit.and_then(|permit| self.open(instance, id, permit, outgoing, now)) {
            Ok(()) => None,
            Err(error) => Some(Err(error)),
        }
    }

    /// The checks after authority for a call: the chain, the caller's pending budgets, then a
    /// provider instance that runs and is not busy. The grants of the chain's plugins the
    /// call rests on.
    fn call_checks(
        &self,
        instance: InstanceId,
        provider: &PluginRef,
        key: &EndpointKey,
        now: Time,
    ) -> Result<Vec<crate::grant::GrantId>, ReplyError> {
        let caller = self
            .instances
            .get(&instance)
            .ok_or(ReplyError::Unavailable)?;
        let target = self
            .registry
            .by_ref(provider)
            .ok_or(ReplyError::Unavailable)?;
        let at = Provider {
            installation: &target.installation,
            manifest: &target.manifest,
        };
        let protected = target.manifest.exposure(key).is_some_and(|e| e.protected());
        let path = chain::of(caller);
        let conditions = self.conditions(now);
        let members = chain::check(
            &path,
            at,
            key,
            protected,
            &self.grants,
            &self.registry,
            &conditions,
        )
        .ok_or(ReplyError::Denied(DenyReason::Chain))?;
        // Requests other than calls are answered at once, so the pending ones are calls.
        let pending = count(caller.requests.len());
        if pending >= DEFAULTS.pending_requests() {
            return Err(ReplyError::BudgetExceeded(Budget::PendingRequests));
        }
        if pending >= DEFAULTS.pending_calls() {
            return Err(ReplyError::BudgetExceeded(Budget::PendingCalls));
        }
        let running = target.instance.and_then(|id| self.instances.get(&id));
        if running.is_none_or(|p| p.load() >= PROVIDER_CALLS) {
            return Err(ReplyError::Unavailable);
        }
        Ok(members)
    }

    /// Queues the call `permit` allows for its provider's instance; the chain's grants it
    /// rests on count as used.
    fn open(
        &mut self,
        instance: InstanceId,
        id: RequestId,
        permit: Permit,
        outgoing: Outgoing,
        now: Time,
    ) -> Result<(), ReplyError> {
        let Need::Edge { provider, key } = permit.need() else {
            return Err(ReplyError::Denied(DenyReason::NotDeclared));
        };
        let members = self.call_checks(instance, provider, key, now)?;
        let target = self
            .registry
            .by_ref(provider)
            .ok_or(ReplyError::Unavailable)?;
        let provider_installation = target.installation.clone();
        let provider_id = target.instance.ok_or(ReplyError::Unavailable)?;
        let caller = self
            .instances
            .get(&instance)
            .ok_or(ReplyError::Unavailable)?;
        let caller_ref = caller.installation.plugin().clone();
        let checked = chain::of(caller);
        let mut carried = checked.clone();
        carried.insert(caller.installation.clone());
        // A grant for once is gone once spent: such a call is not decided again by its grant.
        let once = permit
            .allowed()
            .grant()
            .is_some_and(|grant| self.grants.grants().all(|g| g.id() != grant));
        self.next_ticket = self
            .next_ticket
            .checked_add(1)
            .ok_or(ReplyError::Unavailable)?;
        let ticket = Ticket(self.next_ticket);
        for grant in members {
            let _ = self.grants.spend(grant, now);
        }
        let target = self
            .instances
            .get_mut(&provider_id)
            .ok_or(ReplyError::Unavailable)?;
        let inbound = Inbound {
            ticket,
            caller: instance,
            request: id,
            kind: outgoing.kind,
            chain: carried,
        };
        let undelivered = Undelivered {
            inbound,
            name: key.name.clone(),
            version: key.version,
            caller: caller_ref,
            input: outgoing.input,
        };
        target.undelivered.insert(ticket, undelivered);
        target.outbox.push_back(Waiting::Call(ticket));
        let limit = DEFAULTS.call_timeout_ms();
        let timeout = outgoing.timeout_ms.unwrap_or(limit).min(limit);
        let outbound = Outbound {
            provider: provider_id,
            provider_installation,
            ticket,
            key: key.clone(),
            once,
            chain: checked,
            deadline: now.after(timeout),
        };
        if let Some(caller) = self.instances.get_mut(&instance) {
            caller.requests.insert(id, outbound);
        }
        Ok(())
    }

    /// `instance` takes the call `ticket`: its channel gives it an id now. `None` when the
    /// call was withdrawn, or the channel has no id left (the instance then ends).
    pub(super) fn deliver_call(&mut self, instance: InstanceId, ticket: Ticket) -> Option<ToGuest> {
        let current = self.instances.get_mut(&instance)?;
        let undelivered = current.undelivered.remove(&ticket)?;
        let Some(id) = current.channel.next_call_id() else {
            current.undelivered.insert(ticket, undelivered);
            self.end(instance, EndCause::Exhausted);
            return None;
        };
        let inbound = undelivered.inbound;
        let kind = inbound.kind;
        current.serving.insert(id, inbound);
        Some(ToGuest::Call(Call {
            id,
            kind,
            name: undelivered.name,
            version: undelivered.version,
            caller: undelivered.caller,
            input: undelivered.input,
        }))
    }

    /// The provider `instance` answered its call `call` (or its answer was too large): the
    /// caller gets it, a command only `null` or `failed` without a message. An answer to a call
    /// its caller stopped waiting for takes the call out of the provider's chain and is
    /// dropped; any other is dropped.
    pub(super) fn served(
        &mut self,
        instance: InstanceId,
        call: CallId,
        outcome: Result<Json, ReplyError>,
    ) {
        let Some(provider) = self.instances.get_mut(&instance) else {
            return;
        };
        if provider.orphans.remove(&call).is_some() {
            return;
        }
        let Some(inbound) = provider.serving.remove(&call) else {
            return;
        };
        let outcome = match (inbound.kind, outcome) {
            (CallKind::Command, Ok(_)) => Ok(Json::null()),
            (CallKind::Command, Err(ReplyError::Failed(Failure::Provider { .. }))) => {
                Err(ReplyError::Failed(Failure::Provider { message: None }))
            }
            (_, outcome) => outcome,
        };
        self.answer(inbound.caller, inbound.request, inbound.ticket, outcome);
    }

    /// Answers `caller`'s pending call `request`, if it still waits for `ticket`.
    pub(super) fn answer(
        &mut self,
        caller: InstanceId,
        request: RequestId,
        ticket: Ticket,
        outcome: Result<Json, ReplyError>,
    ) {
        let Some(current) = self.instances.get_mut(&caller) else {
            return;
        };
        if current
            .requests
            .get(&request)
            .is_some_and(|o| o.ticket == ticket)
        {
            current.requests.remove(&request);
            current.send(ToGuest::Reply {
                id: request,
                outcome,
            });
        }
    }

    /// `instance` stopped waiting for its request `request`: a call is withdrawn from its
    /// provider; no reply is sent.
    pub(super) fn cancel(&mut self, instance: InstanceId, request: RequestId) {
        let outbound = self
            .instances
            .get_mut(&instance)
            .and_then(|current| current.requests.remove(&request));
        if let Some(outbound) = outbound {
            self.withdraw(outbound.provider, outbound.ticket);
        }
    }

    /// Withdraws the call `ticket` from `provider`: not taken yet, it never will be; taken,
    /// the provider gets `cancel` and the call stays in its chain until it answers.
    pub(super) fn withdraw(&mut self, provider: InstanceId, ticket: Ticket) {
        let Some(target) = self.instances.get_mut(&provider) else {
            return;
        };
        if let Some(call) = target.abandon(ticket) {
            target.send(ToGuest::Cancel(call));
        }
    }

    /// Ends `caller`'s pending call `request` with `outcome`, withdrawing it from its provider.
    fn end_call(
        &mut self,
        caller: InstanceId,
        request: RequestId,
        outcome: Result<Json, ReplyError>,
    ) {
        let outbound = self
            .instances
            .get_mut(&caller)
            .and_then(|current| current.requests.remove(&request));
        let Some(outbound) = outbound else {
            return;
        };
        self.withdraw(outbound.provider, outbound.ticket);
        if let Some(current) = self.instances.get_mut(&caller) {
            current.send(ToGuest::Reply {
                id: request,
                outcome,
            });
        }
    }

    /// Answers `timeout` to every call whose deadline passed at `now`.
    pub(super) fn timeouts(&mut self, now: Time) {
        let due: Vec<(InstanceId, RequestId)> = self
            .instances
            .iter()
            .flat_map(|(id, instance)| {
                instance
                    .requests
                    .iter()
                    .filter(|(_, outbound)| outbound.deadline <= now)
                    .map(|(request, _)| (*id, *request))
            })
            .collect();
        for (caller, request) in due {
            self.end_call(caller, request, Err(ReplyError::Timeout));
        }
    }

    /// Decides every call in flight and every subscription again after a change that ended
    /// `ended` (see the module documentation): what no longer counts ends.
    pub(super) fn recheck(&mut self, now: Time, ended: &[Ended]) {
        let revoked: Vec<(InstanceId, RequestId)> = self
            .instances
            .iter()
            .flat_map(|(id, instance)| {
                instance
                    .requests
                    .iter()
                    .filter(|(_, outbound)| !self.still_counts(instance, outbound, ended, now))
                    .map(|(request, _)| (*id, *request))
            })
            .collect();
        for (caller, request) in revoked {
            self.end_call(caller, request, Err(ReplyError::Revoked));
        }
        self.recheck_subscriptions(now);
    }

    /// Whether the call `outbound` of `caller` would still be allowed now.
    fn still_counts(
        &self,
        caller: &Instance,
        outbound: &Outbound,
        ended: &[Ended],
        now: Time,
    ) -> bool {
        let Some(plugin) = self.registry.get(caller.installation.id()) else {
            return false;
        };
        let Some(target) = self
            .registry
            .get(outbound.provider_installation.id())
            .filter(|t| t.installation == outbound.provider_installation)
        else {
            return false;
        };
        let provider = Provider {
            installation: &target.installation,
            manifest: &target.manifest,
        };
        let need = Need::Edge {
            provider: target.installation.plugin().clone(),
            key: outbound.key.clone(),
        };
        let question = Question {
            caller: &caller.installation,
            manifest: &plugin.manifest,
            need: &need,
            provider: Some(provider),
        };
        let conditions = self.conditions(now);
        let allowed = if outbound.once {
            let edge_ended = ended.iter().any(|end| {
                end.holder == caller.installation
                    && matches!(&end.subject, Subject::Edge(edge)
                        if edge.provider == outbound.provider_installation && edge.key == outbound.key)
            });
            !edge_ended && counts_without_grant(&question, &conditions)
        } else {
            decide(&self.grants, &question, &conditions)
                .allowed()
                .is_some()
        };
        let protected = target
            .manifest
            .exposure(&outbound.key)
            .is_some_and(|e| e.protected());
        allowed
            && chain::check(
                &outbound.chain,
                provider,
                &outbound.key,
                protected,
                &self.grants,
                &self.registry,
                &conditions,
            )
            .is_some()
    }
}
