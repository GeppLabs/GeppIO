//! Writing frames: compact JSON, members in the order the protocol lists them, plugin values
//! in the host's canonical encoding. The same bytes for the same frame in every build.

use alloc::string::String;

use super::reply::{Failure, GuestError, ReplyError, writable};
use super::{Call, Event, Init, MethodCall, ToGuest, ToHost, ui};
use crate::PROTOCOL;
use crate::endpoint::EndpointKey;
use crate::id::PluginRef;
use crate::limits;
use crate::text::units;

/// An object written member by member.
pub(crate) struct Object {
    out: String,
    first: bool,
}

/// A JSON string literal of `text`. Writing a string cannot fail.
fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

impl Object {
    pub(crate) fn new() -> Object {
        Object {
            out: String::from("{"),
            first: true,
        }
    }

    fn key(&mut self, name: &str) {
        if !self.first {
            self.out.push(',');
        }
        self.first = false;
        self.out.push_str(&quoted(name));
        self.out.push(':');
    }

    pub(crate) fn text(mut self, name: &str, value: &str) -> Object {
        self.key(name);
        self.out.push_str(&quoted(value));
        self
    }

    pub(crate) fn number(mut self, name: &str, value: u64) -> Object {
        self.key(name);
        self.out.push_str(&alloc::format!("{value}"));
        self
    }

    pub(crate) fn boolean(mut self, name: &str, value: bool) -> Object {
        self.key(name);
        self.out.push_str(if value { "true" } else { "false" });
        self
    }

    /// A member whose value is already JSON text.
    pub(crate) fn raw(mut self, name: &str, json: &str) -> Object {
        self.key(name);
        self.out.push_str(json);
        self
    }

    pub(crate) fn end(mut self) -> String {
        self.out.push('}');
        self.out
    }
}

pub(crate) fn plugin_ref(plugin: &PluginRef) -> String {
    Object::new()
        .text("publisher", &alloc::format!("{}", plugin.publisher))
        .text("id", plugin.id.as_str())
        .end()
}

fn key_members(object: Object, key: &EndpointKey) -> Object {
    object
        .text("kind", key.kind.name())
        .text("name", key.name.as_str())
        .number("version", u64::from(key.version.get()))
}

fn array(items: impl Iterator<Item = String>) -> String {
    let items: alloc::vec::Vec<String> = items.collect();
    alloc::format!("[{}]", items.join(","))
}

/// A `failed` or other error as the host writes it.
pub(crate) fn reply_error(error: &ReplyError) -> String {
    let object = Object::new().text("code", error.code().name());
    match error {
        ReplyError::Denied(reason) => object.text("reason", reason.name()),
        ReplyError::BudgetExceeded(budget) => object.text("budget", budget.name()),
        ReplyError::Invalid { reason, field } => {
            let object = object.text("reason", reason.name());
            match field {
                Some(field) if writable(field) => object.text("field", field.as_str()),
                _ => object,
            }
        }
        ReplyError::Failed(Failure::Provider { message }) => match message {
            Some(message) if units(message.raw()) <= limits::FAILED_UNITS => {
                object.text("message", message.raw())
            }
            _ => object,
        },
        ReplyError::Failed(Failure::Host(failure)) => object.text("failure", failure.name()),
        ReplyError::Revoked | ReplyError::Unavailable | ReplyError::Timeout => object,
    }
    .end()
}

fn guest_error(error: &GuestError) -> String {
    match error {
        GuestError::Failed { message } => {
            let object = Object::new().text("code", "failed");
            match message {
                Some(message) if units(message.raw()) <= limits::FAILED_UNITS => {
                    object.text("message", message.raw())
                }
                _ => object,
            }
            .end()
        }
        GuestError::Unavailable => Object::new().text("code", "unavailable").end(),
    }
}

/// A request's params, in the order of the method's record.
fn params(call: &MethodCall) -> String {
    let object = Object::new();
    match call {
        MethodCall::StorageGet { key } | MethodCall::StorageDelete { key } => {
            object.text("key", key.as_str())
        }
        MethodCall::StorageSet { key, value } => object
            .text("key", key.as_str())
            .raw("value", &value.encode()),
        MethodCall::StorageKeys => object,
        MethodCall::TimerSet {
            name,
            after_ms,
            every_ms,
        } => {
            let object = object
                .text("name", name.as_str())
                .number("afterMs", *after_ms);
            match every_ms {
                Some(every) => object.number("everyMs", *every),
                None => object,
            }
        }
        MethodCall::TimerClear { name } => object.text("name", name.as_str()),
        MethodCall::EndpointsCall {
            provider,
            kind,
            name,
            version,
            input,
            timeout_ms,
        } => {
            let object = object
                .raw("provider", &plugin_ref(provider))
                .text("kind", kind.kind().name())
                .text("name", name.as_str())
                .number("version", u64::from(version.get()))
                .raw("input", &input.encode());
            match timeout_ms {
                Some(timeout) => object.number("timeoutMs", *timeout),
                None => object,
            }
        }
        MethodCall::EndpointsEmit {
            name,
            version,
            payload,
        } => object
            .text("name", name.as_str())
            .number("version", u64::from(version.get()))
            .raw("payload", &payload.encode()),
        MethodCall::UiRender { surface, tree } => object
            .text("surface", surface.as_str())
            .raw("tree", &tree.canonical_json()),
        MethodCall::UiValues { source, values } => object
            .text("source", source.as_str())
            .raw("values", &ui::write_values(values)),
        MethodCall::UiAppend {
            source,
            field,
            at,
            text,
        } => object
            .text("source", source.as_str())
            .text("field", field.as_str())
            .number("at", *at as u64)
            .text("text", text.raw()),
        MethodCall::UiFocus { surface, target } => {
            ui::with_target(object.text("surface", surface.as_str()), target)
        }
        MethodCall::UiShow { surface } => object.text("surface", surface.as_str()),
        MethodCall::ProjectsList => object,
        MethodCall::ProjectsGet { project } => object.text("project", &alloc::format!("{project}")),
    }
    .end()
}

impl ToHost {
    /// The frame as the shipped prelude writes it (test runtimes and recorded results).
    pub fn encode(&self) -> String {
        match self {
            ToHost::Request { id, held, call } => {
                let object = Object::new().text("type", "request").number("id", id.get());
                match held {
                    Some(held) => object.number("held", held.get()),
                    None => object,
                }
                .text("method", call.method().name())
                .raw("params", &params(call))
            }
            ToHost::Held(id) => Object::new().text("type", "held").number("id", id.get()),
            ToHost::Freed(id) => Object::new().text("type", "freed").number("id", id.get()),
            ToHost::Reply { id, outcome } => {
                let object = Object::new().text("type", "reply").number("id", id.get());
                match outcome {
                    Ok(value) => object.raw("result", &value.encode()),
                    Err(error) => object.raw("error", &guest_error(error)),
                }
            }
            ToHost::Cancel(id) => Object::new().text("type", "cancel").number("id", id.get()),
            ToHost::Log { level, message } => Object::new()
                .text("type", "log")
                .text("level", level.name())
                .text("message", message.raw()),
            ToHost::Started => Object::new().text("type", "started"),
            ToHost::StartFailed(message) => Object::new()
                .text("type", "startFailed")
                .text("message", message.raw()),
        }
        .end()
    }
}

fn init(init: &Init) -> Object {
    let mut budgets = Object::new();
    for (name, value) in init.budgets.members() {
        budgets = budgets.number(name, value);
    }
    let exposes = array(
        init.exposes
            .iter()
            .map(|key| key_members(Object::new(), key).end()),
    );
    let consumes = array(init.consumes.iter().map(|consumed| {
        key_members(
            Object::new().raw("provider", &plugin_ref(&consumed.provider)),
            &consumed.key,
        )
        .end()
    }));
    Object::new()
        .text("type", "init")
        .number("protocol", PROTOCOL)
        .text("api", &alloc::format!("{}", init.api))
        .raw("plugin", &plugin_ref(&init.plugin))
        .text("reason", init.reason.name())
        .text("locale", init.locale.name())
        .boolean("persistent", init.persistent)
        .raw("budgets", &budgets.end())
        .raw("exposes", &exposes)
        .raw("consumes", &consumes)
}

fn call(call: &Call) -> Object {
    Object::new()
        .text("type", "call")
        .number("id", call.id.get())
        .text("kind", call.kind.kind().name())
        .text("name", call.name.as_str())
        .number("version", u64::from(call.version.get()))
        .raw("caller", &plugin_ref(&call.caller))
        .raw("input", &call.input.encode())
}

fn event(event: &Event) -> Object {
    let object = Object::new().text("type", "event");
    match event {
        Event::Timer { name } => object.text("source", "timer").text("name", name.as_str()),
        Event::Endpoint {
            provider,
            name,
            version,
            payload,
            dropped,
        } => object
            .text("source", "endpoint")
            .raw("provider", &plugin_ref(provider))
            .text("name", name.as_str())
            .number("version", u64::from(version.get()))
            .raw("payload", &payload.encode())
            .number("dropped", (*dropped).min(limits::DROPPED_MAX)),
        Event::Ui(event) => ui::write_event(object.text("source", "ui"), event),
        Event::Projects => object.text("source", "projects"),
    }
}

impl ToGuest {
    /// The frame as the host writes it.
    pub fn encode(&self) -> String {
        match self {
            ToGuest::Init(value) => init(value),
            ToGuest::Reply { id, outcome } => {
                let object = Object::new().text("type", "reply").number("id", id.get());
                match outcome {
                    Ok(value) => object.raw("result", &value.encode()),
                    Err(error) => object.raw("error", &reply_error(error)),
                }
            }
            ToGuest::Call(value) => call(value),
            ToGuest::Event(value) => event(value),
            ToGuest::Cancel(id) => Object::new().text("type", "cancel").number("id", id.get()),
        }
        .end()
    }
}
