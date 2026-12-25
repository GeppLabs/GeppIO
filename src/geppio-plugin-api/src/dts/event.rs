//! What happens in a surface, in the declaration file, from [`UI_EVENTS`]: each event is an
//! interface with the members a frame holds, and `Event` is any of them, told apart by `event`.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::since;
use crate::limits;
use crate::protocol::{UI_EVENTS, UiEventKind, UiEventSpec, UiMember, UiShape};

/// What names a node: what `ui.focus` takes besides the surface. An event has the same members.
const TARGET: &str = "type Target = { key: string; list?: never; row?: never } | { list: string; row: string; key?: string };";

/// Writes what names a node and the events; one newer than `first` carries its `@since`.
pub(super) fn events(line: &mut impl FnMut(&str), first: u16) {
    line(
        "      /** Names a node: list and row, a row of a list; list, row and key, a node in a row; \
         key alone, any other node. */",
    );
    line(&format!("      {TARGET}"));
    for spec in UI_EVENTS {
        let later = (spec.since > first).then(|| format!(" {}", since(spec.since)));
        line(&format!(
            "      /** {} (enforced by the host).{} */",
            meaning(spec.kind),
            later.unwrap_or_default()
        ));
        line(&format!("      {}", interface(spec)));
    }
    line(&format!(
        "      /** dropped: how many events of this surface were lost since the last one that was \
         told, because more than {} waited, or because what waited in all surfaces of the plugin \
         left no room; some may have happened after this one (enforced by the host). */",
        limits::UI_ACTS
    ));
    let names: Vec<String> = UI_EVENTS.iter().map(name).collect();
    line(&format!("      type Event = {};", names.join(" | ")));
}

/// What an event tells its plugin.
fn meaning(kind: UiEventKind) -> &'static str {
    match kind {
        UiEventKind::Activate => {
            "A button or a row was activated, or the status item, which names no node"
        }
        UiEventKind::Select => {
            "An option, a row or a tab was chosen. value: its key; the node named is the control \
             that holds it"
        }
        UiEventKind::Change => {
            "value: what the control holds now, the whole text of a textField or whether a toggle \
             or a checkbox is on"
        }
        UiEventKind::Submit => "Enter in a textField. value: its whole text",
        UiEventKind::Visible => "The surface came into view, or left it",
    }
}

/// The names of the events that are something the person did: `a, b or c`.
pub(super) fn by_person() -> String {
    let done = UI_EVENTS.iter().filter(|spec| spec.by_person);
    let names: Vec<&str> = done.map(|spec| spec.name).collect();
    match names.split_last() {
        Some((last, others)) if !others.is_empty() => format!("{} or {last}", others.join(", ")),
        _ => names.concat(),
    }
}

/// The name of an event's interface: `ActivateEvent` for `activate`.
fn name(spec: &UiEventSpec) -> String {
    let mut letters = spec.name.chars();
    let first = letters.next().map(|letter| letter.to_ascii_uppercase());
    let rest = letters.chain("Event".chars());
    first.into_iter().chain(rest).collect()
}

fn interface(spec: &UiEventSpec) -> String {
    let members = spec.members.iter().map(|m| member(m, spec.since));
    let members: Vec<String> = members.collect();
    format!(
        "interface {} {{ readonly event: \"{}\"; readonly surface: string; {} readonly dropped: \
         number; }}",
        name(spec),
        spec.name,
        members.join(" ")
    )
}

/// `readonly name: type;`, one that may be missing with `?`, one newer than its event after its
/// `@since`.
pub(super) fn member(member: &UiMember, event: u16) -> String {
    let mark = if member.required { "" } else { "?" };
    let shape = match member.shape {
        UiShape::Key | UiShape::Text => "string",
        UiShape::Flag => "boolean",
        UiShape::Value => "string | boolean",
    };
    let text = format!("readonly {}{mark}: {shape};", member.name);
    if member.since > event {
        format!("/** {} */ {text}", since(member.since))
    } else {
        text
    }
}
