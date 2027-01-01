//! Grants: what the person allowed a plugin installation beyond its built-in capabilities, and
//! the advanced mode of each installation ([`GrantStore`]).
//!
//! A grant is per capability (tiers 1 to 3; the built-in tier 0 is never granted), per directed
//! pair (an edge from a consumer to one endpoint of a provider's installation), per program or per
//! folder. It remembers exactly what the person saw: the scope (as the contract writes it,
//! [`Scope::to_json`](geppio_plugin_api::Scope::to_json)), the purposes (for an edge, the
//! consumer's and the provider's) and, for an edge, whether the endpoint was protected. It
//! lasts once (until its first use), for the session, or until revoked; only the last is
//! stored. An unused sensitive grant (tier 2, every edge) ends after [`SENSITIVE_UNUSED`], an
//! unused advanced one (tier 3) after [`ADVANCED_UNUSED`], counted from its last use by the
//! moment the caller gives (what a clock that moves does: `upkeep.rs`).
//!
//! A grant whose purpose an update changed waits for the person's confirmation: until then it
//! counts as not given, exactly as a missing one, even if the purpose changes back;
//! confirming restores it, declining ends it. A grant also waits when a load finds its item
//! no longer declared, or its endpoint no longer protected although the person approved it
//! protected ([`GrantStore::reconcile`]). The authority check
//! ([`crate::authority::decide`]) compares the remembered purposes and protection with the
//! manifests at every decision too, so a change made while the host was not running is never
//! taken as what the person saw.
//!
//! A grant for a program or a folder is for that one alone: another program of the same plugin
//! needs its own, and none covers the whole capability ([`Capability::one_by_one`]). It lasts until
//! revoked. A change of the manifest makes it wait, and only a new question ends the wait: there is
//! nothing to confirm without looking for the program again. No plugin can ask for a folder yet; the
//! grants file has a place for one.
//!
//! Every grant records its source. Only the person gives grants in this version
//! ([`Source::Person`]); an assembly as a source is reserved. For a program and a folder it stays
//! the person: neither what gives such a grant nor its entry in the file has a source to say.

mod found;
mod store;
mod update;
mod upkeep;

use geppio_plugin_api::{
    Capability, EndpointKey, LocalText, Name, Program, ProgramName, Scope, Tier,
};

pub use found::{Folder, Found, FoundFile, Part, Shape, Signer};
pub(crate) use found::{Thing, number};
pub(crate) use store::asks_for;
pub use store::{Ask, GrantStore, MAX_ADVANCED, MAX_FOLDERS, MAX_GRANTS, MAX_PROGRAMS};
pub use update::Update;

use crate::identity::Installation;
use crate::time::{DAY, Time};

/// How long an unused sensitive grant (tier 2, every edge) lasts: 90 days from its last use.
pub const SENSITIVE_UNUSED: u64 = 90 * DAY;
/// How long an unused advanced grant (tier 3) lasts: 30 days from its last use.
pub const ADVANCED_UNUSED: u64 = 30 * DAY;

/// How long a grant lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lifetime {
    /// Until its first use.
    Once,
    /// Until the host's run ends; never stored.
    Session,
    /// Until it is revoked or expires; stored.
    UntilRevoked,
}

impl Lifetime {
    /// Whether a grant of this lifetime is stored in the grants file.
    pub fn stored(self) -> bool {
        self == Lifetime::UntilRevoked
    }
}

/// Who gave a grant. Only the person in this version; an assembly (grants given with a
/// distribution) is reserved, and a grants file naming it is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// The person, through a host-drawn screen.
    Person,
}

impl Source {
    /// Its name in the grants file.
    pub fn name(self) -> &'static str {
        match self {
            Source::Person => "person",
        }
    }
}

/// The sources of grants reserved for a later version, refused until then.
pub const RESERVED_SOURCES: &[&str] = &["assembly"];

/// An edge a consumer holds a grant for: one endpoint of one provider installation.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Edge {
    /// The provider's installation.
    pub provider: Installation,
    /// The endpoint.
    pub key: EndpointKey,
}

/// What a grant is for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Subject {
    /// A declared capability of tier 1 to 3.
    Capability(Capability),
    /// A directed pair: the holder consumes this endpoint.
    Edge(Edge),
    /// One program of those the holder's manifest asks for.
    Program(ProgramName),
    /// One folder, by the name the holder gave it.
    Folder(Name),
}

impl Subject {
    /// The tier the person met: the capability's, sensitive for an edge, advanced for a program or
    /// a folder.
    pub fn tier(&self) -> Tier {
        match self {
            Subject::Capability(capability) => capability.tier(),
            Subject::Edge(_) => Tier::Sensitive,
            Subject::Program(_) | Subject::Folder(_) => Tier::Advanced,
        }
    }

    /// The place of the grants file its grant is kept in, and how many that holds: the capabilities
    /// and the edges together, the programs, the folders.
    fn place(&self) -> (u8, usize) {
        match self {
            Subject::Capability(_) | Subject::Edge(_) => (0, MAX_GRANTS),
            Subject::Program(_) => (1, MAX_PROGRAMS),
            Subject::Folder(_) => (2, MAX_FOLDERS),
        }
    }
}

/// A grant's handle in its store, for the broker to spend it after a use. Means nothing in
/// another store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GrantId(u64);

impl GrantId {
    /// The id of a grant not in a store yet; a store gives every grant its own.
    pub(crate) const UNSET: GrantId = GrantId(0);
}

/// Why a grant stopped counting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EndReason {
    /// The person revoked it.
    Revoked,
    /// The person declined a changed purpose.
    Declined,
    /// It was not used for its tier's span.
    Expired,
    /// An update removed, widened or added the item, or changed the publisher.
    Update,
    /// The plugin's advanced mode was turned off (tier 3 only).
    AdvancedOff,
    /// One of the two plugins was uninstalled.
    Uninstalled,
    /// The host's run ended (session and once grants).
    SessionEnded,
    /// The person gave it, and the grants file did not take it: only for a program.
    NotSaved,
    /// The person gave another in its place that does not allow all of it: a narrower scope, or
    /// the program as it was asked for or found now.
    Replaced,
    /// An update changed a purpose the person saw: it waits for a confirmation.
    Waiting,
    /// The hosting app's policy forbade it as the grants file was read.
    Policy,
}

/// A grant that stopped counting: the broker ends what it allowed in flight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    /// Whose grant it was.
    pub holder: Installation,
    /// What it was for.
    pub subject: Subject,
    /// Why it ended.
    pub why: EndReason,
}

/// A grant, as its store holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub(crate) id: GrantId,
    pub(crate) holder: Installation,
    pub(crate) subject: Subject,
    pub(crate) scope: Option<Scope>,
    /// For a program or a folder, which one the person allowed.
    pub(crate) thing: Option<Box<Thing>>,
    pub(crate) purpose: LocalText,
    pub(crate) exposure: Option<LocalText>,
    /// For an edge: whether the endpoint was protected when the person approved it.
    pub(crate) protected: bool,
    pub(crate) lifetime: Lifetime,
    pub(crate) source: Source,
    pub(crate) given: Time,
    pub(crate) used: Time,
    /// The last use the store counted as a change to write (see `GrantStore::spend`).
    pub(crate) noted: Time,
    pub(crate) waiting: bool,
}

impl Grant {
    /// Its handle.
    pub fn id(&self) -> GrantId {
        self.id
    }

    /// Whose grant it is.
    pub fn holder(&self) -> &Installation {
        &self.holder
    }

    /// What it is for.
    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    /// The scope the person saw, for a capability with a scope.
    pub fn scope(&self) -> Option<&Scope> {
        self.scope.as_ref()
    }

    /// For a program: as the manifest asked for it, and what was found for it.
    pub fn program(&self) -> Option<(&Program, &Found)> {
        match self.thing.as_deref() {
            Some(Thing::Program(program, found)) => Some((program, found)),
            _ => None,
        }
    }

    /// For a folder: which one, and what of it.
    pub fn folder(&self) -> Option<&Folder> {
        match self.thing.as_deref() {
            Some(Thing::Folder(folder)) => Some(folder),
            _ => None,
        }
    }

    /// The purpose the person saw: the capability's, the program's, the folder's, or the
    /// consumer's for an edge.
    pub fn purpose(&self) -> &LocalText {
        &self.purpose
    }

    /// For an edge, the provider's purpose for the endpoint the person saw.
    pub fn exposure_purpose(&self) -> Option<&LocalText> {
        self.exposure.as_ref()
    }

    /// For an edge, whether the endpoint was protected when the person approved it (`false`
    /// for a capability).
    pub fn approved_protected(&self) -> bool {
        self.protected
    }

    /// How long it lasts.
    pub fn lifetime(&self) -> Lifetime {
        self.lifetime
    }

    /// Who gave it.
    pub fn source(&self) -> Source {
        self.source
    }

    /// When it was given.
    pub fn given(&self) -> Time {
        self.given
    }

    /// When it was last used (when it was given, before any use).
    pub fn used(&self) -> Time {
        self.used
    }

    /// Whether it waits for the person to confirm a changed purpose.
    pub fn waiting(&self) -> bool {
        self.waiting
    }

    /// Whether it is unused for longer than its tier allows at `now`. At exactly the span it
    /// still counts; one millisecond later it does not.
    pub fn expired(&self, now: Time) -> bool {
        match unused_span(self.subject.tier()) {
            Some(span) => now.since(self.used) > span,
            None => false,
        }
    }
}

/// How long an unused grant of `tier` lasts; `None` when it does not expire.
pub fn unused_span(tier: Tier) -> Option<u64> {
    match tier {
        Tier::Builtin | Tier::Standard => None,
        Tier::Sensitive => Some(SENSITIVE_UNUSED),
        Tier::Advanced => Some(ADVANCED_UNUSED),
    }
}

/// Whether two scopes allow the same: each within the other ([`Scope::within`]), never `==`,
/// which compares lists in their order.
pub fn same_extent(a: Option<&Scope>, b: Option<&Scope>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.within(b) && b.within(a),
        _ => false,
    }
}

#[cfg(test)]
mod program_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod update_tests;
