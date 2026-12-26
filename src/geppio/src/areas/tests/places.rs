//! Where the window has an area and where the host knows it to be: each is said once, again only
//! when the answer may be another, and nothing is said at rest.

use geppio_app_core::plugins::Over;
use geppio_plugin_host::broker::{FAILURES, IDLE_MS, RESTART_WAITS_MS, Run as Stands, Standing};
use geppio_plugin_host::testing::quiet;

use super::*;

/// The messages that were sent since `from`, once all that comes of them was followed.
fn since(held: &mut Held, from: usize) -> usize {
    held.follow();
    held.said() - from
}

/// How `widget` stands with the host, as the window knows it.
fn placed(held: &Held, widget: &str) -> Placement {
    held.area(widget, |area| area.told)
}

/// Something moves that changes nothing for an area: a report comes, and no message goes.
fn another_report(held: &mut Held) {
    let sent = held.plugins.send(Message::Locale(Locale::En));
    assert!(sent.is_ok());
    assert_eq!(held.follow(), 1);
}

/// A placement that the host refuses because the plugin may not have the widget is not said again
/// by itself, and is once the person allowed it. Nothing of the plugin shows there before that.
#[gpui::test]
fn a_placement_that_is_refused_waits_for_the_permission(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.revokes("one");
    held.follow();
    let from = held.said();
    held.asks_for(&[("one", Placement::Shown)]);
    assert_eq!(since(&mut held, from), 1);
    assert_eq!(placed(&held, "one"), Placement::Closed);
    assert_eq!(held.says("one", "file"), None);
    assert!(held.read().is_empty(), "nor is it prepared");
    another_report(&mut held);
    another_report(&mut held);
    assert_eq!(held.said() - from, 1, "once");
    held.gives("one");
    assert_eq!(since(&mut held, from), 2);
    assert_eq!(placed(&held, "one"), Placement::Shown);
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    another_report(&mut held);
    assert_eq!(held.said() - from, 2);
}

/// The person took the permission back, and the window did not hear of it yet: what shows as the
/// area opens goes as soon as the host refuses it.
#[gpui::test]
fn an_area_that_is_refused_shows_nothing_of_its_plugin(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.revokes("one");
    held.asks_for(&[("one", Placement::Shown)]);
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    held.follow();
    assert_eq!(placed(&held, "one"), Placement::Closed);
    assert_eq!(held.says("one", "file"), None);
}

/// The plugin may have widgets, and has none of that name: what shows as the area opens goes as soon
/// as the host refuses it, and a view file that is read after that does not show.
#[gpui::test]
fn an_area_that_its_plugin_does_not_have_shows_nothing_of_it(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.asks_for(&[(GONE, Placement::Shown)]);
    assert_eq!(held.says(GONE, "file").as_deref(), Some("File"));
    held.follow();
    assert_eq!(placed(&held, GONE), Placement::Closed);
    assert_eq!(held.says(GONE, "file"), None);
    held.shows(&[]);
    assert_eq!(held.read(), [GONE]);
    let places = BTreeMap::from([(at(GONE), Placement::Shown)]);
    let Held {
        app, host, plugins, ..
    } = &mut held;
    app.update(|shell, window, cx| {
        shell.areas.update(cx, |areas, cx| {
            areas.want(&places, cx);
            host.settle();
            areas.follow(plugins.take(), window, cx);
            assert!(areas.owners[&at(GONE).0].reading, "it is not read yet");
        });
        shell.open = places;
        cx.notify();
    });
    assert_eq!(held.read(), [GONE]);
    assert_eq!(placed(&held, GONE), Placement::Closed);
    assert_eq!(held.says(GONE, "file"), None);
}

/// The host tells that a permission ended before it hands over that the area closed, while the
/// window did not take the last of what plugins drew: what shows there is gone by then.
#[gpui::test]
fn an_area_shows_nothing_from_when_its_plugin_may_not_have_it(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "three"]);
    held.drawn("one", &text("t", "drawn"));
    held.draws("three", &text("t", "beside"));
    held.looks();
    held.revokes("one");
    let report = held.plugins.take();
    let closed = |change: &InterfaceChange| matches!(change, InterfaceChange::Closed { .. });
    assert!(!report.interface.iter().any(closed), "{report:?}");
    assert!(report.standing.contains_key(&at("one").0));
    held.follows(report);
    assert_eq!(held.says("one", "t"), None);
    assert_eq!(held.says("one", "file"), None);
    assert_eq!(held.says("three", "t").as_deref(), Some("beside"));
    held.follow();
    assert_eq!(placed(&held, "one"), Placement::Closed);
    held.gives("one");
    held.follow();
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
}

/// An area opens as its plugin is updated and the person takes the permission back. The refusal for
/// the version before counts for nothing, so the area is asked for again; the one for the version
/// that is there counts, and it is asked for once more only when the permission is given.
#[gpui::test]
fn a_refusal_for_the_version_that_is_there_counts(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.updates("one", "2.0.0");
    held.revokes("one");
    let report = held.plugins.take();
    let said = held.said();
    held.asks_for(&[("one", Placement::Shown)]);
    held.follows(report);
    held.follow();
    // The place, the text tables of the version that is there, and the place again.
    assert_eq!(held.said(), said + 3);
    assert_eq!(placed(&held, "one"), Placement::Closed);
    assert!(held.area("one", |area| area.refused));
    assert_eq!(held.says("one", "file"), None);
    let said = held.said();
    held.look();
    assert_eq!(held.said(), said);
    held.gives("one");
    held.follow();
    assert_eq!(placed(&held, "one"), Placement::Shown);
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
}

/// The person takes the permission back and gives it again before the window looks, which then hears
/// that the plugin may have its widgets, as before, and that the host closed the area: it opens
/// again, and shows its view file.
#[gpui::test]
fn an_area_shows_its_view_file_after_a_closing_that_nobody_saw(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.drawn("one", &text("t", "drawn"));
    held.revokes("one");
    held.gives("one");
    held.follow();
    assert_eq!(held.says("one", "t"), None);
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    assert_eq!(placed(&held, "one"), Placement::Shown);
}

/// The host tells that a permission ended before it says that the area closed, while the view file
/// of the area is being read: what is read then does not show.
#[gpui::test]
fn a_view_file_that_is_read_too_late_does_not_show(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["three"]);
    held.draws("three", &text("t", "beside"));
    let places = ["one", "three"].map(|widget| (at(widget), Placement::Shown));
    let places = BTreeMap::from(places);
    let Held {
        app,
        host,
        plugins,
        clock,
        ..
    } = &mut held;
    app.update(|shell, window, cx| {
        shell.areas.update(cx, |areas, cx| {
            areas.want(&places, cx);
            host.settle();
            areas.follow(plugins.take(), window, cx);
            // What the other plugin draws is not taken when the permission ends.
            clock.pass(LOOK_MS, 0);
            host.settle();
            let widget = Subject::Capability(Capability::Widget);
            let revoked = host.host().control().revoke(at("one").0, &widget);
            assert!(revoked.is_ok(), "{revoked:?}");
            host.settle();
            areas.follow(plugins.take(), window, cx);
            let own = &areas.owners[&at("one").0];
            assert!(own.reading, "it is not read yet");
            let told = own.areas[&surface("one")].told;
            assert_eq!(told, Placement::Shown, "nor is it closed");
        });
        shell.open = places;
        cx.notify();
    });
    assert_eq!(held.read(), ["one", "three"]);
    assert_eq!(held.says("three", "t").as_deref(), Some("beside"));
    assert_eq!(placed(&held, "one"), Placement::Shown);
    assert_eq!(held.says("one", "file"), None);
    held.follow();
    assert_eq!(held.says("one", "file"), None);
    held.gives("one");
    held.follow();
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    assert!(held.read().is_empty(), "it is there");
}

/// The person allows the widgets as the window has one opened: that the host opened it comes before
/// the word that the plugin may have it, in one report, and its view file shows.
#[gpui::test]
fn an_area_shows_its_view_file_from_when_its_plugin_may_have_it(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.revokes("one");
    held.follow();
    held.gives("one");
    held.asks_for(&[("one", Placement::Shown)]);
    assert_eq!(held.says("one", "file"), None, "as the window knows");
    held.host.settle();
    let report = held.plugins.take();
    assert_eq!(report.answers.len(), 1);
    assert!(report.standing.contains_key(&at("one").0));
    held.follows(report);
    assert_eq!(placed(&held, "one"), Placement::Shown);
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
}

/// The host may tell that a plugin may have widgets, or may not any more, before the window hears
/// that there is such a plugin: that counts for the areas of the one that comes.
#[gpui::test]
fn what_a_plugin_may_have_counts_before_it_is_known(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    let of = at("one").0;
    let edition = held.areas(|areas| areas.owners[&of].edition);
    let may = held.host.host().broker().standings();
    let may = may.collect::<BTreeMap<_, _>>()[&of];
    let not = Standing {
        widgets: false,
        ..may
    };
    let cleared = |edition| InterfaceChange::Cleared {
        installation: of,
        edition,
    };
    let stands = |standing| Report {
        standing: BTreeMap::from([(of, standing)]),
        ..Report::default()
    };
    for (last, shows) in [(Some(may), true), (Some(not), false), (None, false)] {
        let mut gone = stands(None);
        gone.interface.push(cleared(None));
        held.follows(gone);
        for standing in [Some(may), last] {
            held.follows(stands(standing));
            assert!(!held.areas(|areas| areas.owners.contains_key(&of)));
        }
        let mut next = Report::default();
        next.interface.push(cleared(edition));
        held.follows(next);
        held.asks_for(&[("one", Placement::Shown)]);
        assert_eq!(placed(&held, "one"), Placement::Closed, "not heard yet");
        assert_eq!(held.says("one", "file").is_some(), shows, "{last:?}");
        held.asks_for(&[]);
    }
}

/// One that finds no room is said once there is some, for which the window is woken.
#[gpui::test]
fn a_placement_that_finds_no_room_is_told_again(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    while held.plugins.send(Message::Locale(Locale::En)).is_ok() {}
    let from = held.said();
    held.asks_for(&[("one", Placement::Shown), ("three", Placement::Shown)]);
    // As they are wanted, and as the view file of each is read and prepared.
    let tried = held.said() - from;
    assert_eq!(tried, 5, "each time it stops at the first");
    held.host.turn();
    assert!(held.woken());
    held.takes();
    assert_eq!(held.said() - from, tried + 2);
    held.follow();
    for widget in ["one", "three"] {
        assert_eq!(placed(&held, widget), Placement::Shown);
    }
    assert_eq!(held.said() - from, tried + 2);
}

/// Without its files a plugin has no text tables to give, and the host would refuse each area of it:
/// nothing is said, and nothing shows, until another version of it can be read. A defect in the
/// reading is no more than that.
#[gpui::test]
fn an_area_whose_files_are_not_read_waits_for_them(cx: &mut TestAppContext) {
    let none: ReadFiles = Arc::new(|_| None);
    let broken: ReadFiles = Arc::new(|_| panic!("a defect of the tests"));
    for unread in [none, broken] {
        let mut held = Held::new(cx);
        let from = held.said();
        held.app.update(|shell, _, cx| {
            shell.areas.update(cx, |areas, _| areas.read = unread);
        });
        held.updates("one", "2.0.0");
        held.follow();
        held.shows(&["one"]);
        another_report(&mut held);
        assert_eq!(held.said(), from);
        assert!(held.areas(|areas| areas.area(&at("one"))).is_none());
        let read = reads(&held.views);
        held.app.update(|shell, _, cx| {
            shell.areas.update(cx, |areas, _| areas.read = read);
        });
        held.updates("one", "3.0.0");
        held.follow();
        assert_eq!(held.said() - from, 2, "the tables, and then the area");
        assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    }
}

/// The host closes an area whose permission was taken back. It hears once that the area is closed
/// here, and only then is it asked for again; when the person allows it, it is as at first.
#[gpui::test]
fn a_closed_area_is_answered_once(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.drawn("one", &text("t", "drawn"));
    let from = held.said();
    held.revokes("one");
    held.takes();
    assert_eq!(held.says("one", "t"), None, "at once");
    // Another report before the host read the answer changes nothing.
    held.takes();
    // The answer, and what the window still wants, which the host refuses.
    assert_eq!(since(&mut held, from), 2);
    assert_eq!(placed(&held, "one"), Placement::Closed);
    another_report(&mut held);
    assert_eq!(held.said() - from, 2);
    held.gives("one");
    assert_eq!(since(&mut held, from), 3);
    assert_eq!(placed(&held, "one"), Placement::Shown);
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    held.drawn("one", &text("t", "again"));
    assert_eq!(held.says("one", "t").as_deref(), Some("again"));
}

/// A placement that was on its way as the host closed the area is refused, since the host waits to
/// hear that it is closed here. The window says it again once the host heard.
#[gpui::test]
fn a_placement_that_crosses_a_closing_is_told_again(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.revokes("one");
    held.gives("one");
    held.host.settle();
    let closed = held.plugins.take();
    held.asks_for(&[("one", Placement::Hidden)]);
    held.follows(closed);
    assert_eq!(placed(&held, "one"), Placement::Closed);
    held.follow();
    assert_eq!(placed(&held, "one"), Placement::Hidden);
}

/// An area that the window closed and opened again before the host answered is said as it is in the
/// end, and one that stays closed leaves nothing in the record. What is drawn in one stays as it is
/// hidden and comes back.
#[gpui::test]
fn only_the_last_place_of_an_area_is_told(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    let from = held.said();
    let shown = [("one", Placement::Shown)];
    let none: &[(&str, Placement)] = &[];
    for places in [none, &shown, none, &shown, none] {
        held.asks_for(places);
    }
    assert_eq!(held.said() - from, 1, "one is on its way");
    assert_eq!(
        since(&mut held, from),
        1,
        "it is closed there as it is here"
    );
    another_report(&mut held);
    let left = held.areas(|areas| areas.owners[&at("one").0].areas.len());
    assert_eq!(left, 0);
    held.wants(&[("one", Placement::Hidden)]);
    assert_eq!(placed(&held, "one"), Placement::Hidden);
    held.wants(&shown);
    assert_eq!(held.said() - from, 3);
    assert_eq!(placed(&held, "one"), Placement::Shown);
    held.drawn("one", &text("t", "drawn"));
    held.wants(&[("one", Placement::Hidden)]);
    held.wants(&shown);
    assert_eq!(held.says("one", "t").as_deref(), Some("drawn"));
}

/// An area that the window closes is closed for the host too before it opens there again, though
/// another place of it is on its way or there is no room to say so. The host forgets what was drawn
/// there, which is gone here, and hands it over when the plugin draws the same once more.
#[gpui::test]
fn an_area_opened_again_at_once_was_closed_for_the_host_too(cx: &mut TestAppContext) {
    for full in [false, true] {
        let mut held = Held::new(cx);
        held.shows(&["one"]);
        held.drawn("one", &text("t", "drawn"));
        let from = held.said();
        if full {
            while held.plugins.send(Message::Locale(Locale::En)).is_ok() {}
        } else {
            held.asks_for(&[("one", Placement::Hidden)]);
        }
        held.asks_for(&[]);
        held.asks_for(&[("one", Placement::Shown)]);
        held.follow();
        assert_eq!(placed(&held, "one"), Placement::Shown);
        if !full {
            assert_eq!(held.said() - from, 3, "hidden, closed and shown");
        }
        assert_eq!(held.says("one", "t"), None);
        held.drawn("one", &text("t", "drawn"));
        assert_eq!(held.says("one", "t").as_deref(), Some("drawn"), "{full}");
    }
}

/// The thread's end takes all that the plugins drew off the screen, and nobody hears of an act. A
/// host that starts later finds the areas as they are wanted.
#[gpui::test]
fn when_the_plugins_thread_is_over_no_area_answers(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "three"]);
    held.drawn("one", &text("t", "drawn"));
    let Held {
        mut app,
        plugins,
        host,
        clock,
        ran,
        to_ask,
        views,
    } = held;
    host.end(Over::Ended);
    let runtime = MemoryRuntime::with_clock(clock.clone());
    let report = plugins.take();
    assert_eq!(report.over, Some(Over::Ended));
    app.update(|shell, window, cx| {
        shell
            .areas
            .update(cx, |areas, cx| areas.follow(report, window, cx));
    });
    let gone = app.read(|shell, cx| {
        let areas = shell.areas.read(cx);
        areas.area(&at("one")).is_none() && areas.sent.is_empty()
    });
    assert!(gone);
    assert!(app.read(|shell, _| shell.there.is_empty()));
    assert_eq!(ran.starts(), 2);

    let (host, ran) = hosted(&plugins, runtime, &clock);
    let mut held = Held {
        app,
        plugins,
        host,
        clock,
        ran,
        to_ask,
        views,
    };
    held.follow();
    for widget in ["one", "three"] {
        assert_eq!(placed(&held, widget), Placement::Shown);
        assert_eq!(held.says(widget, "file").as_deref(), Some("File"));
    }
    held.click("three", "send");
    assert_eq!(held.heard(), [event("three", pressed("send"))]);
}

/// Widgets in view whose plugins have nothing to do: no timer runs, the window is not woken, and it
/// draws no frame.
#[gpui::test]
fn a_widget_at_rest_wakes_nobody(cx: &mut TestAppContext) {
    let mut held = Held::with(cx, |runtime| {
        for (name, _) in PLUGINS {
            runtime.script(name, quiet);
        }
    });
    held.shows(&["one", "two", "three", "five"]);
    assert_eq!(held.host.rests(), None);
    let drawn = |held: &Held| {
        let area = held.areas(|areas| areas.area(&at("one")));
        let area = area.expect("it is open");
        held.app.read(|_, cx| area.drawn(cx).0)
    };
    let (ran, before) = (held.ran.runs(), drawn(&held));
    held.app.assert_quiet();
    // An hour goes by.
    held.clock.pass(3_600_000, 0);
    assert_eq!(held.host.rests(), None);
    assert!(!held.woken());
    assert_eq!((held.ran.runs(), drawn(&held)), (ran, before));
    assert_eq!(held.ran.stops(), 0, "it stays while it is in view");
}

/// A widget behind another tab whose plugin has nothing to do: the window is at rest, the plugin
/// ends once, after its time, and then not even a timer is left. It comes back with the widget.
#[gpui::test]
fn a_hidden_widget_sleeps(cx: &mut TestAppContext) {
    let mut held = Held::with(cx, |runtime| runtime.script(FIRST, quiet));
    held.shows(&["one"]);
    held.wants(&[("one", Placement::Hidden)]);
    held.app.assert_quiet();
    let left = held.host.rests().expect("its plugin ends some time");
    assert!(left <= Duration::from_millis(IDLE_MS));
    assert_eq!(held.ran.stops(), 0);
    held.clock.pass(IDLE_MS, 0);
    assert_eq!(held.host.rests(), None);
    assert!(!held.woken(), "nobody has to know");
    assert_eq!((held.ran.starts(), held.ran.stops()), (1, 1));
    held.clock.pass(3_600_000, 0);
    assert_eq!(held.host.rests(), None);
    assert_eq!((held.ran.starts(), held.ran.stops()), (1, 1));
    held.shows(&["one"]);
    assert_eq!((held.ran.starts(), held.ran.stops()), (2, 1));
}

/// A machine too busy to run a plugin in time ends its instance, which is no failure of the
/// plugin's: the window is told nothing of it, what was drawn stays in the area, and the next
/// instance draws there by itself once the wait is over, more often than failures may come.
#[gpui::test]
fn an_area_comes_back_by_itself_after_a_slow_machine(cx: &mut TestAppContext) {
    let runs = Cell::new(0);
    let slow_at_a_press = move |event: &UiEvent, guest: &mut Guest<'_>| {
        if event.what.by_person() {
            guest.wait(60_000);
        } else {
            runs.set(runs.get() + 1);
            let says = text("t", &format!("run {}", runs.get()));
            guest.request(render("one", &column(&[says, control("button", "send")])));
        }
    };
    let mut held = Held::with(cx, |runtime| {
        runtime.script(FIRST, answering(slow_at_a_press));
    });
    held.clock.track_processor();
    held.shows(&["one"]);
    let [_, wait] = RESTART_WAITS_MS;
    for run in 1..=FAILURES + 1 {
        let says = format!("run {run}");
        assert_eq!(held.says("one", "t").as_ref(), Some(&says));
        held.click("one", "send");
        held.host.settle();
        assert_eq!(held.ran.stops(), u64::try_from(run).expect("a few"));
        let report = held.plugins.take();
        assert!(report.interface.is_empty(), "{:?}", report.interface);
        assert!(report.standing.is_empty(), "{:?}", report.standing);
        held.follows(report);
        assert_eq!(held.host.rests(), Some(Duration::from_millis(wait)));
        assert_eq!(held.says("one", "t"), Some(says));
        held.clock.pass(wait, 0);
        held.follow();
    }
}

/// Paused by the person, a plugin leaves its view file on screen, and says how it stands. It is the
/// same version of it: its files are not read again, nor its tables said.
#[gpui::test]
fn a_paused_plugin_shows_its_view_file(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.drawn("one", &text("t", "drawn"));
    let said = held.said();
    let paused = held.plugins.send(Message::Pause(at("one").0));
    assert!(paused.is_ok());
    held.host.settle();
    let report = held.plugins.take();
    let standing = report.standing.get(&at("one").0).copied().flatten();
    assert_eq!(standing.map(|own| own.run), Some(Stands::Paused));
    held.follows(report);
    assert_eq!(held.says("one", "t"), None);
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    assert_eq!(held.said(), said);
}
