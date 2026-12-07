//! The methods of API 1.0, their params and the authority each needs, and the strict reading
//! of a request's params (steps 8 to 10 of reading a frame): exactly the method's record, then
//! each plugin value within its depth, then within its size.

use alloc::vec::Vec;

use alloc::string::String;

use serde_json::{Map, Value};

use super::reply::{InvalidReason, ReplyError};
use super::value::{Json, depth};
use crate::budget::Budget;
use crate::capability::Capability;
use crate::endpoint::CallKind;
use crate::error::Pointer;
use crate::id::{Name, PluginId, PluginRef, Publisher, StorageKey};
use crate::level::{ApiLevel, EndpointVersion, available};
use crate::limits;

/// A method of the API. Not `#[non_exhaustive]`: the broker decides on every method.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    /// `storage.get`: a value of its own data, `null` when absent.
    StorageGet,
    /// `storage.set`: sets a value (not `null`).
    StorageSet,
    /// `storage.delete`: deletes a value (also when absent).
    StorageDelete,
    /// `storage.keys`: every key, sorted by their UTF-8 bytes.
    StorageKeys,
    /// `timer.set`: sets a named timer, replacing one of that name.
    TimerSet,
    /// `timer.clear`: clears a named timer (also when absent).
    TimerClear,
    /// `endpoints.call`: calls a command or service of another plugin.
    EndpointsCall,
    /// `endpoints.emit`: emits one of its own events.
    EndpointsEmit,
}

/// The authority a method needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Authority {
    /// A capability.
    Capability(Capability),
    /// A granted edge to another plugin's endpoint (tier 2).
    Edge,
    /// One of the plugin's own event exposures.
    OwnExposure,
}

/// A member of a method's params.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Param {
    /// Its name.
    pub name: &'static str,
    /// The minor that introduced it.
    pub since: u16,
    /// Whether every request holds it.
    pub required: bool,
}

const fn required(name: &'static str) -> Param {
    Param {
        name,
        since: 0,
        required: true,
    }
}

const fn optional(name: &'static str) -> Param {
    Param {
        name,
        since: 0,
        required: false,
    }
}

/// A method's row of the vocabulary.
#[derive(Clone, Copy, Debug)]
pub struct MethodSpec {
    /// The method.
    pub method: Method,
    /// Its name in a request.
    pub name: &'static str,
    /// The minor that introduced it.
    pub since: u16,
    /// What it needs.
    pub authority: Authority,
    /// Its params.
    pub params: &'static [Param],
    /// Its member in the declaration file, under its namespace.
    pub declaration: &'static str,
}

/// Every method's row, in the order the declaration file lists them.
pub const METHODS: &[MethodSpec] = &SPECS;

/// The rows, in the order of [`Method::ALL`].
const SPECS: [MethodSpec; 8] = [
    MethodSpec {
        method: Method::StorageGet,
        name: "storage.get",
        since: 0,
        authority: Authority::Capability(Capability::Storage),
        params: &[required("key")],
        declaration: "get(key: string): Promise<Json | null>;",
    },
    MethodSpec {
        method: Method::StorageSet,
        name: "storage.set",
        since: 0,
        authority: Authority::Capability(Capability::Storage),
        params: &[required("key"), required("value")],
        declaration: "set(key: string, value: Json): Promise<void>;",
    },
    MethodSpec {
        method: Method::StorageDelete,
        name: "storage.delete",
        since: 0,
        authority: Authority::Capability(Capability::Storage),
        params: &[required("key")],
        declaration: "delete(key: string): Promise<void>;",
    },
    MethodSpec {
        method: Method::StorageKeys,
        name: "storage.keys",
        since: 0,
        authority: Authority::Capability(Capability::Storage),
        params: &[],
        declaration: "keys(): Promise<string[]>;",
    },
    MethodSpec {
        method: Method::TimerSet,
        name: "timer.set",
        since: 0,
        authority: Authority::Capability(Capability::Timer),
        params: &[required("name"), required("afterMs"), optional("everyMs")],
        declaration: "set(name: string, when: { afterMs: number; everyMs?: number }): \
                      Promise<void>;",
    },
    MethodSpec {
        method: Method::TimerClear,
        name: "timer.clear",
        since: 0,
        authority: Authority::Capability(Capability::Timer),
        params: &[required("name")],
        declaration: "clear(name: string): Promise<void>;",
    },
    MethodSpec {
        method: Method::EndpointsCall,
        name: "endpoints.call",
        since: 0,
        authority: Authority::Edge,
        params: &[
            required("provider"),
            required("kind"),
            required("name"),
            required("version"),
            required("input"),
            optional("timeoutMs"),
        ],
        declaration: "call(target: Target, input?: Json, options?: { timeoutMs?: number }): \
                      Promise<Json>;",
    },
    MethodSpec {
        method: Method::EndpointsEmit,
        name: "endpoints.emit",
        since: 0,
        authority: Authority::OwnExposure,
        params: &[required("name"), required("version"), required("payload")],
        declaration: "emit(endpoint: { name: string; version: number }, payload: Json): \
                      Promise<void>;",
    },
];

impl Method {
    /// Every method.
    pub const ALL: &[Method] = &[
        Method::StorageGet,
        Method::StorageSet,
        Method::StorageDelete,
        Method::StorageKeys,
        Method::TimerSet,
        Method::TimerClear,
        Method::EndpointsCall,
        Method::EndpointsEmit,
    ];

    /// Its row of the vocabulary.
    pub fn spec(self) -> &'static MethodSpec {
        match self {
            Method::StorageGet => &SPECS[0],
            Method::StorageSet => &SPECS[1],
            Method::StorageDelete => &SPECS[2],
            Method::StorageKeys => &SPECS[3],
            Method::TimerSet => &SPECS[4],
            Method::TimerClear => &SPECS[5],
            Method::EndpointsCall => &SPECS[6],
            Method::EndpointsEmit => &SPECS[7],
        }
    }

    /// Its name in a request.
    pub fn name(self) -> &'static str {
        self.spec().name
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        self.spec().since
    }

    /// What it needs.
    pub fn authority(self) -> Authority {
        self.spec().authority
    }

    /// The method named `name`, if the API at `level` has it.
    pub fn lookup(name: &str, level: ApiLevel) -> Option<Method> {
        METHODS
            .iter()
            .find(|spec| spec.name == name && available(spec.since, level))
            .map(|spec| spec.method)
    }
}

/// A request's method with its checked params.
#[derive(Clone, Debug, PartialEq)]
pub enum MethodCall {
    /// `storage.get`.
    StorageGet {
        /// The key.
        key: StorageKey,
    },
    /// `storage.set`. The value's size against the storage budget is the broker's check.
    StorageSet {
        /// The key.
        key: StorageKey,
        /// The value, not `null`.
        value: Json,
    },
    /// `storage.delete`.
    StorageDelete {
        /// The key.
        key: StorageKey,
    },
    /// `storage.keys`.
    StorageKeys,
    /// `timer.set`.
    TimerSet {
        /// The timer.
        name: Name,
        /// The first firing, in ms from now: 1,000 to 86,400,000.
        after_ms: u64,
        /// Then every so many ms, if given: 1,000 to 86,400,000.
        every_ms: Option<u64>,
    },
    /// `timer.clear`.
    TimerClear {
        /// The timer.
        name: Name,
    },
    /// `endpoints.call`.
    EndpointsCall {
        /// The provider, by publisher and id.
        provider: PluginRef,
        /// A command or a service.
        kind: CallKind,
        /// The endpoint's name.
        name: Name,
        /// The endpoint's version.
        version: EndpointVersion,
        /// The input.
        input: Json,
        /// A deadline shorter than the default, 1 to 5,000 ms.
        timeout_ms: Option<u64>,
    },
    /// `endpoints.emit`.
    EndpointsEmit {
        /// The event endpoint's name.
        name: Name,
        /// Its version.
        version: EndpointVersion,
        /// What it emits.
        payload: Json,
    },
}

impl MethodCall {
    /// Its method.
    pub fn method(&self) -> Method {
        match self {
            MethodCall::StorageGet { .. } => Method::StorageGet,
            MethodCall::StorageSet { .. } => Method::StorageSet,
            MethodCall::StorageDelete { .. } => Method::StorageDelete,
            MethodCall::StorageKeys => Method::StorageKeys,
            MethodCall::TimerSet { .. } => Method::TimerSet,
            MethodCall::TimerClear { .. } => Method::TimerClear,
            MethodCall::EndpointsCall { .. } => Method::EndpointsCall,
            MethodCall::EndpointsEmit { .. } => Method::EndpointsEmit,
        }
    }
}

/// The params of `method` at `level`, read strictly: no member the method's record does not
/// define at that level (an unknown one is not named back), each member of its type, grammar
/// and range; then each plugin value within its depth, then within its size.
pub(crate) fn read(
    method: Method,
    params: &Map<String, Value>,
    level: ApiLevel,
) -> Result<MethodCall, ReplyError> {
    let spec = method.spec();
    let mut keys: Vec<&str> = params.keys().map(|k| k.as_str()).collect();
    keys.sort_unstable();
    for key in keys {
        match spec.params.iter().find(|param| param.name == key) {
            Some(param) if available(param.since, level) => {}
            Some(param) => return Err(ReplyError::invalid_params(param.name)),
            None => {
                return Err(ReplyError::Invalid {
                    reason: InvalidReason::Params,
                    field: None,
                });
            }
        }
    }
    for param in spec.params.iter().filter(|p| p.required) {
        if !params.contains_key(param.name) {
            return Err(ReplyError::invalid_params(param.name));
        }
    }
    let p = Params(params);
    let call = match method {
        Method::StorageGet => MethodCall::StorageGet { key: p.key()? },
        Method::StorageSet => {
            let key = p.key()?;
            let value = p.get("value");
            if value.is_none_or(Value::is_null) {
                return Err(ReplyError::invalid_params("value"));
            }
            MethodCall::StorageSet {
                key,
                value: p.value("value")?,
            }
        }
        Method::StorageDelete => MethodCall::StorageDelete { key: p.key()? },
        Method::StorageKeys => MethodCall::StorageKeys,
        Method::TimerSet => MethodCall::TimerSet {
            name: p.timer_name()?,
            after_ms: p.integer("afterMs", &limits::TIMER_MS)?,
            every_ms: p.optional_integer("everyMs", &limits::TIMER_MS)?,
        },
        Method::TimerClear => MethodCall::TimerClear {
            name: p.timer_name()?,
        },
        Method::EndpointsCall => {
            let provider = p.provider()?;
            let kind = p
                .get("kind")
                .and_then(Value::as_str)
                .and_then(CallKind::parse)
                .ok_or_else(|| ReplyError::invalid_params("kind"))?;
            let name = p.endpoint_name()?;
            let version = p.version()?;
            let timeout_ms = p.optional_integer("timeoutMs", &limits::CALL_TIMEOUT_MS)?;
            MethodCall::EndpointsCall {
                provider,
                kind,
                name,
                version,
                input: p.value("input")?,
                timeout_ms,
            }
        }
        Method::EndpointsEmit => {
            let name = p.endpoint_name()?;
            let version = p.version()?;
            MethodCall::EndpointsEmit {
                name,
                version,
                payload: p.value("payload")?,
            }
        }
    };
    sizes(&call)?;
    Ok(call)
}

/// Step 10: each plugin value, as the host encodes it, within [`limits::VALUE_BYTES`].
fn sizes(call: &MethodCall) -> Result<(), ReplyError> {
    let value = match call {
        MethodCall::StorageSet { value, .. } => Some(value),
        MethodCall::EndpointsCall { input, .. } => Some(input),
        MethodCall::EndpointsEmit { payload, .. } => Some(payload),
        _ => None,
    };
    if value.is_some_and(|json| json.encoded_len() > limits::VALUE_BYTES) {
        return Err(ReplyError::BudgetExceeded(Budget::MessageSize));
    }
    Ok(())
}

/// A request's params, each read by its member's rules.
struct Params<'a>(&'a Map<String, Value>);

impl Params<'_> {
    fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    fn string(&self, name: &str) -> Result<&str, ReplyError> {
        self.get(name)
            .and_then(Value::as_str)
            .ok_or_else(|| ReplyError::invalid_params(name))
    }

    fn key(&self) -> Result<StorageKey, ReplyError> {
        StorageKey::parse(self.string("key")?).map_err(|_| ReplyError::invalid_params("key"))
    }

    fn timer_name(&self) -> Result<Name, ReplyError> {
        Name::parse(self.string("name")?).map_err(|_| ReplyError::invalid_params("name"))
    }

    fn endpoint_name(&self) -> Result<Name, ReplyError> {
        Name::parse_endpoint(self.string("name")?).map_err(|_| ReplyError::invalid_params("name"))
    }

    fn version(&self) -> Result<EndpointVersion, ReplyError> {
        let version = self.integer("version", &limits::ENDPOINT_VERSIONS)?;
        EndpointVersion::new(version).map_err(|_| ReplyError::invalid_params("version"))
    }

    fn integer(
        &self,
        name: &str,
        range: &core::ops::RangeInclusive<u64>,
    ) -> Result<u64, ReplyError> {
        match self.get(name) {
            Some(Value::Number(n)) if !n.is_f64() => n
                .as_u64()
                .filter(|n| range.contains(n))
                .ok_or_else(|| ReplyError::invalid_params(name)),
            _ => Err(ReplyError::invalid_params(name)),
        }
    }

    fn optional_integer(
        &self,
        name: &str,
        range: &core::ops::RangeInclusive<u64>,
    ) -> Result<Option<u64>, ReplyError> {
        match self.get(name) {
            None => Ok(None),
            Some(_) => self.integer(name, range).map(Some),
        }
    }

    fn provider(&self) -> Result<PluginRef, ReplyError> {
        let at = Pointer::root().key("provider");
        let object = self
            .get("provider")
            .and_then(Value::as_object)
            .filter(|o| o.len() == 2)
            .ok_or_else(|| ReplyError::invalid_at(at.clone()))?;
        let text = |member: &str| {
            object
                .get(member)
                .and_then(Value::as_str)
                .ok_or_else(|| ReplyError::invalid_at(at.clone()))
        };
        let publisher = Publisher::parse(text("publisher")?)
            .map_err(|_| ReplyError::invalid_at(at.key("publisher")))?;
        let id = PluginId::parse(text("id")?).map_err(|_| ReplyError::invalid_at(at.key("id")))?;
        Ok(PluginRef { publisher, id })
    }

    /// Step 9: a plugin value within [`limits::VALUE_DEPTH`] levels.
    fn value(&self, name: &str) -> Result<Json, ReplyError> {
        let value = self
            .get(name)
            .ok_or_else(|| ReplyError::invalid_params(name))?;
        if depth(value) > limits::VALUE_DEPTH {
            return Err(ReplyError::invalid_params(name));
        }
        Json::from_host_value(value.clone()).map_err(|_| ReplyError::invalid_params(name))
    }
}
