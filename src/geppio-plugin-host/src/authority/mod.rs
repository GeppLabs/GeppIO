//! Effective authority, as one pure function ([`decide`]): what a plugin installation may do
//! now is its manifest's declarations ∩ the person's grants ∩ its advanced mode ∩ the projects
//! the person shares with it, and trusts ∩ the hosting app's policy. Scopes are compared with the
//! contract's [`Scope::within`]; nothing is read from a clock, a disk or a plugin's message.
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
//! 5. for a project: it is in the caller's own view → `project`. One that is another plugin's, one
//!    that is shared with nobody and one that is not there are one case: the view has none of them,
//!    and nothing here could tell them apart;
//! 6. for what needs it, the person trusts that project → `trust`;
//! 7. the hosting app's policy, which only narrows → `policy`.
//!
//! Starting a program ([`Need::Program`]) goes through all of them but step 4, for a plugin of
//! GeppIO's own table alone, and [its documentation](Need::Program) says what a start needs besides.
//! To ask for a program, or how one stands ([`Need::Programs`]), needs
//! neither the grant, which is what is asked for, nor a project: steps 1, 2 and 7. So where the
//! policy refuses programs no question is ever shown.
//!
//! An allowed decision ([`Allowed`]) says which grant it rests on and the scope to apply: the
//! one the request named, or else the effective one. Only this module makes one.
//!
//! [`decide`] changes nothing: it answers for display. Whatever has an effect asks
//! [`authorize`], which decides and, in the same call, spends the grant used (a grant for once
//! is gone, any other records its use), so a grant for once allows exactly one request. It
//! answers with a [`Permit`], the only value the host's services act on: nothing but
//! `authorize` makes one, and it cannot be copied.
//!
//! An own event ([`Need::Emit`]) is checked against its declaration only: under a policy that
//! refuses edges it is still allowed, and reaches nobody, since each consumer's delivery is an
//! edge the policy refuses.
//!
//! The reading of a request comes before these steps, the call chain and the budgets after them:
//! they belong to the broker, which asks this module first.

mod counts;
#[cfg(test)]
mod oracle_tests;
mod policy;
#[cfg(test)]
mod program_tests;
#[cfg(test)]
mod scope_tests;
#[cfg(test)]
pub(crate) mod tests;

use geppio_plugin_api::protocol::DenyReason;
use geppio_plugin_api::{
    Capability, EndpointKey, EndpointKind, Manifest, PluginRef, ProgramName, ProjectKey, Scope,
    Tier,
};

pub use counts::narrower;
pub use policy::{Policy, TrustNeed, trust_need};

use crate::grant::{GrantId, GrantStore, asks_for};
use crate::identity::Installation;
use crate::projects::SeenProject;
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
    /// A capability over one project.
    Project {
        /// The capability.
        capability: Capability,
        /// The project, by the key the caller knows it by.
        project: ProjectKey,
    },
    /// To start a program in a project. The answer is about the permission and the project alone.
    /// Whoever starts one still has to see to all of this, and refuses when any of it is missing:
    ///
    /// - the person did something in this plugin, or allowed this program, within the last 2 s,
    ///   and that act served no other start;
    /// - the plugin asks by itself: the request comes from no call of another plugin;
    /// - GeppIO does not run with raised rights;
    /// - the project's folder is inspected again and trusted as it is now, and is held;
    /// - the program's place still leads to exactly its files, each of them is the one that was
    ///   allowed ([`Grant::program`](crate::grant::Grant::program)), and they are held until the
    ///   program runs;
    /// - none of these files is inside a project or in GeppIO's own folders.
    Program {
        /// The program, as the caller's manifest names it.
        name: ProgramName,
        /// The project, by the key the caller knows it by.
        project: ProjectKey,
    },
    /// To ask the person for a program, or to know how the programs it asks for stand.
    Programs {
        /// The program asked for; `None` for how all of them stand.
        asked: Option<ProgramName>,
    },
}

impl Need {
    /// The capability of a need whose answer goes by what the caller sees of the projects: it is
    /// over one of them, or to read them. `None` for every other one.
    pub(crate) fn of_projects(&self) -> Option<Capability> {
        match self {
            Need::Project { capability, .. } => Some(*capability),
            Need::Program { .. } => Some(Capability::ProgramsRun),
            Need::Capability { capability, .. } if *capability == Capability::ProjectsRead => {
                Some(*capability)
            }
            _ => None,
        }
    }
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
    /// For a project, or a program in one: what the caller's own view has under that key, if
    /// anything.
    pub project: Option<&'a SeenProject>,
}

/// The conditions of a decision.
#[derive(Clone, Copy, Debug)]
pub struct Conditions<'a> {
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

/// The proof that one request was authorized: who asked, what it needs and what was
/// allowed. Only [`authorize`] makes one; the host's services act only on one and take it by
/// value, so it serves one effect. It cannot be built or copied elsewhere:
///
/// ```compile_fail
/// fn forge(caller: geppio_plugin_host::Installation, need: geppio_plugin_host::authority::Need,
///          allowed: geppio_plugin_host::authority::Allowed) -> geppio_plugin_host::authority::Permit {
///     geppio_plugin_host::authority::Permit { caller, need, allowed }
/// }
/// ```
///
/// ```compile_fail
/// fn copy(p: &geppio_plugin_host::authority::Permit) -> geppio_plugin_host::authority::Permit {
///     p.clone()
/// }
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct Permit {
    caller: Installation,
    need: Need,
    allowed: Allowed,
}

impl Permit {
    /// Who asked: the installation of the instance the request came from.
    pub fn caller(&self) -> &Installation {
        &self.caller
    }

    /// What the request needs.
    pub fn need(&self) -> &Need {
        &self.need
    }

    /// What was allowed.
    pub fn allowed(&self) -> &Allowed {
        &self.allowed
    }
}

/// [`decide`], and when it allows, the grant it rests on spent in the same call (a grant for
/// once is gone, any other records its use at `conditions.now`), with the [`Permit`] for the
/// one effect. The one way a request with an effect is allowed.
pub fn authorize(
    store: &mut GrantStore,
    question: &Question<'_>,
    conditions: &Conditions<'_>,
) -> Result<Permit, DenyReason> {
    let allowed = steps(store, question, conditions)?;
    if let Some(id) = allowed.grant
        && store.spend(id, conditions.now).is_err()
    {
        // The steps allowed it through a live grant, so spending it cannot fail; if it ever
        // did, the request is refused rather than allowed without its grant.
        return Err(DenyReason::NoGrant);
    }
    Ok(Permit {
        caller: question.caller.clone(),
        need: question.need.clone(),
        allowed,
    })
}

/// Whether an edge's decision would allow `question` but for the grant lookup: the caller's
/// own manifest, its declaration of the edge, the provider installed and still exposing the
/// endpoint, and the policy. For a call made with a grant for once, which the call
/// itself spent: every other step still holds it to the conditions of a call made now.
pub(crate) fn counts_without_grant(question: &Question<'_>, conditions: &Conditions<'_>) -> bool {
    let Need::Edge { provider, key } = question.need else {
        return false;
    };
    if question.manifest.id() != &question.caller.plugin().id
        || question.manifest.consumption(provider, key).is_none()
    {
        return false;
    }
    let exposed = question
        .provider
        .filter(|p| p.installation.plugin() == provider && p.manifest.id() == &provider.id)
        .is_some_and(|p| p.manifest.exposure(key).is_some());
    exposed && conditions.policy.allows_edges()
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
        Need::Project { capability, .. } => {
            capability_steps(store, question, *capability, None, conditions)
        }
        Need::Program { name, .. } => {
            may_ask(store, question, Some(name))?;
            let grant =
                counts::program(store, question, name, conditions).ok_or(DenyReason::NoGrant)?;
            project_steps(question, trust_need(Capability::ProgramsRun))?;
            programs(conditions, Some(grant))
        }
        Need::Programs { asked } => {
            may_ask(store, question, asked.as_ref())?;
            programs(conditions, None)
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
            Ok(Allowed {
                grant: None,
                protected: exposure.protected(),
                scope: None,
            })
        }
    }
}

/// Steps 1 and 2 for a program: the caller's manifest asks for programs, and for the one `named`,
/// as only a plugin of GeppIO's own table may; and its advanced mode is on.
fn may_ask(
    store: &GrantStore,
    question: &Question<'_>,
    named: Option<&ProgramName>,
) -> Result<(), DenyReason> {
    let asks = |name| asks_for(question.caller, question.manifest, name).is_some();
    let declared = match named {
        Some(name) => asks(name),
        None => question.manifest.programs().iter().any(|p| asks(p.name())),
    };
    if !declared {
        return Err(DenyReason::NotDeclared);
    }
    if !store.advanced(question.caller) {
        return Err(DenyReason::Tier);
    }
    Ok(())
}

/// Step 7 for a program, and then what is allowed.
fn programs(conditions: &Conditions<'_>, grant: Option<GrantId>) -> Result<Allowed, DenyReason> {
    if !conditions.policy.allows(Capability::ProgramsRun) {
        return Err(DenyReason::Policy);
    }
    Ok(Allowed {
        grant,
        protected: false,
        scope: None,
    })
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
    project_steps(question, trust_need(capability))?;
    if !conditions.policy.allows(capability) {
        return Err(DenyReason::Policy);
    }
    Ok(Allowed {
        grant,
        protected: false,
        scope,
    })
}

/// The steps about the project that `question` names, for a capability that requires `trust`: it is
/// in the caller's view, and then the person trusts it. A question that names none passes the first
/// and never the second.
fn project_steps(question: &Question<'_>, trust: TrustNeed) -> Result<(), DenyReason> {
    let seen = match question.need {
        Need::Project { project, .. } | Need::Program { project, .. } => {
            let seen = question.project.filter(|seen| seen.key == *project);
            Some(seen.ok_or(DenyReason::Project)?)
        }
        Need::Capability { .. } | Need::Edge { .. } | Need::Emit { .. } | Need::Programs { .. } => {
            None
        }
    };
    match trust {
        TrustNeed::Project if !seen.is_some_and(|seen| seen.trusted) => Err(DenyReason::Trust),
        TrustNeed::None | TrustNeed::Project => Ok(()),
    }
}
