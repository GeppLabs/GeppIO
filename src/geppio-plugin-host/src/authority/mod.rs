//! Effective authority, as one pure function ([`decide`]): what a plugin installation may do
//! now is its manifest's declarations ∩ the person's grants ∩ its advanced mode ∩ workspace
//! trust ∩ the hosting app's policy. Scopes are compared with the contract's
//! [`Scope::within`]; nothing is read from a clock, a disk or a plugin's message.
//!
//! The checks run in the order the plugin API's design fixes (its §4.4, steps 3 to 7), and the
//! first that fails is the answer, so a refusal never tells more than the earlier checks did:
//!
//! 1. declared in the caller's own manifest (built-in capabilities always are)
//!    → `denied`/`notDeclared`; a manifest that is not the caller's plugin's is refused the
//!    same way;
//! 2. an advanced (tier 3) capability while the caller's advanced mode is off → `tier`;
//! 3. a grant that counts → `noGrant`: the caller's own, not waiting for a confirmation, not
//!    expired, for the purposes the manifests hold now; for an edge, for this exact directed
//!    pair to the provider's current installation and not approved as protected for an
//!    endpoint that no longer is. A provider that is not installed and one that is installed
//!    but not granted give the same answer: nothing before this step depends on the
//!    provider. For a capability with a scope, the grant allows the narrower of the granted
//!    and the declared scope ([`narrower`]); when neither lies within the other it allows
//!    nothing; a request that names a scope must lie within it;
//! 4. for an edge, now that the pair is granted: the provider still exposes the endpoint
//!    → `notDeclared`;
//! 5. workspace trust, for what needs it → `trust`;
//! 6. the hosting app's policy, which only narrows → `policy`.
//!
//! An allowed decision ([`Allowed`]) says which grant it rests on and the scope to apply: the
//! one the request named, or else the effective one. Only this module makes one.
//!
//! [`decide`] changes nothing: it answers for display. Whatever has an effect asks
//! [`authorize`], which decides and, in the same call, spends the grant used (a grant for once
//! is gone, any other records its use), so a grant for once allows exactly one request.
//!
//! The rate budget and the reading of a request come before these steps, the call chain and
//! the other budgets after them: they belong to the broker, which asks this module first.

mod counts;
mod policy;
#[cfg(test)]
mod scope_tests;
#[cfg(test)]
mod tests;

use geppio_plugin_api::protocol::DenyReason;
use geppio_plugin_api::{Capability, EndpointKey, EndpointKind, Manifest, PluginRef, Scope, Tier};

pub use counts::narrower;
pub use policy::{Policy, Trust, TrustNeed, trust_need, trusted};

use crate::grant::{GrantId, GrantStore};
use crate::identity::Installation;
use crate::time::Time;

/// What a request needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    /// A capability, and, when the request reaches only part of its scope, that part: it must
    /// lie within the effective scope (the narrower of the granted and the declared one).
    Capability {
        /// The capability.
        capability: Capability,
        /// The extent the request reaches, if the capability has a scope.
        scope: Option<Scope>,
    },
    /// An edge to another plugin's endpoint: a call to a command or service, or an event the
    /// caller receives.
    Edge {
        /// The provider, by publisher and id, as the request named it.
        provider: PluginRef,
        /// The endpoint.
        key: EndpointKey,
    },
    /// One of the caller's own events, emitted.
    Emit {
        /// The event endpoint.
        key: EndpointKey,
    },
}

/// The installed plugin that holds a provider's identity now: its installation and manifest.
#[derive(Clone, Copy, Debug)]
pub struct Provider<'a> {
    /// Its installation.
    pub installation: &'a Installation,
    /// Its manifest.
    pub manifest: &'a Manifest,
}

/// One question: may `caller`, whose manifest is `manifest`, have what `need` needs?
#[derive(Clone, Copy, Debug)]
pub struct Question<'a> {
    /// The caller's installation, as the broker knows it from the instance it created.
    pub caller: &'a Installation,
    /// The caller's manifest.
    pub manifest: &'a Manifest,
    /// What the request needs.
    pub need: &'a Need,
    /// For an edge: the installed plugin with the provider's publisher and id, if any.
    pub provider: Option<Provider<'a>>,
}

/// The conditions of a decision.
#[derive(Clone, Copy, Debug)]
pub struct Conditions<'a> {
    /// Whether the workspace is trusted.
    pub trust: Trust,
    /// The hosting app's policy.
    pub policy: &'a Policy,
    /// The moment of the decision (grant expiry).
    pub now: Time,
}

/// A decision allowing a need. Only [`decide`] and [`authorize`] make one, and it cannot be
/// copied:
///
/// ```compile_fail
/// let forged = geppio_plugin_host::authority::Allowed { grant: None, protected: false, scope: None };
/// ```
///
/// ```compile_fail
/// fn copy(a: &geppio_plugin_host::authority::Allowed) -> geppio_plugin_host::authority::Allowed {
///     a.clone()
/// }
/// ```
///
/// What it holds is read through its methods:
///
/// ```
/// fn scope(a: &geppio_plugin_host::authority::Allowed) -> Option<&geppio_plugin_api::Scope> {
///     a.scope()
/// }
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct Allowed {
    grant: Option<GrantId>,
    protected: bool,
    scope: Option<Scope>,
}

impl Allowed {
    /// The grant it rests on; `None` for a built-in capability or an own event.
    pub fn grant(&self) -> Option<GrantId> {
        self.grant
    }

    /// For an edge or an own event: whether the endpoint is protected.
    pub fn protected(&self) -> bool {
        self.protected
    }

    /// For a capability with a scope, the scope to apply: the one the request named (within
    /// the effective scope), or else the effective scope, the narrower of the granted and the
    /// declared one. `None` otherwise.
    pub fn scope(&self) -> Option<&Scope> {
        self.scope.as_ref()
    }
}

/// The answer to a question. It cannot be copied:
///
/// ```compile_fail
/// fn copy(d: &geppio_plugin_host::authority::Decision) -> geppio_plugin_host::authority::Decision {
///     d.clone()
/// }
/// ```
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Allowed.
    Allowed(Allowed),
    /// Denied, for the first reason found.
    Denied(DenyReason),
}

impl Decision {
    /// What was allowed, if it was.
    pub fn allowed(&self) -> Option<&Allowed> {
        match self {
            Decision::Allowed(allowed) => Some(allowed),
            Decision::Denied(_) => None,
        }
    }

    /// Why it was denied, if it was.
    pub fn denied(&self) -> Option<DenyReason> {
        match self {
            Decision::Allowed(_) => None,
            Decision::Denied(reason) => Some(*reason),
        }
    }
}

/// The decision on `question` under `conditions`, from `store`'s grants and modes (see the
/// module documentation for the order of the checks). Changes nothing: for display. What has
/// an effect asks [`authorize`].
pub fn decide(
    store: &GrantStore,
    question: &Question<'_>,
    conditions: &Conditions<'_>,
) -> Decision {
    match steps(store, question, conditions) {
        Ok(allowed) => Decision::Allowed(allowed),
        Err(reason) => Decision::Denied(reason),
    }
}

/// [`decide`], and when it allows through a grant, that grant spent in the same call: a grant
/// for once is gone, any other records its use at `conditions.now`. The one way a request
/// with an effect is allowed.
pub fn authorize(
    store: &mut GrantStore,
    question: &Question<'_>,
    conditions: &Conditions<'_>,
) -> Decision {
    let decision = decide(store, question, conditions);
    if let Some(id) = decision.allowed().and_then(Allowed::grant)
        && store.spend(id, conditions.now).is_err()
    {
        // `decide` allowed it through a live grant, so spending it cannot fail; if it ever
        // did, the request is refused rather than allowed without its grant.
        return Decision::Denied(DenyReason::NoGrant);
    }
    decision
}

fn steps(
    store: &GrantStore,
    question: &Question<'_>,
    conditions: &Conditions<'_>,
) -> Result<Allowed, DenyReason> {
    let Question {
        caller, manifest, ..
    } = *question;
    if manifest.id() != &caller.plugin().id {
        return Err(DenyReason::NotDeclared);
    }
    match question.need {
        Need::Capability { capability, scope } => {
            capability_steps(store, question, *capability, scope.as_ref(), conditions)
        }
        Need::Edge { provider, key } => {
            if manifest.consumption(provider, key).is_none() {
                return Err(DenyReason::NotDeclared);
            }
            let installed = question
                .provider
                .filter(|p| p.installation.plugin() == provider && p.manifest.id() == &provider.id);
            let grant = installed
                .and_then(|p| counts::edge(store, question, p, key, conditions))
                .ok_or(DenyReason::NoGrant)?;
            let exposure = installed
                .and_then(|p| p.manifest.exposure(key))
                .ok_or(DenyReason::NotDeclared)?;
            trusted(trust_need(question.need), conditions.trust)?;
            if !conditions.policy.allows_edges() {
                return Err(DenyReason::Policy);
            }
            Ok(Allowed {
                grant: Some(grant),
                protected: exposure.protected(),
                scope: None,
            })
        }
        Need::Emit { key } => {
            let exposure = manifest
                .exposure(key)
                .filter(|_| key.kind == EndpointKind::Event)
                .ok_or(DenyReason::NotDeclared)?;
            trusted(trust_need(question.need), conditions.trust)?;
            if !conditions.policy.allows_edges() {
                return Err(DenyReason::Policy);
            }
            Ok(Allowed {
                grant: None,
                protected: exposure.protected(),
                scope: None,
            })
        }
    }
}

fn capability_steps(
    store: &GrantStore,
    question: &Question<'_>,
    capability: Capability,
    asked: Option<&Scope>,
    conditions: &Conditions<'_>,
) -> Result<Allowed, DenyReason> {
    if !capability.implicit() && question.manifest.declaration(capability).is_none() {
        return Err(DenyReason::NotDeclared);
    }
    if capability.tier() == Tier::Advanced && !store.advanced(question.caller) {
        return Err(DenyReason::Tier);
    }
    let (grant, scope) = if capability.implicit() {
        if asked.is_some() {
            return Err(DenyReason::NoGrant);
        }
        (None, None)
    } else {
        let (id, effective) = counts::capability(store, question, capability, conditions)
            .ok_or(DenyReason::NoGrant)?;
        let applied = match (asked, effective) {
            (None, effective) => effective,
            (Some(asked), Some(effective)) if asked.within(&effective) => Some(asked.clone()),
            (Some(_), _) => return Err(DenyReason::NoGrant),
        };
        (Some(id), applied)
    };
    trusted(trust_need(question.need), conditions.trust)?;
    if !conditions.policy.allows(capability) {
        return Err(DenyReason::Policy);
    }
    Ok(Allowed {
        grant,
        protected: false,
        scope,
    })
}
