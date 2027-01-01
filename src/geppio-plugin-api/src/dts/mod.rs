//! The declaration file for authors, `sdk/geppio-plugin.d.ts`, rendered from the crate's
//! tables: every union from its enum ([`Locale::ALL`], [`ErrorCode::ALL`],
//! [`DenyReason::ALL`], [`InvalidReason::ALL`], [`Budget::ALL`], [`HostFailure::ALL`],
//! [`CallKind::ALL`], [`StartReason::ALL`]), the log's members from [`LogLevel::ALL`], the
//! budgets from [`Budgets`](crate::budget::Budgets), the nodes of a tree from the vocabulary
//! ([`Kind::ALL`](crate::view::Kind::ALL)), the events of the interface from
//! [`UI_EVENTS`](crate::protocol::UI_EVENTS), the methods of `storage`, `timer`, `endpoints`,
//! `ui` and `projects` from [`METHODS`], the limits in its comments from [`limits`]; the rest is
//! typed by hand
//! from those unions. A method, a kind of node, a member or a budget that a later minor adds
//! carries `@since 1.<minor>`; any other word of a union, such as an icon, does not. The output is
//! deterministic: the tables' order, LF, a final newline, no time stamp. The repository tracks
//! the file; a test and `xtask check repo` refuse it when it differs from [`render`].

mod event;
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
        match name {
            "Budget" => line(fixed::BUDGET),
            "DenyReason" => line(fixed::DENIED),
            _ => {}
        }
        line(&union(name, &members));
    }
    line(fixed::INTERFACES);
    line(fixed::PACE);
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
    namespace(&mut line, "ui", fixed::UI_LOCAL);
    namespace(&mut line, "projects", fixed::PROJECTS_LOCAL);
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
        let since = (spec.since > 0).then(|| since(spec.since));
        let comment: Vec<String> = doc(spec).into_iter().chain(since).collect();
        if !comment.is_empty() {
            line(&format!("        /** {} */", comment.join(" ")));
        }
        line(&format!("        {}", spec.declaration));
    }
    for member in local {
        line(&format!("        {member}"));
    }
    line("      };");
}

/// `@since 1.<minor>`.
fn since(minor: u16) -> String {
    format!("@since {}.{minor}", crate::API_MAJOR)
}

/// The comment before a method, with the limits it states: what the crate enforces, and what
/// the host does marked so.
fn doc(spec: &MethodSpec) -> Option<String> {
    let value = format!(
        "{} bytes in the host's JSON encoding and {} levels, and it weighs at most {}: about its \
         bytes, {} for each value in it, lists and objects included, {} more for each text, list \
         and object, {} for each new key, about its bytes once more for a text of Latin letters \
         with a character past U+00FF (a dash, an emoji), {} for a number with a fraction or a \
         control character, {} for a number written with an exponent, and {} for one of 1e250 or \
         more or under 2.3e-308",
        grouped(limits::VALUE_BYTES as u64),
        limits::VALUE_DEPTH,
        grouped(limits::VALUE_WEIGHT as u64),
        limits::PART_WEIGHT,
        limits::BLOCK_WEIGHT,
        limits::PART_WEIGHT + limits::BLOCK_WEIGHT,
        limits::PART_WEIGHT,
        limits::EXPONENT_WEIGHT,
        grouped(limits::EXTREME_WEIGHT as u64),
    );
    match spec.method {
        Method::StorageGet => Some(format!(
            "Key: {} to {} bytes of UTF-8, without control characters, \" or \\.",
            limits::STORAGE_KEY_BYTES.start(),
            limits::STORAGE_KEY_BYTES.end(),
        )),
        Method::StorageSet => Some(format!(
            "Value: not null; at most {} levels, and {} bytes in the host's JSON encoding \
             (enforced by the host).",
            limits::VALUE_DEPTH,
            grouped(limits::STORAGE_VALUE_BYTES as u64),
        )),
        Method::TimerSet => Some(format!(
            "afterMs and everyMs: {} to {}. Replaces a timer of the same name, but one that the \
             module sets with the same numbers while it starts goes on as it was. An event that \
             the timer fired and that waits still comes. Timers last while GeppIO runs, and end \
             before that with an update, with Stop, Pause and Disable, and when failures suspend \
             the plugin; after an end by a slow computer they wait 10 seconds, twice as long each \
             time, up to 10 minutes, and then each that is due fires once (enforced by the host). \
             Set them while the module starts, at its top \
             level or in what that awaits: set later, a timer begins its wait anew at each start. \
             For a long interval, take a shorter one and keep in storage when the job last ran.",
            grouped(*limits::TIMER_MS.start()),
            grouped(*limits::TIMER_MS.end()),
        )),
        Method::TimerClear => Some(String::from(
            "An event that the timer fired and that waits does not come, except to a module that \
             still starts (enforced by the host).",
        )),
        Method::EndpointsCall => Some(format!(
            "Input and result: each at most {value}. One text within those bytes fits, but for \
             one with thousands of control characters, and so do about a thousand small records: \
             give a longer list in parts, or as one list for each member. \"{}\" is said of the \
             input, of the provider's result, and while too much waits for this plugin; \"{}\" of \
             too many calls under way, or too much in their inputs at one provider; \
             \"unavailable\" also when the provider has no room for another call; and \"{}\", \
             while this plugin serves a call of another, of a call to that one or to a protected \
             endpoint that it may not use itself, also when a timer started the work: ask again \
             from an event that begins once that call is answered, such as a timer's. timeoutMs \
             counts from when the call goes out: one past 32 under way waits for that (enforced by \
             the host).",
            Budget::MessageSize.name(),
            Budget::PendingCalls.name(),
            DenyReason::Chain.name(),
        )),
        Method::EndpointsEmit => Some(format!(
            "Payload: at most {value}. A plugin that takes its events too slowly loses some, and \
             is told how many; this one is not told. Of more than 64 emits at one moment the \
             oldest are lost, and nobody is told (enforced by the host)."
        )),
        Method::UiRender => Some(format!(
            "Tree: the whole of what the surface shows, at most {} nodes in {} levels, the request \
             at most {} bytes; a segmented has at most {} options and a tabs {} tabs. The latest \
             trees of all surfaces, as their requests, take at most \
             {} bytes ({}), and so do those asked for in one delivery. One past {} levels of \
             lists and objects, or {} values, is not sent. A fault in it is refused at its node: \
             field is /tree/children/3/label, and what is wrong there is in the plugin's log. \
             While the surface is closed, as a widget without a place in the layout is, and every \
             panel, since GeppIO shows none yet, \"unavailable\", unless the plugin just asked to \
             show it; right after an update too, and a visible event comes once it can be drawn. \
             Accepted is not drawn: of several, the one that reached GeppIO last is, and what is \
             asked for in two events has no order. Each surface shows 30 trees as they come and \
             then about 15 a second (these numbers may change until the contract is stable), \
             always the latest; what the person does in a surface of the plugin gives all of its \
             surfaces the 30 again, and each change of a text that they type one more (enforced \
             by the host).",
            grouped(limits::TREE_NODES as u64),
            limits::TREE_DEPTH,
            grouped(limits::FRAME_BYTES as u64),
            limits::SEGMENTS,
            limits::TABS,
            grouped(limits::UI_TREES_BYTES as u64),
            Budget::UiTrees.name(),
            limits::FRAME_DEPTH - 2,
            grouped(limits::VALUE_PARTS as u64),
        )),
        Method::UiValues => Some(format!(
            "Values: {} to {} fields, each a text of at most {} UTF-16 units, true or false, or \
             null, which removes it; the other fields of the source stay. A text cut between the two \
             halves of a character is refused. A field is a letter a to \
             z, then such letters, digits and single hyphens, at most {} in all, and does not end \
             in a hyphen; name them in the code and not after data, and remove one that nothing \
             shows any more. A richText and a codeBlock show all of a text, and any other node its \
             first {} units. A text that the status item shows keeps the rules of its own, one \
             line of at most {} units, and what is wrong with it is in the plugin's log. The \
             request is at most {} bytes ({}), and the plugin's values at most {} fields and {} \
             bytes ({}); one that is refused sets nothing. What is set is shown at a pace like \
             that of the trees, one for all the widgets and panels of the plugin (enforced by the \
             host).",
            limits::UI_VALUES.start(),
            limits::UI_VALUES.end(),
            grouped(limits::UI_TEXT_UNITS as u64),
            limits::SEGMENT_BYTES,
            grouped(limits::TEXT_DATA_UNITS as u64),
            limits::NAME_UNITS,
            grouped(limits::FRAME_BYTES as u64),
            Budget::MessageSize.name(),
            grouped(limits::UI_VALUES_HELD as u64),
            grouped(limits::UI_VALUES_BYTES as u64),
            Budget::UiValues.name(),
        )),
        Method::UiAppend => Some(format!(
            "Puts text at the end of a value that values set, or begins one. at: how many UTF-16 \
             units the text of that field has before it, 0 for none; with another number it is \
             \"invalid\", field is /at, and nothing changes: then set the whole text once. It is a \
             length and does not say which text that is, so before you give the field another one \
             wait for the answers to the pieces. Await one before the next, and put in that all \
             that came meanwhile. The whole text has at most {} units, a piece does not end inside \
             a character, and the rest is as values says. Each piece makes the whole anew: what \
             those of one delivery make has at most {} bytes ({}). Past it await an answer and \
             send the piece again; refused once more, the plugin's values have no room, so remove \
             some (enforced by the host).",
            grouped(limits::UI_TEXT_UNITS as u64),
            grouped(limits::UI_APPENDED_BYTES as u64),
            Budget::UiValues.name(),
        )),
        Method::UiFocus => Some(format!(
            "{} otherwise \"unavailable\". Accepted does not say that the focus moved (enforced by \
             the host).",
            after_an_act(),
        )),
        Method::UiShow => Some(format!(
            "{} one surface for each act, otherwise \"unavailable\". A closed one takes a tree and a \
             focus at once. A widget opens where the person placed it in the layout, and a panel \
             where the host chooses. Accepted does not say that it opened: a widget without a \
             place there does not, nor does any panel yet (enforced by the host).",
            after_an_act(),
        )),
        Method::ProjectsList => Some(String::from(
            "The projects that the person shares with this plugin, in the order they were added; \
             none, an empty list, until they share one. \"unavailable\" while GeppIO has no list, \
             not read yet or not readable: changed comes once it has. One that is not in it may be \
             shared again, with the same key: do not delete what you keep for it. Of a project \
             that is not shared nothing is said, and never where one is (enforced by the host).",
        )),
        Method::ProjectsGet => Some(format!(
            "The project with that key, as the list has it; otherwise \"denied\", with the reason \
             \"{}\". A text that is no key is \"invalid\", with the reason \"{}\", and without a \
             list it is \"unavailable\", as list says (enforced by the host).",
            DenyReason::Project.name(),
            InvalidReason::Params.name(),
        )),
        Method::StorageDelete | Method::StorageKeys => None,
    }
}

/// When `ui.focus` and `ui.show` are accepted.
fn after_an_act() -> String {
    format!(
        "Only while the plugin handles {}, less than {} ms after the person did it;",
        event::by_person(),
        grouped(limits::UI_ACT_MS),
    )
}

#[cfg(test)]
mod tests;
