//! The effective scope a decision returns, the one step that decides and spends, and the
//! waiting state as what denies.

use geppio_format::Plain;
use geppio_plugin_api::protocol::DenyReason;
use geppio_plugin_api::scope::ScopeKind;
use geppio_plugin_api::{Capability, EndpointKind, Manifest, Scope};
use serde_json::json;

use super::tests::{OPEN, Scene, allowed, capability, conditions, denied, edge, t};
use super::*;
use crate::fixtures::*;
use crate::grant::{Lifetime, Subject, Update};

/// The reader's manifest with `budget.memory` declared up to `mib` and the given purpose.
fn reader_with_memory(mib: u32, purpose: &str) -> Manifest {
    let mut value: serde_json::Value =
        serde_json::from_str(&reader_manifest().canonical_json()).unwrap();
    value["capabilities"][0]["scope"]["memoryMiB"] = json!(mib);
    value["capabilities"][0]["purpose"]["en"] = json!(purpose);
    geppio_plugin_api::manifest::parse(value.to_string().as_bytes()).unwrap()
}

const MEMORY_PURPOSE: &str = "Keeps a day of samples in memory.";

fn scope_of(decision: &Decision) -> Option<Scope> {
    decision.allowed().and_then(Allowed::scope).cloned()
}

#[test]
fn a_declaration_narrowed_by_an_update_narrows_what_is_allowed() {
    let mut s = Scene::new();
    s.grant(Capability::BudgetMemory, None);
    let need = capability(Capability::BudgetMemory, None);
    assert_eq!(
        scope_of(&s.ask(&need, None, &OPEN, t(0))),
        Some(memory_scope(64))
    );
    let narrowed = reader_with_memory(48, MEMORY_PURPOSE);
    let update = Update {
        before: &s.reader,
        after: &s.reader,
        old: &s.reader_manifest,
        new: &narrowed,
    };
    assert!(
        s.store.update(&update, t(1)).unwrap().is_empty(),
        "kept by the diff"
    );
    s.reader_manifest = narrowed;
    let decision = s.ask(&need, None, &OPEN, t(1));
    assert_eq!(
        scope_of(&decision),
        Some(memory_scope(48)),
        "declaration ∩ grant"
    );
    assert_eq!(
        scope_of(&s.ask(
            &capability(Capability::BudgetMemory, Some(40)),
            None,
            &OPEN,
            t(1)
        )),
        Some(memory_scope(40))
    );
    assert_eq!(
        s.ask(
            &capability(Capability::BudgetMemory, Some(49)),
            None,
            &OPEN,
            t(1)
        ),
        denied(DenyReason::NoGrant)
    );
}

#[test]
fn a_manifest_narrowed_outside_an_update_narrows_what_is_allowed() {
    let mut s = Scene::new();
    s.grant(Capability::BudgetMemory, Some(56));
    s.reader_manifest = reader_with_memory(40, MEMORY_PURPOSE);
    let need = capability(Capability::BudgetMemory, None);
    assert_eq!(
        scope_of(&s.ask(&need, None, &OPEN, t(0))),
        Some(memory_scope(40))
    );
    s.reader_manifest = reader_with_memory(128, MEMORY_PURPOSE);
    assert_eq!(
        scope_of(&s.ask(&need, None, &OPEN, t(0))),
        Some(memory_scope(56)),
        "never wider than the grant"
    );
}

fn origins(list: &[&str]) -> Scope {
    let value = Plain::from_host_value(json!({ "origins": list })).unwrap();
    Scope::parse(ScopeKind::Origins, &value).unwrap()
}

#[test]
fn scopes_that_are_not_comparable_allow_nothing() {
    let (a, b) = (
        origins(&["https://a.example.com"]),
        origins(&["https://b.example.com"]),
    );
    assert_eq!(narrower(&a, &b), None);
    let both = origins(&["https://b.example.com", "https://a.example.com"]);
    assert_eq!(narrower(&a, &both), Some(&a));
    assert_eq!(narrower(&both, &b), Some(&b));
    assert_eq!(narrower(&memory_scope(40), &a), None, "two kinds");
    assert_eq!(
        narrower(&memory_scope(40), &memory_scope(40)),
        Some(&memory_scope(40))
    );
}

#[test]
fn deciding_spends_nothing_and_authorizing_spends_a_grant_for_once() {
    let mut s = Scene::new();
    s.grant_edge(store_get(), Lifetime::Once);
    let need = edge(store_get());
    assert!(allowed(&s.ask(&need, s.provider(), &OPEN, t(0))));
    assert!(
        allowed(&s.ask(&need, s.provider(), &OPEN, t(0))),
        "deciding again changes nothing"
    );
    let question = Question {
        caller: &s.reader,
        manifest: &s.reader_manifest,
        need: &need,
        provider: Some(Provider {
            installation: &s.provider,
            manifest: &s.provider_manifest,
        }),
        project: None,
    };
    let first = authorize(&mut s.store, &question, &conditions(&OPEN, t(1))).unwrap();
    assert_eq!((first.caller(), first.need()), (&s.reader, &need));
    assert!(first.allowed().grant().is_some());
    let second = authorize(&mut s.store, &question, &conditions(&OPEN, t(2)));
    assert_eq!(second.map(|_| ()), Err(DenyReason::NoGrant), "once is once");
}

#[test]
fn authorizing_records_the_use_and_never_revives_an_expired_grant() {
    let mut s = Scene::new();
    s.grant_edge(store_get(), Lifetime::UntilRevoked);
    let need = edge(store_get());
    let late = t(crate::grant::SENSITIVE_UNUSED + 1);
    {
        let question = Question {
            caller: &s.reader,
            manifest: &s.reader_manifest,
            need: &need,
            provider: Some(Provider {
                installation: &s.provider,
                manifest: &s.provider_manifest,
            }),
            project: None,
        };
        assert!(authorize(&mut s.store, &question, &conditions(&OPEN, t(5))).is_ok());
        assert_eq!(
            authorize(
                &mut s.store,
                &question,
                &conditions(&OPEN, t(5).after(crate::grant::SENSITIVE_UNUSED + 1))
            )
            .map(|_| ()),
            Err(DenyReason::NoGrant)
        );
    }
    let grant = s
        .store
        .find_edge(&s.reader, &s.provider, &store_get())
        .unwrap();
    assert_eq!(
        grant.used(),
        t(5),
        "the use is recorded; the late request moved nothing"
    );
    assert!(grant.expired(late.after(5)));
}

#[test]
fn a_purpose_changed_back_while_waiting_stays_denied_until_confirmed() {
    let mut s = Scene::new();
    s.grant(Capability::BudgetMemory, None);
    let original = s.reader_manifest.clone();
    let changed = reader_with_memory(64, "Keeps a year of samples.");
    let forth = Update {
        before: &s.reader,
        after: &s.reader,
        old: &original,
        new: &changed,
    };
    s.store.update(&forth, t(1)).unwrap();
    let back = Update {
        before: &s.reader,
        after: &s.reader,
        old: &changed,
        new: &original,
    };
    s.store.update(&back, t(2)).unwrap();
    s.store.reconcile(&s.reader, &original, t(2));
    let need = capability(Capability::BudgetMemory, None);
    assert_eq!(
        s.ask(&need, None, &OPEN, t(3)),
        denied(DenyReason::NoGrant),
        "the text is the original; the grant still waits"
    );
    let subject = Subject::Capability(Capability::BudgetMemory);
    s.store
        .confirm(&s.reader, &original, &subject, None, t(4))
        .unwrap();
    assert!(allowed(&s.ask(&need, None, &OPEN, t(4))));
}

#[test]
fn an_edge_approved_protected_does_not_count_once_the_endpoint_is_not() {
    let mut s = Scene::new();
    let put = key(EndpointKind::Command, "store.put", 1);
    s.grant_edge(put.clone(), Lifetime::UntilRevoked);
    let unprotected = manifest(
        STORE,
        json!([]),
        json!([
            exposure("service", "store.get", 1, false, "Reads a stored note."),
            exposure("command", "store.put", 1, false, "Stores a note."),
            exposure(
                "event",
                "store.changed",
                1,
                false,
                "Tells when a note changes."
            ),
        ]),
        json!([]),
    );
    let changed = Some(Provider {
        installation: &s.provider,
        manifest: &unprotected,
    });
    assert_eq!(
        s.ask(&edge(put.clone()), changed, &OPEN, t(0)),
        denied(DenyReason::NoGrant)
    );
    // Approved unprotected and now protected: narrower, it still counts.
    let mut s = Scene::new();
    s.provider_manifest = unprotected.clone();
    s.grant_edge(put.clone(), Lifetime::UntilRevoked);
    let protected = Some(Provider {
        installation: &s.provider,
        manifest: &s.provider_manifest,
    });
    assert!(allowed(&s.ask(&edge(put), protected, &OPEN, t(0))));
    let original = store_manifest();
    let now_protected = Some(Provider {
        installation: &s.provider,
        manifest: &original,
    });
    let decision = s.ask(
        &edge(key(EndpointKind::Command, "store.put", 1)),
        now_protected,
        &OPEN,
        t(0),
    );
    assert!(decision.allowed().unwrap().protected());
}
