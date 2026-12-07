use geppio_plugin_api::{Capability, EndpointKind};
use serde_json::json;

use super::*;
use crate::activity::{About, Change};
use crate::error::HostError;
use crate::fixtures::*;
use crate::identity::InstallationId;
use crate::time::{DAY, Time};

fn t(days: u64) -> Time {
    Time::from_millis(1_765_000_000_000).after(days * DAY)
}

fn memory_ask(scope: Option<u32>, lifetime: Lifetime) -> Ask<'static> {
    Ask::Capability {
        capability: Capability::BudgetMemory,
        scope: scope.map(memory_scope),
        lifetime,
    }
}

/// A store where the reader's advanced mode is on.
fn advanced_store() -> (GrantStore, Installation) {
    let reader = installation(READER, 1);
    let mut store = GrantStore::new();
    store.set_advanced(&reader, true, t(0)).unwrap();
    (store, reader)
}

fn edge_ask<'a>(store: &'a Installation, manifest: &'a geppio_plugin_api::Manifest) -> Ask<'a> {
    Ask::Edge {
        provider: store,
        provider_manifest: manifest,
        key: store_get(),
        lifetime: Lifetime::UntilRevoked,
    }
}

#[test]
fn a_grant_remembers_what_the_person_saw() {
    let (mut store, reader) = advanced_store();
    let manifest = reader_manifest();
    let (id, ended) = store
        .give(
            &reader,
            &manifest,
            memory_ask(None, Lifetime::UntilRevoked),
            t(1),
        )
        .unwrap();
    assert!(ended.is_empty());
    let grant = store
        .find(&reader, &Subject::Capability(Capability::BudgetMemory))
        .unwrap();
    assert_eq!(grant.id(), id);
    assert_eq!(grant.scope(), Some(&memory_scope(64)), "the declared scope");
    assert_eq!(grant.purpose().en(), "Keeps a day of samples in memory.");
    assert_eq!(grant.source(), Source::Person);
    assert_eq!((grant.given(), grant.used()), (t(1), t(1)));
    assert!(!grant.waiting());

    let provider = installation(STORE, 2);
    let provider_manifest = store_manifest();
    store
        .give(
            &reader,
            &manifest,
            edge_ask(&provider, &provider_manifest),
            t(1),
        )
        .unwrap();
    let edge = store.find_edge(&reader, &provider, &store_get()).unwrap();
    assert_eq!(edge.purpose().en(), "Reads notes to show them.");
    assert_eq!(
        edge.exposure_purpose().unwrap().en(),
        "Reads a stored note."
    );
    assert_eq!(edge.subject().tier(), geppio_plugin_api::Tier::Sensitive);

    let log: Vec<_> = store
        .activity(reader.id())
        .unwrap()
        .changes()
        .cloned()
        .collect();
    assert_eq!(log.len(), 3, "the mode and two grants");
    assert_eq!(log[1].change, Change::Given(Lifetime::UntilRevoked));
    assert_eq!(log[1].about, About::Capability(Capability::BudgetMemory));
}

#[test]
fn a_grant_is_refused_before_any_change() {
    let (mut store, reader) = advanced_store();
    let manifest = reader_manifest();
    let provider = installation(STORE, 2);
    let provider_manifest = store_manifest();
    let before = (store.revision(), store.grants().count());
    let cases: Vec<(Ask<'_>, HostError)> = vec![
        (
            Ask::Capability {
                capability: Capability::Storage,
                scope: None,
                lifetime: Lifetime::UntilRevoked,
            },
            HostError::Implicit,
        ),
        (
            memory_ask(Some(65), Lifetime::Session),
            HostError::ScopeOutside,
        ),
        (
            Ask::Capability {
                capability: Capability::BackgroundPersistent,
                scope: Some(memory_scope(40)),
                lifetime: Lifetime::Once,
            },
            HostError::ScopeNotAllowed,
        ),
        (
            Ask::Edge {
                provider: &provider,
                provider_manifest: &provider_manifest,
                key: key(EndpointKind::Service, "store.list", 1),
                lifetime: Lifetime::Once,
            },
            HostError::NotDeclared,
        ),
        (
            Ask::Edge {
                provider: &reader,
                provider_manifest: &manifest,
                key: key(EndpointKind::Service, "reader.list", 1),
                lifetime: Lifetime::Once,
            },
            HostError::SelfEdge,
        ),
        (
            Ask::Edge {
                provider: &provider,
                provider_manifest: &manifest,
                key: store_get(),
                lifetime: Lifetime::Once,
            },
            HostError::OtherPlugin,
        ),
    ];
    for (ask, error) in cases {
        assert_eq!(
            store.give(&reader, &manifest, ask, t(1)).map(|_| ()),
            Err(error)
        );
    }
    // The provider does not consume its own endpoints; nor does it declare budget.memory.
    let undeclared = store.give(
        &provider,
        &provider_manifest,
        memory_ask(None, Lifetime::Once),
        t(1),
    );
    assert_eq!(undeclared.map(|_| ()), Err(HostError::NotDeclared));
    // The edge is declared by the consumer, not exposed by this installation of the store.
    let bare = installation(STORE, 3);
    let bare_manifest = crate::fixtures::manifest(STORE, json!([]), json!([]), json!([]));
    let unexposed = Ask::Edge {
        provider: &bare,
        provider_manifest: &bare_manifest,
        key: store_get(),
        lifetime: Lifetime::Once,
    };
    assert_eq!(
        store.give(&reader, &manifest, unexposed, t(1)).map(|_| ()),
        Err(HostError::NotDeclared)
    );
    assert_eq!(
        store
            .give(&provider, &manifest, memory_ask(None, Lifetime::Once), t(1))
            .map(|_| ()),
        Err(HostError::OtherPlugin)
    );
    assert_eq!((store.revision(), store.grants().count()), before);

    let mut off = GrantStore::new();
    assert_eq!(
        off.give(
            &reader,
            &manifest,
            memory_ask(None, Lifetime::Session),
            t(1)
        )
        .map(|_| ()),
        Err(HostError::AdvancedOff),
        "an advanced grant needs the mode on"
    );
}

#[test]
fn a_narrower_grant_replaces_the_wider_and_ends_it() {
    let (mut store, reader) = advanced_store();
    let manifest = reader_manifest();
    store
        .give(
            &reader,
            &manifest,
            memory_ask(Some(64), Lifetime::UntilRevoked),
            t(1),
        )
        .unwrap();
    let (_, ended) = store
        .give(
            &reader,
            &manifest,
            memory_ask(Some(64), Lifetime::UntilRevoked),
            t(1),
        )
        .unwrap();
    assert!(ended.is_empty(), "the same extent, given again");
    let (_, ended) = store
        .give(
            &reader,
            &manifest,
            memory_ask(Some(40), Lifetime::UntilRevoked),
            t(1),
        )
        .unwrap();
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].why, EndReason::Narrowed);
    assert_eq!(store.grants_of(&reader).count(), 1);
    let (_, ended) = store
        .give(
            &reader,
            &manifest,
            memory_ask(Some(50), Lifetime::UntilRevoked),
            t(1),
        )
        .unwrap();
    assert!(ended.is_empty(), "a wider grant ends nothing");
}

#[test]
fn same_extent_compares_with_within_both_ways() {
    assert!(same_extent(None, None));
    assert!(same_extent(
        Some(&memory_scope(40)),
        Some(&memory_scope(40))
    ));
    assert!(!same_extent(
        Some(&memory_scope(40)),
        Some(&memory_scope(41))
    ));
    assert!(!same_extent(Some(&memory_scope(40)), None));
}

#[test]
fn revoking_ends_a_grant_and_logs_it() {
    let (mut store, reader) = advanced_store();
    let manifest = reader_manifest();
    store
        .give(
            &reader,
            &manifest,
            memory_ask(None, Lifetime::UntilRevoked),
            t(1),
        )
        .unwrap();
    let subject = Subject::Capability(Capability::BudgetMemory);
    let revision = store.revision();
    let ended = store.revoke(&reader, &subject, t(2)).unwrap();
    assert_eq!(
        ended,
        vec![Ended {
            holder: reader.clone(),
            subject: subject.clone(),
            why: EndReason::Revoked
        }]
    );
    assert!(store.revision() != revision);
    assert!(store.find(&reader, &subject).is_none());
    assert_eq!(
        store.revoke(&reader, &subject, t(2)),
        Err(HostError::NoGrant)
    );
    let last = store
        .activity(reader.id())
        .unwrap()
        .changes()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        (last.at, last.change),
        (t(2), Change::Ended(EndReason::Revoked))
    );
}

#[test]
fn lifetimes_once_session_and_until_revoked() {
    let (mut store, reader) = advanced_store();
    let manifest = reader_manifest();
    let provider = installation(STORE, 2);
    let provider_manifest = store_manifest();
    let revision = store.revision();
    let (once, _) = store
        .give(&reader, &manifest, memory_ask(None, Lifetime::Once), t(1))
        .unwrap();
    let session = Ask::Edge {
        provider: &provider,
        provider_manifest: &provider_manifest,
        key: store_get(),
        lifetime: Lifetime::Session,
    };
    store.give(&reader, &manifest, session, t(1)).unwrap();
    assert_eq!(store.revision(), revision, "neither is stored");
    store.spend(once, t(1)).unwrap();
    assert_eq!(store.spend(once, t(1)), Err(HostError::NoGrant), "once");
    assert!(
        store
            .find(&reader, &Subject::Capability(Capability::BudgetMemory))
            .is_none(),
        "spent"
    );
    let lasting = Ask::Capability {
        capability: Capability::BackgroundPersistent,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    };
    store.give(&reader, &manifest, lasting, t(1)).unwrap();
    assert!(store.revision() != revision);
    let ended = store.end_session(t(2));
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].why, EndReason::SessionEnded);
    assert_eq!(store.grants().count(), 1);
    assert_eq!(
        store.grants().next().unwrap().lifetime(),
        Lifetime::UntilRevoked
    );
}

#[test]
fn a_use_is_written_at_most_once_a_day() {
    let (mut store, reader) = advanced_store();
    let manifest = reader_manifest();
    let (id, _) = store
        .give(
            &reader,
            &manifest,
            memory_ask(None, Lifetime::UntilRevoked),
            t(0),
        )
        .unwrap();
    let revision = store.revision();
    store.spend(id, t(0).after(DAY - 1)).unwrap();
    assert_eq!(
        store.revision(),
        revision,
        "less than a day: kept in memory"
    );
    assert_eq!(store.grants().next().unwrap().used(), t(0).after(DAY - 1));
    store.spend(id, t(1)).unwrap();
    assert!(
        store.revision() != revision,
        "a day later: a change to write"
    );
    let revision = store.revision();
    store.spend(id, t(0)).unwrap();
    assert_eq!(
        store.grants().next().unwrap().used(),
        t(0),
        "a use is now, also when the clock was set back"
    );
    assert!(
        store.revision() != revision,
        "a day back: a change to write"
    );
    assert_eq!(store.spend(GrantId(999), t(5)), Err(HostError::NoGrant));
}

#[test]
fn a_grant_that_does_not_count_cannot_be_spent() {
    let (mut store, reader) = advanced_store();
    let manifest = reader_manifest();
    let (id, _) = store
        .give(
            &reader,
            &manifest,
            memory_ask(None, Lifetime::UntilRevoked),
            t(0),
        )
        .unwrap();
    let late = t(0).after(ADVANCED_UNUSED + 1);
    let revision = store.revision();
    assert_eq!(store.spend(id, late), Err(HostError::Expired));
    let grant = store.grants().next().unwrap();
    assert_eq!(grant.used(), t(0), "a use never revives an expired grant");
    assert!(grant.expired(late));
    assert_eq!(store.revision(), revision);
    assert_eq!(store.expire(late).len(), 1);
}

#[test]
fn times_in_the_future_are_brought_back_to_now() {
    let (mut store, reader) = advanced_store();
    let manifest = reader_manifest();
    // Given while the clock was ten days ahead, then set back.
    store
        .give(
            &reader,
            &manifest,
            memory_ask(None, Lifetime::UntilRevoked),
            t(10),
        )
        .unwrap();
    let revision = store.revision();
    assert!(store.expire(t(0)).is_empty());
    let grant = store.grants().next().unwrap();
    assert_eq!((grant.given(), grant.used()), (t(0), t(0)));
    assert!(store.revision() != revision, "a change to write");
    // Counted from now: it expires a span after the step back, not after the future time.
    assert_eq!(store.expire(t(0).after(ADVANCED_UNUSED + 1)).len(), 1);
}

#[test]
fn unused_grants_expire_by_tier() {
    let (mut store, reader) = advanced_store();
    let manifest = reader_manifest();
    let provider = installation(STORE, 2);
    let provider_manifest = store_manifest();
    let (memory, _) = store
        .give(
            &reader,
            &manifest,
            memory_ask(None, Lifetime::UntilRevoked),
            t(0),
        )
        .unwrap();
    store
        .give(
            &reader,
            &manifest,
            edge_ask(&provider, &provider_manifest),
            t(0),
        )
        .unwrap();
    let advanced = store
        .find(&reader, &Subject::Capability(Capability::BudgetMemory))
        .unwrap();
    let edge = store.find_edge(&reader, &provider, &store_get()).unwrap();
    assert!(
        !advanced.expired(t(0).after(ADVANCED_UNUSED)),
        "at the limit"
    );
    assert!(
        advanced.expired(t(0).after(ADVANCED_UNUSED + 1)),
        "one past it"
    );
    assert!(!edge.expired(t(0).after(SENSITIVE_UNUSED)));
    assert!(edge.expired(t(0).after(SENSITIVE_UNUSED + 1)));
    assert!(
        !edge.expired(Time::EPOCH),
        "a clock set back expires nothing"
    );
    assert_eq!(unused_span(geppio_plugin_api::Tier::Standard), None);
    assert_eq!(unused_span(geppio_plugin_api::Tier::Builtin), None);

    store.spend(memory, t(20)).unwrap();
    assert!(
        store.expire(t(0).after(ADVANCED_UNUSED + 1)).is_empty(),
        "a use counts from then"
    );
    let ended = store.expire(t(20).after(ADVANCED_UNUSED + 1));
    assert_eq!(ended.len(), 1);
    assert_eq!(
        (ended[0].why, ended[0].subject.clone()),
        (
            EndReason::Expired,
            Subject::Capability(Capability::BudgetMemory)
        )
    );
    let ended = store.expire(t(0).after(SENSITIVE_UNUSED + 1));
    assert_eq!(ended.len(), 1);
    assert!(matches!(ended[0].subject, Subject::Edge(_)));
    assert_eq!(store.grants().count(), 0);
}

#[test]
fn advanced_mode_grants_nothing_and_off_ends_every_advanced_grant() {
    let (mut store, reader) = advanced_store();
    let manifest = reader_manifest();
    let provider = installation(STORE, 2);
    let provider_manifest = store_manifest();
    assert_eq!(store.grants().count(), 0, "on grants nothing by itself");
    assert!(store.set_advanced(&reader, true, t(0)).unwrap().is_empty());
    store
        .give(
            &reader,
            &manifest,
            memory_ask(None, Lifetime::UntilRevoked),
            t(1),
        )
        .unwrap();
    let persistent = Ask::Capability {
        capability: Capability::BackgroundPersistent,
        scope: None,
        lifetime: Lifetime::Session,
    };
    store.give(&reader, &manifest, persistent, t(1)).unwrap();
    store
        .give(
            &reader,
            &manifest,
            edge_ask(&provider, &provider_manifest),
            t(1),
        )
        .unwrap();
    let ended = store.set_advanced(&reader, false, t(2)).unwrap();
    assert_eq!(ended.len(), 2);
    assert!(ended.iter().all(|e| e.why == EndReason::AdvancedOff));
    assert!(!store.advanced(&reader));
    assert_eq!(store.grants().count(), 1, "the edge stays");
    let last = store
        .activity(reader.id())
        .unwrap()
        .changes()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        (last.about, last.change),
        (About::AdvancedMode, Change::Off)
    );
    assert!(store.set_advanced(&reader, false, t(3)).unwrap().is_empty());
}

#[test]
fn the_store_bounds_what_the_file_holds() {
    let mut store = GrantStore::new();
    let provider = installation(STORE, 0);
    let provider_manifest = store_manifest();
    let manifest = reader_manifest();
    let holder = |n: usize| {
        let mut bytes = [0u8; 16];
        bytes[0] = 1;
        bytes[14] = (n >> 8) as u8;
        bytes[15] = n as u8;
        Installation::new(plugin(READER), InstallationId::from_bytes(bytes))
    };
    for n in 0..MAX_GRANTS {
        store
            .give(
                &holder(n),
                &manifest,
                edge_ask(&provider, &provider_manifest),
                t(0),
            )
            .unwrap();
    }
    let one_more = store.give(
        &holder(MAX_GRANTS),
        &manifest,
        edge_ask(&provider, &provider_manifest),
        t(0),
    );
    assert_eq!(one_more.map(|_| ()), Err(HostError::TooMany));
    let session = Ask::Edge {
        provider: &provider,
        provider_manifest: &provider_manifest,
        key: store_get(),
        lifetime: Lifetime::Session,
    };
    assert!(
        store
            .give(&holder(MAX_GRANTS), &manifest, session, t(0))
            .is_ok(),
        "not stored"
    );
    assert!(
        store
            .give(
                &holder(7),
                &manifest,
                edge_ask(&provider, &provider_manifest),
                t(0)
            )
            .is_ok(),
        "a grant replaced takes no room"
    );

    let mut modes = GrantStore::new();
    for n in 0..MAX_ADVANCED {
        modes.set_advanced(&holder(n), true, t(0)).unwrap();
    }
    assert_eq!(
        modes.set_advanced(&holder(MAX_ADVANCED), true, t(0)),
        Err(HostError::TooMany)
    );
}
