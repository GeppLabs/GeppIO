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
//! **What a call takes of its provider** is counted by the same rule, from when the call is
//! accepted until the provider answers it: its place, among [`PROVIDER_CALLS`], and what its
//! input weighs ([`Json::weight`]), among [`CALLER_BYTES`] for its caller and
//! [`QUEUED_BYTES`] for all. A handler keeps its input as long as it runs, so counting only what
//! waits would let callers fill a provider's memory with calls that it took one by one.
//!
//! **Revocation is immediate:** after any change of grants, modes, the policy or the
//! installed plugins, every call in flight is decided again as if it were made now: the
//! caller's edge (for a call made with a grant for once, every step but the grant itself,
//! which the call spent, and the call also ends when any grant of the caller for that edge
//! ends) and, for a protected endpoint, every plugin of its chain. A call that no longer
//! counts ends with `revoked`; its provider gets `cancel` and a late reply is dropped. A call
//! that, decided again, only a grant for once allows (the person replaced a lasting grant
//! with one for once) takes that grant, as a call made now would, and is held as such a call
//! from then on.

use geppio_fs::Disk;
use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{
    CallId, DenyReason, Failure, ReplyError, RequestId, StartReason,
};
use geppio_plugin_api::{Budget, CallKind, EndpointKey, Json, PluginRef};

use super::Broker;
use super::chain;
use super::instance::{
    Inbound, Instance, InstanceId, Outbound, REPLY_TAKE_MS, Ticket, Undelivered,
};
use super::registry::Run;
use super::waiting::cost;
use crate::activity::About;
use crate::authority::{Need, Permit, Provider, Question, counts_without_grant, decide};
use crate::grant::{Ended, GrantId, Lifetime, Subject};
use crate::time::Now;

/// The most calls that have a place at a provider's instance at once; the next caller gets
/// `unavailable`. A call has its place from when it is accepted until the provider answers it
/// or ends: one its caller gave up (cancelled, timed out, or ended) once the provider took it
/// keeps it, since its handler still runs, so callers that give up and call again bring a
/// provider no more than this many at a time. One plugin has at most
/// `DEFAULTS.pending_calls()` (32) of them at one provider, whichever of its instances called;
/// its next call to it is refused `budgetExceeded`/`pendingCalls`; the last [`KEPT_CALLS`] go
/// only to callers with few. A handler that never answers keeps its place for as long as its
/// instance runs: an idle one is suspended ([`IDLE_MS`](super::IDLE_MS)) and starts afresh; one
/// that may stay alive while idle, or that something reaches within every such span, runs on.
pub const PROVIDER_CALLS: usize = 64;

/// How many of a provider's places are left to callers that have fewer than [`FEW_CALLS`] there:
/// when no more are free, any other caller gets `unavailable`. So two callers cannot take all of
/// them; callers in number still can.
pub const KEPT_CALLS: usize = 16;

/// The calls at one provider with which a caller no longer has few.
pub const FEW_CALLS: usize = 4;

/// The most that the inputs of one plugin's calls may weigh at one provider, those it handles
/// included: past it, the next call is refused `budgetExceeded`/`pendingCalls`, so one caller
/// cannot fill what a provider may hold for others ([`QUEUED_BYTES`](super::QUEUED_BYTES)) and
/// make it unavailable to them.
pub const CALLER_BYTES: usize = 1_048_576;

/// Whether a call in flight still counts.
enum Counts {
    No,
    Yes,
    /// Only through this grant for once, not spent yet.
    Through(GrantId),
}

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
        now: Now,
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
        let weight = outgoing.input.weight();
        let permit = self.gate(instance, need, about, now, |broker| {
            broker
                .call_checks(instance, &provider, &key, weight, now)
                .map(|_| ())
        });
        match permit.and_then(|permit| self.open(instance, id, permit, (outgoing, weight), now)) {
            Ok(()) => None,
            Err(error) => Some(Err(error)),
        }
    }

    /// The checks after authority for a call: the chain, the caller's pending budgets (its
    /// calls; then its plugin's places at this provider and what its inputs weigh there,
    /// [`CALLER_BYTES`]), then a provider that may run (an instance is started for it when it
    /// runs none), with a place for this caller and room for an input of `weight`. The grants of
    /// the chain's plugins the call rests on.
    fn call_checks(
        &self,
        instance: InstanceId,
        provider: &PluginRef,
        key: &EndpointKey,
        weight: usize,
        now: Now,
    ) -> Result<Vec<GrantId>, ReplyError> {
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
        let from = caller.installation.id();
        let (calls, held) = running.map_or((0, 0), |provider| provider.load_of(from));
        if count(calls) >= DEFAULTS.pending_calls() || held.saturating_add(weight) > CALLER_BYTES {
            return Err(ReplyError::BudgetExceeded(Budget::PendingCalls));
        }
        let kept = if calls < FEW_CALLS { 0 } else { KEPT_CALLS };
        let free = PROVIDER_CALLS - running.map_or(0, Instance::load).min(PROVIDER_CALLS);
        let room = self.room(target.installation.id());
        if target.run != Run::Enabled || free <= kept || cost(weight) > room {
            return Err(ReplyError::Unavailable);
        }
        Ok(members)
    }

    /// Queues the call `permit` allows, whose input has this `weight`, for its provider's instance;
    /// the chain's grants it rests on count as used.
    fn open(
        &mut self,
        instance: InstanceId,
        id: RequestId,
        permit: Permit,
        (outgoing, weight): (Outgoing, usize),
        now: Now,
    ) -> Result<(), ReplyError> {
        let Need::Edge { provider, key } = permit.need() else {
            return Err(ReplyError::Denied(DenyReason::NotDeclared));
        };
        let members = self.call_checks(instance, provider, key, weight, now)?;
        let target = self
            .registry
            .by_ref(provider)
            .ok_or(ReplyError::Unavailable)?;
        let provider_installation = target.installation.clone();
        let provider_id = match target.instance {
            Some(running) => running,
            None => self
                .activate(provider_installation.id(), StartReason::Demand, now)
                .ok_or(ReplyError::Unavailable)?,
        };
        let caller = self
            .instances
            .get(&instance)
            .ok_or(ReplyError::Unavailable)?;
        let caller_ref = caller.installation.plugin().clone();
        let from = caller.installation.id();
        let carried = caller.slice_now();
        let mut chain = carried.chain.clone();
        chain.insert(caller.installation.clone());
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
            let _ = self.grants.spend(grant, now.wall);
        }
        let limit = DEFAULTS.call_timeout_ms();
        let timeout = outgoing.timeout_ms.unwrap_or(limit).min(limit);
        let deadline = now.monotonic.after(timeout);
        let target = self
            .instances
            .get_mut(&provider_id)
            .ok_or(ReplyError::Unavailable)?;
        let inbound = Inbound {
            ticket,
            caller: instance,
            from,
            deadline,
            request: id,
            kind: outgoing.kind,
            weight,
            chain,
        };
        let undelivered = Undelivered {
            inbound,
            name: key.name.clone(),
            version: key.version,
            caller: caller_ref,
            input: outgoing.input.encode(),
        };
        target.queue_call(ticket, undelivered);
        let outbound = Outbound {
            provider: provider_id,
            provider_installation,
            ticket,
            key: key.clone(),
            once,
            carried,
            deadline,
        };
        if let Some(caller) = self.instances.get_mut(&instance) {
            // A module that waits for this answer to start has until it can take it.
            if !caller.channel.started() {
                caller.start_by = caller.start_by.max(deadline.after(REPLY_TAKE_MS));
            }
            caller.requests.insert(id, outbound);
        }
        Ok(())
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
            (CallKind::Command, Err(_)) => {
                Err(ReplyError::Failed(Failure::Provider { message: None }))
            }
            (CallKind::Service, outcome) => outcome,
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
            && let Some(outbound) = current.requests.remove(&request)
        {
            current.answer(request, outcome, outbound.carried);
        }
    }

    /// `instance` stopped waiting for its request `request`: a call is withdrawn from its
    /// provider, and an answer that waits already leaves; no reply is sent.
    pub(super) fn cancel(&mut self, instance: InstanceId, request: RequestId) {
        let Some(current) = self.instances.get_mut(&instance) else {
            return;
        };
        match current.requests.remove(&request) {
            Some(outbound) => self.withdraw(outbound.provider, outbound.ticket),
            None => current.outbox.drop_answer(request),
        }
    }

    /// Withdraws the call `ticket` from `provider`: not taken yet, it never will be; taken,
    /// the provider gets `cancel`, and the call stays in its chain and keeps its place until it
    /// answers.
    pub(super) fn withdraw(&mut self, provider: InstanceId, ticket: Ticket) {
        let Some(target) = self.instances.get_mut(&provider) else {
            return;
        };
        if let Some(call) = target.abandon(ticket) {
            target.cancel(call);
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
            current.answer(request, outcome, outbound.carried);
        }
    }

    /// Answers `timeout` to every call whose deadline passed at `now`.
    pub(super) fn timeouts(&mut self, now: Now) {
        let due: Vec<(InstanceId, RequestId)> = self
            .instances
            .iter()
            .flat_map(|(id, instance)| {
                instance
                    .requests
                    .iter()
                    .filter(|(_, outbound)| outbound.deadline <= now.monotonic)
                    .map(|(request, _)| (*id, *request))
            })
            .collect();
        for (caller, request) in due {
            self.end_call(caller, request, Err(ReplyError::Timeout));
        }
    }

    /// Decides every call in flight and every subscription again after a change that ended
    /// `ended` (see the module documentation): what no longer counts ends.
    pub(super) fn recheck(&mut self, now: Now, ended: &[Ended]) {
        let mut revoked = Vec::new();
        let mut carried = Vec::new();
        for (id, instance) in &self.instances {
            for (request, outbound) in &instance.requests {
                match self.still_counts(instance, outbound, ended, now) {
                    Counts::No => revoked.push((*id, *request)),
                    Counts::Through(grant) => carried.push((*id, *request, grant)),
                    Counts::Yes => {}
                }
            }
        }
        // A call in flight that only a grant for once still allows takes it, as a call made
        // now would, and is held as such a call from then on; once it is taken, the next
        // call it would have carried no longer counts.
        for (caller, request, grant) in carried {
            let spent = self.grants.spend(grant, now.wall).is_ok();
            let outbound = self
                .instances
                .get_mut(&caller)
                .and_then(|current| current.requests.get_mut(&request));
            match outbound {
                Some(outbound) if spent => outbound.once = true,
                _ => revoked.push((caller, request)),
            }
        }
        for (caller, request) in revoked {
            self.end_call(caller, request, Err(ReplyError::Revoked));
        }
        self.recheck_subscriptions(now);
        self.recheck_surfaces(now);
        self.recheck_budgets(now, ended);
    }

    /// Whether the call `outbound` of `caller` would still be allowed now, and through what.
    fn still_counts(
        &self,
        caller: &Instance,
        outbound: &Outbound,
        ended: &[Ended],
        now: Now,
    ) -> Counts {
        let Some(plugin) = self.registry.get(caller.installation.id()) else {
            return Counts::No;
        };
        let Some(target) = self
            .registry
            .get(outbound.provider_installation.id())
            .filter(|t| t.installation == outbound.provider_installation)
        else {
            return Counts::No;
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
            project: None,
        };
        let conditions = self.conditions(now);
        let mut through = None;
        let allowed = if outbound.once {
            let edge_ended = ended.iter().any(|end| {
                end.holder == caller.installation
                    && matches!(&end.subject, Subject::Edge(edge)
                        if edge.provider == outbound.provider_installation && edge.key == outbound.key)
            });
            !edge_ended && counts_without_grant(&question, &conditions)
        } else {
            let decision = decide(&self.grants, &question, &conditions);
            let grant = decision.allowed().and_then(|allowed| allowed.grant());
            through = grant.filter(|id| {
                self.grants
                    .grants()
                    .any(|g| g.id() == *id && g.lifetime() == Lifetime::Once)
            });
            decision.allowed().is_some()
        };
        let protected = target
            .manifest
            .exposure(&outbound.key)
            .is_some_and(|e| e.protected());
        let chained = chain::check(
            &outbound.carried.chain,
            provider,
            &outbound.key,
            protected,
            &self.grants,
            &self.registry,
            &conditions,
        )
        .is_some();
        match (allowed && chained, through) {
            (false, _) => Counts::No,
            (true, Some(grant)) => Counts::Through(grant),
            (true, None) => Counts::Yes,
        }
    }
}
