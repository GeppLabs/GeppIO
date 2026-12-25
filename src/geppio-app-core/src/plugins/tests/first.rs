//! Which message goes first: what takes away what a plugin may do does not wait behind the rest,
//! and never comes before what it is about.

use geppio_plugin_host::HostError;
use geppio_plugin_host::broker::DataChoice;

use super::super::waiting::Waiting;
use super::cycle::Alone;
use super::interface::{edition, texts};
use super::*;

/// The numbers of `messages`, from 1, in the order they are done, and how many go first.
fn order(messages: Vec<Message>) -> (usize, Vec<u64>) {
    let mut waiting = Waiting::default();
    let letters = messages.into_iter().zip(1..).map(|(message, no)| {
        Letter::Message(Asked {
            no: RequestNo(no),
            sent: Instant::now(),
            message,
        })
    });
    waiting.add([Letter::Wake].into_iter().chain(letters));
    let first = waiting.forward();
    let done = std::iter::from_fn(|| waiting.pop()).map(|asked| asked.no.0);
    (first, done.collect())
}

#[test]
fn what_takes_away_goes_first_with_all_it_is_about() {
    use Message::{Disable, Install, Pause, Resume, Show, Stop, Trust as Trusted, Uninstall};
    let install = |n| Install(Box::new(plugin(STORE, n, false)));
    assert_eq!(order(vec![Resume(id(1)), Show(id(2))]), (0, vec![1, 2]));
    // Past the messages of others, among themselves in order.
    let both = vec![Show(id(3)), Stop(id(1)), Show(id(3)), Pause(id(2))];
    assert_eq!(order(both), (2, vec![2, 4, 1, 3]));
    // Never before the install, or the resume, that it is about; what follows it stays after.
    let same = vec![
        Show(id(3)),
        install(1),
        Uninstall(id(1), DataChoice::Keep),
        Resume(id(2)),
        Disable(id(2)),
        Resume(id(2)),
        install(1),
    ];
    assert_eq!(order(same), (4, vec![2, 3, 4, 5, 1, 6, 7]));
    // Trust is about no plugin, and given back it takes nothing away.
    let trust = vec![
        Show(id(1)),
        Trusted(Trust::Trusted),
        Trusted(Trust::NotTrusted),
        Trusted(Trust::Trusted),
    ];
    assert_eq!(order(trust), (2, vec![2, 3, 1, 4]));
}

#[test]
fn a_stop_is_done_before_what_waits_for_other_plugins() {
    let both = vec![plugin(READER, 1, true), plugin(STORE, 2, false)];
    let mut alone = Alone::over(both, |_| {});
    alone.turn();
    let _ = alone.take();
    for _ in 0..3 * ROUND {
        alone.send(Message::Resume(id(2)));
    }
    alone.send(Message::Stop(id(1)));
    assert_eq!(alone.turn(), Next::Again, "the rest waits");
    let answers = alone.take().answers;
    assert_eq!(answers.len(), 1 + ROUND, "and does not hold the plugins");
    assert_eq!(answers[0], (RequestNo(3 * ROUND as u64 + 1), Answer::Done));
    let broker = alone.cycle.host().broker();
    assert_eq!(broker.instance_of(id(1)), None);
}

/// Each install may wait for the disk, and a stop sent meanwhile is only seen when the next cycle
/// looks: it waits for one of them, not for all.
#[test]
fn a_stop_waits_for_one_install_of_others_at_most() {
    let mut alone = Alone::over(vec![plugin(READER, 1, true)], |_| {});
    alone.turn();
    let _ = alone.take();
    for (name, n) in [("acme.one", 2), ("acme.two", 3), ("acme.three", 4)] {
        alone.send(Message::Install(Box::new(plugin(name, n, false))));
    }
    let answered = |alone: &mut Alone| {
        assert_eq!(alone.turn(), Next::Again, "the rest waits");
        let answers = alone.take().answers;
        answers.iter().map(|(no, _)| no.0).collect::<Vec<_>>()
    };
    assert_eq!(answered(&mut alone), [1]);
    alone.send(Message::Stop(id(1)));
    assert_eq!(answered(&mut alone), [4, 2]);
}

/// The answers are there while the plugins still run: a defect of the host in what follows cannot
/// make what was done look like nothing.
#[test]
fn an_answer_does_not_wait_for_the_plugins_turn() {
    let plugins = Plugins::default();
    let (hold, script) = hold();
    let (sent, go) = channel::<()>();
    let start = only(vec![plugin(READER, 1, true)]);
    started(&plugins, start, move |runtime| {
        script(runtime, READER);
        // The message is there before the first turn.
        let _ = go.recv();
    });
    let no = plugins.send(Message::Stop(id(9))).unwrap();
    sent.send(()).unwrap();
    hold.reached();
    let refused = Answer::Refused(HostError::Unknown);
    assert_eq!(plugins.take().answers, vec![(no, refused)]);
    hold.release();
    assert!(plugins.end(PATIENCE));
}

/// The plugin was there for the host of before under the same names, which the interface still
/// holds for a moment: nothing of it reaches the next one.
#[test]
fn an_edition_of_an_earlier_host_names_nothing_of_the_next() {
    let plugins = Plugins::default();
    let begins = || {
        started(&plugins, only(vec![plugin(READER, 1, false)]), |_| {});
        edition(&until(&plugins, |report| !report.interface.is_empty()))
    };
    let earlier = begins();
    assert!(plugins.end(PATIENCE));
    let _ = plugins.take();
    let now = begins();
    assert_ne!(earlier, now);
    let give = |edition| Message::Texts(id(1), edition, texts());
    let outdated = Answer::Refused(HostError::Outdated);
    assert_eq!(asked(&plugins, give(earlier)), outdated);
    assert_eq!(asked(&plugins, give(now)), Answer::Done);
    assert!(plugins.end(PATIENCE));
}
