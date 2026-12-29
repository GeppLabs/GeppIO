//! Reading the host's frames, as strictly as the instance's: for test runtimes, round trips and
//! recorded results. The prelude treats a frame it cannot read as a host bug and ends.

use alloc::vec::Vec;

use alloc::string::String;

use serde_json::{Map, Value};

use super::fields::{
    boolean, endpoint_key, endpoint_name, exactly, id, integer, member, object, plugin_ref, string,
    text, version,
};
use super::reply::{DenyReason, Failure, HostFailure, InvalidReason, ReplyError};
use super::{
    Call, CallId, Consumed, Event, FRAME_LIMITS, Init, Json, RequestId, StartReason, ToGuest,
    frame_problem, ui,
};
use crate::PROTOCOL;
use crate::budget::{Budget, Budgets};
use crate::endpoint::CallKind;
use crate::error::{FrameProblem, Pointer};
use crate::id::Name;
use crate::level::ApiLevel;
use crate::limits;
use crate::text::Locale;

impl ToGuest {
    /// Reads a frame the host wrote.
    pub fn decode(bytes: &[u8]) -> Result<ToGuest, FrameProblem> {
        let text = core::str::from_utf8(bytes).map_err(|_| FrameProblem::NotUtf8)?;
        if text.starts_with('\u{feff}') {
            return Err(FrameProblem::Syntax);
        }
        let document = geppio_format::parse_with(text, FRAME_LIMITS).map_err(frame_problem)?;
        let frame = document
            .value()
            .as_object()
            .ok_or(FrameProblem::NotObject)?;
        match string(member(frame, "type")?)? {
            "init" => init(frame).map(ToGuest::Init),
            "reply" => {
                let id = RequestId(id(member(frame, "id")?)?);
                let outcome = match (frame.get("result"), frame.get("error")) {
                    (Some(result), None) => {
                        exactly(frame, &["type", "id", "result"], &[])?;
                        Ok(json(result)?)
                    }
                    (None, Some(error)) => {
                        exactly(frame, &["type", "id", "error"], &[])?;
                        Err(reply_error(error)?)
                    }
                    _ => return Err(FrameProblem::Shape),
                };
                Ok(ToGuest::Reply { id, outcome })
            }
            "call" => call(frame).map(ToGuest::Call),
            "event" => event(frame).map(ToGuest::Event),
            "cancel" => {
                exactly(frame, &["type", "id"], &[])?;
                Ok(ToGuest::Cancel(CallId(id(member(frame, "id")?)?)))
            }
            _ => Err(FrameProblem::UnknownType),
        }
    }
}

/// A plugin value of a frame the strict reader read, within its depth.
pub(crate) fn json(value: &Value) -> Result<Json, FrameProblem> {
    Json::from_host_value(value.clone()).map_err(|_| FrameProblem::TooDeep)
}

fn init(frame: &Map<String, Value>) -> Result<Init, FrameProblem> {
    exactly(
        frame,
        &[
            "type",
            "protocol",
            "api",
            "plugin",
            "reason",
            "locale",
            "persistent",
            "budgets",
            "exposes",
            "consumes",
        ],
        &[],
    )?;
    if integer(member(frame, "protocol")?, &(PROTOCOL..=PROTOCOL)).is_err() {
        return Err(FrameProblem::Shape);
    }
    let api = ApiLevel::parse(string(member(frame, "api")?)?).map_err(|_| FrameProblem::Shape)?;
    let reason =
        StartReason::parse(string(member(frame, "reason")?)?).ok_or(FrameProblem::Shape)?;
    let locale = Locale::parse(string(member(frame, "locale")?)?).ok_or(FrameProblem::Shape)?;
    let budgets_object = object(member(frame, "budgets")?)?;
    let mut members = Vec::new();
    for (name, value) in budgets_object {
        members.push((name.as_str(), integer(value, &(0..=u64::MAX))?));
    }
    let budgets = Budgets::from_members(&members).ok_or(FrameProblem::Shape)?;
    let mut exposes = Vec::new();
    for item in member(frame, "exposes")?
        .as_array()
        .ok_or(FrameProblem::Shape)?
    {
        let item = object(item)?;
        exactly(item, &["kind", "name", "version"], &[])?;
        exposes.push(endpoint_key(item)?);
    }
    let mut consumes = Vec::new();
    for item in member(frame, "consumes")?
        .as_array()
        .ok_or(FrameProblem::Shape)?
    {
        let item = object(item)?;
        exactly(item, &["provider", "kind", "name", "version"], &[])?;
        consumes.push(Consumed {
            provider: plugin_ref(member(item, "provider")?)?,
            key: endpoint_key(item)?,
        });
    }
    Ok(Init {
        api,
        plugin: plugin_ref(member(frame, "plugin")?)?,
        reason,
        locale,
        persistent: boolean(member(frame, "persistent")?)?,
        budgets,
        exposes,
        consumes,
    })
}

fn call(frame: &Map<String, Value>) -> Result<Call, FrameProblem> {
    exactly(
        frame,
        &["type", "id", "kind", "name", "version", "caller", "input"],
        &[],
    )?;
    Ok(Call {
        id: CallId(id(member(frame, "id")?)?),
        kind: CallKind::parse(string(member(frame, "kind")?)?).ok_or(FrameProblem::Shape)?,
        name: endpoint_name(member(frame, "name")?)?,
        version: version(member(frame, "version")?)?,
        caller: plugin_ref(member(frame, "caller")?)?,
        input: json(member(frame, "input")?)?,
    })
}

fn event(frame: &Map<String, Value>) -> Result<Event, FrameProblem> {
    match string(member(frame, "source")?)? {
        "timer" => {
            exactly(frame, &["type", "source", "name"], &[])?;
            let name =
                Name::parse(string(member(frame, "name")?)?).map_err(|_| FrameProblem::Shape)?;
            Ok(Event::Timer { name })
        }
        "endpoint" => {
            exactly(
                frame,
                &[
                    "type", "source", "provider", "name", "version", "payload", "dropped",
                ],
                &[],
            )?;
            Ok(Event::Endpoint {
                provider: plugin_ref(member(frame, "provider")?)?,
                name: endpoint_name(member(frame, "name")?)?,
                version: version(member(frame, "version")?)?,
                payload: json(member(frame, "payload")?)?,
                dropped: integer(member(frame, "dropped")?, &(0..=limits::DROPPED_MAX))?,
            })
        }
        "ui" => ui::read_event(frame).map(Event::Ui),
        "projects" => {
            exactly(frame, &["type", "source"], &[])?;
            Ok(Event::Projects)
        }
        _ => Err(FrameProblem::Shape),
    }
}

/// An error the host wrote: exactly its code's members.
fn reply_error(value: &Value) -> Result<ReplyError, FrameProblem> {
    let error = object(value)?;
    let code = string(member(error, "code")?)?;
    let only = |others: &[&str]| -> Result<(), FrameProblem> {
        let mut required = alloc::vec!["code"];
        required.extend_from_slice(others);
        exactly(error, &required, &[])
    };
    Ok(match code {
        "denied" => {
            only(&["reason"])?;
            ReplyError::Denied(
                DenyReason::parse(string(member(error, "reason")?)?).ok_or(FrameProblem::Shape)?,
            )
        }
        "budgetExceeded" => {
            only(&["budget"])?;
            ReplyError::BudgetExceeded(
                Budget::parse(string(member(error, "budget")?)?).ok_or(FrameProblem::Shape)?,
            )
        }
        "invalid" => {
            exactly(error, &["code", "reason"], &["field"])?;
            let reason = InvalidReason::parse(string(member(error, "reason")?)?)
                .ok_or(FrameProblem::Shape)?;
            let field = match error.get("field") {
                Some(field) => {
                    let field = string(field)?;
                    if field.len() > limits::FIELD_BYTES || !pointer(field) {
                        return Err(FrameProblem::Shape);
                    }
                    Some(Pointer::from_text(field))
                }
                None => None,
            };
            ReplyError::Invalid { reason, field }
        }
        "failed" => {
            exactly(error, &["code"], &["message", "failure"])?;
            ReplyError::Failed(match (error.get("message"), error.get("failure")) {
                (Some(_), Some(_)) => return Err(FrameProblem::Shape),
                (None, Some(failure)) => {
                    Failure::Host(HostFailure::parse(string(failure)?).ok_or(FrameProblem::Shape)?)
                }
                (Some(message), None) => Failure::Provider {
                    message: Some(text(message, limits::FAILED_UNITS)?),
                },
                (None, None) => Failure::Provider { message: None },
            })
        }
        "revoked" | "unavailable" | "timeout" => {
            only(&[])?;
            match code {
                "revoked" => ReplyError::Revoked,
                "unavailable" => ReplyError::Unavailable,
                _ => ReplyError::Timeout,
            }
        }
        _ => return Err(FrameProblem::Shape),
    })
}

/// A JSON pointer: empty, or `/` and its tokens.
fn pointer(text: &str) -> bool {
    text.is_empty() || text.starts_with('/')
}
