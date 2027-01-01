//! The pure authority check: each step at its place in the order, the caller's identity, and
//! properties over generated questions.

use geppio_plugin_api::protocol::DenyReason;
use geppio_plugin_api::{
    Capability, EndpointKey, EndpointKind, Manifest, PluginId, PluginRef, Publisher,
};
use serde_json::json;

use super::*;
use crate::fixtures::*;
use crate::grant::{
    ADVANCED_UNUSED, Ask, Grant, GrantStore, Lifetime, SENSITIVE_UNUSED, Source, Subject,
};
use crate::time::Time;

pub(super) fn t(n: u64) -> Time {
    Time::from_millis(1_765_000_000_000 + n)
}

pub(super) const OPEN: Policy = Policy {
    deny: Vec::new(),
    advanced: true,
    edges: true,
};

pub(super) fn conditions(policy: &Policy, now: Time) -> Conditions<'_> {
    Conditions { policy, now }
}

pub(super) struct Scene {
    pub(super) store: GrantStore,
    pub(super) reader: Installation,
    pub(super) provider: Installation,
    pub(super) reader_manifest: Manifest,
    pub(super) provider_manifest: Manifest,
}

impl Scene {
    pub(super) fn new() -> Scene {
        Scene {
            store: GrantStore::new(),
            reader: installation(READER, 1),
            provider: installation(STORE, 2),
            reader_manifest: reader_manifest(),
            provider_manifest: store_manifest(),
        }
    }

    pub(super) fn provider(&self) -> Option<Provider<'_>> {
        Some(Provider {
            installation: &self.provider,
            manifest: &self.provider_manifest,
        })
    }

    pub(super) fn question<'a>(
        &'a self,
        need: &'a Need,
        provider: Option<Provider<'a>>,
    ) -> Question<'a> {
        Question {
            caller: &self.reader,
            manifest: &self.reader_manifest,
            need,
            provider,
            project: None,
        }
    }

    pub(super) fn ask(
        &self,
        need: &Need,
        provider: Option<Provider<'_>>,
        policy: &Policy,
        now: Time,
    ) -> Decision {
        decide(
            &self.store,
            &self.question(need, provider),
            &conditions(policy, now),
        )
    }

    pub(super) fn grant_edge(&mut self, endpoint: EndpointKey, lifetime: Lifetime) {
        let ask = Ask::Edge {
            provider: &self.provider,
            provider_manifest: &self.provider_manifest,
            key: endpoint,
            lifetime,
        };
        self.store
            .give(&self.reader, &self.reader_manifest, ask, t(0))
            .unwrap();
    }

    pub(super) fn grant(&mut self, capability: Capability, scope: Option<u32>) {
        self.store.set_advanced(&self.reader, true, t(0)).unwrap();
        let ask = Ask::Capability {
            capability,
            scope: scope.map(memory_scope),
            lifetime: Lifetime::UntilRevoked,
        };
        self.store
            .give(&self.reader, &self.reader_manifest, ask, t(0))
            .unwrap();
    }
}

pub(super) fn capability(capability: Capability, scope: Option<u32>) -> Need {
    Need::Capability {
        capability,
        scope: scope.map(memory_scope),
    }
}

pub(super) fn edge(endpoint: EndpointKey) -> Need {
    Need::Edge {
        provider: plugin(STORE),
        key: endpoint,
    }
}

pub(super) fn denied(reason: DenyReason) -> Decision {
    Decision::Denied(reason)
}

pub(super) fn allowed(decision: &Decision) -> bool {
    decision.allowed().is_some()
}

#[test]
fn built_in_capabilities_need_no_declaration_and_no_grant() {
    let s = Scene::new();
    for c in [
        Capability::Storage,
        Capability::Log,
        Capability::Timer,
        Capability::Surface,
    ] {
        let decision = s.ask(&capability(c, None), None, &OPEN, t(0));
        let expected = Allowed {
            grant: None,
            protected: false,
            scope: None,
        };
        assert_eq!(decision, Decision::Allowed(expected));
        assert_eq!(
            s.ask(&capability(c, Some(40)), None, &OPEN, t(0)),
            denied(DenyReason::NoGrant)
        );
        let policy = Policy::open().denying(c);
        assert_eq!(
            s.ask(&capability(c, None), None, &policy, t(0)),
            denied(DenyReason::Policy)
        );
    }
}

#[test]
fn an_advanced_capability_needs_its_declaration_the_mode_and_a_grant_in_that_order() {
    let mut s = Scene::new();
    let undeclared = Scene {
        reader_manifest: manifest(READER, json!([]), json!([]), json!([])),
        ..Scene::new()
    };
    let need = capability(Capability::BudgetMemory, None);
    assert_eq!(
        undeclared.ask(&need, None, &OPEN, t(0)),
        denied(DenyReason::NotDeclared)
    );
    assert_eq!(s.ask(&need, None, &OPEN, t(0)), denied(DenyReason::Tier));
    s.store.set_advanced(&s.reader, true, t(0)).unwrap();
    assert_eq!(
        s.ask(&need, None, &OPEN, t(0)),
        denied(DenyReason::NoGrant),
        "the mode grants nothing"
    );
    s.grant(Capability::BudgetMemory, None);
    let grant = s.store.grants().next().unwrap().id();
    let decision = s.ask(&need, None, &OPEN, t(0));
    let allowed_ = decision.allowed().unwrap();
    assert_eq!(
        (allowed_.grant(), allowed_.protected()),
        (Some(grant), false)
    );
    assert_eq!(
        allowed_.scope(),
        Some(&memory_scope(64)),
        "the scope to apply"
    );
    let policy = Policy::open().without_advanced();
    assert_eq!(
        s.ask(&need, None, &policy, t(0)),
        denied(DenyReason::Policy)
    );
    assert!(!policy.allows_advanced() && policy.allows_edges());
    s.store.set_advanced(&s.reader, false, t(1)).unwrap();
    assert_eq!(
        s.ask(&need, None, &OPEN, t(1)),
        denied(DenyReason::Tier),
        "off ended the grant"
    );
    s.store.set_advanced(&s.reader, true, t(2)).unwrap();
    assert_eq!(
        s.ask(&need, None, &OPEN, t(2)),
        denied(DenyReason::NoGrant),
        "on again restores nothing"
    );
}

#[test]
fn an_undeclared_capability_with_a_restored_grant_record_is_not_declared() {
    let s = Scene::new();
    let record = Grant {
        id: crate::grant::GrantId::UNSET,
        holder: s.reader.clone(),
        subject: Subject::Capability(Capability::BudgetTime),
        scope: None,
        thing: None,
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
    let advanced = [s.reader.clone()].into_iter().collect();
    let restored = Scene {
        store: GrantStore::restore(advanced, vec![record]),
        reader_manifest: manifest(READER, json!([]), json!([]), json!([])),
        ..Scene::new()
    };
    let need = capability(Capability::BudgetTime, None);
    assert_eq!(
        restored.ask(&need, None, &OPEN, t(0)),
        denied(DenyReason::NotDeclared)
    );
}

#[test]
fn a_grant_belongs_to_one_installation_of_one_publisher() {
    let mut s = Scene::new();
    s.grant(Capability::BudgetMemory, None);
    s.grant_edge(store_get(), Lifetime::UntilRevoked);
    let fingerprint = "0f".repeat(32);
    let others = [
        installation(READER, 9),
        Installation::new(
            PluginRef {
                publisher: Publisher::parse(&format!("key:{fingerprint}")).unwrap(),
                id: PluginId::parse(READER).unwrap(),
            },
            s.reader.id(),
        ),
    ];
    for other in &others {
        s.store.set_advanced(other, true, t(0)).unwrap();
        for need in [
            capability(Capability::BudgetMemory, None),
            edge(store_get()),
        ] {
            let question = Question {
                caller: other,
                manifest: &s.reader_manifest,
                need: &need,
                provider: s.provider(),
                project: None,
            };
            let decision = decide(&s.store, &question, &conditions(&OPEN, t(0)));
            assert_eq!(decision, denied(DenyReason::NoGrant), "{other:?} {need:?}");
        }
    }
    // A manifest that is not the caller's plugin's is refused before anything else.
    let need = capability(Capability::Storage, None);
    let question = Question {
        caller: &s.reader,
        manifest: &s.provider_manifest,
        need: &need,
        provider: None,
        project: None,
    };
    assert_eq!(
        decide(&s.store, &question, &conditions(&OPEN, t(0))),
        denied(DenyReason::NotDeclared)
    );
}

#[test]
fn an_edge_without_a_grant_is_denied_alike_whether_the_provider_is_installed_or_not() {
    let s = Scene::new();
    let need = edge(store_get());
    let installed = s.ask(&need, s.provider(), &OPEN, t(0));
    let absent = s.ask(&need, None, &OPEN, t(0));
    assert_eq!(installed, denied(DenyReason::NoGrant));
    assert_eq!(
        absent, installed,
        "nothing before the grant depends on the provider"
    );
    let bare = manifest(STORE, json!([]), json!([]), json!([]));
    let gone = Some(Provider {
        installation: &s.provider,
        manifest: &bare,
    });
    assert_eq!(s.ask(&need, gone, &OPEN, t(0)), installed);
    let undeclared = edge(key(EndpointKind::Service, "store.list", 1));
    assert_eq!(
        s.ask(&undeclared, s.provider(), &OPEN, t(0)),
        denied(DenyReason::NotDeclared)
    );
    assert_eq!(
        s.ask(&undeclared, None, &OPEN, t(0)),
        denied(DenyReason::NotDeclared)
    );
}

#[test]
fn a_granted_edge_is_allowed_while_both_sides_declare_it() {
    let mut s = Scene::new();
    s.grant_edge(store_get(), Lifetime::UntilRevoked);
    let put = key(EndpointKind::Command, "store.put", 1);
    s.grant_edge(put.clone(), Lifetime::UntilRevoked);
    let decision = s.ask(&edge(store_get()), s.provider(), &OPEN, t(0));
    let allowed_ = decision.allowed().unwrap();
    assert!(allowed_.grant().is_some() && !allowed_.protected() && allowed_.scope().is_none());
    let decision = s.ask(&edge(put), s.provider(), &OPEN, t(0));
    assert!(
        decision.allowed().unwrap().protected(),
        "store.put is protected"
    );
    assert_eq!(
        s.ask(&edge(store_get()), None, &OPEN, t(0)),
        denied(DenyReason::NoGrant),
        "provider gone"
    );
    let bare = manifest(STORE, json!([]), json!([]), json!([]));
    let gone = Some(Provider {
        installation: &s.provider,
        manifest: &bare,
    });
    assert_eq!(
        s.ask(&edge(store_get()), gone, &OPEN, t(0)),
        denied(DenyReason::NotDeclared)
    );
    let again = installation(STORE, 7);
    let other = Some(Provider {
        installation: &again,
        manifest: &s.provider_manifest,
    });
    assert_eq!(
        s.ask(&edge(store_get()), other, &OPEN, t(0)),
        denied(DenyReason::NoGrant)
    );
    let impostor = installation(OTHER, 2);
    let wrong = Some(Provider {
        installation: &impostor,
        manifest: &s.provider_manifest,
    });
    assert_eq!(
        s.ask(&edge(store_get()), wrong, &OPEN, t(0)),
        denied(DenyReason::NoGrant)
    );
    let policy = Policy::open().without_edges();
    assert_eq!(
        s.ask(&edge(store_get()), s.provider(), &policy, t(0)),
        denied(DenyReason::Policy)
    );
}

#[test]
fn an_interface_capability_needs_its_declaration_and_a_grant_and_no_advanced_mode() {
    for (c, name) in [
        (Capability::Widget, "ui.widget"),
        (Capability::Panel, "ui.panel"),
        (Capability::StatusItem, "status.item"),
    ] {
        let mut s = Scene::new();
        let need = capability(c, None);
        assert_eq!(
            s.ask(&need, None, &OPEN, t(0)),
            denied(DenyReason::NotDeclared)
        );
        let declared = json!([{"name": name, "purpose": {"en": "Shows notes."}}]);
        s.reader_manifest = interface(READER, declared);
        assert_eq!(s.ask(&need, None, &OPEN, t(0)), denied(DenyReason::NoGrant));
        let ask = Ask::Capability {
            capability: c,
            scope: None,
            lifetime: Lifetime::UntilRevoked,
        };
        s.store
            .give(&s.reader, &s.reader_manifest, ask, t(0))
            .unwrap();
        assert!(!s.store.advanced(&s.reader));
        // A standard grant does not expire while it is not used.
        for now in [0, ADVANCED_UNUSED + 1, SENSITIVE_UNUSED + 1] {
            assert!(allowed(&s.ask(&need, None, &OPEN, t(now))), "{name}: {now}");
        }
        let policy = Policy::open().denying(c);
        assert_eq!(
            s.ask(&need, None, &policy, t(0)),
            denied(DenyReason::Policy)
        );
    }
}

#[test]
fn an_interface_grant_that_does_not_count_allows_nothing() {
    for c in [
        Capability::Widget,
        Capability::Panel,
        Capability::StatusItem,
    ] {
        let need = capability(c, None);
        let declared = |purpose| interface(READER, json!([declaration(c.name(), purpose)]));
        let granted = |lifetime| {
            let mut s = Scene::new();
            s.reader_manifest = declared("Shows notes.");
            let ask = Ask::Capability {
                capability: c,
                scope: None,
                lifetime,
            };
            s.store
                .give(&s.reader, &s.reader_manifest, ask, t(0))
                .unwrap();
            assert!(allowed(&s.ask(&need, None, &OPEN, t(0))), "{c:?}");
            s
        };
        let refused = denied(DenyReason::NoGrant);
        // A scope is asked for, and the capability has none.
        let s = granted(Lifetime::UntilRevoked);
        let scoped = capability(c, Some(64));
        assert_eq!(s.ask(&scoped, None, &OPEN, t(0)), refused, "{c:?}");
        // Another installation of the same plugin.
        let other = installation(READER, 9);
        let question = Question {
            caller: &other,
            ..s.question(&need, None)
        };
        let decision = decide(&s.store, &question, &conditions(&OPEN, t(0)));
        assert_eq!(decision, refused, "{c:?}");
        // One the person took back.
        let subject = Subject::Capability(c);
        let mut s = granted(Lifetime::UntilRevoked);
        s.store.revoke(&s.reader, &subject, t(1)).unwrap();
        assert_eq!(s.ask(&need, None, &OPEN, t(1)), refused, "{c:?}");
        // One for a purpose that changed since: compared by the decision itself, then waiting
        // until the person confirms the new one.
        let mut s = granted(Lifetime::UntilRevoked);
        s.reader_manifest = declared("Shows every note.");
        assert_eq!(s.ask(&need, None, &OPEN, t(1)), refused, "{c:?}");
        s.store.reconcile(&s.reader, &s.reader_manifest, t(1));
        assert_eq!(s.ask(&need, None, &OPEN, t(1)), refused, "{c:?}");
        s.store
            .confirm(&s.reader, &s.reader_manifest, &subject, None, t(2))
            .unwrap();
        assert!(allowed(&s.ask(&need, None, &OPEN, t(2))), "{c:?}");
        // One for once, spent.
        let mut s = granted(Lifetime::Once);
        let question = Question {
            caller: &s.reader,
            manifest: &s.reader_manifest,
            need: &need,
            provider: None,
            project: None,
        };
        let policy = Policy::open();
        let open = conditions(&policy, t(0));
        assert!(authorize(&mut s.store, &question, &open).is_ok(), "{c:?}");
        assert_eq!(
            authorize(&mut s.store, &question, &open).map(|_| ()),
            Err(DenyReason::NoGrant),
            "{c:?}"
        );
    }
}

#[test]
fn an_undeclared_edge_is_denied_even_with_a_grant_record() {
    let mut s = Scene::new();
    s.grant_edge(store_get(), Lifetime::UntilRevoked);
    s.reader_manifest = manifest(READER, json!([]), json!([]), json!([]));
    assert_eq!(
        s.ask(&edge(store_get()), s.provider(), &OPEN, t(0)),
        denied(DenyReason::NotDeclared)
    );
}

#[test]
fn a_waiting_or_expired_grant_is_denied_as_a_missing_one() {
    let mut s = Scene::new();
    s.grant_edge(store_get(), Lifetime::UntilRevoked);
    s.grant(Capability::BudgetMemory, None);
    let need = edge(store_get());
    let memory = capability(Capability::BudgetMemory, None);
    assert!(allowed(&s.ask(
        &need,
        s.provider(),
        &OPEN,
        t(SENSITIVE_UNUSED)
    )));
    assert_eq!(
        s.ask(&need, s.provider(), &OPEN, t(SENSITIVE_UNUSED + 1)),
        denied(DenyReason::NoGrant)
    );
    assert!(allowed(&s.ask(&memory, None, &OPEN, t(ADVANCED_UNUSED))));
    assert_eq!(
        s.ask(&memory, None, &OPEN, t(ADVANCED_UNUSED + 1)),
        denied(DenyReason::NoGrant)
    );

    // The provider's purpose changed, unseen by the store: the decision compares it anyway.
    let changed = manifest(
        STORE,
        json!([]),
        json!([exposure(
            "service",
            "store.get",
            1,
            false,
            "Reads and shares a stored note."
        )]),
        json!([]),
    );
    let provider = Some(Provider {
        installation: &s.provider,
        manifest: &changed,
    });
    assert_eq!(
        s.ask(&need, provider, &OPEN, t(0)),
        denied(DenyReason::NoGrant)
    );
    s.store.reconcile(&s.provider, &changed, t(0));
    assert_eq!(
        s.ask(&need, provider, &OPEN, t(0)),
        denied(DenyReason::NoGrant)
    );
    let subject = s
        .store
        .find_edge(&s.reader, &s.provider, &store_get())
        .unwrap()
        .subject()
        .clone();
    s.store
        .confirm(
            &s.reader,
            &s.reader_manifest,
            &subject,
            Some(&changed),
            t(1),
        )
        .unwrap();
    assert!(allowed(&s.ask(&need, provider, &OPEN, t(1))));
}

#[test]
fn an_own_event_needs_its_exposure() {
    let s = Scene::new();
    let ask = |key: EndpointKey, policy: &Policy| {
        let question = Question {
            caller: &s.provider,
            manifest: &s.provider_manifest,
            need: &Need::Emit { key },
            provider: None,
            project: None,
        };
        decide(&s.store, &question, &conditions(policy, t(0)))
    };
    let changed = key(EndpointKind::Event, "store.changed", 1);
    let decision = ask(changed.clone(), &OPEN);
    let allowed_ = decision.allowed().unwrap();
    assert!(allowed_.grant().is_none() && !allowed_.protected());
    assert_eq!(
        ask(key(EndpointKind::Event, "store.moved", 1), &OPEN),
        denied(DenyReason::NotDeclared)
    );
    assert_eq!(
        ask(store_get(), &OPEN),
        denied(DenyReason::NotDeclared),
        "a service is not emitted"
    );
    assert!(
        allowed(&ask(changed, &Policy::open().without_edges())),
        "an own event is allowed under a policy without edges; it reaches nobody"
    );
}

/// The project that a view has under the key made of `n`.
fn seen(n: u8, trusted: bool) -> SeenProject {
    SeenProject {
        key: ProjectKey::from_bytes([n; 16]),
        name: String::from("Notes"),
        trusted,
    }
}

/// `projects.read` over the project of the key made of `n`.
fn of_project(n: u8) -> Need {
    Need::Project {
        capability: Capability::ProjectsRead,
        project: ProjectKey::from_bytes([n; 16]),
    }
}

/// Trust is what one project has: that another of the caller's projects is trusted says nothing,
/// and neither does anything of GeppIO as a whole. The step is asked here by itself.
#[test]
fn trust_is_per_project() {
    let s = Scene::new();
    let (need, own) = (of_project(1), capability(Capability::ProjectsRead, None));
    let steps = |need: &Need, project: Option<&SeenProject>, trust: TrustNeed| {
        let question = Question {
            project,
            ..s.question(need, None)
        };
        project_steps(&question, trust)
    };
    let (trusted, not_trusted, another) = (seen(1, true), seen(1, false), seen(2, true));
    assert_eq!(steps(&need, Some(&trusted), TrustNeed::Project), Ok(()));
    assert_eq!(
        steps(&need, Some(&not_trusted), TrustNeed::Project),
        Err(DenyReason::Trust)
    );
    assert_eq!(steps(&need, Some(&not_trusted), TrustNeed::None), Ok(()));
    for trust in [TrustNeed::None, TrustNeed::Project] {
        // Not in the view comes first, so that whoever may not see it learns nothing of its trust.
        for project in [None, Some(&another)] {
            let refused = Err(DenyReason::Project);
            assert_eq!(steps(&need, project, trust), refused, "{project:?}");
        }
    }
    // A need that names no project finds none trusted, whatever comes with the question.
    for project in [None, Some(&trusted)] {
        let refused = Err(DenyReason::Trust);
        assert_eq!(steps(&own, project, TrustNeed::Project), refused);
        assert_eq!(steps(&own, project, TrustNeed::None), Ok(()));
    }
    for c in Capability::ALL {
        let starts = *c == Capability::ProgramsRun;
        let needs = trust_need(*c) == TrustNeed::Project;
        assert_eq!(needs, starts, "only what starts a program needs it: {c:?}");
    }
}

/// Each step before the project's own answers first: a plugin that may read no projects gets one
/// answer for all of them, whether or not it could see that one.
#[test]
fn whether_a_project_is_shared_is_said_only_to_who_may_read_projects() {
    let purpose = "Lists your projects.";
    let mut s = Scene {
        reader_manifest: interface(READER, json!([declaration("projects.read", purpose)])),
        ..Scene::new()
    };
    let need = of_project(1);
    let (own, other) = (seen(1, false), seen(2, true));
    let views = [None, Some(&other), Some(&own)];
    let ask = |s: &Scene, project: Option<&SeenProject>, policy: &Policy| {
        let question = Question {
            project,
            ..s.question(&need, None)
        };
        decide(&s.store, &question, &conditions(policy, t(1)))
    };
    let undeclared = Scene::new();
    for project in views {
        let refused = denied(DenyReason::NotDeclared);
        assert_eq!(ask(&undeclared, project, &OPEN), refused);
        assert_eq!(ask(&s, project, &OPEN), denied(DenyReason::NoGrant));
    }
    let ask_for = Ask::Capability {
        capability: Capability::ProjectsRead,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    };
    s.store
        .give(&s.reader, &s.reader_manifest, ask_for, t(0))
        .unwrap();
    let closed = Policy::closed();
    for project in [None, Some(&other)] {
        // Also under a policy that refuses it all: what is not there is so whatever is allowed.
        for policy in [&OPEN, &closed] {
            assert_eq!(ask(&s, project, policy), denied(DenyReason::Project));
        }
    }
    let decision = ask(&s, Some(&own), &OPEN);
    let given = decision.allowed().unwrap();
    assert!(given.grant().is_some() && given.scope().is_none() && !given.protected());
    assert_eq!(ask(&s, Some(&own), &closed), denied(DenyReason::Policy));
}

/// A seeded linear congruential generator (Knuth's MMIX constants).
pub(crate) struct Lcg(pub(crate) u64);

impl Lcg {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Over generated stores, modes, policies, projects and needs: a narrower policy never allows
/// what the open one refuses, whether a project is trusted never changes an answer of API 1.1, one
/// that is not in the caller's view is never allowed, and nothing is ever
/// allowed that the caller's manifest does not declare (a built-in capability aside).
#[test]
fn generated_questions_keep_the_intersection() {
    // About half of them are about projects.
    for seed in 0..128u64 {
        let mut rng = Lcg(seed);
        let mut s = Scene::new();
        if rng.below(2) == 0 {
            // Another plugin than the reader of the other questions, which reads projects too.
            s.reader_manifest = interface(READER, json!([declaration("projects.read", "Lists.")]));
            let ask = Ask::Capability {
                capability: Capability::ProjectsRead,
                scope: None,
                lifetime: Lifetime::Session,
            };
            s.store
                .give(&s.reader, &s.reader_manifest, ask, t(0))
                .unwrap();
            for _ in 0..16 {
                let (need, own) = (of_project(1), rng.below(2) == 0);
                let decided = |trusted: bool| {
                    let view = seen(if own { 1 } else { 2 }, trusted);
                    let question = Question {
                        project: Some(&view),
                        ..s.question(&need, None)
                    };
                    decide(&s.store, &question, &conditions(&OPEN, t(1)))
                };
                assert_eq!(decided(true), decided(false), "seed {seed}: trust");
                assert_eq!(allowed(&decided(true)), own, "seed {seed}: another's");
            }
            continue;
        }
        if rng.below(2) == 0 {
            s.store.set_advanced(&s.reader, true, t(0)).unwrap();
        }
        for c in [
            Capability::BudgetMemory,
            Capability::BudgetTime,
            Capability::BackgroundPersistent,
        ] {
            if s.store.advanced(&s.reader) && rng.below(2) == 0 {
                let ask = Ask::Capability {
                    capability: c,
                    scope: None,
                    lifetime: Lifetime::Session,
                };
                s.store
                    .give(&s.reader, &s.reader_manifest, ask, t(0))
                    .unwrap();
            }
        }
        let endpoints = [
            store_get(),
            key(EndpointKind::Command, "store.put", 1),
            key(EndpointKind::Event, "store.changed", 1),
            key(EndpointKind::Service, "store.list", 1),
        ];
        for endpoint in &endpoints[..3] {
            if rng.below(2) == 0 {
                s.grant_edge(endpoint.clone(), Lifetime::UntilRevoked);
            }
        }
        let policies = [
            Policy::open().denying(Capability::Storage),
            Policy::open().denying(Capability::BudgetMemory),
            Policy::open().without_advanced(),
            Policy::open().without_edges(),
        ];
        for _ in 0..32 {
            let need = match rng.below(3) {
                0 => capability(Capability::ALL[rng.below(Capability::ALL.len())], None),
                1 => edge(endpoints[rng.below(endpoints.len())].clone()),
                _ => Need::Emit {
                    key: endpoints[rng.below(endpoints.len())].clone(),
                },
            };
            let provider = if rng.below(4) == 0 {
                None
            } else {
                s.provider()
            };
            let now = t(rng.next() % (SENSITIVE_UNUSED * 2));
            let open = s.ask(&need, provider, &OPEN, now);
            let policy = &policies[rng.below(policies.len())];
            let narrow = s.ask(&need, provider, policy, now);
            assert!(
                !allowed(&narrow) || allowed(&open),
                "seed {seed}: a policy widened {need:?}"
            );
            if allowed(&open) {
                let declared = match &need {
                    Need::Capability { capability, .. } => {
                        capability.implicit()
                            || s.reader_manifest.declaration(*capability).is_some()
                    }
                    Need::Edge { provider, key } => {
                        s.reader_manifest.consumption(provider, key).is_some()
                    }
                    Need::Emit { key } => s.reader_manifest.exposure(key).is_some(),
                    Need::Project { .. } | Need::Program { .. } | Need::Programs { .. } => false,
                };
                assert!(declared, "seed {seed}: allowed undeclared {need:?}");
            }
        }
    }
}
