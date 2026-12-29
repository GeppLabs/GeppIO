//! Call chains (the plugin API's design, §5.3, decision D5): computed by the host from each
//! instance's unanswered inbound calls and the delivery it is handling; nothing a plugin sends
//! takes part, and no plugin ever sees a chain.
//!
//! - The chain of a request R from instance B is the union, over the calls B took and has not
//!   answered itself (its caller still waiting or not: a caller that cancels, times out, ends
//!   or loses its grant does not leave the chain of a plugin still working for it), of each
//!   call's caller and that caller's own chain when it called; and of what the frame B is
//!   handling carries, from its delivery until the next delivery to B: for a call, its caller
//!   and the caller's chain (so answering the call first does not take the caller out of
//!   what B does in that turn); for an endpoint event, its provider and the provider's chain
//!   when it emitted; for the reply to one of B's own requests, that request's chain. So what
//!   B does after awaiting something it asked for while serving a call or handling an event
//!   still carries that call's or that event's chain. B itself is not in its chain.
//! - A request that waited in B carries, in place of the frame B is handling as it comes, what the
//!   delivery it was made in carried, the calls not answered then included (`made_in.rs`): what B
//!   asks for a caller, however much at once, carries that caller, and what it asks by itself
//!   carries nobody because another plugin's event let it go.
//! - **Cycles and depth**, for every call: refused (`denied`/`chain`) when the provider is in
//!   the chain, or when the chain holds 8 plugins or more.
//! - **Protected exposures:** a call to one is delivered only when every plugin of the chain
//!   itself consumes that endpoint and holds its own grant for it, decided as if it called,
//!   for the session or until revoked: a grant for once allows one call of its holder's own,
//!   never calls through a deputy. Each such grant counts as used by the call.
//!
//! The rule is conservative: while B serves any call, all its requests carry that call's
//! chain, even one a timer started. It is exact for a plugin that forwards inside its
//! handler, awaits included: the shipped prelude names, for each request that waited, the delivery
//! it was made in. **Residual risk, stated:** a plugin that keeps data it received
//! and acts on it on a later, unrelated delivery (a timer, another plugin's call or event)
//! after it answered the call or handled the event is not caught: neither is in its chain
//! any more. The consent screen for a protected exposure says so (R-07), and data already
//! delivered cannot be recalled. A plugin that does not use the prelude as it is can do the same at
//! once, by naming another delivery of its own than the one a request was made in; the calls it has
//! not answered count all the same.

use std::collections::BTreeSet;

use geppio_plugin_api::EndpointKey;

use crate::grant::{GrantId, Lifetime};

use super::instance::Instance;
use super::registry::Registry;
use crate::authority::{Conditions, Need, Provider, Question, decide};
use crate::grant::GrantStore;
use crate::identity::Installation;

/// The plugins of a chain, by installation.
pub(crate) type Chain = BTreeSet<Installation>;

/// The longest chain a call may carry: a chain of this many plugins or more is refused.
pub const MAX_CHAIN: usize = 8;

/// The chain of a request `instance` makes now.
pub(crate) fn of(instance: &Instance) -> Chain {
    let mut chain = Chain::new();
    for inbound in instance.serving.values() {
        chain.extend(inbound.chain.iter().cloned());
    }
    for orphan in instance.orphans.values() {
        chain.extend(orphan.chain.iter().cloned());
    }
    if let Some(slice) = &instance.slice {
        chain.extend(slice.chain.iter().cloned());
    }
    chain.remove(&instance.installation);
    chain
}

/// When a call along `chain` to `key` of `provider` may be delivered (see the module
/// documentation: no cycle, not too long, and for a protected endpoint every plugin of the
/// chain holding its own grant for the session or until revoked, decided under
/// `conditions`), the grants of the chain's plugins it rests on, which the call uses; `None`
/// when it may not.
pub(crate) fn check(
    chain: &Chain,
    provider: Provider<'_>,
    key: &EndpointKey,
    protected: bool,
    grants: &GrantStore,
    registry: &Registry,
    conditions: &Conditions<'_>,
) -> Option<Vec<GrantId>> {
    if chain.contains(provider.installation) || chain.len() >= MAX_CHAIN {
        return None;
    }
    if !protected {
        return Some(Vec::new());
    }
    chain
        .iter()
        .map(|member| {
            let plugin = registry
                .get(member.id())
                .filter(|p| p.installation == *member)?;
            let need = Need::Edge {
                provider: provider.installation.plugin().clone(),
                key: key.clone(),
            };
            let question = Question {
                caller: member,
                manifest: &plugin.manifest,
                need: &need,
                provider: Some(provider),
                project: None,
            };
            let grant = decide(grants, &question, conditions).allowed()?.grant()?;
            let lasting = grants
                .grants()
                .any(|g| g.id() == grant && g.lifetime() != Lifetime::Once);
            lasting.then_some(grant)
        })
        .collect()
}
