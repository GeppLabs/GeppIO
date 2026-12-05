//! The coordinator scripts: snapshots, retirements, restorations and configuration over a
//! scripted storage. A case gives the storage's replies in order; the result records, per
//! step, the reply, the status, the stored data and the storage calls the coordinator made
//! (`write:quota` and `write:invalid` are writes refused before they reach the storage).

use std::collections::{BTreeMap, VecDeque};

use crate::common::json::Json;
use geppio_core::document::recovery::codec::{self, GenerationError};
use geppio_core::document::recovery::coordinator::{
    self, Captured, DraftRecovery, LiveDocument, Reconcile, RestoreTarget, Route, Step,
};
use geppio_core::document::recovery::storage::StorageError;
use geppio_core::document::recovery::{Draft, RecoveryStatus};
use geppio_core::document::registry::DocumentId;

use super::{generation, generation_out, spec_text, status_out, token};
use crate::common::{Case, Cases, EXACT, array, count, flag, get, num, object, text};

#[derive(Clone, Debug)]
struct FakeDoc {
    id: u64,
    revision: u64,
    name: String,
    untitled: bool,
    bom: bool,
    text: String,
}
fn docs_of(v: &Json) -> Vec<FakeDoc> {
    v.as_array()
        .expect("docs")
        .iter()
        .map(|d| {
            let d = d.as_array().expect("doc");
            FakeDoc {
                id: d[0].as_f64().expect("id") as u64,
                revision: d[1].as_f64().expect("revision") as u64,
                name: d[2].as_str().expect("name").to_owned(),
                untitled: d[3].as_bool().expect("untitled"),
                bom: d[4].as_bool().expect("bom"),
                text: d[5].as_str().expect("text").to_owned(),
            }
        })
        .collect()
}
fn live(docs: &[FakeDoc]) -> Vec<LiveDocument<'_>> {
    docs.iter()
        .map(|d| LiveDocument {
            id: DocumentId(d.id),
            revision: d.revision,
            name: &d.name,
            untitled: d.untitled,
            bom: d.bom,
            text: &d.text,
        })
        .collect()
}
fn drafts(v: &Json, spec: bool) -> Vec<Draft> {
    v.as_array()
        .expect("drafts")
        .iter()
        .map(|d| {
            let d = d.as_array().expect("draft");
            Draft {
                id: DocumentId(d[0].as_f64().expect("id") as u64),
                revision: d[1].as_f64().expect("revision") as u64,
                text: if spec {
                    spec_text(&d[2])
                } else {
                    d[2].as_str().expect("text").to_owned()
                },
            }
        })
        .collect()
}

/// The scripted storage of one step: its replies in order and the calls made.
struct Storage {
    replies: VecDeque<String>,
    calls: Vec<String>,
}

impl Storage {
    fn reply(&mut self, context: &str) -> String {
        let reply = self
            .replies
            .pop_front()
            .unwrap_or_else(|| panic!("{context}: no scripted storage reply left"));
        self.calls.push(reply.clone());
        reply
    }
}

/// Finishes an operation as the scripted storage does, logging every call.
fn finish(
    recovery: &mut DraftRecovery,
    step: Step,
    docs: &[LiveDocument],
    tokens: &mut dyn FnMut() -> String,
    storage: &mut Storage,
    context: &str,
) -> RecoveryStatus {
    let write = match step {
        Step::Done(status) => return status,
        Step::Write(write) => write,
    };
    let outcome = match codec::encode_generation(write.generation()) {
        Err(GenerationError::Quota) => {
            storage.calls.push("write:quota".to_owned());
            Err(StorageError::Quota)
        }
        Err(GenerationError::Invalid) => {
            storage.calls.push("write:invalid".to_owned());
            Err(StorageError::Invalid)
        }
        Ok(_) => match storage.reply(context).as_str() {
            "write:ok" if recovery.is_current(&write, docs) => Ok(()),
            "write:ok" | "write:stale" => Err(StorageError::Stale),
            "write:fail" => Err(StorageError::Invalid),
            other => panic!("{context}: {other} answers a write"),
        },
    };
    recovery.written(write, outcome, docs, tokens)
}

/// The status after a configure or clear request, through reconciliation or a reset.
fn configure(
    recovery: &mut DraftRecovery,
    step: &Json,
    live: &[LiveDocument],
    tokens: &mut dyn FnMut() -> String,
    storage: &mut Storage,
    context: &str,
) -> RecoveryStatus {
    let epoch = recovery.epoch().to_owned();
    let route = if text(step, "op") == "clear" {
        recovery.route_clear(&epoch)
    } else {
        recovery.route_configure(&epoch, flag(step, "enabled"))
    };
    match route {
        None => coordinator::expired(),
        Some(Route::Reconcile) => match recovery.reconcile(&epoch) {
            Reconcile::Done(status) => status,
            Reconcile::Storage(inspect) => {
                let result = match storage.reply(context).as_str() {
                    "reconcile:expected" => Ok(inspect.expected.clone()),
                    "reconcile:attempted" => Ok(inspect
                        .attempted
                        .clone()
                        .unwrap_or_else(|| inspect.expected.clone())),
                    "reconcile:fail" => Err(StorageError::Invalid),
                    other => panic!("{context}: {other} answers a reconciliation"),
                };
                let next = recovery.inspected(inspect, result, live, tokens);
                finish(recovery, next, live, tokens, storage, context)
            }
        },
        Some(Route::Confirm { enabled }) => {
            if flag(step, "confirm") {
                let next = recovery.reset(&epoch, enabled, live);
                finish(recovery, next, live, tokens, storage, context)
            } else {
                recovery.status()
            }
        }
        Some(Route::Reset { enabled }) => {
            let next = recovery.reset(&epoch, enabled, live);
            finish(recovery, next, live, tokens, storage, context)
        }
    }
}

/// A restoration's reply: the document it activates or creates (with the id the host gives
/// a created one) and the text, or `"stale"`.
fn restore(recovery: &mut DraftRecovery, step: &Json, docs: &mut Vec<FakeDoc>) -> Json {
    let epoch = match text(step, "epoch") {
        "current" => recovery.epoch().to_owned(),
        other => other.to_owned(),
    };
    // The documents before the restoration: without the one it creates.
    let created = step.get("created").and_then(Json::as_f64).map(|n| n as u64);
    if let Some(created) = created {
        docs.retain(|d| d.id != created);
    }
    let live = live(docs);
    let Ok(restore) = recovery.restore(&epoch, text(step, "key"), &live) else {
        return "stale".into();
    };
    let (id, target) = match &restore.target {
        RestoreTarget::Activate(DocumentId(at)) => (*at, object([("activate", count(*at))])),
        RestoreTarget::Create { name, bom } => (
            created.expect("the id the host gives the created document"),
            object([(
                "create",
                Json::Array(vec![name.as_str().into(), (*bom).into()]),
            )]),
        ),
    };
    let reply = object([
        ("id", count(id)),
        ("target", target),
        ("text", restore.text.as_str().into()),
    ]);
    recovery.restored(&restore, DocumentId(id));
    reply
}

fn run_scenario(case: &Case) -> Json {
    let mut issued = 0u64;
    let mut tokens = move || {
        issued += 1;
        token(issued)
    };
    let loaded = match get(case, "loaded") {
        Json::Null => Err(codec::Invalid),
        spec => Ok(generation(spec)),
    };
    let mut recovery = DraftRecovery::new(
        tokens(),
        loaded,
        flag(case, "interrupted"),
        "Rascunho".into(),
    );
    let mut captures: BTreeMap<String, Captured> = BTreeMap::new();
    let mut observed = Vec::new();
    for (n, step) in array(case, "steps").iter().enumerate() {
        let op = text(step, "op");
        let context = format!("{} step {n} ({op})", case.label());
        let mut storage = Storage {
            replies: step
                .get("storage")
                .and_then(Json::as_array)
                .map(|s| {
                    s.iter()
                        .map(|e| e.as_str().expect("reply").to_owned())
                        .collect()
                })
                .unwrap_or_default(),
            calls: Vec::new(),
        };
        let mut docs = step.get("docs").map(docs_of).unwrap_or_default();
        let reply = match op {
            "start" => {
                observed.push(object([("status", status_out(&recovery.status()))]));
                continue;
            }
            "note" | "capture" => {
                if op == "capture" {
                    captures.insert(text(step, "name").to_owned(), recovery.capture());
                }
                observed.push(Json::Null);
                continue;
            }
            "revoke" => {
                recovery.revoke(tokens());
                observed.push(object([("epoch", recovery.epoch().into())]));
                continue;
            }
            "snapshot" => {
                let epoch = match text(step, "epoch") {
                    "current" => recovery.epoch().to_owned(),
                    other => other.to_owned(),
                };
                let live = live(&docs);
                let result = recovery.snapshot(
                    &epoch,
                    num(step, "sequence") as u64,
                    drafts(get(step, "drafts"), true),
                    &live,
                    &mut tokens,
                );
                let status = finish(
                    &mut recovery,
                    result,
                    &live,
                    &mut tokens,
                    &mut storage,
                    &context,
                );
                Some(status_out(&status))
            }
            "retire" => {
                let ids: Vec<DocumentId> = array(step, "ids")
                    .iter()
                    .map(|i| DocumentId(i.as_f64().expect("id") as u64))
                    .collect();
                let live = live(&docs);
                let result = recovery.retire(
                    &ids,
                    &captures[text(step, "captured")],
                    &drafts(get(step, "resolved"), false),
                    &live,
                );
                finish(
                    &mut recovery,
                    result,
                    &live,
                    &mut tokens,
                    &mut storage,
                    &context,
                );
                None
            }
            "restore" => Some(restore(&mut recovery, step, &mut docs)),
            "configure" | "clear" => {
                let live = live(&docs);
                let status = configure(
                    &mut recovery,
                    step,
                    &live,
                    &mut tokens,
                    &mut storage,
                    &context,
                );
                Some(status_out(&status))
            }
            other => panic!("{context}: {other}"),
        };
        assert!(
            storage.replies.is_empty(),
            "{context}: storage replies left {:?}",
            storage.replies
        );
        let calls = storage.calls.into_iter().map(Json::from).collect();
        let mut state = object([
            ("status", status_out(&recovery.status())),
            ("data", generation_out(recovery.data())),
            ("storage", Json::Array(calls)),
        ]);
        if let (Some(reply), Json::Object(state)) = (reply, &mut state) {
            state.insert("reply".to_owned(), reply);
        }
        observed.push(state);
    }
    Json::Array(observed)
}

#[test]
fn coordinator_scripts_match() {
    let cases = Cases::load("recovery");
    let mut golden = cases.golden("coordinator", EXACT);
    let mut ops = 0;
    for case in cases.section("coordinator") {
        let result = run_scenario(&case);
        ops += result.as_array().map_or(0, |steps| {
            steps.iter().filter(|s| s.get("data").is_some()).count()
        });
        golden.record(&case, result);
    }
    golden.finish();
    assert!(ops >= 45, "{ops}");
}
