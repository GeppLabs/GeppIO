//! The authority check against an independent oracle. A generator chooses a case (the
//! caller's declarations and consumptions, a forged manifest, the advanced mode, the
//! provider's presence and exposures, one grant record that may be forged, waiting, expired,
//! another installation's, for a changed purpose or wider or narrower than declared, the
//! policy, what the caller's view has of a project) and builds the manifests and the store from
//! it. The oracle predicts the
//! answer from the choices alone, never from the objects built, the deny reason included, and
//! `decide` and `authorize` must give it.

use std::collections::BTreeSet;

use geppio_plugin_api::protocol::DenyReason;
use geppio_plugin_api::scope::ScopeView;
use geppio_plugin_api::{
    Capability, EndpointKey, EndpointKind, LocalText, Manifest, ProjectKey, Scope,
};
use serde_json::{Value, json};

use super::tests::{Lcg, t};
use super::*;
use crate::fixtures::*;
use crate::grant::{Edge, Grant, GrantId, Lifetime};
use crate::grant::{GrantStore, Source, Subject};

/// The oracle's own spans, from the design (§4.3): an advanced grant unused for 30 days
/// ends, a sensitive one (every edge) unused for 90 days.
const DAY_MS: u64 = 24 * 60 * 60 * 1_000;
const ADVANCED_UNUSED: u64 = 30 * DAY_MS;
const SENSITIVE_UNUSED: u64 = 90 * DAY_MS;

const PURPOSE: &str = "Does its work.";
const CHANGED: &str = "Does other work.";
const EXPOSED: &str = "Serves the work.";

const ADVANCED: [Capability; 3] = [
    Capability::BudgetMemory,
    Capability::BudgetTime,
    Capability::BackgroundPersistent,
];

/// The interface's and that of projects: declared and granted as those, without the advanced mode,
/// and a grant of theirs does not end because nobody uses it.
const STANDARD: [Capability; 4] = [
    Capability::Widget,
    Capability::Panel,
    Capability::StatusItem,
    Capability::ProjectsRead,
];

/// The store's endpoints a caller may consume; the last is never consumed.
fn endpoint(n: usize) -> EndpointKey {
    match n {
        0 => key(EndpointKind::Service, "store.get", 1),
        1 => key(EndpointKind::Command, "store.put", 1),
        2 => key(EndpointKind::Event, "store.changed", 1),
        _ => key(EndpointKind::Service, "store.list", 1),
    }
}

/// The caller's own endpoints: an event, a service.
fn own(n: usize) -> EndpointKey {
    match n {
        0 => key(EndpointKind::Event, "reader.changed", 1),
        _ => key(EndpointKind::Service, "reader.list", 1),
    }
}

fn kind_name(kind: EndpointKind) -> &'static str {
    match kind {
        EndpointKind::Service => "service",
        EndpointKind::Command => "command",
        EndpointKind::Event => "event",
    }
}

fn text(en: &str) -> LocalText {
    LocalText::new(en.to_owned(), None, 1_000).unwrap()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presence {
    Installed,
    Absent,
    /// Another plugin's installation stands where the provider is asked for.
    OtherPlugin,
    /// The provider's installation with another plugin's manifest.
    ForgedManifest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    Caller,
    /// The caller's plugin, another installation id.
    OtherInstallation,
    /// Another plugin with the caller's installation id.
    OtherPlugin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Age {
    Fresh,
    AtSpan,
    PastSpan,
}

#[derive(Clone, Debug)]
struct Record {
    holder: Holder,
    /// For an edge: recorded for the provider's current installation.
    provider_current: bool,
    waiting: bool,
    age: Age,
    purpose_same: bool,
    exposure_same: bool,
    approved_protected: bool,
    /// The granted scope's value, in the capability's own unit; for a capability without a
    /// scope, a stray memory scope.
    scope: Option<u32>,
    lifetime: Lifetime,
}

/// What comes with the question about a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InView {
    /// Nothing: another plugin's, one that is not shared, one that is not there.
    Nothing,
    /// A project the caller sees, and not the one it asked about.
    Another,
    /// That one, trusted or not.
    That(bool),
}

#[derive(Clone, Copy, Debug)]
enum Asked {
    Capability(Capability, Option<u32>),
    Edge(usize),
    Emit(usize),
    Project(InView),
}

#[derive(Clone, Debug)]
struct Case {
    forged_manifest: bool,
    /// Of [`ADVANCED`], then of [`STANDARD`].
    declared: [bool; 7],
    memory: u32,
    time: u32,
    consumed: [bool; 3],
    exposes_own: [bool; 2],
    advanced: bool,
    provider: Presence,
    exposed: [bool; 3],
    protected: [bool; 3],
    record: Option<Record>,
    deny: Option<Capability>,
    without_advanced: bool,
    without_edges: bool,
    asked: Asked,
}

fn pick<T: Copy>(rng: &mut Lcg, items: &[T]) -> T {
    items[rng.below(items.len())]
}

fn chance(rng: &mut Lcg, in_four: usize) -> bool {
    rng.below(4) < in_four
}

fn generate(rng: &mut Lcg) -> Case {
    let memory = 33 + u32::try_from(rng.below(96)).unwrap();
    let time = 2_001 + u32::try_from(rng.below(8_000)).unwrap();
    let asked = match rng.below(4) {
        0 => {
            let capability = pick(rng, Capability::ALL);
            let scope = match capability {
                Capability::BudgetMemory => {
                    chance(rng, 2).then(|| 33 + u32::try_from(rng.below(96)).unwrap())
                }
                Capability::BudgetTime => {
                    chance(rng, 2).then(|| 2_001 + u32::try_from(rng.below(8_000)).unwrap())
                }
                // A scope asked of a capability that has none.
                _ => (rng.below(8) == 0).then_some(64),
            };
            Asked::Capability(capability, scope)
        }
        1 => Asked::Edge(rng.below(4)),
        2 => Asked::Emit(rng.below(3)),
        _ => Asked::Project(pick(
            rng,
            &[
                InView::Nothing,
                InView::Another,
                InView::That(false),
                InView::That(true),
            ],
        )),
    };
    let record = (rng.below(5) != 0).then(|| Record {
        holder: pick(
            rng,
            &[
                Holder::Caller,
                Holder::Caller,
                Holder::Caller,
                Holder::OtherInstallation,
                Holder::OtherPlugin,
            ],
        ),
        provider_current: rng.below(5) != 0,
        waiting: rng.below(5) == 0,
        age: pick(rng, &[Age::Fresh, Age::Fresh, Age::AtSpan, Age::PastSpan]),
        purpose_same: rng.below(5) != 0,
        exposure_same: rng.below(5) != 0,
        approved_protected: chance(rng, 2),
        scope: match asked {
            Asked::Capability(Capability::BudgetMemory, _) if rng.below(6) != 0 => {
                Some(33 + u32::try_from(rng.below(96)).unwrap())
            }
            Asked::Capability(Capability::BudgetTime, _) if rng.below(6) != 0 => {
                Some(2_001 + u32::try_from(rng.below(8_000)).unwrap())
            }
            Asked::Capability(c, _)
                if (c == Capability::BackgroundPersistent || STANDARD.contains(&c))
                    && rng.below(6) == 0 =>
            {
                Some(64)
            }
            _ => None,
        },
        lifetime: pick(
            rng,
            &[Lifetime::Once, Lifetime::Session, Lifetime::UntilRevoked],
        ),
    });
    Case {
        forged_manifest: rng.below(10) == 0,
        declared: std::array::from_fn(|_| chance(rng, 3)),
        memory,
        time,
        consumed: [chance(rng, 3), chance(rng, 3), chance(rng, 3)],
        exposes_own: [chance(rng, 3), chance(rng, 2)],
        advanced: chance(rng, 3),
        provider: pick(
            rng,
            &[
                Presence::Installed,
                Presence::Installed,
                Presence::Absent,
                Presence::OtherPlugin,
                Presence::ForgedManifest,
            ],
        ),
        exposed: [chance(rng, 3), chance(rng, 3), chance(rng, 3)],
        protected: [chance(rng, 1), chance(rng, 2), chance(rng, 1)],
        record,
        deny: (rng.below(4) == 0).then(|| pick(rng, Capability::ALL)),
        without_advanced: rng.below(6) == 0,
        without_edges: rng.below(6) == 0,
        asked,
    }
}

/// What the oracle expects of an allowed decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Expect {
    grant: bool,
    scope: Option<u32>,
    protected: bool,
}

/// The oracle: the rules of the design's §4.4, step by step, over the generator's choices.
fn predict(case: &Case) -> Result<Expect, DenyReason> {
    use DenyReason::*;
    if case.forged_manifest {
        return Err(NotDeclared);
    }
    let policy_allows = |c: Capability| {
        case.deny != Some(c)
            && !(case.without_advanced && c.tier() == geppio_plugin_api::Tier::Advanced)
    };
    let record = case.record.as_ref();
    let kept = |r: &Record| r.holder == Holder::Caller && !r.waiting && r.purpose_same;
    let live = |r: &Record| kept(r) && r.age != Age::PastSpan;
    match case.asked {
        // As the capability alone, and before the policy: it is in the view.
        Asked::Project(view) => {
            let c = Capability::ProjectsRead;
            if !case.declared[ADVANCED.len() + 3] {
                return Err(NotDeclared);
            }
            if !record.is_some_and(kept) {
                return Err(NoGrant);
            }
            if !matches!(view, InView::That(_)) {
                return Err(Project);
            }
            if !policy_allows(c) {
                return Err(Policy);
            }
            Ok(Expect {
                grant: true,
                scope: None,
                protected: false,
            })
        }
        // Only a plugin of GeppIO's own table can ask for it. No caller of this generator is one,
        // and no manifest that it makes could be read with it.
        Asked::Capability(Capability::ProgramsRun, _) => Err(NotDeclared),
        Asked::Capability(c, asked) => {
            let advanced = ADVANCED.contains(&c);
            let Some(index) = ADVANCED.iter().chain(&STANDARD).position(|a| *a == c) else {
                // A built-in capability: no grant, no scope.
                if asked.is_some() {
                    return Err(NoGrant);
                }
                if !policy_allows(c) {
                    return Err(Policy);
                }
                return Ok(Expect {
                    grant: false,
                    scope: None,
                    protected: false,
                });
            };
            if !case.declared[index] {
                return Err(NotDeclared);
            }
            if advanced && !case.advanced {
                return Err(Tier);
            }
            let counts = |r: &&Record| if advanced { live(r) } else { kept(r) };
            let r = record.filter(counts).ok_or(NoGrant)?;
            let effective = match c {
                Capability::BudgetMemory => Some(r.scope.ok_or(NoGrant)?.min(case.memory)),
                Capability::BudgetTime => Some(r.scope.ok_or(NoGrant)?.min(case.time)),
                _ if r.scope.is_some() => return Err(NoGrant),
                _ => None,
            };
            let scope = match (asked, effective) {
                (None, effective) => effective,
                (Some(a), Some(e)) if a <= e => Some(a),
                (Some(_), _) => return Err(NoGrant),
            };
            if !policy_allows(c) {
                return Err(Policy);
            }
            Ok(Expect {
                grant: true,
                scope,
                protected: false,
            })
        }
        Asked::Edge(n) => {
            if n >= 3 || !case.consumed[n] {
                return Err(NotDeclared);
            }
            let installed = case.provider == Presence::Installed;
            let counts = installed
                && record.is_some_and(|r| {
                    live(r)
                        && r.provider_current
                        && (!case.exposed[n]
                            || (r.exposure_same && !(r.approved_protected && !case.protected[n])))
                });
            if !counts {
                return Err(NoGrant);
            }
            if !case.exposed[n] {
                return Err(NotDeclared);
            }
            if case.without_edges {
                return Err(Policy);
            }
            Ok(Expect {
                grant: true,
                scope: None,
                protected: case.protected[n],
            })
        }
        Asked::Emit(n) => {
            // Only its own event: `reader.changed`, when it exposes it.
            if n == 0 && case.exposes_own[0] {
                Ok(Expect {
                    grant: false,
                    scope: None,
                    protected: false,
                })
            } else {
                Err(NotDeclared)
            }
        }
    }
}

/// What the generator's choices build: the caller's manifest, the provider's, the store.
struct Built {
    caller: crate::identity::Installation,
    manifest: Manifest,
    provider_installation: crate::identity::Installation,
    provider_manifest: Manifest,
    store: GrantStore,
    need: Need,
    policy: Policy,
    now: crate::time::Time,
}

fn caller_manifest(case: &Case, purpose: &str) -> Manifest {
    let mut capabilities = Vec::new();
    if case.declared[0] {
        capabilities.push(memory(case.memory, purpose));
    }
    if case.declared[1] {
        capabilities.push(
            json!({"name": "budget.time", "scope": {"eventMs": case.time},
            "purpose": {"en": purpose}}),
        );
    }
    if case.declared[2] {
        capabilities.push(persistent(purpose));
    }
    let standard = ["ui.widget", "ui.panel", "status.item", "projects.read"];
    for (n, name) in standard.iter().enumerate() {
        if case.declared[ADVANCED.len() + n] {
            capabilities.push(declaration(name, purpose));
        }
    }
    let mut exposes = Vec::new();
    if case.exposes_own[0] {
        exposes.push(exposure(
            "event",
            "reader.changed",
            1,
            false,
            "Tells of reads.",
        ));
    }
    if case.exposes_own[1] {
        exposes.push(exposure("service", "reader.list", 1, false, "Lists reads."));
    }
    let consumes: Vec<Value> = (0..3)
        .filter(|n| case.consumed[*n])
        .map(|n| {
            let k = endpoint(n);
            consumption(STORE, kind_name(k.kind), k.name.as_str(), 1, purpose)
        })
        .collect();
    sharing_interface(
        READER,
        Value::Array(capabilities),
        Value::Array(exposes),
        Value::Array(consumes),
    )
}

fn provider_manifest(case: &Case, purpose: &str) -> Manifest {
    let exposes: Vec<Value> = (0..3)
        .filter(|n| case.exposed[*n])
        .map(|n| {
            let k = endpoint(n);
            exposure(
                kind_name(k.kind),
                k.name.as_str(),
                1,
                case.protected[n],
                purpose,
            )
        })
        .collect();
    manifest(STORE, json!([]), Value::Array(exposes), json!([]))
}

fn build(case: &Case) -> Built {
    let caller = installation(READER, 1);
    let mut manifest = caller_manifest(case, PURPOSE);
    if case.forged_manifest {
        manifest = crate::fixtures::manifest(OTHER, json!([]), json!([]), json!([]));
    }
    let current = installation(STORE, 2);
    let (provider_installation, provider_manifest) = match case.provider {
        Presence::Installed | Presence::Absent => {
            (current.clone(), provider_manifest(case, EXPOSED))
        }
        Presence::OtherPlugin => (installation(OTHER, 2), provider_manifest(case, EXPOSED)),
        Presence::ForgedManifest => (
            current.clone(),
            crate::fixtures::manifest(OTHER, json!([]), json!([]), json!([])),
        ),
    };
    let now = t(5 * ADVANCED_UNUSED);
    let mut grants = Vec::new();
    if let Some(r) = &case.record {
        let holder = match r.holder {
            Holder::Caller => caller.clone(),
            Holder::OtherInstallation => installation(READER, 9),
            Holder::OtherPlugin => installation(OTHER, 1),
        };
        let (subject, span) = match case.asked {
            // Past the longest span there is, a standard grant still counts.
            Asked::Capability(c, _) if STANDARD.contains(&c) => {
                (Subject::Capability(c), SENSITIVE_UNUSED)
            }
            Asked::Project(_) => (
                Subject::Capability(Capability::ProjectsRead),
                SENSITIVE_UNUSED,
            ),
            Asked::Capability(c, _) => (Subject::Capability(c), ADVANCED_UNUSED),
            Asked::Edge(n) | Asked::Emit(n) => {
                let provider = if r.provider_current {
                    current.clone()
                } else {
                    installation(STORE, 8)
                };
                (
                    Subject::Edge(Edge {
                        provider,
                        key: endpoint(n),
                    }),
                    SENSITIVE_UNUSED,
                )
            }
        };
        let used = match r.age {
            Age::Fresh => now,
            Age::AtSpan => crate::time::Time::from_millis(now.millis() - span),
            Age::PastSpan => crate::time::Time::from_millis(now.millis() - span - 1),
        };
        let scope: Option<Scope> = match (case.asked, r.scope) {
            (Asked::Capability(Capability::BudgetTime, _), Some(ms)) => Some(time_scope(ms)),
            (_, Some(mib)) => Some(memory_scope(mib)),
            (_, None) => None,
        };
        let is_edge = matches!(subject, Subject::Edge(_));
        grants.push(Grant {
            id: GrantId::UNSET,
            holder,
            subject,
            scope,
            thing: None,
            purpose: text(if r.purpose_same { PURPOSE } else { CHANGED }),
            exposure: is_edge.then(|| text(if r.exposure_same { EXPOSED } else { CHANGED })),
            protected: is_edge && r.approved_protected,
            lifetime: r.lifetime,
            source: Source::Person,
            given: used,
            used,
            noted: used,
            waiting: r.waiting,
        });
    }
    let advanced: BTreeSet<_> = case.advanced.then(|| caller.clone()).into_iter().collect();
    let need = match case.asked {
        Asked::Capability(capability, scope) => Need::Capability {
            capability,
            scope: scope.map(|v| match capability {
                Capability::BudgetTime => time_scope(v),
                _ => memory_scope(v),
            }),
        },
        Asked::Edge(n) => Need::Edge {
            provider: plugin(STORE),
            key: endpoint(n),
        },
        Asked::Emit(n) => Need::Emit {
            key: if n == 2 { endpoint(2) } else { own(n) },
        },
        Asked::Project(_) => Need::Project {
            capability: Capability::ProjectsRead,
            project: ProjectKey::from_bytes([1; 16]),
        },
    };
    let mut policy = Policy::open();
    if let Some(c) = case.deny {
        policy = policy.denying(c);
    }
    if case.without_advanced {
        policy = policy.without_advanced();
    }
    if case.without_edges {
        policy = policy.without_edges();
    }
    Built {
        caller,
        manifest,
        provider_installation,
        provider_manifest,
        store: GrantStore::restore(advanced, grants),
        need,
        policy,
        now,
    }
}

fn observed(decision: Result<&Allowed, DenyReason>) -> Result<Expect, DenyReason> {
    decision.map(|allowed| Expect {
        grant: allowed.grant().is_some(),
        scope: allowed.scope().map(|scope| match scope.view() {
            ScopeView::Memory(n) | ScopeView::Time(n) => n,
            other => panic!("a scope of another kind: {other:?}"),
        }),
        protected: allowed.protected(),
    })
}

#[test]
fn decisions_match_an_independent_oracle_reason_included() {
    let mut allowed = 0;
    // Of the interface's capabilities, without the advanced mode and with an old grant.
    let (mut without_mode, mut unused) = (0, 0);
    let mut reasons = BTreeSet::new();
    for seed in 0..4_000u64 {
        let mut rng = Lcg(seed);
        let case = generate(&mut rng);
        let expected = predict(&case);
        let mut b = build(&case);
        let provider = (case.provider != Presence::Absent).then_some(Provider {
            installation: &b.provider_installation,
            manifest: &b.provider_manifest,
        });
        let seen = |n: u8, trusted: bool| SeenProject {
            key: ProjectKey::from_bytes([n; 16]),
            name: String::from("Notes"),
            trusted,
        };
        let project = match case.asked {
            Asked::Project(InView::Another) => Some(seen(2, true)),
            Asked::Project(InView::That(trusted)) => Some(seen(1, trusted)),
            _ => None,
        };
        let question = Question {
            caller: &b.caller,
            manifest: &b.manifest,
            need: &b.need,
            provider,
            project: project.as_ref(),
        };
        let conditions = Conditions {
            policy: &b.policy,
            now: b.now,
        };
        let decision = decide(&b.store, &question, &conditions);
        let got = match &decision {
            Decision::Allowed(a) => observed(Ok(a)),
            Decision::Denied(reason) => Err(*reason),
        };
        assert_eq!(got, expected, "seed {seed}: {case:?}");
        let permit = authorize(&mut b.store, &question, &conditions);
        assert_eq!(
            observed(permit.as_ref().map(Permit::allowed).map_err(|r| *r)),
            expected,
            "seed {seed}: authorize"
        );
        match &expected {
            Ok(_) => {
                allowed += 1;
                let standard =
                    matches!(case.asked, Asked::Capability(c, _) if STANDARD.contains(&c));
                let old = |r: &Record| r.age == Age::PastSpan;
                without_mode += usize::from(standard && !case.advanced);
                unused += usize::from(standard && case.record.as_ref().is_some_and(old));
            }
            Err(reason) => {
                reasons.insert(format!("{reason:?}"));
            }
        }
        // A grant for once allowed exactly one request.
        let once = case
            .record
            .as_ref()
            .is_some_and(|r| r.lifetime == Lifetime::Once);
        if expected.is_ok_and(|e| e.grant) && once {
            assert_eq!(
                authorize(&mut b.store, &question, &conditions).map(|_| ()),
                Err(DenyReason::NoGrant),
                "seed {seed}: spent"
            );
        }
    }
    assert!(
        allowed > 200,
        "the generator reaches allowed answers: {allowed}"
    );
    assert!(
        without_mode > 0 && unused > 0,
        "and those of the interface: {without_mode}, {unused}"
    );
    let every: BTreeSet<String> = ["NotDeclared", "Tier", "NoGrant", "Project", "Policy"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    assert_eq!(reasons, every, "every reason that this generator can reach");
}
