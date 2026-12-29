//! A surface that the interface keeps in view and takes nothing in, as while the person arranges
//! what is on screen: a run that goes on is not touched by it, and nothing starts one before it is
//! shown again.

use super::desk::*;
use super::*;
use crate::Due;
use crate::broker::{EndCause, IDLE_MS, Placement, RESTART_WAITS_MS};

const SHOWN: Placement = Placement::Shown;
const HIDDEN: Placement = Placement::Hidden;
const KEPT: Placement = Placement::Kept;

fn running(desk: &Desk) -> Option<InstanceId> {
    desk.broker.instance_of(desk.agents)
}

fn typed_in(desk: &mut Desk, at: Now) {
    desk.does("agents", typed("a"), at);
}

#[test]
fn a_run_goes_on_in_a_surface_that_is_kept() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    desk.place("agents", KEPT, now());
    assert_eq!(desk.takes(&guest, now()), [], "it is in view as it was");
    desk.broker.tick(at(4 * IDLE_MS));
    assert_eq!(running(&desk), Some(guest.id), "nor does it sleep");
    let drawn = desk.ask(&mut guest, draw("agents", "new"), at(4 * IDLE_MS));
    assert_eq!(drawn, Ok(json!(null)));
    assert_eq!(names(&desk.changes(at(4 * IDLE_MS))), ["tree agents"]);
    typed_in(&mut desk, at(4 * IDLE_MS));
    let heard = desk.takes(&guest, at(4 * IDLE_MS));
    assert_eq!(heard, [told("agents", typed("a"), 0)]);
    desk.place("agents", SHOWN, at(4 * IDLE_MS));
    assert_eq!(desk.takes(&guest, at(4 * IDLE_MS)), []);
    assert_eq!(running(&desk), Some(guest.id));
}

/// However a run ended, and whatever else would start the next one: it starts as the surface is
/// shown again, and the wait after a failure holds then too.
#[test]
fn nothing_starts_in_a_surface_that_is_kept() {
    type Way = fn(&mut Desk, &Guest);
    let ways: [(&str, Way, u64); 3] = [
        (
            "ended",
            |desk, guest| desk.broker.end(guest.id, EndCause::Narrowed, now()),
            0,
        ),
        (
            "failed",
            |desk, guest| {
                guest.raw(&mut desk.broker, "{}");
            },
            RESTART_WAITS_MS[0],
        ),
        (
            "updated",
            |desk, _| {
                desk.update((&[], &["agents"]));
                desk.gives_tables();
            },
            0,
        ),
    ];
    for (way, ends, wait) in ways {
        let mut desk = Desk::new();
        let guest = desk.drawn();
        desk.place("agents", KEPT, now());
        ends(&mut desk, &guest);
        let later = at(2 * wait);
        desk.broker.tick(later);
        assert_eq!(running(&desk), None, "{way}");
        assert_eq!(desk.broker.next_due(later), Due::Never, "{way}");
        // Nor does what the person did there, which is lost.
        desk.changes(later);
        typed_in(&mut desk, later);
        desk.broker.tick(later);
        assert_eq!(running(&desk), None, "{way}: an act");
        desk.place("agents", SHOWN, later);
        desk.broker.tick(later);
        assert!(running(&desk).is_some(), "{way}: shown again");
        let next = Guest::start(&mut desk.broker, desk.agents);
        let first = told("agents", visible(true), 1);
        assert_eq!(desk.takes(&next, later), [first], "{way}");
    }
}

/// One that waits after a failure waits as long when its surface is shown again before that is over.
#[test]
fn the_wait_after_a_failure_goes_on_while_it_is_kept() {
    let mut desk = Desk::new();
    let guest = desk.drawn();
    guest.raw(&mut desk.broker, "{}");
    desk.place("agents", KEPT, now());
    desk.place("agents", SHOWN, now());
    desk.broker.tick(at(RESTART_WAITS_MS[0] - 1));
    assert_eq!(running(&desk), None);
    desk.broker.tick(at(RESTART_WAITS_MS[0]));
    assert!(running(&desk).is_some());
}

/// An act that an ended run did not take waits with the surface that it was done in, and does so when
/// that leaves the view meanwhile, as with a window that is minimised.
#[test]
fn an_act_that_waited_waits_on_while_its_surface_is_kept() {
    for places in [[KEPT].as_slice(), &[KEPT, HIDDEN]] {
        let mut desk = Desk::new();
        let guest = desk.drawn();
        typed_in(&mut desk, now());
        guest.raw(&mut desk.broker, "{}");
        for placement in places {
            desk.place("agents", *placement, now());
        }
        let later = at(RESTART_WAITS_MS[0]);
        desk.broker.tick(later);
        assert_eq!(running(&desk), None, "{places:?}");
        assert_eq!(desk.broker.next_due(later), Due::Never, "{places:?}");
        desk.place("agents", SHOWN, later);
        desk.broker.tick(later);
        assert!(running(&desk).is_some(), "{places:?}: shown again");
        let next = Guest::start(&mut desk.broker, desk.agents);
        let first = [
            told("agents", visible(true), 0),
            told("agents", typed("a"), 0),
        ];
        assert_eq!(desk.takes(&next, later), first, "{places:?}");
    }
}

/// One that sleeps and comes into view so stays asleep, and another surface of the same plugin
/// starts it as ever.
#[test]
fn a_kept_surface_holds_back_no_other() {
    let mut desk = Desk::new();
    let guest = desk.drawn();
    desk.place("agents", HIDDEN, now());
    desk.takes(&guest, now());
    desk.broker.tick(at(IDLE_MS));
    desk.place("agents", KEPT, at(IDLE_MS));
    desk.broker.tick(at(IDLE_MS));
    assert_eq!(running(&desk), None);
    desk.place("conversation", SHOWN, at(IDLE_MS));
    assert!(running(&desk).is_some());
}
