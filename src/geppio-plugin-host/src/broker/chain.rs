//! Call chains (the plugin API's design, §5.3, decision D5): computed by the host from each
//! instance's unanswered inbound calls and the event delivery it is handling; nothing a plugin
//! sends takes part, and no plugin ever sees a chain.
//!
//! - The chain of a request R from instance B is the union, over the calls B took and has not
//!   answered itself (its caller still waiting or not: a caller that cancels, times out, ends
//!   or loses its grant does not leave the chain of a plugin still working for it), of each
//!   call's caller and that caller's own chain when it called, and, while B handles an
//!   endpoint event, of the event's provider and the provider's chain when it emitted. B
//!   itself is not in its chain.
//! - **Cycles and depth**, for every call: refused (`denied`/`chain`) when the provider is in
//!   the chain, or when the chain holds 8 plugins or more.
//! - **Protected exposures:** a call to one is delivered only when every plugin of the chain
//!   itself consumes that endpoint and holds its own grant for it, decided as if it called,
//!   for the session or until revoked: a grant for once allows one call of its holder's own,
//!   never calls through a deputy. Each such grant counts as used by the call.
//!
//! The rule is conservative: while B serves any call, all its requests carry that call's
//! chain, even one a timer started. It is exact for a plugin that forwards inside its
//! handler. **Residual risk, stated:** a plugin that has already answered a call and calls
//! later, or keeps data it received, is not caught: when it calls, the call it answered is no
//! longer in its chain. The consent screen for a protected exposure says so (R-07), and data
//! already delivered cannot be recalled.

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
        chain.extend(orphan.iter().cloned());
    }
    chain.extend(instance.sticky.iter().cloned());
    if let Some(event) = &instance.event {
        chain.extend(event.iter().cloned());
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
            };
            let grant = decide(grants, &question, conditions).allowed()?.grant()?;
            let lasting = grants
                .grants()
                .any(|g| g.id() == grant && g.lifetime() != Lifetime::Once);
            lasting.then_some(grant)
        })
        .collect()
}
