//! Sharing between plugins. An edge from a consumer C to an endpoint of a provider P exists
//! only if P's manifest exposes it, C's manifest consumes it naming P's publisher and id, and
//! the person granted that directed pair. These types carry the declarations; grants, the
//! chain of a call and installation ids belong to the broker.

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

use crate::id::{Name, PluginRef};
use crate::level::EndpointVersion;
use crate::text::LocalText;

/// What an endpoint does. Not `#[non_exhaustive]`: the broker decides on every kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EndpointKind {
    /// The consumer calls, the provider acts; nothing flows back (`null`).
    Command,
    /// The consumer calls, the provider answers with a value.
    Service,
    /// The provider emits, granted consumers receive; it learns nothing of who received it.
    Event,
}

/// The reserved endpoint kind, for interface slots in a later minor.
pub const RESERVED_KIND: &str = "slot";

/// What an endpoint kind's name is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindLookup {
    /// A kind of this build.
    Known(EndpointKind),
    /// [`RESERVED_KIND`].
    Reserved,
    /// Anything else.
    Unknown,
}

impl EndpointKind {
    /// Every kind.
    pub const ALL: &[EndpointKind] = &[
        EndpointKind::Command,
        EndpointKind::Service,
        EndpointKind::Event,
    ];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            EndpointKind::Command => "command",
            EndpointKind::Service => "service",
            EndpointKind::Event => "event",
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        0
    }

    /// What `name` is.
    pub fn lookup(name: &str) -> KindLookup {
        if name == RESERVED_KIND {
            return KindLookup::Reserved;
        }
        EndpointKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name() == name)
            .map_or(KindLookup::Unknown, KindLookup::Known)
    }
}

impl Serialize for EndpointKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// The kinds a consumer can call: a command or a service, never an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CallKind {
    /// A command.
    Command,
    /// A service.
    Service,
}

impl CallKind {
    /// Every kind that can be called.
    pub const ALL: &[CallKind] = &[CallKind::Command, CallKind::Service];

    /// The endpoint kind.
    pub fn kind(self) -> EndpointKind {
        match self {
            CallKind::Command => EndpointKind::Command,
            CallKind::Service => EndpointKind::Service,
        }
    }

    /// The kind named `name`, if it can be called.
    pub fn parse(name: &str) -> Option<CallKind> {
        CallKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.kind().name() == name)
    }
}

/// An endpoint: its kind, name and version, matched exactly.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EndpointKey {
    /// What it does.
    pub kind: EndpointKind,
    /// Its name.
    pub name: Name,
    /// Its version.
    pub version: EndpointVersion,
}

impl Serialize for EndpointKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut object = serializer.serialize_struct("EndpointKey", 3)?;
        object.serialize_field("kind", &self.kind)?;
        object.serialize_field("name", &self.name)?;
        object.serialize_field("version", &self.version)?;
        object.end()
    }
}

/// An endpoint a plugin offers to others, as its manifest declares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exposure {
    pub(crate) key: EndpointKey,
    pub(crate) protected: bool,
    pub(crate) purpose: LocalText,
}

impl Exposure {
    /// The endpoint.
    pub fn key(&self) -> &EndpointKey {
        &self.key
    }

    /// Whether a call may reach it only through plugins that each hold their own grant for it.
    pub fn protected(&self) -> bool {
        self.protected
    }

    /// What it is for, shown to the person when a consumer asks for the edge.
    pub fn purpose(&self) -> &LocalText {
        &self.purpose
    }
}

/// An endpoint of another plugin a plugin uses, as its manifest declares it: the provider is
/// pinned by publisher and id, so a plugin with the same id from another publisher never
/// satisfies the edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consumption {
    pub(crate) provider: PluginRef,
    pub(crate) key: EndpointKey,
    pub(crate) purpose: LocalText,
}

impl Consumption {
    /// The provider.
    pub fn provider(&self) -> &PluginRef {
        &self.provider
    }

    /// The endpoint.
    pub fn key(&self) -> &EndpointKey {
        &self.key
    }

    /// Why the plugin uses it.
    pub fn purpose(&self) -> &LocalText {
        &self.purpose
    }
}
