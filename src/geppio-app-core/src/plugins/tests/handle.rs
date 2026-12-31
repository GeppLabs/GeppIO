//! The handle: nothing runs without a plugin, a message comes back with its answer, and the
//! interface is never held, whatever the thread does.

use std::collections::BTreeMap;

use geppio_plugin_host::broker::{Run, Saved};
use geppio_plugin_host::grants_file::{FileProblem, Reported};
use geppio_plugin_host::{FileState, HostError, OwnFile, StoreError, StoreProblem};

use super::*;

#[test]
fn no_plugin_installed_starts_no_thread() {
    let folder = Folder::new("none");
    folder.disk.forget_touched();
    let plugins = Plugins::default();
    let (ran, never) = channel::<()>();
    let start = folder.with(Vec::new());
    let started = plugins.start(Builder::new(), start, move || {
        ran.send(()).unwrap();
        Ok((MemoryRuntime::new(), ManualClock::new(now()).boxed()))
    });
    assert_eq!(started, Ok(()));
    // The closure is gone and never ran: its side of the channel closed without a word.
    assert!(never.recv().is_err());
    assert!(!plugins.running());
    assert!(folder.disk.touched().is_empty(), "no file was read");
    let refused = plugins.send(Message::Show(id(1)));
    assert_eq!(refused, Err(SendProblem::NotRunning));
    assert!(plugins.end(PATIENCE), "nothing to end");
    assert!(plugins.take().is_empty());
}

/// Disabled plugins run nothing, so they start nothing either: the first one that is enabled does.
#[test]
fn disabled_plugins_alone_start_no_thread() {
    let folder = Folder::new("disabled");
    folder.disk.forget_touched();
    let plugins = Plugins::default();
    let disabled = |name, n| Installed {
        enabled: false,
        ..plugin(name, n, true)
    };
    let all = |reader| folder.with(vec![reader, disabled(STORE, 2)]);
    let (ran, never) = channel::<()>();
    let started = plugins.start(Builder::new(), all(disabled(READER, 1)), move || {
        ran.send(()).unwrap();
        Ok((MemoryRuntime::new(), ManualClock::new(now()).boxed()))
    });
    assert_eq!(started, Ok(()));
    assert!(never.recv().is_err());
    assert!(!plugins.running());
    assert!(folder.disk.touched().is_empty(), "no file was read");
    self::started(&plugins, all(plugin(READER, 1, true)), |_| {});
    let shown = asked(&plugins, Message::Show(id(2)));
    assert!(matches!(shown, Answer::Shown(_)), "it is there too");
    assert!(plugins.end(PATIENCE));
}

#[test]
fn a_message_reaches_the_host_and_its_answer_returns() {
    let plugins = Plugins::default();
    started(&plugins, only(vec![plugin(READER, 1, true)]), |_| {});
    let Answer::Shown(shown) = asked(&plugins, Message::Show(id(1))) else {
        panic!("not shown");
    };
    assert_eq!((shown.run, shown.running), (Run::Enabled, true));
    assert_eq!(asked(&plugins, Message::Pause(id(1))), Answer::Done);
    let Answer::Shown(shown) = asked(&plugins, Message::Show(id(1))) else {
        panic!("not shown");
    };
    assert_eq!((shown.run, shown.running), (Run::Paused, false));
    assert_eq!(shown.ends.len(), 1);
    // One more plugin, and what the host refuses.
    let store = Box::new(plugin(STORE, 2, false));
    let installed = asked(&plugins, Message::Install(store.clone()));
    assert_eq!(installed, Answer::Saved(Saved::Unchanged));
    let again = asked(&plugins, Message::Install(store));
    assert_eq!(again, Answer::Refused(HostError::Installed));
    let unknown = asked(&plugins, Message::Stop(id(9)));
    assert_eq!(unknown, Answer::Refused(HostError::Unknown));
    assert!(plugins.end(PATIENCE));
    assert!(!plugins.running());
}

#[test]
fn the_interface_never_waits_for_a_busy_host() {
    let plugins = Plugins::default();
    let (hold, script) = hold();
    let start = only(vec![plugin(READER, 1, true)]);
    started(&plugins, start, move |runtime| script(runtime, READER));
    hold.reached();
    // The thread is held inside a plugin's turn: each of these returns all the same. They run on a
    // thread of their own, so that one that waits fails the test instead of holding it.
    let interface = plugins.clone();
    let (tell, told) = channel();
    std::thread::spawn(move || {
        assert!(interface.running());
        for _ in 0..INBOX {
            interface.send(Message::Resume(id(1))).unwrap();
        }
        let full = interface.send(Message::Resume(id(1)));
        // What takes something away still has its places, which nothing else gets.
        for _ in 0..RESERVED {
            interface.send(Message::Pause(id(9))).unwrap();
        }
        let past = [Message::Resume(id(1)), Message::Pause(id(9))].map(|m| interface.send(m));
        let answers = interface.take().answers.len();
        tell.send((full, past, answers)).unwrap();
    });
    let returned = told.recv_timeout(PATIENCE);
    let returned = returned.expect("the interface waits for the host");
    let full = Err(SendProblem::Full);
    assert_eq!(returned, (full, [full, full], 0));
    hold.release();
    let report = until(&plugins, |report| report.answers.len() == INBOX + RESERVED);
    let (first, rest) = report.answers.split_at(RESERVED);
    let refused = Answer::Refused(HostError::Unknown);
    assert!(first.iter().all(|(_, answer)| *answer == refused));
    assert!(rest.iter().all(|(_, answer)| *answer == Answer::Done));
    for answers in [first, rest] {
        assert!(answers.is_sorted_by_key(|(no, _)| *no), "in order");
    }
    // All of it is answered and taken, and what was not sent holds no place.
    assert!(filled(&plugins.inner.out).is_ok());
    assert!(plugins.end(PATIENCE));
}

/// Counts out as many messages as may be.
fn filled(out: &Out) -> Result<(), SendProblem> {
    let resume = Message::Resume(id(1));
    (0..INBOX as u64).try_for_each(|no| out.ask(RequestNo(no), &resume))
}

/// Only wakes could fill the inbox before the messages do, and a message that finds it so is not
/// out.
#[test]
fn a_message_that_finds_no_place_is_not_counted() {
    let plugins = Plugins::default();
    let rests = plugins.rests();
    let (hold, script) = hold();
    let start = only(vec![plugin(READER, 1, true)]);
    started(&plugins, start, move |runtime| script(runtime, READER));
    hold.reached();
    let run = plugins.inner.run();
    let inbox = run.as_ref().unwrap().inbox.clone();
    drop(run);
    while inbox.try_send(Letter::Wake).is_ok() {}
    drop(inbox);
    // On a thread of its own: one that waits for a place fails the test instead of holding it.
    let interface = plugins.clone();
    let (tell, told) = channel();
    std::thread::spawn(move || {
        let twice = [(); 2].map(|()| interface.send(Message::Show(id(1))));
        tell.send(twice).unwrap();
    });
    let refused = told.recv_timeout(PATIENCE);
    let refused = refused.expect("the interface waits for a place");
    // The second not as one that was asked before.
    assert_eq!(refused, [Err(SendProblem::Full); 2]);
    hold.release();
    // The turn that held it, and the one that finds the inbox full.
    for _ in 0..2 {
        next_rest(&rests);
    }
    let shown = asked(&plugins, Message::Show(id(1)));
    assert!(matches!(shown, Answer::Shown(_)));
    assert!(filled(&plugins.inner.out).is_ok());
    assert!(plugins.end(PATIENCE));
}

/// What a screen shows of a plugin holds its log: as many of them as messages would be large.
#[test]
fn one_show_of_a_plugin_is_out_at_a_time() {
    let out = Out::default();
    let show = |no, n| out.ask(RequestNo(no), &Message::Show(id(n)));
    assert_eq!(show(1, 1), Ok(()));
    assert_eq!(show(2, 1), Err(SendProblem::Asked));
    assert_eq!(show(3, 2), Ok(()), "another plugin's");
    let answered = |no| Report {
        answers: vec![(RequestNo(no), Answer::Refused(HostError::Unknown))],
        ..Report::default()
    };
    out.put(answered(1));
    assert_eq!(show(4, 1), Err(SendProblem::Asked), "nobody took it");
    let _ = out.take(Instant::now());
    assert_eq!(show(5, 1), Ok(()));
    assert_eq!(show(6, 2), Err(SendProblem::Asked), "not answered yet");
    // The thread ended without answering any of them.
    out.put(answered(3));
    out.restart(true);
    assert_eq!(show(7, 1), Ok(()));
    assert_eq!(show(8, 2), Err(SendProblem::Asked), "this one was");
}

/// Which plugins are new is said to each start: what became of those of the last one is not of
/// them.
#[test]
fn a_start_is_not_told_what_became_of_the_last_one() {
    let out = Out::default();
    out.put(Report {
        started: Some(Saved::Written),
        answers: vec![(RequestNo(1), Answer::Done)],
        ..Report::default()
    });
    out.restart(true);
    let (report, _) = out.take(Instant::now());
    assert_eq!(report.started, None);
    assert_eq!(report.answers.len(), 1, "its answers are still to be taken");
}

/// The crash report tells the thread by its name, so no caller chooses it.
#[test]
fn the_thread_has_its_name_whatever_its_builder_says() {
    let plugins = Plugins::default();
    let (tell, name) = channel();
    let builder = Builder::new().name("another".to_owned());
    let start = only(vec![plugin(READER, 1, false)]);
    let started = plugins.start(builder, start, move || {
        let name = std::thread::current().name().map(str::to_owned);
        tell.send(name).unwrap();
        Ok((MemoryRuntime::new(), ManualClock::new(now()).boxed()))
    });
    assert_eq!(started, Ok(()));
    let name = name.recv_timeout(PATIENCE).unwrap();
    assert_eq!(name.as_deref(), Some(THREAD_NAME));
    assert!(plugins.end(PATIENCE));
}

/// A file that failed and is well again before anyone looked is well, whatever came first.
#[test]
fn of_a_file_the_last_state_is_told() {
    let out = Out::default();
    let files = [OwnFile::Grants, OwnFile::Data(id(1))];
    let put = |n: usize, state| {
        out.put(Report {
            files: BTreeMap::from([(files[n], state)]),
            ..Report::default()
        });
    };
    put(0, FileState::Unsaved);
    put(1, FileState::Unread);
    put(0, FileState::Well);
    assert!(out.changed().hold(Duration::ZERO), "the window is woken");
    let (report, _) = out.take(Instant::now());
    let stand = [(files[0], FileState::Well), (files[1], FileState::Unread)];
    assert_eq!(report.files, BTreeMap::from(stand));
    assert!(out.take(Instant::now()).0.is_empty());
}

#[test]
fn a_report_nobody_takes_stays_bounded() {
    let out = Out::default();
    let problem = StoreProblem {
        installation: id(1),
        error: StoreError::Write,
    };
    let ask = |no| out.ask(RequestNo(no), &Message::Resume(id(1)));
    for no in 0..INBOX as u64 {
        assert_eq!(ask(no), Ok(()));
        out.put(Report {
            answers: vec![(RequestNo(no), Answer::Done)],
            data_problems: vec![problem],
            grant_problems: vec![Reported {
                problem: FileProblem::NotSaved(HostError::NotLoaded),
                times: 1,
            }],
            ..Report::default()
        });
    }
    // Every message is answered, and the answers nobody took still hold their place.
    assert_eq!(ask(0), Err(SendProblem::Full));
    let (report, _) = out.take(Instant::now());
    assert_eq!(report.answers.len(), INBOX);
    assert_eq!(report.data_problems, vec![problem]);
    assert_eq!(report.grant_problems.len(), 1);
    assert_eq!(report.grant_problems[0].times, INBOX as u64);
    assert_eq!(ask(0), Ok(()), "taken: there is room again");
    assert!(out.take(Instant::now()).0.is_empty());
}

#[test]
fn a_start_is_refused_while_a_host_runs() {
    let plugins = Plugins::default();
    let one = || only(vec![plugin(READER, 1, false)]);
    started(&plugins, one(), |_| {});
    let again = plugins.start(Builder::new(), one(), || {
        Ok((MemoryRuntime::new(), ManualClock::new(now()).boxed()))
    });
    assert_eq!(again, Err(StartProblem::Running));
    assert!(plugins.end(PATIENCE));
    // Over: another may start, and works.
    started(&plugins, one(), |_| {});
    let shown = asked(&plugins, Message::Show(id(1)));
    assert!(matches!(shown, Answer::Shown(_)));
    assert!(plugins.end(PATIENCE));
}

#[test]
fn a_runtime_that_cannot_be_made_reads_no_file() {
    let folder = Folder::new("engine");
    folder.disk.forget_touched();
    let plugins = Plugins::default();
    let start = folder.with(vec![plugin(READER, 1, true)]);
    let problem = RuntimeProblem("no engine".to_owned());
    let told = problem.clone();
    plugins
        .start(Builder::new(), start, move || {
            Err::<(MemoryRuntime, Box<dyn Clock>), _>(problem)
        })
        .unwrap();
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report.over, Some(Over::NoRuntime(told)));
    assert!(folder.disk.touched().is_empty());
    assert!(!plugins.running());
}

#[test]
fn a_plugin_the_host_refuses_is_told_and_the_others_run() {
    let plugins = Plugins::default();
    // Two plugins under one installation id: the host takes the first.
    let twice = vec![plugin(READER, 1, false), plugin(STORE, 1, false)];
    started(&plugins, only(twice), |_| {});
    let report = until(&plugins, |report| !report.refused.is_empty());
    assert_eq!(report.refused, vec![(id(1), HostError::Installed)]);
    let shown = asked(&plugins, Message::Show(id(1)));
    assert!(matches!(shown, Answer::Shown(_)));
    assert!(plugins.end(PATIENCE));
}
