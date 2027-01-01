//! What the host holds every decision to beside the person's grants: whether a capability requires
//! that the person trusts the project it reaches ([`trust_need`]), and the hosting app's policy
//! ([`Policy`]), which can only take authority away.

use geppio_plugin_api::{Capability, Tier};

use crate::grant::Subject;

/// What a capability requires of the person's trust. Trust is each project's own: there is none of
/// GeppIO as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrustNeed {
    /// None: it reveals nothing of what is in a project.
    None,
    /// A project the person trusts: it reveals where one is or what is in it, or changes that.
    Project,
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
            Subject::Program(_) => self.allows(Capability::ProgramsRun),
            // No capability is for one yet, so none is ever used.
            Subject::Folder(_) => false,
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

/// What `capability` requires of trust. `programs.run` needs it: a program started in a project
/// reads what is in it, and may do what it says. `projects.read` does not: it says a project's name
/// and whether it is trusted, which a plugin may know of one that is not, and never where it is or
/// what is in it. Each one is listed, so a new capability does not compile until it says.
pub fn trust_need(capability: Capability) -> TrustNeed {
    match capability {
        Capability::Storage
        | Capability::Log
        | Capability::Timer
        | Capability::BackgroundPersistent
        | Capability::BudgetMemory
        | Capability::BudgetTime
        | Capability::Surface
        | Capability::Widget
        | Capability::Panel
        | Capability::StatusItem
        | Capability::ProjectsRead => TrustNeed::None,
        Capability::ProgramsRun => TrustNeed::Project,
    }
}
