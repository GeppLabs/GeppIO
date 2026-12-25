//! What the thread costs while nothing happens, counted: every wait it makes is reported to
//! the test, so a wake-up nobody caused would show as one wait too many.

use geppio_fs::ProfileFile;
use geppio_fs::disk::memory::Step;
use geppio_plugin_host::StoreError;
use geppio_plugin_host::broker::IDLE_MS;
use geppio_plugin_host::data_file::HANDOVER_MS;

use super::*;

#[test]
fn an_idle_host_sleeps_without_a_timer() {
    let plugins = Plugins::default();
    let rests = plugins.rests();
    let installed = vec![plugin(READER, 1, false), plugin(STORE, 2, false)];
    started(&plugins, only(installed), |_| {});
    // One cycle to start, then a wait without a timer.
    assert_eq!(next_rest(&rests), Next::Wait);
    let _ = plugins.take();
    for _ in 0..3 {
        let answer = asked(&plugins, Message::Show(id(1)));
        assert!(matches!(answer, Answer::Shown(_)));
        assert_eq!(next_rest(&rests), Next::Wait, "one cycle for a message");
    }
    // The thread is gone, so the count is final: four waits, each caused by the test.
    assert!(plugins.end(PATIENCE));
    assert_eq!(rests.try_iter().count(), 0);
}

#[test]
fn a_running_plugin_costs_one_timer_for_its_first_due_time() {
    let plugins = Plugins::default();
    let rests = plugins.rests();
    started(&plugins, only(vec![plugin(READER, 1, true)]), |_| {});
    let idle = Duration::from_millis(IDLE_MS);
    assert_eq!(next_rest(&rests), Next::After(idle));
    assert!(plugins.end(PATIENCE));
    assert_eq!(rests.try_iter().count(), 0);
}

#[test]
fn a_write_that_fails_while_the_host_sleeps_is_told() {
    let folder = Folder::new("wakes");
    let plugins = Plugins::default();
    let rests = plugins.rests();
    folder.disk.revive();
    folder.disk.fail(Step::Write, 1);
    let (release, held) = channel::<()>();
    let writer = folder.writer.clone();
    let start = folder.with(vec![plugin(READER, 1, true)]);
    started(&plugins, start, move |runtime| {
        // Held once the start waited for it, so the write fails only while the host sleeps.
        assert!(writer.submit(ProfileFile::Preferences, move |_| {
            let _ = held.recv();
            Ok(())
        }));
        runtime.script(READER, || {
            starting(|guest| {
                guest.started();
                guest.request(keep(1));
            })
        });
    });
    // The value is handed over, and the plugin paused: nothing is due, so only the failure
    // can wake the thread.
    caught_up(&plugins, &rests);
    assert_eq!(asked(&plugins, Message::Pause(id(1))), Answer::Done);
    assert_eq!(next_rest(&rests), Next::Wait);
    release.send(()).unwrap();
    let report = until(&plugins, |report| !report.data_problems.is_empty());
    let problem = report.data_problems[0];
    assert_eq!(
        (problem.installation, problem.error),
        (id(1), StoreError::Write)
    );
    // Written again once its interval is over.
    let again = Duration::from_millis(HANDOVER_MS);
    assert_eq!(next_rest(&rests), Next::After(again));
    assert!(plugins.end(PATIENCE));
}
