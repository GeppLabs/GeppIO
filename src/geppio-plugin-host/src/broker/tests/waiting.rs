//! The queue of what waits for one instance: the order its items leave in, and that each gives
//! back what it counted, whichever way it leaves.

use geppio_plugin_api::SurfaceName;

use super::desk::*;
use super::*;
use crate::broker::ITEM_BYTES;
use crate::broker::acts::Happened;
use crate::broker::instance::{Slice, Ticket};
use crate::broker::waiting::{Outbox, Waiting};
use crate::service::Wait;

fn request(n: u64) -> RequestId {
    RequestId::new(n).unwrap()
}

/// The answer to the request `n`.
fn answer(n: u64, bytes: usize) -> Waiting {
    Waiting::Answer {
        request: request(n),
        bytes: vec![b'x'; bytes],
        carried: Slice::default(),
    }
}

fn call(ticket: u64, weight: usize) -> Waiting {
    let ticket = Ticket(ticket);
    Waiting::Call { ticket, weight }
}

fn timer(name: &str) -> Waiting {
    let wait = Wait {
        after_ms: 1_000,
        every_ms: None,
    };
    Waiting::Timer(Name::parse(name).unwrap(), wait)
}

/// What an instance that has, or has not, `started` takes from `outbox`, in order.
fn taken(outbox: &mut Outbox, started: bool) -> Vec<String> {
    let items = std::iter::from_fn(|| outbox.take_next(started));
    items
        .map(|item| match item {
            Waiting::Init(_) => "init".to_owned(),
            Waiting::Answer { request, .. } => format!("answer {}", request.get()),
            Waiting::Cancel(_) => "cancel".to_owned(),
            Waiting::Call { ticket, .. } => format!("call {}", ticket.0),
            Waiting::Timer(name, _) => format!("timer {}", name.as_str()),
            Waiting::Happened(happened) => format!("{:?}", happened.what.kind()),
            Waiting::Projects => "projects".to_owned(),
        })
        .collect()
}

/// That the surface `agents` came into view.
fn shown() -> Waiting {
    let agents = SurfaceName::parse("agents").unwrap();
    Waiting::Happened(Box::new(Happened::visible(&agents, true)))
}

/// That the person clicked there.
fn clicked() -> Waiting {
    let (what, file) = (click("send"), Desk::new().file());
    let act = file.act(&what, 1, 0);
    let agents = surface("agents");
    Waiting::Happened(Box::new(Happened::act(agents, what, &act, now().monotonic)))
}

/// What the person did counts in a share of its own, and all else in the other: each gives back what
/// it counted where it did.
#[test]
fn an_act_and_all_else_count_apart() {
    let mut outbox = Outbox::default();
    let [one, two] = [clicked(), shown()].map(|item| item.cost());
    let places = [clicked(), shown(), clicked()].map(|item| outbox.push(item));
    let counts = |outbox: &Outbox| (outbox.acts_bytes(), outbox.bytes());
    assert_eq!(counts(&outbox), (2 * one, two));
    let left = [(one, two), (one, 0), (0, 0)];
    for (place, left) in places.into_iter().zip(left) {
        outbox.drop_at(place);
        assert_eq!(counts(&outbox), left);
    }
}

#[test]
fn what_leaves_gives_back_what_it_counted_whichever_way_it_leaves() {
    let mut outbox = Outbox::default();
    let [.., first, second, _] = [
        Waiting::Init(vec![b'x'; 10]),
        answer(1, 20),
        answer(2, 30),
        Waiting::Cancel(vec![b'x'; 40]),
        call(1, 50),
        call(2, 60),
        timer("tick"),
    ]
    .map(|item| outbox.push(item));
    let holds = |outbox: &Outbox, items: usize, texts: usize, answers: usize| {
        assert_eq!(outbox.iter().count(), items);
        assert_eq!(outbox.bytes(), texts + items * ITEM_BYTES);
        assert_eq!(outbox.answers(), answers);
    };
    holds(&outbox, 7, 214, 2);
    // What is dropped twice gives back once.
    for _ in 0..2 {
        outbox.drop_answer(request(2));
        holds(&outbox, 6, 184, 1);
    }
    for _ in 0..2 {
        outbox.drop_at(first);
        holds(&outbox, 5, 134, 1);
    }
    assert_eq!(
        taken(&mut outbox, true),
        ["init", "answer 1", "cancel", "call 2", "timer tick"]
    );
    holds(&outbox, 0, 0, 0);
    // What was taken is no longer there to drop.
    outbox.drop_answer(request(1));
    outbox.drop_at(second);
    holds(&outbox, 0, 0, 0);
    assert!(!outbox.has_next(true));
}

/// Whatever it is, and however many answers wait: nothing overtakes what came before it.
#[test]
fn what_waits_leaves_in_the_order_it_came() {
    let mut outbox = Outbox::default();
    for item in [
        timer("tick"),
        answer(1, 0),
        call(1, 0),
        Waiting::Cancel(Vec::new()),
        answer(2, 0),
        timer("tock"),
        shown(),
        call(2, 0),
        answer(3, 0),
    ] {
        outbox.push(item);
    }
    assert_eq!(
        taken(&mut outbox, true),
        [
            "timer tick",
            "answer 1",
            "call 1",
            "cancel",
            "answer 2",
            "timer tock",
            "Visible",
            "call 2",
            "answer 3"
        ]
    );
}

#[test]
fn before_it_started_an_instance_takes_its_init_and_its_answers() {
    let mut outbox = Outbox::default();
    for item in [
        call(1, 0),
        timer("tick"),
        shown(),
        Waiting::Projects,
        Waiting::Init(Vec::new()),
        answer(1, 0),
    ] {
        outbox.push(item);
    }
    assert_eq!(taken(&mut outbox, false), ["init", "answer 1"]);
    assert!(!outbox.has_next(false) && outbox.has_next(true));
    let rest = ["call 1", "timer tick", "Visible", "projects"];
    assert_eq!(taken(&mut outbox, true), rest);
}

#[test]
fn the_event_of_a_timer_is_found_by_its_name_while_it_waits() {
    let mut outbox = Outbox::default();
    outbox.push(call(1, 0));
    let [tick, tock] = ["tick", "tock"].map(|name| outbox.push(timer(name)));
    let at = |outbox: &Outbox| {
        ["tick", "tock", "tack"].map(|name| outbox.timer(&Name::parse(name).unwrap()))
    };
    assert_eq!(at(&outbox), [Some(tick), Some(tock), None]);
    outbox.drop_at(tick);
    assert_eq!(at(&outbox), [None, Some(tock), None]);
}

/// An answer has a place in the queue and one in the list of where the answers are, and each
/// may stand beside an empty one.
#[test]
fn an_item_counts_the_places_it_takes() {
    const PLACES: usize = size_of::<(u64, Waiting)>() + size_of::<(RequestId, u64)>();
    const { assert!(2 * PLACES <= ITEM_BYTES) };
}
