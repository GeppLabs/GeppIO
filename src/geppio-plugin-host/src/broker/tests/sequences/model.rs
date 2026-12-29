//! What the generated sequences are held to: the pure decision for a holder and a need, the
//! steps of a decision but the grant, and an independent model of who is upstream of each
//! request, from the deliveries each instance took and the calls it has not answered.

use std::collections::{BTreeMap, BTreeSet};

use geppio_plugin_api::protocol::{CallId, MethodCall};
use geppio_plugin_api::{CallKind, Capability, EndpointKey, EndpointKind, PluginRef};

use super::super::*;
use crate::authority::{
    Conditions, Decision, Need, Provider, Question, counts_without_grant, decide,
};
use crate::broker::MAX_CHAIN;
use crate::grant::Lifetime;

fn question<'a>(
    b: &'a Broker<MemoryDisk>,
    holder: InstallationId,
    need: &'a Need,
) -> Option<Question<'a>> {
    let plugin = b.registry.get(holder)?;
    let provider = match need {
        Need::Edge { provider, .. } => b.registry.by_ref(provider).map(|p| Provider {
            installation: &p.installation,
            manifest: &p.manifest,
        }),
        _ => None,
    };
    Some(Question {
        caller: &plugin.installation,
        manifest: &plugin.manifest,
        need,
        provider,
        project: None,
    })
}

/// The decision on `need` for `holder` now; `None` when it is not installed.
pub(super) fn decision(
    b: &Broker<MemoryDisk>,
    holder: InstallationId,
    need: &Need,
    now: Now,
) -> Option<Decision> {
    let question = question(b, holder, need)?;
    Some(decide(&b.grants, &question, &b.conditions(now)))
}

/// Whether `need` is allowed to `holder` now.
pub(super) fn allowed(
    b: &Broker<MemoryDisk>,
    holder: InstallationId,
    need: &Need,
    now: Now,
) -> bool {
    decision(b, holder, need, now).is_some_and(|d| d.allowed().is_some())
}

/// Whether every step but the grant still allows `need` for `holder` (a call that spent a
/// grant for once).
pub(super) fn without_grant(
    b: &Broker<MemoryDisk>,
    holder: InstallationId,
    need: &Need,
    now: Now,
) -> bool {
    let Some(question) = question(b, holder, need) else {
        return false;
    };
    let conditions: Conditions<'_> = b.conditions(now);
    counts_without_grant(&question, &conditions)
}

/// Whether `holder` holds a lasting grant (for the session or until revoked) allowing `need`.
fn lasting(b: &Broker<MemoryDisk>, holder: InstallationId, need: &Need, now: Now) -> bool {
    let grant = decision(b, holder, need, now).and_then(|d| d.allowed().and_then(|a| a.grant()));
    grant.is_some_and(|id| {
        b.grants
            .grants()
            .any(|g| g.id() == id && g.lifetime() != Lifetime::Once)
    })
}

/// The edge a call needs.
pub(super) fn edge(provider: PluginRef, kind: CallKind, key: EndpointKey) -> Need {
    let kind = match kind {
        CallKind::Command => EndpointKind::Command,
        CallKind::Service => EndpointKind::Service,
    };
    Need::Edge {
        provider,
        key: EndpointKey { kind, ..key },
    }
}

/// What a request needs.
pub(super) fn need_of(call: &MethodCall) -> Need {
    let capability = |capability| Need::Capability {
        capability,
        scope: None,
    };
    match call {
        MethodCall::StorageGet { .. } | MethodCall::StorageSet { .. } => {
            capability(Capability::Storage)
        }
        MethodCall::TimerSet { .. } | MethodCall::TimerClear { .. } => {
            capability(Capability::Timer)
        }
        MethodCall::EndpointsCall {
            provider,
            kind,
            name,
            version,
            ..
        } => edge(
            provider.clone(),
            *kind,
            EndpointKey {
                kind: EndpointKind::Service,
                name: name.clone(),
                version: *version,
            },
        ),
        MethodCall::EndpointsEmit { name, version, .. } => Need::Emit {
            key: EndpointKey {
                kind: EndpointKind::Event,
                name: name.clone(),
                version: *version,
            },
        },
        _ => capability(Capability::Log),
    }
}

/// The plugins upstream of a request, by installation.
pub(super) type Upstream = BTreeSet<InstallationId>;

/// What a request made now is.
pub(super) enum Made {
    Call(u64),
    Emit(u64),
    Other,
}

/// The independent model of chains (the design's §5.3): a request's upstream is what the
/// delivery its instance handles carries (a call's caller and the caller's upstream, an
/// event's provider and the provider's upstream, a reply's request's upstream, nothing for
/// anything else), with every call it took and has not answered, its caller's upstream and
/// the caller; never the instance itself. One that waited under a number has, in place of what the
/// delivery it comes in carries, the upstream of what was made in each delivery that said so.
#[derive(Debug, Default)]
pub(super) struct Chains {
    serving: BTreeMap<InstanceId, BTreeMap<CallId, Upstream>>,
    slice: BTreeMap<InstanceId, Upstream>,
    held: BTreeMap<(InstanceId, u64), Upstream>,
    calls: BTreeMap<u64, Upstream>,
    emits: BTreeMap<u64, Upstream>,
    requests: BTreeMap<(InstanceId, u64), Upstream>,
}

impl Chains {
    /// The upstream of a request `id` (of `me`) makes now, or made in the deliveries `held`.
    pub(super) fn upstream(
        &self,
        id: InstanceId,
        me: InstallationId,
        held: Option<u64>,
    ) -> Upstream {
        let carried = match held {
            Some(held) => self.held.get(&(id, held)),
            None => self.slice.get(&id),
        };
        let mut upstream = carried.cloned().unwrap_or_default();
        if let Some(calls) = self.serving.get(&id) {
            for caller in calls.values() {
                upstream.extend(caller.iter().copied());
            }
        }
        upstream.remove(&me);
        upstream
    }

    /// Requests that `id` (of `me`) makes now wait under the number `held`.
    pub(super) fn holds(&mut self, id: InstanceId, me: InstallationId, held: u64) {
        let now = self.upstream(id, me, None);
        self.held.entry((id, held)).or_default().extend(now);
    }

    /// Nothing of `id` waits under the number `held` any more.
    pub(super) fn frees(&mut self, id: InstanceId, held: u64) {
        self.held.remove(&(id, held));
    }

    /// `id` makes its request `request`, or sends one that waited: what it carries is kept for its
    /// answer, a call's and an emit's (with `me`) for their delivery.
    pub(super) fn made(
        &mut self,
        id: InstanceId,
        me: InstallationId,
        (request, held): (u64, Option<u64>),
        made: Made,
    ) -> Upstream {
        let upstream = self.upstream(id, me, held);
        self.requests.insert((id, request), upstream.clone());
        let mut with_me = upstream.clone();
        with_me.insert(me);
        match made {
            Made::Call(tag) => {
                self.calls.insert(tag, with_me);
            }
            Made::Emit(tag) => {
                self.emits.insert(tag, with_me);
            }
            Made::Other => {}
        }
        upstream
    }

    /// `id` took the call `call`, tagged `tag`; its upstream, the caller included.
    pub(super) fn took_call(&mut self, id: InstanceId, call: CallId, tag: u64) -> Upstream {
        let upstream = self.calls.get(&tag).cloned().unwrap_or_default();
        self.serving
            .entry(id)
            .or_default()
            .insert(call, upstream.clone());
        self.slice.insert(id, upstream.clone());
        upstream
    }

    /// `id` took the event tagged `tag`.
    pub(super) fn took_event(&mut self, id: InstanceId, tag: u64) {
        let upstream = self.emits.get(&tag).cloned().unwrap_or_default();
        self.slice.insert(id, upstream);
    }

    /// `id` took the answer to its request `request`.
    pub(super) fn took_reply(&mut self, id: InstanceId, request: u64) {
        let upstream = self
            .requests
            .get(&(id, request))
            .cloned()
            .unwrap_or_default();
        self.slice.insert(id, upstream);
    }

    /// `id` took something that carries nothing (its start, a cancel, a timer).
    pub(super) fn took_other(&mut self, id: InstanceId) {
        self.slice.insert(id, Upstream::new());
    }

    /// `id` answered its call `call`.
    pub(super) fn answered(&mut self, id: InstanceId, call: CallId) {
        if let Some(calls) = self.serving.get_mut(&id) {
            calls.remove(&call);
        }
    }

    /// Forgets the instances that ended.
    pub(super) fn forget(&mut self, live: &BTreeSet<InstanceId>) {
        self.serving.retain(|id, _| live.contains(id));
        self.slice.retain(|id, _| live.contains(id));
        self.requests.retain(|(id, _), _| live.contains(id));
        self.held.retain(|(id, _), _| live.contains(id));
    }
}

/// Whether the chain rule refuses a call along `upstream` to `key` of the installed plugin
/// `target`: a cycle, a chain of eight or more, or a protected endpoint some member of the
/// chain does not consume or holds no lasting grant of its own for.
pub(super) fn chain_refuses(
    b: &Broker<MemoryDisk>,
    target: InstallationId,
    need: &Need,
    upstream: &Upstream,
    now: Now,
) -> bool {
    let Need::Edge { key, .. } = need else {
        return false;
    };
    if upstream.contains(&target) || upstream.len() >= MAX_CHAIN {
        return true;
    }
    let protected = b
        .registry
        .get(target)
        .and_then(|p| p.manifest.exposure(key))
        .is_some_and(|e| e.protected());
    protected
        && upstream
            .iter()
            .any(|member| !lasting(b, *member, need, now))
}
