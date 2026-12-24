//! The declaration file for authors, `sdk/geppio-plugin.d.ts`, rendered from the crate's
//! tables: every union from its enum ([`Locale::ALL`], [`ErrorCode::ALL`],
//! [`DenyReason::ALL`], [`InvalidReason::ALL`], [`Budget::ALL`], [`HostFailure::ALL`],
//! [`CallKind::ALL`], [`StartReason::ALL`]), the log's members from [`LogLevel::ALL`], the
//! budgets from [`Budgets`](crate::budget::Budgets), the nodes of a tree from the vocabulary
//! ([`Kind::ALL`](crate::view::Kind::ALL)), the methods of `storage`, `timer` and `endpoints`
//! from [`METHODS`], the limits in its comments from [`limits`]; the rest is typed by hand
//! from those unions. A method, a kind of node or a member that a later minor adds carries
//! `@since 1.<minor>`; a word of a union, such as an icon, does not. The output is
//! deterministic: the tables' order, LF, a final newline, no time stamp. The repository tracks
//! the file; a test and `xtask check repo` refuse it when it differs from [`render`].

mod fixed;
mod view;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::budget::{self, Budget};
use crate::endpoint::CallKind;
use crate::level::{ApiLevel, grouped};
use crate::limits;
use crate::protocol::{
    DenyReason, ErrorCode, HostFailure, InvalidReason, LogLevel, METHODS, Method, MethodSpec,
    StartReason,
};
use crate::text::Locale;

/// Where the repository keeps the rendered file, from its root.
pub const PATH: &str = "sdk/geppio-plugin.d.ts";

/// Members of one line of the budgets interface.
const BUDGETS_PER_LINE: usize = 3;

/// Members of one line of the log.
const LEVELS_PER_LINE: usize = 2;

/// Every union of the file: its name and its members, each from its enum.
pub(crate) fn unions() -> Vec<(&'static str, Vec<&'static str>)> {
    alloc::vec![
        ("Locale", Locale::ALL.iter().map(|l| l.name()).collect()),
        (
            "ErrorCode",
            ErrorCode::ALL.iter().map(|c| c.name()).collect()
        ),
        (
            "DenyReason",
            DenyReason::ALL.iter().map(|r| r.name()).collect()
        ),
        (
            "InvalidReason",
            InvalidReason::ALL.iter().map(|r| r.name()).collect()
        ),
        ("Budget", Budget::ALL.iter().map(|b| b.name()).collect()),
        (
            "Failure",
            HostFailure::ALL.iter().map(|f| f.name()).collect()
        ),
        (
            "CallKind",
            CallKind::ALL.iter().map(|k| k.kind().name()).collect()
        ),
        (
            "StartReason",
            StartReason::ALL.iter().map(|r| r.name()).collect()
        ),
    ]
}

/// The declaration file of this build's API level.
pub fn render() -> String {
    let mut out = String::new();
    let mut line = |text: &str| {
        out.push_str(text);
        out.push('\n');
    };
    line(&fixed::HEADER.replace("{level}", &ApiLevel::CURRENT.to_string()));
    line(fixed::OPENING);
    for (name, members) in unions() {
        line(&union(name, &members));
    }
    line(fixed::INTERFACES);
    line("    interface Budgets {");
    let names: Vec<String> = budget::DEFAULTS
        .members()
        .map(|(name, _)| format!("readonly {name}: number;"))
        .collect();
    for chunk in names.chunks(BUDGETS_PER_LINE) {
        line(&format!("      {}", chunk.join(" ")));
    }
    line("    }");
    view::namespace(&mut line);
    line(fixed::INSTANCE);
    namespace(&mut line, "storage", &[]);
    line("      readonly log: {");
    let levels: Vec<String> = LogLevel::ALL
        .iter()
        .map(|level| format!("{}(message: string): void;", level.name()))
        .collect();
    for chunk in levels.chunks(LEVELS_PER_LINE) {
        line(&format!("        {}", chunk.join(" ")));
    }
    line("      };");
    namespace(&mut line, "timer", &[fixed::TIMER_ON]);
    namespace(&mut line, "endpoints", fixed::ENDPOINTS_LOCAL);
    line(fixed::CLOSING);
    out
}

/// `    type Name = "a" | "b";`
fn union(name: &str, members: &[&str]) -> String {
    let members: Vec<String> = members
        .iter()
        .map(|member| format!("\"{member}\""))
        .collect();
    format!("    type {name} = {};", members.join(" | "))
}

/// A namespace of the API: its methods from [`METHODS`], then its local members.
fn namespace(line: &mut impl FnMut(&str), name: &str, local: &[&str]) {
    line(&format!("      readonly {name}: {{"));
    let prefix = format!("{name}.");
    for spec in METHODS.iter().filter(|spec| spec.name.starts_with(&prefix)) {
        if let Some(doc) = doc(spec) {
            line(&format!("        /** {doc} */"));
        }
        if spec.since > 0 {
            line(&format!(
                "        /** @since {}.{} */",
                crate::API_MAJOR,
                spec.since
            ));
        }
        line(&format!("        {}", spec.declaration));
    }
    for member in local {
        line(&format!("        {member}"));
    }
    line("      };");
}

/// The comment before a method, with the limits it states: what the crate enforces, and what
/// the host does marked so.
fn doc(spec: &MethodSpec) -> Option<String> {
    let value = grouped(limits::VALUE_BYTES as u64);
    match spec.method {
        Method::StorageGet => Some(format!(
            "Key: {} to {} bytes of UTF-8, without control characters, \" or \\.",
            limits::STORAGE_KEY_BYTES.start(),
            limits::STORAGE_KEY_BYTES.end(),
        )),
        Method::StorageSet => Some(format!(
            "Value: not null; at most {} bytes in the host's JSON encoding (enforced by the \
             host).",
            grouped(limits::STORAGE_VALUE_BYTES as u64),
        )),
        Method::TimerSet => Some(format!(
            "afterMs and everyMs: {} to {}. Replaces a timer of the same name (enforced by the \
             host).",
            grouped(*limits::TIMER_MS.start()),
            grouped(*limits::TIMER_MS.end()),
        )),
        Method::EndpointsCall => Some(format!(
            "Input and result: at most {value} bytes each in the host's JSON encoding."
        )),
        Method::EndpointsEmit => Some(format!(
            "Payload: at most {value} bytes in the host's JSON encoding."
        )),
        Method::StorageDelete | Method::StorageKeys | Method::TimerClear => None,
    }
}

#[cfg(test)]
mod tests;
