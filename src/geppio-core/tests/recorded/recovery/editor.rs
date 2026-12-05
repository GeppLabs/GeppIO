//! The editor side of recovery: a fake editor and host replay a scenario event by event.
//! A case gives the replies to the machine's calls in order (a held snapshot reply waits for
//! a `release` event); the result records, per event, the calls the machine made and its
//! view, deadline, pending drafts and feedback.

use std::collections::VecDeque;

use crate::common::json::Json;
use geppio_core::document::recovery::Draft;
use geppio_core::document::recovery::editor::{
    Call, ConfigureAction, EditorFacts, EditorRecovery, ObservedTab,
};
use geppio_core::document::registry::DocumentId;
use geppio_i18n::Msg;

use super::{reply_of, status_out, text_of};
use crate::common::{Cases, EXACT, array, count, flag, get, num, object, text, with_some};

#[derive(Clone, Debug)]
struct Tab {
    id: u64,
    revision: u64,
    untitled: bool,
    text: String,
    disk: String,
}

/// The fake editor and host of the scenario.
struct EditorHost {
    tabs: Vec<Tab>,
    disk_version: u64,
    busy: bool,
    connected: bool,
    now: u64,
    revisions: u64,
    held: VecDeque<(Call, Json)>,
    feedback: Vec<Msg>,
}

impl EditorHost {
    fn observed(&self) -> Vec<ObservedTab<'_>> {
        self.tabs
            .iter()
            .map(|t| ObservedTab {
                id: DocumentId(t.id),
                revision: t.revision,
                untitled: t.untitled,
                text: &t.text,
                disk: &t.disk,
                detached: false,
            })
            .collect()
    }
    fn with_facts<R>(&self, run: impl FnOnce(&EditorFacts) -> R) -> R {
        let tabs = self.observed();
        run(&EditorFacts {
            tabs: &tabs,
            disk_version: self.disk_version,
            busy: self.busy,
            locked: false,
        })
    }
    fn observe(&self, machine: &mut EditorRecovery) -> Option<Call> {
        if !self.connected {
            return None;
        }
        self.with_facts(|facts| machine.observe(facts, self.now))
    }
}

fn drafts_out(drafts: &[Draft]) -> Json {
    Json::Array(
        drafts
            .iter()
            .map(|d| {
                Json::Array(vec![
                    count(d.id.0),
                    count(d.revision),
                    d.text.as_str().into(),
                ])
            })
            .collect(),
    )
}

/// The scripted replies of one event and the calls the machine made.
struct Calls {
    replies: VecDeque<Json>,
    made: Vec<Json>,
}

impl Calls {
    /// Logs a call and returns its scripted reply and whether the host holds it.
    fn answer(&mut self, call: Json, context: &str) -> (Json, bool) {
        self.made.push(call);
        let entry = self
            .replies
            .pop_front()
            .unwrap_or_else(|| panic!("{context}: no scripted reply for call {}", self.made.len()));
        (
            entry.get("reply").cloned().unwrap_or(Json::Null),
            flag(&entry, "held"),
        )
    }
}

/// Answers `call` and everything it leads to with the scripted replies.
fn dispatch(
    machine: &mut EditorRecovery,
    host: &mut EditorHost,
    call: Option<Call>,
    calls: &mut Calls,
    context: &str,
) {
    let mut queue: VecDeque<Call> = call.into_iter().collect();
    while let Some(call) = queue.pop_front() {
        let next = match call {
            Call::Read(ticket) => {
                let (reply, _) = calls.answer(object([("op", "read".into())]), context);
                host.with_facts(|facts| {
                    machine.read_done(ticket, reply_of(&reply), facts, host.now)
                })
            }
            Call::Snapshot(ticket) => {
                let logged = object([
                    ("op", "snapshot".into()),
                    ("epoch", ticket.epoch.as_str().into()),
                    ("sequence", count(ticket.sequence)),
                    ("drafts", drafts_out(&ticket.drafts)),
                ]);
                let (reply, held) = calls.answer(logged, context);
                if held {
                    host.held.push_back((Call::Snapshot(ticket), reply));
                    None
                } else {
                    let next = host.with_facts(|facts| {
                        machine.snapshot_done(ticket, reply_of(&reply), facts, host.now)
                    });
                    host.feedback.extend(next.feedback);
                    next.call
                }
            }
            Call::Configure(ticket) => {
                let op = if ticket.clears() {
                    "clear"
                } else {
                    "configure"
                };
                let logged = object([("op", op.into()), ("epoch", ticket.epoch.as_str().into())]);
                let enabled = (!ticket.clears()).then_some(Json::Bool(ticket.enabled));
                let (reply, _) = calls.answer(with_some(logged, "enabled", enabled), context);
                host.with_facts(|facts| {
                    machine.configure_done(ticket, reply_of(&reply), facts, host.now)
                })
            }
            Call::Restore(ticket) => {
                let logged = object([
                    ("op", "restore".into()),
                    ("epoch", ticket.epoch.as_str().into()),
                    ("key", ticket.key.as_str().into()),
                ]);
                let (reply, _) = calls.answer(logged, context);
                let result = get(&reply, "result");
                let mut recovered = None;
                if flag(result, "ok")
                    && let Some(document) = result.get("document")
                {
                    let (id, revision) =
                        (num(document, "id") as u64, num(document, "revision") as u64);
                    host.tabs.push(Tab {
                        id,
                        revision,
                        untitled: true,
                        text: String::new(),
                        disk: String::new(),
                    });
                    queue.extend(host.observe(machine));
                    let adopted = text(&reply, "text").to_owned();
                    let tab = host.tabs.iter_mut().find(|t| t.id == id).expect("tab");
                    tab.text = adopted.clone();
                    queue.extend(host.observe(machine));
                    recovered = Some(Draft {
                        id: DocumentId(id),
                        revision,
                        text: adopted,
                    });
                }
                host.with_facts(|facts| machine.restore_opened(ticket, recovered, facts, host.now))
            }
        };
        queue.extend(next);
    }
}

/// Applies one event to the host and returns the machine's first call.
fn event(
    machine: &mut EditorRecovery,
    host: &mut EditorHost,
    step: &Json,
    calls: &mut Calls,
    context: &str,
) -> Option<Call> {
    let tab_id = step.get("id").and_then(Json::as_f64).map(|i| i as u64);
    match text(step, "event") {
        "connect" => {
            host.connected = true;
            Some(machine.connect())
        }
        "disconnect" => {
            host.connected = false;
            machine.disconnect();
            None
        }
        "open" => {
            host.revisions += 1;
            host.tabs.push(Tab {
                id: tab_id.expect("tab id"),
                revision: host.revisions,
                untitled: flag(step, "untitled"),
                text: text(step, "text").to_owned(),
                disk: text(step, "disk").to_owned(),
            });
            host.observe(machine)
        }
        "edit" => {
            let tab = host
                .tabs
                .iter_mut()
                .find(|t| Some(t.id) == tab_id)
                .expect("tab");
            tab.text = text(step, "text").to_owned();
            host.observe(machine)
        }
        "save" => {
            host.revisions += 1;
            let revision = host.revisions;
            let tab = host
                .tabs
                .iter_mut()
                .find(|t| Some(t.id) == tab_id)
                .expect("tab");
            tab.disk = tab.text.clone();
            tab.untitled = false;
            tab.revision = revision;
            host.disk_version += 1;
            host.observe(machine)
        }
        "close" => {
            host.tabs.retain(|t| Some(t.id) != tab_id);
            host.disk_version += 1;
            host.observe(machine)
        }
        "busy" => {
            host.busy = flag(step, "value");
            host.observe(machine)
        }
        "tick" => {
            let to = num(step, "to") as u64;
            while let Some(deadline) = machine.deadline().filter(|d| *d <= to) {
                host.now = deadline;
                let call = machine.flush();
                dispatch(machine, host, call, calls, context);
            }
            host.now = to;
            None
        }
        "configure" => {
            let action = match text(step, "action") {
                "toggle" => ConfigureAction::Toggle,
                _ => ConfigureAction::Clear,
            };
            host.with_facts(|facts| machine.configure(action, facts))
        }
        "retry" => host.with_facts(|facts| machine.retry(facts)),
        "restore" => {
            let key = text(step, "key").to_owned();
            host.with_facts(|facts| machine.restore(&key, facts))
        }
        "release" => match host.held.pop_front() {
            Some((Call::Snapshot(ticket), reply)) => {
                let next = host.with_facts(|facts| {
                    machine.snapshot_done(ticket, reply_of(&reply), facts, host.now)
                });
                host.feedback.extend(next.feedback);
                next.call
            }
            _ => None,
        },
        other => panic!("{context}: {other}"),
    }
}

#[test]
fn editor_scenarios_match() {
    let cases = Cases::load("recovery");
    let mut golden = cases.golden("editor", EXACT);
    let mut events = 0;
    for case in cases.section("editor") {
        let mut machine = EditorRecovery::new();
        let mut host = EditorHost {
            tabs: Vec::new(),
            disk_version: 0,
            busy: false,
            connected: false,
            now: 0,
            revisions: 100,
            held: VecDeque::new(),
            feedback: Vec::new(),
        };
        let mut observed = Vec::new();
        for (n, step) in array(&case, "steps").iter().enumerate() {
            let context = format!("{} event {n} ({})", case.label(), text(step, "event"));
            let mut calls = Calls {
                replies: array(step, "replies").iter().cloned().collect(),
                made: Vec::new(),
            };
            if let Some(at) = step.get("at").and_then(Json::as_f64) {
                host.now = at as u64;
            }
            let call = event(&mut machine, &mut host, step, &mut calls, &context);
            dispatch(&mut machine, &mut host, call, &mut calls, &context);
            assert!(
                calls.replies.is_empty(),
                "{context}: replies not used {:?}",
                calls.replies
            );
            let view = machine.view();
            let feedback = host.feedback.drain(..).map(|m| text_of(m).into()).collect();
            observed.push(object([
                ("calls", Json::Array(calls.made)),
                ("phase", view.phase.key().into()),
                (
                    "message",
                    view.message.map_or(Json::Null, |m| text_of(m).into()),
                ),
                ("busy", view.busy.into()),
                (
                    "status",
                    view.status.as_ref().map_or(Json::Null, status_out),
                ),
                ("deadline", machine.deadline().map_or(Json::Null, count)),
                ("pending", drafts_out(machine.pending())),
                ("feedback", Json::Array(feedback)),
            ]));
            events += 1;
        }
        golden.record(&case, Json::Array(observed));
    }
    golden.finish();
    assert!(events >= 90, "{events}");
}
