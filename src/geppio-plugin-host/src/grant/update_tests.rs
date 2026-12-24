//! What updates, changed manifests found at load and uninstalls do to grants.

use geppio_plugin_api::{Capability, EndpointKind, Manifest, PluginId, PluginRef, Publisher};
use serde_json::json;

use super::*;
use crate::activity::Change;
use crate::error::HostError;
use crate::fixtures::*;
use crate::time::Time;

fn t(n: u64) -> Time {
    Time::from_millis(1_765_000_000_000 + n)
}

/// The usual scenario, granted: the reader holds budget.memory and persistent (advanced mode
/// on) and the three edges to the store; another consumer holds store.get too.
struct Scene {
    store: GrantStore,
    reader: Installation,
    provider: Installation,
    other: Installation,
    reader_manifest: Manifest,
    provider_manifest: Manifest,
}

fn other_manifest() -> Manifest {
    manifest(
        OTHER,
        json!([]),
        json!([]),
        json!([consumption(
            STORE,
            "service",
            "store.get",
            1,
            "Counts notes."
        )]),
    )
}

fn scene() -> Scene {
    let reader = installation(READER, 1);
    let provider = installation(STORE, 2);
    let other = installation(OTHER, 3);
    let (reader_manifest, provider_manifest) = (reader_manifest(), store_manifest());
    let mut store = GrantStore::new();
    store.set_advanced(&reader, true, t(0)).unwrap();
    for capability in [Capability::BudgetMemory, Capability::BackgroundPersistent] {
        let ask = Ask::Capability {
            capability,
            scope: None,
            lifetime: Lifetime::UntilRevoked,
        };
        store.give(&reader, &reader_manifest, ask, t(0)).unwrap();
    }
    for (kind, name) in [
        (EndpointKind::Service, "store.get"),
        (EndpointKind::Command, "store.put"),
        (EndpointKind::Event, "store.changed"),
    ] {
        let ask = Ask::Edge {
            provider: &provider,
            provider_manifest: &provider_manifest,
            key: key(kind, name, 1),
            lifetime: Lifetime::UntilRevoked,
        };
        store.give(&reader, &reader_manifest, ask, t(0)).unwrap();
    }
    let ask = Ask::Edge {
        provider: &provider,
        provider_manifest: &provider_manifest,
        key: store_get(),
        lifetime: Lifetime::UntilRevoked,
    };
    store.give(&other, &other_manifest(), ask, t(0)).unwrap();
    Scene {
        store,
        reader,
        provider,
        other,
        reader_manifest,
        provider_manifest,
    }
}

/// The reader's manifest with one change.
fn reader_with(capabilities: serde_json::Value, consumes: serde_json::Value) -> Manifest {
    manifest(
        READER,
        capabilities,
        json!([exposure(
            "service",
            "reader.list",
            1,
            false,
            "Lists what it read."
        )]),
        consumes,
    )
}

fn reader_consumes() -> serde_json::Value {
    json!([
        consumption(
            STORE,
            "service",
            "store.get",
            1,
            "Reads notes to show them."
        ),
        consumption(STORE, "command", "store.put", 1, "Saves notes."),
        consumption(STORE, "event", "store.changed", 1, "Refreshes its list."),
    ])
}

fn update<'a>(installation: &'a Installation, old: &'a Manifest, new: &'a Manifest) -> Update<'a> {
    Update {
        before: installation,
        after: installation,
        old,
        new,
    }
}

fn waiting(store: &GrantStore) -> usize {
    store.grants().filter(|grant| grant.waiting()).count()
}

#[test]
fn a_changed_purpose_waits_for_the_person_alone() {
    let mut s = scene();
    let new = reader_with(
        json!([
            memory(64, "Keeps a week of samples in memory."),
            event_time(4000, "Sorts long lists."),
            persistent("Watches the clock."),
        ]),
        reader_consumes(),
    );
    let ended = s
        .store
        .update(&update(&s.reader, &s.reader_manifest, &new), t(1))
        .unwrap();
    let subject = Subject::Capability(Capability::BudgetMemory);
    assert_eq!(
        ended,
        vec![Ended {
            holder: s.reader.clone(),
            subject: subject.clone(),
            why: EndReason::Waiting
        }]
    );
    assert!(s.store.find(&s.reader, &subject).unwrap().waiting());
    assert_eq!(waiting(&s.store), 1, "every other grant goes on");
    assert!(s.store.advanced(&s.reader), "a purpose is no widening");
    let last = s
        .store
        .activity(s.reader.id())
        .unwrap()
        .changes()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last.change, Change::Waiting);

    assert_eq!(
        s.store.confirm(
            &s.reader,
            &new,
            &Subject::Capability(Capability::BackgroundPersistent),
            None,
            t(2)
        ),
        Err(HostError::NotWaiting)
    );
    s.store
        .confirm(&s.reader, &new, &subject, None, t(2))
        .unwrap();
    let grant = s.store.find(&s.reader, &subject).unwrap();
    assert!(!grant.waiting());
    assert_eq!(
        grant.purpose().en(),
        "Keeps a week of samples in memory.",
        "the purpose confirmed"
    );

    let newer = reader_with(
        json!([
            memory(64, "Keeps a month."),
            event_time(4000, "Sorts long lists."),
            persistent("Watches the clock.")
        ]),
        reader_consumes(),
    );
    s.store
        .update(&update(&s.reader, &new, &newer), t(3))
        .unwrap();
    let ended = s.store.decline(&s.reader, &subject, t(4)).unwrap();
    assert_eq!(ended[0].why, EndReason::Declined);
    assert!(s.store.find(&s.reader, &subject).is_none());
    assert_eq!(
        s.store.decline(&s.reader, &subject, t(4)),
        Err(HostError::NoGrant)
    );
}

#[test]
fn an_interface_capability_follows_an_update_as_any_other() {
    let reader = installation(READER, 1);
    let (budget, panel) = (
        memory(64, "Keeps a day of samples in memory."),
        declaration("ui.panel", "Lists notes."),
    );
    let old = interface(READER, json!([budget, panel]));
    // The two grants of the old manifest, updated to `new`: the store, and what ended.
    let updated = |new: &Manifest| {
        let mut store = GrantStore::new();
        store.set_advanced(&reader, true, t(0)).unwrap();
        for capability in [Capability::BudgetMemory, Capability::Panel] {
            let ask = Ask::Capability {
                capability,
                scope: None,
                lifetime: Lifetime::UntilRevoked,
            };
            store.give(&reader, &old, ask, t(0)).unwrap();
        }
        let ended = store.update(&update(&reader, &old, new), t(1)).unwrap();
        let ended: Vec<(Subject, EndReason)> =
            ended.into_iter().map(|e| (e.subject, e.why)).collect();
        (store, ended)
    };
    let (memory, panels) = (
        Subject::Capability(Capability::BudgetMemory),
        Subject::Capability(Capability::Panel),
    );

    // One more: the plugin asks for more than the person saw, so the mode goes off with what
    // needs it. The new one has no grant; the panel's goes on.
    let item = declaration("status.item", "Counts notes.");
    let (store, ended) = updated(&interface(READER, json!([budget, panel, item])));
    assert_eq!(ended, [(memory, EndReason::Update)]);
    assert!(!store.advanced(&reader));
    assert!(!store.find(&reader, &panels).unwrap().waiting());
    assert_eq!(store.grants().count(), 1);

    // One less: its grant ends, the rest goes on.
    let (store, ended) = updated(&interface(READER, json!([budget])));
    assert_eq!(ended, [(panels.clone(), EndReason::Update)]);
    assert!(store.advanced(&reader));
    assert_eq!(store.grants().count(), 1);

    // Another purpose: it waits for the person.
    let other = declaration("ui.panel", "Lists notes and their authors.");
    let (store, ended) = updated(&interface(READER, json!([budget, other])));
    assert_eq!(ended, [(panels.clone(), EndReason::Waiting)]);
    assert!(store.advanced(&reader));
    assert!(store.find(&reader, &panels).unwrap().waiting());
}

#[test]
fn a_consumption_whose_purpose_changed_waits() {
    let mut s = scene();
    let consumes = json!([
        consumption(
            STORE,
            "service",
            "store.get",
            1,
            "Reads notes to print them."
        ),
        consumption(STORE, "command", "store.put", 1, "Saves notes."),
        consumption(STORE, "event", "store.changed", 1, "Refreshes its list."),
    ]);
    let new = reader_with(
        json!([
            memory(64, "Keeps a day of samples in memory."),
            event_time(4000, "Sorts long lists."),
            persistent("Watches the clock.")
        ]),
        consumes,
    );
    let ended = s
        .store
        .update(&update(&s.reader, &s.reader_manifest, &new), t(1))
        .unwrap();
    assert_eq!(ended.len(), 1);
    assert!(
        s.store
            .find_edge(&s.reader, &s.provider, &store_get())
            .unwrap()
            .waiting()
    );
    assert!(
        !s.store
            .find_edge(&s.other, &s.provider, &store_get())
            .unwrap()
            .waiting(),
        "another consumer's grant is its own"
    );
    s.store
        .confirm(
            &s.reader,
            &new,
            &ended[0].subject,
            Some(&s.provider_manifest),
            t(2),
        )
        .unwrap();
    assert_eq!(waiting(&s.store), 0);
}

#[test]
fn an_exposure_whose_purpose_changed_holds_its_consumers_grants() {
    let mut s = scene();
    let new = manifest(
        STORE,
        json!([]),
        json!([
            exposure(
                "service",
                "store.get",
                1,
                false,
                "Reads and counts a stored note."
            ),
            exposure("command", "store.put", 1, true, "Stores a note."),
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
    let ended = s
        .store
        .update(&update(&s.provider, &s.provider_manifest, &new), t(1))
        .unwrap();
    let holders: Vec<_> = ended.iter().map(|e| e.holder.clone()).collect();
    assert_eq!(
        holders,
        vec![s.reader.clone(), s.other.clone()],
        "each consumer of store.get"
    );
    assert_eq!(waiting(&s.store), 2);
    let put = key(EndpointKind::Command, "store.put", 1);
    assert!(
        !s.store
            .find_edge(&s.reader, &s.provider, &put)
            .unwrap()
            .waiting()
    );
    let last = s
        .store
        .activity(s.other.id())
        .unwrap()
        .changes()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        last.change,
        Change::Waiting,
        "recorded in the consumer's log"
    );
    let subject = ended[0].subject.clone();
    s.store
        .confirm(&s.reader, &s.reader_manifest, &subject, Some(&new), t(2))
        .unwrap();
    let grant = s
        .store
        .find_edge(&s.reader, &s.provider, &store_get())
        .unwrap();
    assert_eq!(
        grant.exposure_purpose().unwrap().en(),
        "Reads and counts a stored note."
    );
}

#[test]
fn an_item_widened_removed_or_with_a_new_key_ends_its_grants() {
    let mut s = scene();
    let consumes = json!([
        consumption(
            STORE,
            "service",
            "store.get",
            2,
            "Reads notes to show them."
        ),
        consumption(STORE, "command", "store.put", 1, "Saves notes."),
    ]);
    let new = reader_with(
        json!([
            memory(96, "Keeps a day of samples in memory."),
            event_time(4000, "Sorts long lists.")
        ]),
        consumes,
    );
    let ended = s
        .store
        .update(&update(&s.reader, &s.reader_manifest, &new), t(1))
        .unwrap();
    let reasons: Vec<_> = ended.iter().map(|e| (e.subject.clone(), e.why)).collect();
    // store.get version 1 became version 2: removed and added. store.changed: removed.
    // budget.memory: widened. background.persistent: removed. The added consumption and the
    // widened capability turn advanced mode off.
    assert!(reasons.iter().all(|(_, why)| *why == EndReason::Update));
    assert_eq!(ended.len(), 4);
    assert!(!s.store.advanced(&s.reader));
    let left: Vec<_> = s
        .store
        .grants_of(&s.reader)
        .map(|g| g.subject().clone())
        .collect();
    assert_eq!(left.len(), 1);
    assert!(matches!(&left[0], Subject::Edge(edge) if edge.key.name.as_str() == "store.put"));
}

#[test]
fn a_narrowed_item_keeps_its_grant_and_the_mode() {
    let mut s = scene();
    let new = reader_with(
        json!([
            memory(48, "Keeps a day of samples in memory."),
            event_time(4000, "Sorts long lists."),
            persistent("Watches the clock.")
        ]),
        reader_consumes(),
    );
    let ended = s
        .store
        .update(&update(&s.reader, &s.reader_manifest, &new), t(1))
        .unwrap();
    assert!(ended.is_empty());
    assert!(s.store.advanced(&s.reader));
    assert_eq!(s.store.grants_of(&s.reader).count(), 5);
}

#[test]
fn a_provider_update_that_drops_or_unprotects_an_exposure_ends_its_consumers_grants() {
    let mut s = scene();
    let new = manifest(
        STORE,
        json!([]),
        json!([
            exposure("service", "store.get", 1, false, "Reads a stored note."),
            exposure("command", "store.put", 1, false, "Stores a note."),
        ]),
        json!([]),
    );
    let ended = s
        .store
        .update(&update(&s.provider, &s.provider_manifest, &new), t(1))
        .unwrap();
    let names: Vec<_> = ended
        .iter()
        .map(|e| match &e.subject {
            Subject::Edge(edge) => edge.key.name.as_str().to_owned(),
            Subject::Capability(_) => String::new(),
        })
        .collect();
    assert_eq!(names, vec!["store.changed", "store.put"]);
    assert_eq!(
        s.store
            .grants()
            .filter(|g| matches!(g.subject(), Subject::Edge(_)))
            .count(),
        2
    );
    assert!(
        s.store.advanced(&s.reader),
        "the provider's update is not the reader's"
    );
}

#[test]
fn a_grant_for_an_item_the_plugin_never_declared_ends_at_its_next_update() {
    let mut s = scene();
    // As if forged on disk: a grant for an item the reader does not declare.
    let forged = Grant {
        id: GrantId::UNSET,
        holder: s.reader.clone(),
        subject: Subject::Capability(Capability::BudgetTime),
        scope: None,
        purpose: s
            .reader_manifest
            .declaration(Capability::BudgetTime)
            .unwrap()
            .purpose()
            .clone(),
        exposure: None,
        protected: false,
        lifetime: Lifetime::UntilRevoked,
        source: Source::Person,
        given: t(0),
        used: t(0),
        noted: t(0),
        waiting: false,
    };
    let narrowed = reader_with(
        json!([
            memory(64, "Keeps a day of samples in memory."),
            persistent("Watches the clock.")
        ]),
        reader_consumes(),
    );
    let mut store = GrantStore::restore(s.store.advanced.clone(), vec![forged]);
    let ended = store
        .update(&update(&s.reader, &narrowed, &narrowed), t(1))
        .unwrap();
    assert_eq!(ended.len(), 1, "not declared after the update");
    assert_eq!(store.grants().count(), 0);
    s.store = store;
}

#[test]
fn another_publisher_keeps_nothing() {
    let mut s = scene();
    let fingerprint = "0f".repeat(32);
    let signed = Installation::new(
        PluginRef {
            publisher: Publisher::parse(&format!("key:{fingerprint}")).unwrap(),
            id: PluginId::parse(READER).unwrap(),
        },
        s.reader.id(),
    );
    let change = Update {
        before: &s.reader,
        after: &signed,
        old: &s.reader_manifest,
        new: &s.reader_manifest,
    };
    let ended = s.store.update(&change, t(1)).unwrap();
    assert_eq!(ended.len(), 5);
    assert!(!s.store.advanced(&s.reader) && !s.store.advanced(&signed));
    assert_eq!(
        s.store.grants().count(),
        1,
        "only the other consumer's own grant"
    );

    let mut s = scene();
    let signed_store = Installation::new(
        PluginRef {
            publisher: Publisher::parse(&format!("key:{fingerprint}")).unwrap(),
            id: PluginId::parse(STORE).unwrap(),
        },
        s.provider.id(),
    );
    let change = Update {
        before: &s.provider,
        after: &signed_store,
        old: &s.provider_manifest,
        new: &s.provider_manifest,
    };
    let ended = s.store.update(&change, t(1)).unwrap();
    assert_eq!(ended.len(), 4, "every consumer's edge to it");
    assert!(s.store.advanced(&s.reader));

    let elsewhere = installation(READER, 9);
    let mismatched = Update {
        before: &s.reader,
        after: &elsewhere,
        old: &s.reader_manifest,
        new: &s.reader_manifest,
    };
    assert_eq!(
        s.store.update(&mismatched, t(1)),
        Err(HostError::OtherInstallation)
    );
    let wrong = Update {
        before: &s.reader,
        after: &s.reader,
        old: &s.provider_manifest,
        new: &s.reader_manifest,
    };
    assert_eq!(s.store.update(&wrong, t(1)), Err(HostError::OtherPlugin));
}

#[test]
fn a_manifest_changed_unseen_is_reconciled_at_load() {
    let mut s = scene();
    let new = manifest(
        STORE,
        json!([]),
        json!([
            exposure("service", "store.get", 1, false, "Reads a stored note."),
            exposure("command", "store.put", 1, true, "Stores and shares a note."),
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
    let ended = s.store.reconcile(&s.provider, &new, t(1));
    assert_eq!(ended.len(), 1);
    assert!(
        s.store
            .find_edge(
                &s.reader,
                &s.provider,
                &key(EndpointKind::Command, "store.put", 1)
            )
            .unwrap()
            .waiting()
    );
    assert!(
        s.store.reconcile(&s.provider, &new, t(2)).is_empty(),
        "once"
    );
    assert!(
        s.store
            .reconcile(&s.reader, &s.reader_manifest, t(2))
            .is_empty(),
        "the reader's own purposes are the same"
    );
    assert!(
        s.store.reconcile(&s.reader, &new, t(2)).is_empty(),
        "another plugin's manifest changes nothing"
    );
}

#[test]
fn an_uninstall_ends_every_grant_on_both_sides() {
    let mut s = scene();
    let ended = s.store.uninstall(&s.provider, t(1));
    assert_eq!(ended.len(), 4);
    assert!(ended.iter().all(|e| e.why == EndReason::Uninstalled));
    assert_eq!(s.store.grants_of(&s.reader).count(), 2);
    let ended = s.store.uninstall(&s.reader, t(2));
    assert_eq!(ended.len(), 2);
    assert!(!s.store.advanced(&s.reader));
    assert!(s.store.activity(s.reader.id()).is_none());
    assert_eq!(s.store.grants().count(), 0);
}

#[test]
fn an_item_no_longer_declared_waits_and_needs_the_person_when_it_comes_back() {
    let mut s = scene();
    let without = reader_with(
        json!([
            event_time(4000, "Sorts long lists."),
            persistent("Watches the clock.")
        ]),
        json!([consumption(
            STORE,
            "service",
            "store.get",
            1,
            "Reads notes to show them."
        )]),
    );
    let ended = s.store.reconcile(&s.reader, &without, t(1));
    // budget.memory, store.put and store.changed are no longer declared.
    assert_eq!(ended.len(), 3);
    assert_eq!(waiting(&s.store), 3);
    // The manifest comes back as it was: nothing comes back without the person.
    assert!(
        s.store
            .reconcile(&s.reader, &s.reader_manifest, t(2))
            .is_empty()
    );
    assert_eq!(waiting(&s.store), 3);
    let memory = Subject::Capability(Capability::BudgetMemory);
    assert_eq!(
        s.store.confirm(&s.reader, &without, &memory, None, t(3)),
        Err(HostError::NotDeclared),
        "not while the item is not declared"
    );
    s.store
        .confirm(&s.reader, &s.reader_manifest, &memory, None, t(3))
        .unwrap();
    assert_eq!(waiting(&s.store), 2);
}

#[test]
fn an_edge_approved_protected_waits_when_the_endpoint_is_no_longer() {
    let mut s = scene();
    let put = key(EndpointKind::Command, "store.put", 1);
    let grant = s.store.find_edge(&s.reader, &s.provider, &put).unwrap();
    assert!(grant.approved_protected());
    assert!(
        !s.store
            .find_edge(&s.reader, &s.provider, &store_get())
            .unwrap()
            .approved_protected()
    );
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
    let ended = s.store.reconcile(&s.provider, &unprotected, t(1));
    assert_eq!(ended.len(), 1, "only the grant approved as protected");
    let subject = ended[0].subject.clone();
    s.store
        .confirm(
            &s.reader,
            &s.reader_manifest,
            &subject,
            Some(&unprotected),
            t(2),
        )
        .unwrap();
    let grant = s.store.find_edge(&s.reader, &s.provider, &put).unwrap();
    assert!(
        !grant.waiting() && !grant.approved_protected(),
        "what the person saw now"
    );
}

#[test]
fn nothing_comes_back_with_a_plugin_installed_again() {
    let mut s = scene();
    s.store.uninstall(&s.reader, t(1));
    // Installed again with the same installation id (its data comes back, not its grants).
    assert_eq!(s.store.grants_of(&s.reader).count(), 0);
    assert!(!s.store.advanced(&s.reader));

    // What an uninstall left (an interrupted one) is dropped by a load.
    let mut s = scene();
    let ended = s
        .store
        .retain_installed(&[s.reader.clone(), s.other.clone()], t(1));
    assert_eq!(
        ended.len(),
        4,
        "every edge to the provider no longer installed"
    );
    assert!(ended.iter().all(|e| e.why == EndReason::Uninstalled));
    assert!(s.store.advanced(&s.reader));
    let ended = s.store.retain_installed(&[s.other.clone()], t(2));
    assert_eq!(ended.len(), 2, "the reader's capability grants");
    assert!(!s.store.advanced(&s.reader), "and its mode");
    assert!(s.store.activity(s.reader.id()).is_none());
    assert!(s.store.activity(s.other.id()).is_some());
    assert_eq!(s.store.grants().count(), 0);
}

#[test]
fn a_waiting_grant_cannot_be_spent() {
    let mut s = scene();
    let new = reader_with(
        json!([
            memory(64, "Keeps a week."),
            event_time(4000, "Sorts long lists."),
            persistent("Watches the clock.")
        ]),
        reader_consumes(),
    );
    s.store
        .update(&update(&s.reader, &s.reader_manifest, &new), t(1))
        .unwrap();
    let id = s
        .store
        .find(&s.reader, &Subject::Capability(Capability::BudgetMemory))
        .unwrap()
        .id();
    assert_eq!(s.store.spend(id, t(2)), Err(HostError::Waiting));
    let grant = s
        .store
        .find(&s.reader, &Subject::Capability(Capability::BudgetMemory))
        .unwrap();
    assert_eq!(grant.used(), t(0));
}
