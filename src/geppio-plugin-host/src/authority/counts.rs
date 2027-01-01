//! The grant step: whether the caller holds a grant that counts now, and how much of a scoped
//! capability it allows.

use geppio_plugin_api::scope::ScopeKind;
use geppio_plugin_api::{Capability, EndpointKey, ProgramName, Scope};

use super::{Conditions, Provider, Question};
use crate::grant::{Grant, GrantId, GrantStore, Subject};
use crate::time::Time;

/// Whether a grant counts at `now`: not waiting for a confirmation and not expired.
fn live(grant: &Grant, now: Time) -> bool {
    !grant.waiting && !grant.expired(now)
}

/// The narrower of two scopes, by [`Scope::within`]: `a` when it lies within `b`, else `b`
/// when it lies within `a`; `None` when neither lies within the other (or they are of two
/// kinds), which allows nothing.
pub fn narrower<'a>(a: &'a Scope, b: &'a Scope) -> Option<&'a Scope> {
    if a.within(b) {
        Some(a)
    } else if b.within(a) {
        Some(b)
    } else {
        None
    }
}

/// The caller's grant for `capability`, if it counts (live, for the purpose the manifest
/// declares now), with the scope it allows: the narrower of the granted and the declared
/// scope, for a capability with a scope. None is for the whole of one that is allowed one by one.
pub(super) fn capability(
    store: &GrantStore,
    question: &Question<'_>,
    capability: Capability,
    conditions: &Conditions<'_>,
) -> Option<(GrantId, Option<Scope>)> {
    if capability.one_by_one() {
        return None;
    }
    let declaration = question.manifest.declaration(capability)?;
    let grant = store.find(question.caller, &Subject::Capability(capability))?;
    if !live(grant, conditions.now) || grant.purpose != *declaration.purpose() {
        return None;
    }
    let effective = match capability.scope_kind() {
        ScopeKind::None => {
            if grant.scope.is_some() || declaration.scope().is_some() {
                return None;
            }
            None
        }
        _ => Some(narrower(grant.scope.as_ref()?, declaration.scope()?)?.clone()),
    };
    Some((grant.id, effective))
}

/// The caller's grant for the program `name`, if it counts: live, and for the program as the
/// manifest asks for it now, its purpose and its variables.
pub(super) fn program(
    store: &GrantStore,
    question: &Question<'_>,
    name: &ProgramName,
    conditions: &Conditions<'_>,
) -> Option<GrantId> {
    let asked = question.manifest.program(name)?;
    let grant = store.find(question.caller, &Subject::Program(name.clone()))?;
    let allowed = grant.program().is_some_and(|(program, _)| program == asked);
    (live(grant, conditions.now) && allowed).then_some(grant.id)
}

/// The caller's grant for the edge to `key` of `provider`'s installation, if it counts: live,
/// for the consumer's purpose the caller's manifest declares now and, while the provider
/// still exposes the endpoint, for the provider's purpose it holds now, and not approved as
/// protected for an endpoint that no longer is.
pub(super) fn edge(
    store: &GrantStore,
    question: &Question<'_>,
    provider: Provider<'_>,
    key: &EndpointKey,
    conditions: &Conditions<'_>,
) -> Option<GrantId> {
    let consumption = question
        .manifest
        .consumption(provider.installation.plugin(), key)?;
    let grant = store.find_edge(question.caller, provider.installation, key)?;
    if !live(grant, conditions.now) || grant.purpose != *consumption.purpose() {
        return None;
    }
    if let Some(exposure) = provider.manifest.exposure(key)
        && (grant.exposure.as_ref() != Some(exposure.purpose())
            || (grant.protected && !exposure.protected()))
    {
        return None;
    }
    Some(grant.id)
}
