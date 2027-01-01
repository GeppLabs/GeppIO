//! Who may have a surface: the hosting app allows surfaces or not, the person allows a plugin
//! each kind of them, and a surface that is no longer allowed closes.

use std::collections::BTreeSet;

use geppio_plugin_api::protocol::{DenyReason, InvalidReason, ReplyError};
use geppio_plugin_api::{Capability, Pointer};

use super::desk::*;
use super::*;
use crate::HostError;
use crate::broker::held::Drawing;
use crate::broker::{IDLE_MS, InterfaceChange, Placement, RESTART_WAITS_MS};
use crate::grant::Subject;

const SHOWN: Placement = Placement::Shown;
const HIDDEN: Placement = Placement::Hidden;
const CLOSED: Placement = Placement::Closed;

type Answer = Result<Value, ReplyError>;

fn done() -> Answer {
    Ok(json!(null))
}

fn denied(reason: DenyReason) -> Answer {
    Err(ReplyError::Denied(reason))
}

/// The person takes back the capability `kind`.
fn revoke(desk: &mut Desk, kind: Capability) {
    let subject = Subject::Capability(kind);
    desk.broker.revoke(desk.agents, &subject, now()).unwrap();
}

fn try_place(desk: &mut Desk, name: &str, placement: Placement) -> Result<(), HostError> {
    desk.broker
        .place(desk.agents, &surface(name), placement, now())
}

#[test]
fn a_surface_opens_only_where_its_plugin_may_have_one() {
    let mut desk = Desk::new();
    let absent = Err(HostError::NotDeclared);
    for name in ["notes", "status"] {
        assert_eq!(try_place(&mut desk, name, SHOWN), absent, "{name}");
        assert_eq!(try_place(&mut desk, name, CLOSED), absent, "{name}");
    }
    let nobody = InstallationId::from_bytes([99; 16]);
    let of_nobody = desk.broker.place(nobody, &surface("agents"), SHOWN, now());
    assert_eq!(of_nobody, Err(HostError::Unknown));

    // The person allowed the widget and not the panel.
    revoke(&mut desk, Capability::Panel);
    for placement in [SHOWN, HIDDEN] {
        let refused = try_place(&mut desk, "agents", placement);
        assert_eq!(refused, Err(HostError::NoGrant));
    }
    assert_eq!(try_place(&mut desk, "conversation", HIDDEN), Ok(()));
    // Closing is always taken.
    assert_eq!(try_place(&mut desk, "agents", CLOSED), Ok(()));

    // The hosting app refuses that kind, or surfaces at all, whatever the person allowed.
    for refused in [Capability::Widget, Capability::Surface] {
        let mut desk = Desk::new();
        let policy = Policy::open().denying(refused);
        desk.broker.set_policy(policy, now());
        let placed = try_place(&mut desk, "conversation", SHOWN);
        assert_eq!(placed, Err(HostError::Policy), "{refused:?}");
        assert_eq!(desk.broker.instance_of(desk.agents), None);
    }
}

/// `ui.surface`, which every plugin holds, opens no kind of surface.
#[test]
fn each_kind_needs_its_own_permission() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    desk.place("conversation", SHOWN, now());
    desk.takes(&guest, now());
    revoke(&mut desk, Capability::Panel);
    let left = told("agents", visible(false), 0);
    let refused = desk.ask_past(&mut guest, draw("agents", "x"), now());
    assert_eq!(refused, (vec![left], denied(DenyReason::NoGrant)));
    for call in [focus("agents", "send"), show("agents")] {
        let refused = desk.ask(&mut guest, call, now());
        assert_eq!(refused, denied(DenyReason::NoGrant));
    }
    // The widget goes on, and the values, which are of no surface.
    for call in [draw("conversation", "x"), values(&[("a", Some("x"))])] {
        assert_eq!(desk.ask(&mut guest, call, now()), done());
    }
    let changes = names(&desk.changes(now()));
    assert_eq!(
        changes,
        ["closed agents", "tree conversation", "values agents"]
    );
}

/// A tree that may not be drawn is not read: neither the answer nor the plugin's log says what is
/// wrong in it.
#[test]
fn a_tree_that_may_not_be_drawn_is_not_read() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let faulty = json!({"kind": "canvas"});
    let invalid = |at: Pointer| {
        Err(ReplyError::Invalid {
            reason: InvalidReason::Params,
            field: Some(at),
        })
    };
    let lines = |desk: &Desk| desk.broker.log(desk.agents).count();
    let mut draws = |desk: &mut Desk, name: &str| desk.draw_as_written(&mut guest, name, &faulty);
    let absent = invalid(Pointer::root().key("surface"));
    assert_eq!(draws(&mut desk, "status"), absent);
    let closed = Err(ReplyError::Unavailable);
    assert_eq!(draws(&mut desk, "conversation"), closed);
    revoke(&mut desk, Capability::Widget);
    let refused = denied(DenyReason::NoGrant);
    assert_eq!(draws(&mut desk, "conversation"), refused);
    assert_eq!(lines(&desk), 0);
    let fault = invalid(Pointer::root().key("tree").key("kind"));
    assert_eq!(draws(&mut desk, "agents"), fault);
    assert_eq!(lines(&desk), 1);
}

/// Whoever changes what a surface holds shows the permit again: one of another kind, or of no
/// kind, changes nothing.
#[test]
fn a_permit_of_another_kind_changes_nothing() {
    let mut desk = Desk::new();
    let guest = desk.drawn();
    let refused = Err(ReplyError::Denied(DenyReason::NotDeclared));
    let permit = |desk: &mut Desk, kind: Capability| {
        let permit = desk.broker.permit_for(desk.agents, kind, now());
        permit.unwrap()
    };
    for kind in [Capability::Widget, Capability::Surface] {
        let permit = permit(&mut desk, kind);
        let drawing = Drawing {
            tree: tree(board("x", 0)),
            bytes: 1,
            run: guest.id,
        };
        let (panel, surfaces) = (surface("agents"), &mut desk.broker.surfaces);
        let answer = surfaces.render(permit, &panel, drawing, now().monotonic);
        assert_eq!(answer, refused, "{kind:?}");
    }
    let permit = permit(&mut desk, Capability::Panel);
    let MethodCall::UiValues { source, values } = values(&[("a", Some("x"))]) else {
        panic!("not values");
    };
    let answer = desk.broker.surfaces.set(permit, &source, values);
    assert_eq!(answer, refused);
    assert_eq!(desk.changes(now()), []);
}

/// Nor is it told of the act once it may have the status item.
#[test]
fn an_act_without_the_permission_starts_nothing() {
    let mut desk = Desk::new();
    revoke(&mut desk, Capability::StatusItem);
    desk.does("status", item(), now());
    assert_eq!(desk.broker.instance_of(desk.agents), None);
    let kind = Capability::StatusItem;
    desk.allow(desk.agents, kind, Lifetime::UntilRevoked, now());
    let guest = Guest::start(&mut desk.broker, desk.agents);
    assert_eq!(desk.takes(&guest, now()), []);
}

/// What the person did on the status item waits only as long as the plugin may have it: allowed
/// again it is told nothing of that, nor does it start a run.
#[test]
fn an_act_on_a_status_item_goes_with_its_permission() {
    type Change = fn(&mut Desk);
    let changes: [(&str, Change); 2] = [
        ("the hosting app", |desk| {
            let refusing = Policy::open().denying(Capability::StatusItem);
            desk.broker.set_policy(refusing, now());
            desk.broker.set_policy(Policy::open(), now());
        }),
        ("the person", |desk| {
            revoke(desk, Capability::StatusItem);
            let kind = Capability::StatusItem;
            desk.allow(desk.agents, kind, Lifetime::UntilRevoked, now());
        }),
    ];
    for (who, change) in changes {
        let mut desk = Desk::new();
        let guest = desk.in_view();
        desk.does("status", item(), now());
        change(&mut desk);
        assert_eq!(desk.takes(&guest, now()), [], "{who}");
        // One that an instance ended without taking.
        let mut desk = Desk::new();
        desk.does("status", item(), now());
        let guest = Guest::start(&mut desk.broker, desk.agents);
        guest.raw(&mut desk.broker, "{}");
        change(&mut desk);
        desk.broker.tick(at(RESTART_WAITS_MS[0]));
        assert_eq!(desk.broker.instance_of(desk.agents), None, "{who}");
    }
}

/// Who may have a surface is looked at as that changes. With nothing changed a tick asks nothing,
/// or the host would decide about every surface of every plugin all the time.
#[test]
fn a_tick_decides_nothing_again_while_nothing_changed() {
    let mut desk = Desk::new();
    desk.drawn();
    let before = desk.broker.work.get();
    for ms in [0, 1_000] {
        desk.broker.tick(at(ms));
    }
    assert_eq!(desk.broker.work.get(), before);
}

/// The surfaces of that kind close at once, the plugin is told that they left the view, and what
/// the person did there is told no more. Allowed again, the interface places them anew.
#[test]
fn a_permission_that_ends_closes_its_surfaces() {
    let mut desk = Desk::new();
    let guest = desk.drawn();
    desk.place("conversation", SHOWN, now());
    desk.takes(&guest, now());
    desk.does("agents", click("send"), now());
    desk.does("conversation", click("send"), now());
    desk.does("status", item(), now());
    revoke(&mut desk, Capability::Panel);
    revoke(&mut desk, Capability::StatusItem);
    assert_eq!(
        names(&desk.changes(now())),
        ["closed agents", "closed status"]
    );
    // An act on a surface that closed, or on a status item it may not have, does nothing.
    desk.does("agents", click("send"), now());
    desk.does("status", item(), now());
    assert_eq!(
        desk.takes(&guest, now()),
        [
            told("conversation", click("send"), 0),
            told("agents", visible(false), 0),
        ]
    );
    for kind in [Capability::Panel, Capability::StatusItem] {
        desk.allow(desk.agents, kind, Lifetime::UntilRevoked, now());
    }
    desk.does("agents", click("send"), now());
    assert_eq!(desk.takes(&guest, now()), [], "it is not open");
    desk.place("agents", SHOWN, now());
    desk.does("status", item(), now());
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", visible(true), 0), told("status", item(), 0),]
    );
}

/// The interface still shows what the plugin drew there until it hears that the surface closed, and
/// what it said until then is about that: only its answer lets the surface open again, or it would
/// show what the host forgot.
#[test]
fn a_surface_the_host_closed_opens_again_once_the_interface_answers() {
    let mut desk = Desk::new();
    desk.drawn();
    let again = |desk: &mut Desk| {
        revoke(desk, Capability::Panel);
        let kind = Capability::Panel;
        desk.allow(desk.agents, kind, Lifetime::UntilRevoked, now());
    };
    let closing = Err(HostError::Closing);
    again(&mut desk);
    assert_eq!(try_place(&mut desk, "agents", SHOWN), closing);
    // Taken, and not read yet: what the interface says comes from before.
    let taken = desk.broker.interface_changes(now());
    assert_eq!(names(&taken), ["closed agents"]);
    for placement in [SHOWN, HIDDEN] {
        assert_eq!(try_place(&mut desk, "agents", placement), closing);
    }
    assert_eq!(desk.broker.interface_changes(now()), [], "told once");
    assert_eq!(try_place(&mut desk, "agents", CLOSED), Ok(()));
    assert_eq!(try_place(&mut desk, "agents", SHOWN), Ok(()));
    // One that the interface closed itself before it heard is no answer: it answers then.
    again(&mut desk);
    assert_eq!(try_place(&mut desk, "agents", CLOSED), Ok(()));
    assert_eq!(try_place(&mut desk, "agents", SHOWN), closing);
    assert_eq!(names(&desk.changes(now())), ["closed agents"]);
    assert_eq!(try_place(&mut desk, "agents", SHOWN), Ok(()));
}

/// The interface answers for a panel that the new manifest has no more, too; after that it is as any
/// other name that the manifest does not have.
#[test]
fn a_surface_that_an_update_took_away_is_answered_for() {
    let mut desk = Desk::new();
    desk.in_view();
    desk.update((&["conversation"], &[]));
    let taken = desk.broker.interface_changes(now());
    assert_eq!(names(&taken), ["cleared", "closed agents"]);
    assert_eq!(try_place(&mut desk, "agents", CLOSED), Ok(()));
    let absent = Err(HostError::NotDeclared);
    assert_eq!(try_place(&mut desk, "agents", CLOSED), absent);
}

/// An update may give the name of a panel to the status item, and the other way round: what closed is
/// told by its kind too, so the interface takes away that one and keeps the other.
#[test]
fn a_closing_says_which_kind_closed() {
    let mut desk = Desk::new();
    desk.drawn();
    let closed = |changes: &[InterfaceChange]| -> Vec<(String, Capability)> {
        let closed = changes.iter().filter_map(|change| match change {
            InterfaceChange::Closed { surface, kind, .. } => {
                Some((surface.as_str().to_owned(), *kind))
            }
            _ => None,
        });
        closed.collect()
    };
    let widget: (&[&str], &[&str]) = (&["conversation"], &[]);
    let item_agents = drawing_with(AGENTS, widget, "agents", (json!([]), json!([])));
    desk.update_to(item_agents);
    // The status items of the new version, as the interface shows them: it takes away those that
    // are told as closed.
    let mut bar = BTreeSet::from(["agents".to_owned()]);
    let changes = desk.changes(now());
    for (name, kind) in closed(&changes) {
        if kind == Capability::StatusItem {
            bar.remove(&name);
        }
    }
    let panel = ("agents".to_owned(), Capability::Panel);
    let status = ("status".to_owned(), Capability::StatusItem);
    assert_eq!(closed(&changes), [panel, status]);
    assert_eq!(bar.len(), 1, "the status item stays");
    desk.does("agents", item(), now());
    let guest = Guest::start(&mut desk.broker, desk.agents);
    assert_eq!(desk.takes(&guest, now()), [told("agents", item(), 0)]);
    // Back again: nobody answers for the item that went, so the panel opens at once.
    desk.update((&["conversation"], &["agents"]));
    desk.gives_tables();
    let changes = desk.changes(now());
    let went = ("agents".to_owned(), Capability::StatusItem);
    assert_eq!(closed(&changes), [went]);
    assert_eq!(try_place(&mut desk, "agents", SHOWN), Ok(()));
}

/// A plugin that is uninstalled and installed again before the interface looks starts with nothing:
/// the interface is told that it went first, so it lets go of what it showed, whose permissions
/// ended. Until then it opens nothing: what it says is about what it had from the one that went.
#[test]
fn an_uninstall_is_told_though_the_plugin_is_there_again() {
    let mut desk = Desk::new();
    desk.drawn();
    let agents = desk.agents;
    desk.broker.stop(agents, now()).unwrap();
    let gone = desk.broker.uninstall(agents, DataChoice::Keep, now());
    gone.unwrap();
    let surfaces: (&[&str], &[&str]) = (&["conversation"], &["agents"]);
    let manifest = drawing(AGENTS, surfaces, json!([]), json!([]));
    let again = installation(AGENTS, 7);
    let installed = desk.broker.install(again, manifest, Vec::new(), now());
    installed.unwrap();
    desk.gives_tables();
    for kind in KINDS {
        desk.allow(agents, kind, Lifetime::UntilRevoked, now());
    }
    let closing = Err(HostError::Closing);
    for placement in [SHOWN, HIDDEN] {
        assert_eq!(try_place(&mut desk, "agents", placement), closing);
    }
    let edition = desk.broker.edition(agents);
    assert!(edition.is_some());
    let told = [None, edition].map(|edition| InterfaceChange::Cleared {
        installation: agents,
        edition,
    });
    assert_eq!(desk.changes(now()), told, "each once, in this order");
    assert_eq!(desk.changes(now()), []);
    assert_eq!(try_place(&mut desk, "agents", SHOWN), Ok(()));
    // One that does not come back is told once, though it changed just before.
    desk.update(surfaces);
    let gone = desk.broker.uninstall(agents, DataChoice::Keep, now());
    gone.unwrap();
    let [left, _] = told;
    assert_eq!(desk.changes(now()), [left]);
}

/// Nobody opens a status item, so the interface is told when its plugin may not have it any more,
/// whatever took it away: once, and not of one that came back before it heard.
#[test]
fn a_status_item_that_its_plugin_may_not_have_closes() {
    type Change = fn(&mut Desk);
    let refusing = |desk: &mut Desk, kind: Capability| {
        let policy = Policy::open().denying(kind);
        desk.broker.set_policy(policy, now());
    };
    let kind = Capability::StatusItem;
    let gives = |desk: &mut Desk| {
        let of = desk.agents;
        desk.allow(of, Capability::StatusItem, Lifetime::UntilRevoked, now());
    };
    let changes: [(&str, Change, Change); 3] = [
        (
            "the person",
            |desk| revoke(desk, Capability::StatusItem),
            gives,
        ),
        (
            "the hosting app",
            |desk| {
                let policy = Policy::open().denying(Capability::StatusItem);
                desk.broker.set_policy(policy, now());
            },
            |desk| desk.broker.set_policy(Policy::open(), now()),
        ),
        (
            "surfaces refused",
            |desk| {
                let policy = Policy::open().denying(Capability::Surface);
                desk.broker.set_policy(policy, now());
            },
            |desk| desk.broker.set_policy(Policy::open(), now()),
        ),
    ];
    for (who, takes, gives) in changes {
        let mut desk = Desk::new();
        for _ in 0..2 {
            takes(&mut desk);
            assert_eq!(names(&desk.changes(now())), ["closed status"], "{who}");
            desk.broker.tick(now());
            assert_eq!(desk.changes(now()), [], "{who}: once");
            gives(&mut desk);
            assert_eq!(desk.changes(now()), [], "{who}: allowed again");
        }
        takes(&mut desk);
        gives(&mut desk);
        assert_eq!(desk.changes(now()), [], "{who}: it came back");
    }
    // Allowed for once, it takes one click and closes at the next tick.
    let mut desk = Desk::new();
    desk.allow(desk.agents, kind, Lifetime::Once, now());
    desk.broker.tick(now());
    assert_eq!(desk.changes(now()), [], "not used yet");
    desk.does("status", item(), now());
    let guest = Guest::start(&mut desk.broker, desk.agents);
    assert_eq!(desk.takes(&guest, now()), [told("status", item(), 0)]);
    desk.broker.tick(now());
    assert_eq!(names(&desk.changes(now())), ["closed status"]);
    // An update leaves it as it is, and the interface is told only of the other edition.
    let mut desk = Desk::new();
    desk.update((&["conversation"], &["agents"]));
    assert_eq!(names(&desk.changes(now())), ["cleared"]);
    refusing(&mut desk, kind);
    desk.update((&["conversation"], &["agents"]));
    let both = ["cleared", "closed status"];
    assert_eq!(names(&desk.changes(now())), both);
}

/// A panel asked for and not open yet is none either.
#[test]
fn a_permission_that_ends_takes_what_the_plugin_asked_for() {
    let mut desk = Desk::new();
    desk.does("status", item(), now());
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    desk.takes(&guest, now());
    for call in [show("agents"), draw("agents", ""), focus("agents", "send")] {
        assert_eq!(desk.ask(&mut guest, call, now()), done());
    }
    revoke(&mut desk, Capability::Panel);
    assert!(!desk.broker.surfaces.asks(desk.agents));
    assert_eq!(desk.changes(now()), []);
}

/// A grant for once allows one thing: the plugin is told that its surface came into view, and
/// the surface closes at the next tick. The screens are not to offer it for an area.
#[test]
fn a_permission_for_once_lets_one_thing_through() {
    let mut desk = Desk::new();
    desk.allow(desk.agents, Capability::Panel, Lifetime::Once, now());
    desk.place("agents", SHOWN, now());
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", visible(true), 0)]
    );
    let refused = desk.ask(&mut guest, draw("agents", "x"), now());
    assert_eq!(refused, denied(DenyReason::NoGrant));
    desk.broker.tick(now());
    assert_eq!(names(&desk.changes(now())), ["closed agents"]);
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", visible(false), 0)]
    );
}

/// While the hosting app refuses surfaces no plugin has one, and nothing of what they drew stays.
/// What they set stays with the host, which tells it again once surfaces are allowed; then the
/// interface places them anew.
#[test]
fn a_policy_that_refuses_surfaces_closes_them_all() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    desk.place("conversation", HIDDEN, now());
    let set = values(&[("count", Some("1"))]);
    assert_eq!(desk.ask(&mut guest, set, now()), done());
    let given = desk.changes(now());
    assert_eq!(names(&given), ["values agents"]);
    // Another waits, which the interface has not heard of.
    let more = values(&[("note", Some("x"))]);
    assert_eq!(desk.ask(&mut guest, more, now()), done());
    desk.does("agents", click("send"), now());
    desk.does("status", item(), now());
    let refusing = Policy::open().denying(Capability::Surface);
    desk.broker.set_policy(refusing, now());
    assert_eq!(
        names(&desk.changes(now())),
        [
            "cleared",
            "closed agents",
            "closed conversation",
            "closed status"
        ]
    );
    // It is told that its surface left the view, and no more: what waited is dropped as it comes
    // to take it.
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", visible(false), 0)]
    );
    let refused = [
        draw("agents", ""),
        focus("agents", "send"),
        show("agents"),
        values(&[("count", Some("2"))]),
        append("count", 1, "2"),
    ];
    for call in refused {
        let answer = desk.ask(&mut guest, call, now());
        assert_eq!(answer, denied(DenyReason::Policy));
    }
    desk.does("agents", click("send"), now());
    desk.does("status", item(), now());
    assert_eq!(desk.takes(&guest, now()), []);
    // Each tick looks again, and has nothing more to say.
    desk.broker.tick(now());
    assert_eq!(desk.changes(now()), []);

    desk.broker.set_policy(Policy::open(), now());
    let MethodCall::UiValues { source, values } =
        values(&[("count", Some("1")), ("note", Some("x"))])
    else {
        panic!("not values");
    };
    let both = InterfaceChange::Values {
        installation: desk.agents,
        source,
        values,
    };
    assert_eq!(desk.changes(now()), [], "nothing shows them");
    assert_eq!(desk.takes(&guest, now()), [], "none is open");
    desk.place("agents", SHOWN, now());
    assert_eq!(desk.changes(now()), [both], "as the plugin left them");
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", visible(true), 0)]
    );
}

/// The interface has nothing to forget of a plugin that set nothing, or that it was not told of; and
/// what the person stops while surfaces are refused is over all the same.
#[test]
fn a_policy_that_refuses_surfaces_says_only_what_the_interface_has() {
    let refusing = || Policy::open().denying(Capability::Surface);
    let mut desk = Desk::new();
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    let set = values(&[("count", Some("1"))]);
    assert_eq!(desk.ask(&mut guest, set, now()), done());
    desk.broker.set_policy(refusing(), now());
    assert_eq!(names(&desk.changes(now())), ["closed status"]);
    desk.broker.stop(desk.agents, now()).unwrap();
    desk.changes(now());
    desk.broker.set_policy(Policy::open(), now());
    assert_eq!(desk.changes(now()), [], "nothing of a stopped one");
}

/// With no surface in view it sleeps as any other, and nothing starts it.
#[test]
fn a_plugin_that_lost_its_surfaces_sleeps() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    let refusing = Policy::open().denying(Capability::Surface);
    desk.broker.set_policy(refusing, now());
    desk.takes(&guest, now());
    for _ in 0..2 {
        desk.broker.tick(at(IDLE_MS));
        assert_eq!(desk.broker.instance_of(desk.agents), None);
    }
}
