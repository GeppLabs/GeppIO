//! The methods of the API, their params and the authority each needs, the names kept for later
//! ones, and the strict reading of a request's params (steps 8 to 10 of reading a frame):
//! exactly the method's record, then each plugin value within its depth, then within its size.
//! What the interface's methods hold is read in [`ui`].

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use serde_json::{Map, Value};

use super::reply::{InvalidReason, ReplyError};
use super::ui::{self, UiValues};
use super::value::{Json, depth};
use crate::bind::FieldName;
use crate::budget::Budget;
use crate::capability::Capability;
use crate::endpoint::CallKind;
use crate::error::Pointer;
use crate::id::{Name, PluginId, PluginRef, ProjectKey, Publisher, StorageKey, SurfaceName};
use crate::level::{ApiLevel, EndpointVersion, available};
use crate::limits;
use crate::view::{LongText, Target, Tree};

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
    /// `ui.render`: this tree is now what one of its surfaces shows.
    UiRender,
    /// `ui.values`: sets or removes values its texts and flags bind to.
    UiValues,
    /// `ui.append`: puts text at the end of such a value.
    UiAppend,
    /// `ui.focus`: moves the focus to a node of one of its surfaces.
    UiFocus,
    /// `ui.show`: brings one of its widgets or panels into view.
    UiShow,
    /// `projects.list`: the projects the person shares with it.
    ProjectsList,
    /// `projects.get`: one of them.
    ProjectsGet,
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

/// `param`, introduced by the minor `since`.
const fn from(since: u16, param: Param) -> Param {
    Param { since, ..param }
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
const SPECS: [MethodSpec; 15] = [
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
    MethodSpec {
        method: Method::UiRender,
        name: "ui.render",
        since: 1,
        authority: Authority::Capability(Capability::Surface),
        params: &[from(1, required("surface")), from(1, required("tree"))],
        declaration: "render(surface: string, tree: Ui.Node): Promise<void>;",
    },
    MethodSpec {
        method: Method::UiValues,
        name: "ui.values",
        since: 1,
        authority: Authority::Capability(Capability::Surface),
        params: &[from(1, required("source")), from(1, required("values"))],
        declaration: "values(source: string, values: { [field: string]: string | boolean | null }): \
                      Promise<void>;",
    },
    MethodSpec {
        method: Method::UiAppend,
        name: "ui.append",
        since: 1,
        authority: Authority::Capability(Capability::Surface),
        params: &[
            from(1, required("source")),
            from(1, required("field")),
            from(1, required("at")),
            from(1, required("text")),
        ],
        declaration: "append(source: string, field: string, at: number, text: string): Promise<void>;",
    },
    MethodSpec {
        method: Method::UiFocus,
        name: "ui.focus",
        since: 1,
        authority: Authority::Capability(Capability::Surface),
        params: &[
            from(1, required("surface")),
            from(1, optional("list")),
            from(1, optional("row")),
            from(1, optional("key")),
        ],
        declaration: "focus(surface: string, target: Ui.Target): Promise<void>;",
    },
    MethodSpec {
        method: Method::UiShow,
        name: "ui.show",
        since: 1,
        authority: Authority::Capability(Capability::Surface),
        params: &[from(1, required("surface"))],
        declaration: "show(surface: string): Promise<void>;",
    },
    MethodSpec {
        method: Method::ProjectsList,
        name: "projects.list",
        since: 1,
        authority: Authority::Capability(Capability::ProjectsRead),
        params: &[],
        declaration: "list(): Promise<Project[]>;",
    },
    MethodSpec {
        method: Method::ProjectsGet,
        name: "projects.get",
        since: 1,
        authority: Authority::Capability(Capability::ProjectsRead),
        params: &[from(1, required("project"))],
        declaration: "get(project: string): Promise<Project>;",
    },
];

/// Methods kept for later, for this minor while it stays open or for another one: `ui.patch`, a
/// part of a tree, by its key; `ui.source` and `ui.rows`, a list's rows kept by the host in pages;
/// `notifications.post`. A request of one is answered as any unknown method is, since a method has no
/// other refusal.
pub const RESERVED_METHODS: &[&str] = &["notifications.post", "ui.patch", "ui.rows", "ui.source"];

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
        Method::UiRender,
        Method::UiValues,
        Method::UiAppend,
        Method::UiFocus,
        Method::UiShow,
        Method::ProjectsList,
        Method::ProjectsGet,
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
            Method::UiRender => &SPECS[8],
            Method::UiValues => &SPECS[9],
            Method::UiAppend => &SPECS[10],
            Method::UiFocus => &SPECS[11],
            Method::UiShow => &SPECS[12],
            Method::ProjectsList => &SPECS[13],
            Method::ProjectsGet => &SPECS[14],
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
    /// `ui.render`.
    UiRender {
        /// The surface.
        surface: SurfaceName,
        /// The whole of what it shows now.
        tree: Box<Tree>,
    },
    /// `ui.values`.
    UiValues {
        /// The plugin's source the fields belong to.
        source: Name,
        /// Its fields that change; the others keep their values.
        values: UiValues,
    },
    /// `ui.append`.
    UiAppend {
        /// The plugin's source that the field belongs to.
        source: Name,
        /// The field, whose text gets longer.
        field: FieldName,
        /// How many UTF-16 units that text has before `text`.
        at: usize,
        /// What goes on after it.
        text: LongText,
    },
    /// `ui.focus`.
    UiFocus {
        /// The surface.
        surface: SurfaceName,
        /// The node that takes the focus.
        target: Target,
    },
    /// `ui.show`.
    UiShow {
        /// The surface.
        surface: SurfaceName,
    },
    /// `projects.list`.
    ProjectsList,
    /// `projects.get`.
    ProjectsGet {
        /// The project, by the key this plugin knows it by.
        project: ProjectKey,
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
            MethodCall::UiRender { .. } => Method::UiRender,
            MethodCall::UiValues { .. } => Method::UiValues,
            MethodCall::UiAppend { .. } => Method::UiAppend,
            MethodCall::UiFocus { .. } => Method::UiFocus,
            MethodCall::UiShow { .. } => Method::UiShow,
            MethodCall::ProjectsList => Method::ProjectsList,
            MethodCall::ProjectsGet { .. } => Method::ProjectsGet,
        }
    }
}

/// What a request asks, its params read.
pub(crate) enum Asked {
    /// A call of a method.
    Call(MethodCall),
    /// A `ui.render` of this surface, whose tree is not read yet.
    Render(SurfaceName),
}

/// The params of `method` at `level`, read strictly: no member the method's record does not
/// define at that level (an unknown one is not named back), each member of its type, grammar
/// and range; then each plugin value within its depth, then within its size. A tree is left
/// unread.
pub(crate) fn read(
    method: Method,
    params: &Map<String, Value>,
    level: ApiLevel,
) -> Result<Asked, ReplyError> {
    members(method.spec(), params, level)?;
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
        Method::UiRender => return Ok(Asked::Render(ui::surface(params)?)),
        Method::UiValues => ui::values(params)?,
        Method::UiAppend => ui::append(params)?,
        Method::UiFocus => ui::focus(params)?,
        Method::UiShow => MethodCall::UiShow {
            surface: ui::surface(params)?,
        },
        Method::ProjectsList => MethodCall::ProjectsList,
        Method::ProjectsGet => MethodCall::ProjectsGet {
            project: p.project()?,
        },
    };
    sizes(&call)?;
    Ok(Asked::Call(call))
}

/// The members a request has: none the method's record does not define at `level`, and every
/// one it requires.
fn members(
    spec: &MethodSpec,
    params: &Map<String, Value>,
    level: ApiLevel,
) -> Result<(), ReplyError> {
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
    Ok(())
}

/// Step 10: each plugin value, as the host encodes it, within [`limits::VALUE_BYTES`], and one for
/// another plugin within [`limits::VALUE_WEIGHT`]. A tree
/// and what a text binds to are no such value: the host reads them into a form of its own and
/// hands them to no plugin, so the frame that carries them is their bound.
fn sizes(call: &MethodCall) -> Result<(), ReplyError> {
    let fits = match call {
        MethodCall::StorageSet { value, .. } => value.encoded_len() <= limits::VALUE_BYTES,
        MethodCall::EndpointsCall { input, .. } => for_another(input),
        MethodCall::EndpointsEmit { payload, .. } => for_another(payload),
        _ => true,
    };
    if fits {
        Ok(())
    } else {
        Err(ReplyError::BudgetExceeded(Budget::MessageSize))
    }
}

/// Whether `value` may be given to another plugin: its text and its weight within their limits.
pub(super) fn for_another(value: &Json) -> bool {
    value.encoded_len() <= limits::VALUE_BYTES && value.weight() <= limits::VALUE_WEIGHT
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

    fn project(&self) -> Result<ProjectKey, ReplyError> {
        ProjectKey::parse(self.string("project")?)
            .map_err(|_| ReplyError::invalid_params("project"))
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
