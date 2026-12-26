//! The two conditions the host sets for every decision: whether the workspace is trusted
//! ([`Trust`], what a need requires of it: [`trust_need`]) and the hosting app's policy
//! ([`Policy`]), which can only take authority away.

use geppio_plugin_api::protocol::DenyReason;
use geppio_plugin_api::{Capability, Tier};

use super::Need;
use crate::grant::Subject;

/// Whether the open workspace is trusted. The trust model itself is a later version's; until
/// then nothing is trusted unless the host says so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Trust {
    /// Not trusted: what needs trust is refused.
    #[default]
    NotTrusted,
    /// Trusted.
    Trusted,
}

/// What a need requires of workspace trust.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrustNeed {
    /// Nothing: it reveals no workspace content.
    None,
    /// A trusted workspace: it reveals or changes the workspace's content.
    Workspace,
}

/// The hosting app's policy: it can only take authority away. There is no default: whoever makes
/// one says whether it takes nothing ([`Policy::open`]) or everything a grant could give
/// ([`Policy::closed`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Policy {
    pub(super) deny: Vec<Capability>,
    pub(super) advanced: bool,
    pub(super) edges: bool,
}

impl Policy {
    /// The policy that takes nothing away.
    pub fn open() -> Policy {
        Policy {
            deny: Vec::new(),
            advanced: true,
            edges: true,
        }
    }

    /// The policy that leaves plugins only what each has without a grant.
    pub fn closed() -> Policy {
        let asked = Capability::ALL.iter().filter(|one| !one.implicit());
        Policy {
            deny: asked.copied().collect(),
            advanced: false,
            edges: false,
        }
    }

    /// This policy, also refusing `capability` to every plugin.
    pub fn denying(mut self, capability: Capability) -> Policy {
        if !self.deny.contains(&capability) {
            self.deny.push(capability);
        }
        self
    }

    /// This policy, also refusing every advanced capability.
    pub fn without_advanced(mut self) -> Policy {
        self.advanced = false;
        self
    }

    /// This policy, also refusing every edge between plugins: no call between plugins and no
    /// event delivered to a consumer (an own event is still emitted, and reaches nobody).
    pub fn without_edges(mut self) -> Policy {
        self.edges = false;
        self
    }

    /// Whether it lets plugins use `capability`.
    pub fn allows(&self, capability: Capability) -> bool {
        !self.deny.contains(&capability) && (self.advanced || capability.tier() != Tier::Advanced)
    }

    /// Whether it lets plugins hold a grant for `subject`.
    pub fn allows_subject(&self, subject: &Subject) -> bool {
        match subject {
            Subject::Capability(capability) => self.allows(*capability),
            Subject::Edge(_) => self.edges,
        }
    }

    /// Whether it lets plugins turn advanced mode on.
    pub fn allows_advanced(&self) -> bool {
        self.advanced
    }

    /// Whether it lets plugins call one another's endpoints and receive one another's events.
    pub fn allows_edges(&self) -> bool {
        self.edges
    }
}

/// What `need` requires of workspace trust. No capability of API 1.1 reveals the
/// workspace's content (the project capabilities are reserved, and a surface shows only what
/// its plugin puts in it), so none needs it yet; each one is listed, so a new capability does
/// not compile until it says.
pub fn trust_need(need: &Need) -> TrustNeed {
    match need {
        Need::Capability { capability, .. } => match capability {
            Capability::Storage
            | Capability::Log
            | Capability::Timer
            | Capability::BackgroundPersistent
            | Capability::BudgetMemory
            | Capability::BudgetTime
            | Capability::Surface
            | Capability::Widget
            | Capability::Panel
            | Capability::StatusItem => TrustNeed::None,
        },
        Need::Edge { .. } | Need::Emit { .. } => TrustNeed::None,
    }
}

/// The trust step: a need that requires a trusted workspace is refused in one that is not.
pub fn trusted(need: TrustNeed, trust: Trust) -> Result<(), DenyReason> {
    match (need, trust) {
        (TrustNeed::Workspace, Trust::NotTrusted) => Err(DenyReason::Trust),
        _ => Ok(()),
    }
}
