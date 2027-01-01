//! Scopes: the extent of a capability, the same JSON in a manifest, a grant and the activity
//! log, so a grant holds exactly what the person saw. Each grammar is strict (one spelling per
//! scope); [`Scope::within`] is pure, total and fails closed.
//!
//! The grammars of origins, project prefixes and picked access are implemented although their
//! capabilities are still reserved, so the riskiest grammars are reviewed with the
//! vocabulary; a manifest cannot reach them until a minor implements those capabilities.

mod origin;
mod prefix;
mod program;

use alloc::borrow::ToOwned;
use alloc::vec::Vec;

use geppio_format::Plain;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

pub use origin::Origin;
pub use prefix::Prefix;
pub use program::{Program, ProgramName, REFUSED_VARIABLES, refused_variable};

use crate::error::{ApiError, ManifestProblem, Pointer};
use crate::limits;

/// Which grammar a scope follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScopeKind {
    /// No scope: the capability is declared without one.
    None,
    /// `{"memoryMiB": 33..=128}` (`budget.memory`).
    Memory,
    /// `{"eventMs": 2001..=10000}` (`budget.time`).
    Time,
    /// `{"storageMiB": 2..=64}` (`budget.storage`, reserved).
    Storage,
    /// `{"origins": [Origin]}`, 1 to 16 distinct (`net.fetch`, reserved).
    Origins,
    /// `{"paths": [Prefix]}`, 1 to 16, none under another (`project.*`, reserved).
    Prefixes,
    /// `{"access": "read" | "write"}` (`files.pick`, reserved).
    Access,
    /// `{"programs": [Program]}`, 1 to 8, each name once (`programs.run`).
    Programs,
}

/// Read or write, for a picked file or folder: read is within write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Access {
    /// `read`.
    Read,
    /// `write`.
    Write,
}

impl Access {
    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            Access::Read => "read",
            Access::Write => "write",
        }
    }
}

/// A checked scope. Only [`Scope::parse`] builds one; [`Scope::view`] reads it.
///
/// Equality (`==`) compares the lists in their order: two scopes that list the same origins in
/// another order are not equal. Grants and declarations are compared with [`Scope::within`],
/// in both directions when the question is whether two scopes allow the same.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Scope(Inner);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Inner {
    Memory(u32),
    Time(u32),
    Storage(u32),
    Origins(Vec<Origin>),
    Prefixes(Vec<Prefix>),
    Access(Access),
    Programs(Vec<Program>),
}

/// What a scope holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeView<'a> {
    /// The memory cap, in MiB.
    Memory(u32),
    /// The computation per turn, in ms.
    Time(u32),
    /// The own-data quota, in MiB.
    Storage(u32),
    /// The origins, in the order written.
    Origins(&'a [Origin]),
    /// The project prefixes, in the order written.
    Prefixes(&'a [Prefix]),
    /// Read or write.
    Access(Access),
    /// The programs, in the order written.
    Programs(&'a [Program]),
}

impl Scope {
    /// Reads a scope of `kind` from its JSON. A problem's pointer is relative to `value`.
    pub fn parse(kind: ScopeKind, value: &Plain) -> Result<Scope, ApiError> {
        parse_at(kind, value.value(), &Pointer::root())
    }

    /// Its grammar.
    pub fn kind(&self) -> ScopeKind {
        match &self.0 {
            Inner::Memory(_) => ScopeKind::Memory,
            Inner::Time(_) => ScopeKind::Time,
            Inner::Storage(_) => ScopeKind::Storage,
            Inner::Origins(_) => ScopeKind::Origins,
            Inner::Prefixes(_) => ScopeKind::Prefixes,
            Inner::Access(_) => ScopeKind::Access,
            Inner::Programs(_) => ScopeKind::Programs,
        }
    }

    /// What it holds.
    pub fn view(&self) -> ScopeView<'_> {
        match &self.0 {
            Inner::Memory(n) => ScopeView::Memory(*n),
            Inner::Time(n) => ScopeView::Time(*n),
            Inner::Storage(n) => ScopeView::Storage(*n),
            Inner::Origins(origins) => ScopeView::Origins(origins),
            Inner::Prefixes(prefixes) => ScopeView::Prefixes(prefixes),
            Inner::Access(access) => ScopeView::Access(*access),
            Inner::Programs(programs) => ScopeView::Programs(programs),
        }
    }

    /// Whether everything `self` allows, `wider` allows. Scopes of different kinds: never.
    /// A budget is within a larger or equal one; origins are within when each is byte-equal to
    /// one of `wider`'s; prefixes when each is under one of `wider`'s; read is within write;
    /// programs when each is one of `wider`'s, its purpose and its variables too.
    pub fn within(&self, wider: &Scope) -> bool {
        match (&self.0, &wider.0) {
            (Inner::Memory(a), Inner::Memory(b))
            | (Inner::Time(a), Inner::Time(b))
            | (Inner::Storage(a), Inner::Storage(b)) => a <= b,
            (Inner::Origins(a), Inner::Origins(b)) => a.iter().all(|o| b.contains(o)),
            (Inner::Prefixes(a), Inner::Prefixes(b)) => {
                a.iter().all(|p| b.iter().any(|q| p.under(q)))
            }
            (Inner::Access(a), Inner::Access(b)) => a <= b,
            (Inner::Programs(a), Inner::Programs(b)) => a.iter().all(|p| b.contains(p)),
            _ => false,
        }
    }

    /// Its JSON, as a manifest writes it.
    pub fn to_json(&self) -> Value {
        let (member, value) = match &self.0 {
            Inner::Memory(n) => ("memoryMiB", Value::from(*n)),
            Inner::Time(n) => ("eventMs", Value::from(*n)),
            Inner::Storage(n) => ("storageMiB", Value::from(*n)),
            Inner::Origins(origins) => (
                "origins",
                Value::Array(origins.iter().map(|o| Value::from(o.as_str())).collect()),
            ),
            Inner::Prefixes(prefixes) => (
                "paths",
                Value::Array(prefixes.iter().map(|p| Value::from(p.text())).collect()),
            ),
            Inner::Access(access) => ("access", Value::from(access.name())),
            Inner::Programs(programs) => (
                "programs",
                Value::Array(programs.iter().map(Program::to_json).collect()),
            ),
        };
        let mut object = Map::new();
        object.insert(member.to_owned(), value);
        Value::Object(object)
    }
}

impl Serialize for Scope {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let json = self.to_json();
        let mut map = serializer.serialize_map(Some(1))?;
        if let Value::Object(object) = &json {
            for (key, value) in object {
                map.serialize_entry(key, value)?;
            }
        }
        map.end()
    }
}

fn problem(at: &Pointer, problem: ManifestProblem) -> ApiError {
    ApiError::Manifest {
        path: at.clone(),
        problem,
    }
}

/// The scope of `kind` in `value`, which sits at `at` of the document read.
pub(crate) fn parse_at(kind: ScopeKind, value: &Value, at: &Pointer) -> Result<Scope, ApiError> {
    let member = match kind {
        ScopeKind::None => return Err(problem(at, ManifestProblem::ScopeNotAllowed)),
        ScopeKind::Memory => "memoryMiB",
        ScopeKind::Time => "eventMs",
        ScopeKind::Storage => "storageMiB",
        ScopeKind::Origins => "origins",
        ScopeKind::Prefixes => "paths",
        ScopeKind::Access => "access",
        ScopeKind::Programs => "programs",
    };
    let only = value
        .as_object()
        .filter(|object| object.len() == 1)
        .and_then(|object| object.get(member))
        .ok_or_else(|| problem(at, ManifestProblem::Malformed))?;
    let path = at.key(member);
    let inner = match kind {
        ScopeKind::Memory => Inner::Memory(number(only, &limits::MEMORY_MIB, &path)?),
        ScopeKind::Time => Inner::Time(number(only, &limits::EVENT_MS, &path)?),
        ScopeKind::Storage => Inner::Storage(number(only, &limits::STORAGE_MIB, &path)?),
        ScopeKind::Origins => Inner::Origins(origin::list(only, &path)?),
        ScopeKind::Prefixes => Inner::Prefixes(prefix::list(only, &path)?),
        ScopeKind::Access => Inner::Access(match only.as_str() {
            Some("read") => Access::Read,
            Some("write") => Access::Write,
            Some(_) => return Err(problem(&path, ManifestProblem::Unknown)),
            None => return Err(problem(&path, ManifestProblem::Malformed)),
        }),
        ScopeKind::Programs => Inner::Programs(program::list(only, &path)?),
        ScopeKind::None => return Err(problem(at, ManifestProblem::ScopeNotAllowed)),
    };
    Ok(Scope(inner))
}

/// An integer in `range`: another type is malformed, another integer out of range.
fn number(
    value: &Value,
    range: &core::ops::RangeInclusive<u64>,
    at: &Pointer,
) -> Result<u32, ApiError> {
    let Some(n) = value.as_u64().filter(|_| !value.is_f64()) else {
        let negative = value.as_i64().is_some();
        let kind = if negative {
            ManifestProblem::Range
        } else {
            ManifestProblem::Malformed
        };
        return Err(problem(at, kind));
    };
    if !range.contains(&n) {
        return Err(problem(at, ManifestProblem::Range));
    }
    u32::try_from(n).map_err(|_| problem(at, ManifestProblem::Range))
}

/// The strings of a list scope: an array of 1 to `max` strings, each read by `parse` and
/// distinct by `same`. A problem at its item's pointer.
fn strings<T, F, D>(
    value: &Value,
    at: &Pointer,
    sizes: &core::ops::RangeInclusive<usize>,
    parse: F,
    clash: D,
) -> Result<Vec<T>, ApiError>
where
    F: Fn(&str) -> Result<T, crate::error::GrammarProblem>,
    D: Fn(&T, &T) -> Option<ManifestProblem>,
{
    let items = value
        .as_array()
        .ok_or_else(|| problem(at, ManifestProblem::Malformed))?;
    if items.len() < *sizes.start() {
        return Err(problem(at, ManifestProblem::Range));
    }
    if items.len() > *sizes.end() {
        return Err(problem(at, ManifestProblem::TooMany { max: *sizes.end() }));
    }
    let mut out: Vec<T> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let path = at.index(index);
        let text: &str = item
            .as_str()
            .ok_or_else(|| problem(&path, ManifestProblem::Malformed))?;
        let parsed = parse(text).map_err(|e| problem(&path, e.into()))?;
        if let Some(found) = out.iter().find_map(|earlier| clash(earlier, &parsed)) {
            return Err(problem(&path, found));
        }
        out.push(parsed);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
