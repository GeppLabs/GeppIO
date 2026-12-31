//! What the interface is told without asking: how each plugin stands (`broker/mark.rs`), and whether
//! what changed is for now ([`Broker::tells_interface`]) or waits, merged, for what comes with it.

use geppio_plugin_api::Capability;
use geppio_plugin_api::protocol::SourceValue;

use super::desk::*;
use super::*;
use crate::broker::{EndCause, FAILURES, IDLE_MS, InterfaceChange, Placement, Run, Standing};
use crate::grant::Subject;

const SHOWN: Placement = Placement::Shown;
const HIDDEN: Placement = Placement::Hidden;
const UNTIL_REVOKED: Lifetime = Lifetime::UntilRevoked;

fn standing(desk: &Desk) -> Option<Standing> {
    let mut all = desk.broker.standings();
    all.find_map(|(of, standing)| (of == desk.agents).then_some(standing))
}

fn revoke(desk: &mut Desk, kind: Capability) {
    let subject = Subject::Capability(kind);
    desk.broker.revoke(desk.agents, &subject, now()).unwrap();
}

/// A widget is drawn, or its reason not to be, by this alone: a control or a permission that it did
/// not say would leave the window with what is no longer true.
#[test]
fn standing_moves_with_each_control_and_each_permission() {
    type Step = fn(&mut Desk);
    let steps: [(&str, Step, Run, bool); 13] = [
        ("installed and allowed", |_| {}, Run::Enabled, true),
        (
            "the widget is taken back",
            |desk| revoke(desk, Capability::Widget),
            Run::Enabled,
            false,
        ),
        (
            "the panel is no widget",
            |desk| desk.allow(desk.agents, Capability::Panel, UNTIL_REVOKED, now()),
            Run::Enabled,
            false,
        ),
        (
            "given again",
            |desk| desk.allow(desk.agents, Capability::Widget, UNTIL_REVOKED, now()),
            Run::Enabled,
            true,
        ),
        (
            "the application refuses widgets",
            |desk| {
                let refusing = Policy::open().denying(Capability::Widget);
                desk.broker.set_policy(refusing, now());
            },
            Run::Enabled,
            false,
        ),
        (
            "the application refuses surfaces",
            |desk| {
                let refusing = Policy::open().denying(Capability::Surface);
                desk.broker.set_policy(refusing, now());
            },
            Run::Enabled,
            false,
        ),
        (
            "it allows them again",
            |desk| desk.broker.set_policy(Policy::open(), now()),
            Run::Enabled,
            true,
        ),
        (
            "paused",
            |desk| desk.broker.pause(desk.agents, now()).unwrap(),
            Run::Paused,
            true,
        ),
        (
            "disabled",
            |desk| desk.broker.disable(desk.agents, now()).unwrap(),
            Run::Disabled,
            true,
        ),
        (
            "allowed to run",
            |desk| desk.broker.resume(desk.agents).unwrap(),
            Run::Enabled,
            true,
        ),
        (
            "suspended by its failures",
            |desk| {
                for _ in 0..FAILURES {
                    let guest = Guest::start(&mut desk.broker, desk.agents);
                    guest.raw(&mut desk.broker, "{}");
                }
            },
            Run::Suspended,
            true,
        ),
        (
            "allowed once",
            |desk| {
                desk.broker.resume(desk.agents).unwrap();
                revoke(desk, Capability::Widget);
                desk.allow(desk.agents, Capability::Widget, Lifetime::Once, now());
            },
            Run::Enabled,
            true,
        ),
        (
            "that once is over",
            |desk| {
                desk.place("conversation", SHOWN, now());
                let guest = Guest::start(&mut desk.broker, desk.agents);
                desk.takes(&guest, now());
                desk.broker.tick(now());
            },
            Run::Enabled,
            false,
        ),
    ];
    let mut desk = Desk::new();
    let edition = desk.broker.edition(desk.agents).unwrap();
    for (name, step, run, widgets) in steps {
        step(&mut desk);
        let expected = Standing {
            edition,
            run,
            widgets,
        };
        assert_eq!(standing(&desk), Some(expected), "{name}");
    }
    desk.update((&["conversation"], &[]));
    let updated = standing(&desk).unwrap();
    assert_ne!(updated.edition, edition);
    desk.broker
        .uninstall(desk.agents, DataChoice::Keep, now())
        .unwrap();
    assert_eq!(standing(&desk), None);
}

/// The interface keeps it, so nothing that a plugin draws, sets or asks for moves it, nor a slow end.
#[test]
fn what_a_plugin_does_moves_no_standing() {
    let mut desk = Desk::new();
    let before = standing(&desk);
    let mut guest = desk.drawn();
    for call in [
        draw("agents", "new"),
        values(&[("count", Some("1"))]),
        show("conversation"),
    ] {
        let _ = desk.ask(&mut guest, call, now());
    }
    desk.broker.end(guest.id, EndCause::Slow, now());
    desk.broker.tick(at(IDLE_MS));
    assert_eq!(standing(&desk), before);
}

/// Out of view a plugin may draw as often as it likes: the window is not wanted for any of it, and
/// is handed none of it when it comes for something else. What it drew and set waits as it always
/// did, the last tree of each surface and the last value of each field, and comes whole as the
/// surface is in view again.
#[test]
fn what_is_drawn_out_of_view_waits_merged_and_comes_in_one_report() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    desk.place("agents", HIDDEN, now());
    desk.takes(&guest, now());
    assert!(!desk.broker.tells_interface());
    // At the pace of the pump's turns, not faster than a plugin may ask.
    let last = at(199_000);
    for turn in 0..200 {
        let (note, moment) = (format!("{turn}"), at(turn * 1_000));
        assert!(desk.ask(&mut guest, draw("agents", &note), moment).is_ok());
        let set = values(&[("count", Some(&note)), ("last", Some("x"))]);
        assert!(desk.ask(&mut guest, set, moment).is_ok());
        assert!(!desk.broker.tells_interface(), "{turn}");
        assert_eq!(desk.changes(moment), [], "{turn}");
    }
    desk.place("agents", SHOWN, last);
    assert!(desk.broker.tells_interface());
    let changes = desk.changes(last);
    assert_eq!(names(&changes), ["tree agents", "values agents"]);
    let [
        InterfaceChange::Tree { tree: drawn, .. },
        InterfaceChange::Values { values: set, .. },
    ] = changes.as_slice()
    else {
        panic!("not a tree and its values: {changes:?}");
    };
    assert_eq!(**drawn, tree(board("199", 0)));
    let texts = set.values().map(|value| match value {
        Some(SourceValue::Text(text)) => &**text.raw(),
        other => panic!("{other:?}"),
    });
    assert_eq!(texts.collect::<Vec<_>>(), ["199", "x"]);
    assert!(!desk.broker.tells_interface(), "taken");
}

/// That content is over is told at once, in view or not: the interface lets go of it then, and shows
/// nothing of another edition.
#[test]
fn what_is_over_is_told_though_nothing_is_in_view() {
    type End = fn(&mut Desk);
    let ends: [(&str, End, &[&str]); 5] = [
        (
            "stopped",
            |desk| desk.broker.stop(desk.agents, now()).unwrap(),
            &["cleared"],
        ),
        (
            "updated",
            |desk| desk.update((&["conversation"], &["agents"])),
            &["cleared"],
        ),
        (
            "uninstalled",
            |desk| {
                let gone = desk.broker.uninstall(desk.agents, DataChoice::Keep, now());
                gone.unwrap();
            },
            &["cleared"],
        ),
        (
            "the panel is taken back",
            |desk| revoke(desk, Capability::Panel),
            &["closed agents"],
        ),
        (
            "the status item is taken back",
            |desk| revoke(desk, Capability::StatusItem),
            &["closed status"],
        ),
    ];
    for (name, end, told) in ends {
        let mut desk = Desk::new();
        desk.drawn();
        desk.place("agents", HIDDEN, now());
        assert!(!desk.broker.tells_interface(), "{name}");
        end(&mut desk);
        assert!(desk.broker.tells_interface(), "{name}");
        assert_eq!(names(&desk.changes(now())), told, "{name}");
        assert!(!desk.broker.tells_interface(), "{name}");
    }
}

/// What a plugin asks for because of an act is for the person who did it. Its status item is no
/// reason to hand over what it sets with every area hidden: nothing shows one yet.
#[test]
fn what_an_act_asked_for_tells_at_once_and_a_status_item_nothing() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    desk.place("conversation", HIDDEN, now());
    desk.does("agents", click("send"), now());
    desk.takes(&guest, now());
    // What it draws in a hidden surface waits for the surface to be asked for.
    for (call, tells) in [
        (draw("conversation", ""), false),
        (show("conversation"), true),
        (focus("agents", "send"), true),
    ] {
        assert!(desk.ask(&mut guest, call.clone(), now()).is_ok());
        assert_eq!(desk.broker.tells_interface(), tells, "{call:?}");
        if tells {
            desk.changes(now());
            assert!(!desk.broker.tells_interface(), "{call:?}");
        }
    }
    desk.place("agents", HIDDEN, now());
    desk.takes(&guest, now());
    let set = values(&[("count", Some("1"))]);
    assert!(desk.ask(&mut guest, set, now()).is_ok());
    assert!(!desk.broker.tells_interface());
    assert_eq!(desk.changes(now()), []);
    desk.place("agents", SHOWN, now());
    assert_eq!(names(&desk.changes(now())), ["values agents"]);
}

/// While the application refuses surfaces nothing of a plugin is on screen, and what it set before
/// asks for nobody. It comes back with them.
#[test]
fn what_was_set_tells_nothing_while_surfaces_are_refused() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    let set = values(&[("count", Some("1"))]);
    assert!(desk.ask(&mut guest, set, now()).is_ok());
    let refusing = Policy::open().denying(Capability::Surface);
    desk.broker.set_policy(refusing, now());
    assert!(desk.broker.tells_interface(), "the panel closed");
    let told = desk.changes(now());
    assert!(
        !names(&told).contains(&"values agents".to_owned()),
        "{told:?}"
    );
    assert!(!desk.broker.tells_interface());
    desk.broker.set_policy(Policy::open(), now());
    assert!(!desk.broker.tells_interface(), "nothing is in view");
    desk.place("agents", SHOWN, now());
    assert_eq!(names(&desk.changes(now())), ["values agents"]);
}
