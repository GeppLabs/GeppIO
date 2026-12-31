//! The broker protocol: frames between a plugin instance and the host, as JSON text read
//! strictly. The frame layout is host-internal (the host ships the prelude that speaks it, so
//! it changes with the host build, [`PROTOCOL`](crate::PROTOCOL)); what authors rely on is the
//! `geppio` global the prelude builds on it ([`dts`](crate::dts)).
//!
//! Every frame from an instance passes its [`Channel`]: there is no typed shortcut into the
//! broker, since only the channel builds the [`GuestFrame`] a [`Received::Frame`] holds, and the
//! [`Render`] whose tree the broker reads once it may be drawn.
//! A frame the shipped prelude would never send ends the instance
//! ([`FrameProblem`](crate::FrameProblem)); a well-formed request the plugin's level does not
//! allow is refused with a reply ([`Received::Refused`]). Guest frames carry no identity,
//! chain or handle: such a field is an unknown field. Request and call ids are per instance
//! and per direction; a number of one instance means nothing in another.
//!
//! **Every plugin value is sized** as the host encodes it (canonically, which can be longer
//! than the plugin wrote it): a request's `value`, `input` and `payload`
//! ([`Received::Refused`] with `budgetExceeded`/`messageSize`) and a provider's reply
//! ([`Received::ReplyTooLarge`]), each within [`limits::VALUE_BYTES`]; and what goes to another
//! plugin (an `input`, a `payload`, a reply's result) within [`limits::VALUE_WEIGHT`] too, as
//! [`Json::weight`] counts it. The prelude writes no answer past either: it replies the error
//! `tooLarge`, which no other frame has. A host frame therefore
//! carries only values within that limit: a call's input and an event's payload are values a
//! request carried, a reply's result is a provider's sized result, a stored value (within the
//! storage budget), the stored keys (bounded, see
//! [`StorageKey`](crate::id::StorageKey)) or `null`; and the largest host frame with the
//! largest value and the longest names fits [`limits::FRAME_BYTES`].
//!
//! **The interface** ([`UiEvent`] and the four `ui` methods): a tree and the values its texts
//! and flags bind to are read into checked forms of the host's own ([`Tree`](crate::Tree),
//! [`UiValues`]), never handed on, and bounded by the frame that carries them.

mod channel;
mod decode;
mod encode;
mod fields;
mod method;
mod reply;
mod ui;
mod value;

use alloc::vec::Vec;

pub use channel::{Admission, Channel, GuestFrame, Opened, Received, Render};
pub use method::{Authority, METHODS, Method, MethodCall, MethodSpec, Param, RESERVED_METHODS};
pub use reply::{
    DenyReason, ErrorCode, Failure, GuestError, HostFailure, InvalidReason, ReplyError,
};
pub use ui::{
    RESERVED_EVENTS, RESERVED_MEMBERS, SourceValue, UI_EVENTS, UiEvent, UiEventKind, UiEventSpec,
    UiHappened, UiMember, UiSeen, UiShape, UiValue, UiValues,
};
pub use value::Json;

use crate::budget::Budgets;
use crate::endpoint::{CallKind, EndpointKey};
use crate::id::{Name, PluginRef};
use crate::level::{ApiLevel, EndpointVersion};
use crate::limits;
use crate::text::{Locale, PluginText};

/// The id of a request from an instance: 1 to 2^53 - 1, strictly increasing from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(u64);

/// The id of a call the host delivers to an instance: 1 to 2^53 - 1, strictly increasing
/// from 1 ([`Channel::next_call_id`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CallId(u64);

/// The number of a delivery whose requests an instance holds back for the pace: 1 to 2^53 - 1,
/// strictly increasing from 1. The host judges such a request by the delivery it was made in, and
/// not by the one it comes in: it names that delivery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HeldId(u64);

macro_rules! id {
    ($type:ident) => {
        impl $type {
            /// The id `value`, if it is from 1 to 2^53 - 1.
            pub fn new(value: u64) -> Option<$type> {
                (1..=limits::ID_MAX)
                    .contains(&value)
                    .then_some($type(value))
            }

            /// The number.
            pub fn get(self) -> u64 {
                self.0
            }
        }
    };
}

id!(RequestId);
id!(CallId);
id!(HeldId);

/// A log line's level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LogLevel {
    /// `debug`.
    Debug,
    /// `info`.
    Info,
    /// `warn`.
    Warn,
    /// `error`.
    Error,
}

impl LogLevel {
    /// Every level.
    pub const ALL: &[LogLevel] = &[
        LogLevel::Debug,
        LogLevel::Info,
        LogLevel::Warn,
        LogLevel::Error,
    ];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            LogLevel::Debug => "debug",
            LogLevel::Info => "info",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<LogLevel> {
        LogLevel::ALL
            .iter()
            .copied()
            .find(|level| level.name() == name)
    }
}

/// Why an instance was created.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StartReason {
    /// The application started with the plugin enabled.
    Startup,
    /// Something targeted it: a call, an event, a timer.
    Demand,
}

impl StartReason {
    /// Every reason, in the order the declaration file lists them.
    pub const ALL: &[StartReason] = &[StartReason::Startup, StartReason::Demand];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            StartReason::Startup => "startup",
            StartReason::Demand => "demand",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<StartReason> {
        StartReason::ALL
            .iter()
            .copied()
            .find(|reason| reason.name() == name)
    }
}

/// A frame from an instance. The broker acts only on one [`Channel::receive`] read (inside a
/// [`GuestFrame`]); a value built here directly serves test runtimes and recorded results
/// ([`ToHost::encode`]).
#[derive(Clone, Debug, PartialEq)]
pub enum ToHost {
    /// A request; the host replies exactly once unless the instance cancels it first.
    Request {
        /// Its id.
        id: RequestId,
        /// The delivery it was made in, when it was held back there.
        held: Option<HeldId>,
        /// The method and its checked params.
        call: MethodCall,
    },
    /// The instance holds back requests that it made in this delivery: they come later, and name
    /// this number. The next number opens; one that is open goes on, and then stands for this
    /// delivery too.
    Held(HeldId),
    /// None of the requests of that number waits any more: no request names it from here on.
    Freed(HeldId),
    /// The answer to a call the host delivered: a value, or `failed` or `unavailable`. A
    /// reply to a call no longer pending is the broker's to drop.
    Reply {
        /// The call answered.
        id: CallId,
        /// The value or the error.
        outcome: Result<Json, GuestError>,
    },
    /// The instance stops waiting for one of its requests.
    Cancel(RequestId),
    /// A line for the plugin's own log: one way, never counted as a request.
    Log {
        /// Its level.
        level: LogLevel,
        /// The line, at most 2,000 UTF-16 units.
        message: PluginText,
    },
    /// The entry module's evaluation settled.
    Started,
    /// The entry module's evaluation threw; the text of the exception, at most 2,000 units.
    StartFailed(PluginText),
}

/// The first frame the host delivers to an instance.
#[derive(Clone, Debug, PartialEq)]
pub struct Init {
    /// The level the plugin runs at: its manifest's.
    pub api: ApiLevel,
    /// Who it is, as the host established it.
    pub plugin: PluginRef,
    /// Why this instance was created.
    pub reason: StartReason,
    /// The interface language.
    pub locale: Locale,
    /// Whether it may stay alive while idle.
    pub persistent: bool,
    /// Its effective budgets.
    pub budgets: Budgets,
    /// The endpoints its manifest exposes.
    pub exposes: Vec<EndpointKey>,
    /// The endpoints of other plugins its manifest consumes.
    pub consumes: Vec<Consumed>,
}

/// An endpoint of another plugin an instance consumes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consumed {
    /// The provider.
    pub provider: PluginRef,
    /// The endpoint.
    pub key: EndpointKey,
}

/// A call from another plugin, delivered to its provider.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// Its id, from [`Channel::next_call_id`].
    pub id: CallId,
    /// A command or a service.
    pub kind: CallKind,
    /// The endpoint's name.
    pub name: Name,
    /// The endpoint's version.
    pub version: EndpointVersion,
    /// The immediate caller, as the broker knows it from the channel the request came on.
    pub caller: PluginRef,
    /// The caller's input.
    pub input: Json,
}

/// An event delivered to an instance.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// One of its timers fired.
    Timer {
        /// The timer.
        name: Name,
    },
    /// A provider it consumes emitted.
    Endpoint {
        /// The provider.
        provider: PluginRef,
        /// The event endpoint's name.
        name: Name,
        /// Its version.
        version: EndpointVersion,
        /// What it emitted.
        payload: Json,
        /// Events of this endpoint dropped since the last delivery (queue full), 0 to 2^53 - 1.
        dropped: u64,
    },
    /// Something happened in one of its surfaces.
    Ui(UiEvent),
    /// What it may see of the projects is no longer what it was (`projects.changed`). It says
    /// nothing else: the plugin asks again.
    Projects,
}

/// A frame from the host to an instance.
#[derive(Clone, Debug, PartialEq)]
pub enum ToGuest {
    /// The first frame.
    Init(Init),
    /// The answer to one of the instance's requests.
    Reply {
        /// The request answered.
        id: RequestId,
        /// The value or the error.
        outcome: Result<Json, ReplyError>,
    },
    /// A call from another plugin.
    Call(Call),
    /// An event.
    Event(Event),
    /// The caller stopped waiting for a call (cancelled, timed out, revoked).
    Cancel(CallId),
}

/// The limits a frame is read within.
pub(crate) const FRAME_LIMITS: geppio_format::ShapeLimits = geppio_format::ShapeLimits {
    bytes: limits::FRAME_BYTES,
    depth: limits::FRAME_DEPTH,
    values: limits::FRAME_VALUES,
};

/// The frame problem of a refusal of the strict reader.
pub(crate) fn frame_problem(error: geppio_format::FormatError) -> crate::FrameProblem {
    use crate::FrameProblem;
    use geppio_format::FormatError;
    match error {
        FormatError::TooLarge => FrameProblem::TooLarge,
        FormatError::DuplicateKey => FrameProblem::DuplicateKey,
        FormatError::TooDeep => FrameProblem::TooDeep,
        FormatError::TooManyValues => FrameProblem::TooManyValues,
        _ => FrameProblem::Syntax,
    }
}

#[cfg(test)]
mod tests;
