//! Error codes: what the host answers a request with when it does not run it, and what a
//! provider may answer a call with. A provider's error is only `failed` or `unavailable`: it
//! cannot send `denied`, `revoked` or any other decision of the host to its caller.

use crate::budget::Budget;
use crate::error::Pointer;
use crate::limits;
use crate::text::PluginText;

/// Every error code a plugin can meet, `cancelled` included (made by the prelude, never on
/// the wire). Closed and versioned: a later code declares the code an older plugin gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// Effective authority refuses it.
    Denied,
    /// The grant ended while the request was in flight.
    Revoked,
    /// A refusal budget.
    BudgetExceeded,
    /// Not a request this level understands.
    Invalid,
    /// What it needs is not there now: the provider of a call is not running, disabled,
    /// suspended, busy, ended while serving, or has no handler; a surface is not open, or the
    /// person did nothing in the plugin's surfaces or on its status item just before.
    Unavailable,
    /// The deadline passed.
    Timeout,
    /// The plugin cancelled it.
    Cancelled,
    /// The operation ran and failed.
    Failed,
}

impl ErrorCode {
    /// Every code, in the order the declaration file lists them.
    pub const ALL: &[ErrorCode] = &[
        ErrorCode::Denied,
        ErrorCode::Revoked,
        ErrorCode::BudgetExceeded,
        ErrorCode::Invalid,
        ErrorCode::Unavailable,
        ErrorCode::Timeout,
        ErrorCode::Cancelled,
        ErrorCode::Failed,
    ];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            ErrorCode::Denied => "denied",
            ErrorCode::Revoked => "revoked",
            ErrorCode::BudgetExceeded => "budgetExceeded",
            ErrorCode::Invalid => "invalid",
            ErrorCode::Unavailable => "unavailable",
            ErrorCode::Timeout => "timeout",
            ErrorCode::Cancelled => "cancelled",
            ErrorCode::Failed => "failed",
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        0
    }
}

/// Why effective authority refuses a request, in the order the broker checks them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DenyReason {
    /// Not declared in the plugin's manifest, or, for an edge, no longer in the provider's.
    NotDeclared,
    /// Not granted (for an edge: this directed pair).
    NoGrant,
    /// Tier 3 while advanced mode is off.
    Tier,
    /// The project named is not shared with this plugin, or not there: the two are one answer,
    /// and never told apart.
    Project,
    /// The person does not trust the project named (no capability needs that yet).
    Trust,
    /// Refused by the hosting app's policy.
    Policy,
    /// A plugin of the call's chain may not reach a protected endpoint, or a cycle, or the
    /// chain is too long.
    Chain,
}

impl DenyReason {
    /// Every reason, in the order the declaration file lists them.
    pub const ALL: &[DenyReason] = &[
        DenyReason::NotDeclared,
        DenyReason::NoGrant,
        DenyReason::Tier,
        DenyReason::Project,
        DenyReason::Trust,
        DenyReason::Policy,
        DenyReason::Chain,
    ];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            DenyReason::NotDeclared => "notDeclared",
            DenyReason::NoGrant => "noGrant",
            DenyReason::Tier => "tier",
            DenyReason::Project => "project",
            DenyReason::Trust => "trust",
            DenyReason::Policy => "policy",
            DenyReason::Chain => "chain",
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        match self {
            DenyReason::NotDeclared
            | DenyReason::NoGrant
            | DenyReason::Tier
            | DenyReason::Trust
            | DenyReason::Policy
            | DenyReason::Chain => 0,
            DenyReason::Project => 1,
        }
    }

    pub(crate) fn parse(name: &str) -> Option<DenyReason> {
        DenyReason::ALL
            .iter()
            .copied()
            .find(|reason| reason.name() == name)
    }
}

/// What is invalid about a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InvalidReason {
    /// A method this level does not have.
    Method,
    /// Params other than the method's record.
    Params,
}

impl InvalidReason {
    /// Every reason, in the order the declaration file lists them.
    pub const ALL: &[InvalidReason] = &[InvalidReason::Method, InvalidReason::Params];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            InvalidReason::Method => "method",
            InvalidReason::Params => "params",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<InvalidReason> {
        InvalidReason::ALL
            .iter()
            .copied()
            .find(|reason| reason.name() == name)
    }
}

/// The host's answer to a request it does not run, or the error a call ended with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplyError {
    /// `denied`, with its reason.
    Denied(DenyReason),
    /// `revoked`.
    Revoked,
    /// `budgetExceeded`, with the budget.
    BudgetExceeded(Budget),
    /// `invalid`, with what is invalid and, for params, the member: a pointer into `params`
    /// that names only members the method and a tree define, positions, and a field of
    /// `ui.values` within its grammar (an unknown member is not named, so no text of the plugin
    /// comes back in it).
    Invalid {
        /// The method or its params.
        reason: InvalidReason,
        /// The member, when one of the method's own is at fault; written only when at most
        /// [`limits::FIELD_BYTES`] long.
        field: Option<Pointer>,
    },
    /// `unavailable`.
    Unavailable,
    /// `timeout`.
    Timeout,
    /// `failed`: the operation ran and failed.
    Failed(Failure),
}

/// Why an operation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A provider's handler threw: its message, as the provider wrote it, handed on to its
    /// caller (written as `message`, and only when at most [`limits::FAILED_UNITS`] units, as
    /// a provider's always is).
    Provider {
        /// The provider's text, if it gave one.
        message: Option<PluginText>,
    },
    /// A service of the host failed: what failed, from a closed set (written as `failure`).
    /// No text of the host (an error of the system, a path) ever reaches a plugin.
    Host(HostFailure),
}

/// What of the host failed, as a plugin may learn it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostFailure {
    /// The plugin's own data could not be read or written.
    Storage,
}

impl HostFailure {
    /// Every host failure, in the order the declaration file lists them.
    pub const ALL: &[HostFailure] = &[HostFailure::Storage];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            HostFailure::Storage => "storage",
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        0
    }

    pub(crate) fn parse(name: &str) -> Option<HostFailure> {
        HostFailure::ALL
            .iter()
            .copied()
            .find(|failure| failure.name() == name)
    }
}

impl ReplyError {
    /// Its code.
    pub fn code(&self) -> ErrorCode {
        match self {
            ReplyError::Denied(_) => ErrorCode::Denied,
            ReplyError::Revoked => ErrorCode::Revoked,
            ReplyError::BudgetExceeded(_) => ErrorCode::BudgetExceeded,
            ReplyError::Invalid { .. } => ErrorCode::Invalid,
            ReplyError::Unavailable => ErrorCode::Unavailable,
            ReplyError::Timeout => ErrorCode::Timeout,
            ReplyError::Failed(_) => ErrorCode::Failed,
        }
    }

    pub(crate) fn invalid_params(member: &str) -> ReplyError {
        ReplyError::Invalid {
            reason: InvalidReason::Params,
            field: Some(Pointer::root().key(member)),
        }
    }

    pub(crate) fn invalid_at(field: Pointer) -> ReplyError {
        ReplyError::Invalid {
            reason: InvalidReason::Params,
            field: Some(field),
        }
    }
}

/// The error a provider answers a call with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuestError {
    /// `failed`: its handler threw; the message, at most [`limits::FAILED_UNITS`] units (the
    /// broker hands it on as [`Failure::Provider`]).
    Failed {
        /// The exception's message.
        message: Option<PluginText>,
    },
    /// `unavailable`: no handler for the endpoint.
    Unavailable,
}

/// Whether a field pointer is short enough to write.
pub(crate) fn writable(field: &Pointer) -> bool {
    field.as_str().len() <= limits::FIELD_BYTES
}
