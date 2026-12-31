//! Trees are prepared off the interface's thread, one at a time for the window, and what is over
//! meanwhile is never shown and is let go of there.

use std::sync::Weak;

use geppio_plugin_host::broker::DataChoice;

use super::*;
use crate::automation::Shown;

/// What began to be prepared and what showed since the last time, in that order: a tree that began
/// has `false` and one that showed `true`.
fn prepared(held: &mut Held) -> Vec<(String, bool)> {
    let log = held.app.update(|shell, _, cx| {
        let taken = |areas: &mut Areas| std::mem::take(&mut areas.prepared);
        shell.areas.update(cx, |areas, _| taken(areas))
    });
    let named = log
        .into_iter()
        .map(|(area, showed)| (area.as_str().to_owned(), showed));
    named.collect()
}

/// The same where only one area is open.
fn showed(held: &mut Held) -> Vec<bool> {
    let log = prepared(held).into_iter();
    log.map(|(_, showed)| showed).collect()
}

/// Each of `widgets` was prepared and shown, one after another.
fn in_turn(widgets: &[&str]) -> Vec<(String, bool)> {
    let each = widgets
        .iter()
        .flat_map(|widget| [(widget.to_string(), false), (widget.to_string(), true)]);
    each.collect()
}

/// The trees that `report` hands over.
fn trees(report: &Report) -> Vec<Weak<Tree>> {
    let trees = report.interface.iter().filter_map(|change| match change {
        InterfaceChange::Tree { tree, .. } => Some(Arc::downgrade(tree)),
        _ => None,
    });
    trees.collect()
}

/// Has the window follow these reports in one step, nothing prepared between them, and then does
/// `then`, all before anything else runs.
fn at_once(
    held: &mut Held,
    reports: Vec<Report>,
    then: impl FnOnce(&mut Areas, &mut Context<Areas>),
) {
    held.app.update(|shell, window, cx| {
        shell.areas.update(cx, |areas, cx| {
            for report in reports {
                areas.follow(report, window, cx);
            }
            then(areas, cx);
        });
    });
}

/// What was told, once the plugins looked, not followed yet.
fn told(held: &mut Held) -> Report {
    held.looks();
    assert!(held.woken());
    held.plugins.take()
}

/// The three plugins, one area of each in view, and what is drawn next in all of them told in one
/// report. The person acted in `five`.
fn three(cx: &mut TestAppContext) -> (Held, Report) {
    let mut held = Held::new(cx);
    held.shows(&["one", "three", "five"]);
    // Their view files were read side by side, in any order. The turns go on after the last of these.
    for widget in ["one", "three", "five"] {
        held.drawn(widget, &view_file());
    }
    held.click("five", "send");
    held.follow();
    for widget in ["one", "three", "five"] {
        held.draws(widget, &text("t", "first"));
    }
    let report = told(&mut held);
    assert_eq!(trees(&report).len(), 3);
    prepared(&mut held);
    (held, report)
}

/// One tree is prepared for the whole window, and only once it shows the next one begins: first
/// that of the area which the person acted in, then those of the plugins in turns.
#[gpui::test]
fn one_tree_is_prepared_at_a_time_the_acted_area_first(cx: &mut TestAppContext) {
    let (mut held, report) = three(cx);
    at_once(&mut held, vec![report], |areas, _| {
        assert_eq!(areas.prepared.len(), 1, "one began");
        assert!(areas.under.is_some());
    });
    assert_eq!(prepared(&mut held), in_turn(&["five", "one", "three"]));
    for widget in ["one", "three", "five"] {
        assert_eq!(held.says(widget, "t").as_deref(), Some("first"));
    }
}

/// The area that the person acted in goes before the others once, not each time: one that has
/// another tree whenever the last one is prepared holds back nobody.
#[gpui::test]
fn an_area_that_draws_without_end_holds_back_nobody(cx: &mut TestAppContext) {
    let (mut held, report) = three(cx);
    held.draws("five", &text("t", "second"));
    let next = told(&mut held);
    assert_eq!(trees(&next).len(), 1);
    at_once(&mut held, vec![report, next], |_, _| {});
    let order = ["five", "one", "five", "three"];
    assert_eq!(prepared(&mut held), in_turn(&order));
    assert_eq!(held.says("five", "t").as_deref(), Some("second"));
    // Alone, it need not wait for anybody.
    held.draws("five", &text("t", "third"));
    let report = told(&mut held);
    held.draws("five", &text("t", "fourth"));
    let next = told(&mut held);
    at_once(&mut held, vec![report, next], |_, _| {});
    assert_eq!(prepared(&mut held), in_turn(&["five", "five"]));
}

/// The plugins go in turns, each with one tree, however many areas one has and whichever comes first
/// in the record.
#[gpui::test]
fn a_plugin_with_many_areas_takes_turns_as_the_others_do(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "two", "three"]);
    held.drawn("two", &text("t", "before"));
    prepared(&mut held);
    for widget in ["one", "two", "three"] {
        held.draws(widget, &text("t", "first"));
    }
    let report = told(&mut held);
    at_once(&mut held, vec![report], |_, _| {});
    assert_eq!(prepared(&mut held), in_turn(&["three", "one", "two"]));
}

/// What a plugin draws and sets behind another tab stays with the host while other areas change:
/// none of it is prepared before somebody looks there, and then the last of it is.
#[gpui::test]
fn nothing_is_prepared_for_an_area_out_of_view(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "three"]);
    held.wants(&[("one", Placement::Shown), ("three", Placement::Hidden)]);
    prepared(&mut held);
    for says in ["1", "2"] {
        held.draws("one", &text("t", says));
        held.draws("three", &column(&[text("t", says), count()]));
        held.asks("three", counts(says));
        held.look();
    }
    assert_eq!(prepared(&mut held), in_turn(&["one", "one"]));
    held.shows(&["one", "three"]);
    assert_eq!(prepared(&mut held), in_turn(&["three"]));
    assert_eq!(held.says("three", "t").as_deref(), Some("2"));
    assert_eq!(held.says("three", "count").as_deref(), Some("2"));
}

/// A view file is read as its area opens, once for as long as it stays open: those of the areas
/// that nobody opens cost nothing.
#[gpui::test]
fn a_view_file_is_read_as_its_area_opens(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    assert!(held.read().is_empty());
    held.shows(&["one", "three"]);
    assert_eq!(held.read(), ["one", "three"]);
    assert_eq!(held.says("three", "file").as_deref(), Some("File"));
    held.drawn("one", &text("t", "drawn"));
    let stop = held.plugins.send(Message::Stop(at("one").0));
    assert!(stop.is_ok());
    held.follow();
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    assert!(held.read().is_empty(), "it is there");
    held.shows(&["three"]);
    held.shows(&["one", "three"]);
    assert_eq!(held.read(), ["one"]);
    // Another version of the plugin has another one.
    held.updates("one", "2.0.0");
    held.follow();
    assert_eq!(held.read(), ["one"]);
}

/// A plugin's files are read off the interface's thread: its name and its tables as it comes, and a
/// view file as its area opens.
#[gpui::test]
fn no_file_is_read_on_the_interface(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    let read = std::mem::take(&mut folder(&held.views).on_the_interface);
    assert_eq!(read, [false; PLUGINS.len() + 1]);
}

/// A disk that takes its time over a view file holds back no tree and no other plugin: it is read
/// beside what is prepared, one file at a time for each plugin.
#[gpui::test]
fn a_view_file_is_read_beside_what_is_prepared(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["three"]);
    held.draws("three", &text("t", "drawn"));
    let report = told(&mut held);
    let all = ["one", "two", "three", "five"];
    at_once(&mut held, vec![report], |areas, cx| {
        assert!(areas.under.is_some());
        let places = all.map(|widget| (at(widget), Placement::Shown));
        areas.want(&BTreeMap::from(places), cx);
        areas.go_on(cx);
        assert!(areas.under.is_some(), "it is not prepared yet");
        for (widget, waits) in [("one", vec![surface("two")]), ("five", Vec::new())] {
            let own = &areas.owners[&at(widget).0];
            assert!(own.reading, "{widget}");
            assert_eq!(own.unread, waits, "one at a time");
        }
    });
    held.shows(&all);
    assert_eq!(held.says("three", "t").as_deref(), Some("drawn"));
    for widget in ["one", "two", "five"] {
        assert_eq!(held.says(widget, "file").as_deref(), Some("File"));
    }
    assert_eq!(held.read(), ["five", "one", "three", "two"], "each once");
}

/// A plugin is updated, once or twice, or uninstalled and installed again, as an area of it opens
/// and while its view file is being read: what is read then is of what is gone, does not show and
/// holds up nothing, and the host has the area once it has the text tables of the plugin that is
/// there now, whose files the areas show.
#[gpui::test]
fn a_view_file_that_is_read_as_its_plugin_goes_holds_up_none(cx: &mut TestAppContext) {
    for goes in ["updated", "updated twice", "installed again"] {
        let mut held = Held::new(cx);
        let mut reports = Vec::new();
        if goes == "updated twice" {
            held.updates("one", "1.5.0");
            reports.push(held.plugins.take());
        }
        if goes == "installed again" {
            let uninstall = Message::Uninstall(at("one").0, DataChoice::Keep);
            assert!(held.plugins.send(uninstall).is_ok());
            held.host.settle();
            reports.push(held.plugins.take());
            let install = Message::Install(Box::new(installed(owner("one"), "2.0.0")));
            assert!(held.plugins.send(install).is_ok());
            held.host.settle();
            held.gives("one");
            held.host.settle();
        } else {
            held.updates("one", "2.0.0");
        }
        reports.push(held.plugins.take());
        let another = Arc::new(tree(&text("file", "Another")));
        let both = ["one", "two"];
        let next: Views = Arc::new(Mutex::new(Folder {
            files: BTreeMap::from(both.map(|widget| (at(widget), Arc::clone(&another)))),
            ..Folder::default()
        }));
        held.app.update(|shell, window, cx| {
            let places = both.map(|widget| (at(widget), Placement::Shown));
            shell.open = BTreeMap::from(places);
            shell.areas.update(cx, |areas, cx| {
                areas.want(&shell.open, cx);
                assert!(areas.owners[&at("one").0].reading);
                areas.read = reads(&next);
                for report in reports {
                    areas.follow(report, window, cx);
                }
            });
            cx.notify();
        });
        held.follow();
        assert_eq!(held.read(), ["one"], "the other one waited");
        let mut read = std::mem::take(&mut folder(&next).read);
        read.sort();
        assert_eq!(read, both, "{goes}");
        for widget in both {
            assert_eq!(held.says(widget, "file").as_deref(), Some("Another"));
            let told = held.area(widget, |area| (area.told, area.refused));
            assert_eq!(told, (Placement::Shown, false), "{widget}, {goes}");
        }
    }
}

/// A view file that a defect keeps from being read, or that is not there, is asked for once: its
/// area is empty until its plugin draws there, and the others of the plugin show theirs.
#[gpui::test]
fn a_view_file_that_cannot_be_read_costs_no_other_area(cx: &mut TestAppContext) {
    for there in [true, false] {
        let mut held = Held::new(cx);
        if there {
            folder(&held.views).broken = Some(at("one"));
        } else {
            folder(&held.views).files.remove(&at("one"));
        }
        held.shows(&["one", "two", "three"]);
        assert_eq!(held.read(), ["one", "three", "two"]);
        assert_eq!(held.says("one", "file"), None);
        for widget in ["two", "three"] {
            assert_eq!(held.says(widget, "file").as_deref(), Some("File"));
        }
        held.drawn("one", &text("t", "drawn"));
        assert_eq!(held.says("one", "t").as_deref(), Some("drawn"));
        let stop = held.plugins.send(Message::Stop(at("one").0));
        assert!(stop.is_ok());
        held.follow();
        assert_eq!(held.says("one", "t"), None);
        assert!(held.read().is_empty(), "{there}");
    }
}

/// A defect in the preparation of a tree costs that area alone: what its plugin set in the meantime
/// counts, the other areas are drawn as ever, and so is this one with its next tree.
#[gpui::test]
fn a_preparation_that_fails_costs_no_other_area(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "two", "three"]);
    held.drawn("one", &count());
    let breaks = |held: &mut Held, widget: Option<&str>| {
        let widget = widget.map(surface);
        held.app.update(|shell, _, cx| {
            shell.areas.update(cx, |areas, _| areas.breaks = widget);
        });
    };
    breaks(&mut held, Some("two"));
    prepared(&mut held);
    // They go together, the values first.
    held.draws("two", &text("t", "broken"));
    held.asks("two", counts("1"));
    held.draws("three", &text("t", "drawn"));
    held.look();
    assert_eq!(
        prepared(&mut held).len(),
        4,
        "two began, and both were over"
    );
    assert_eq!(held.says("two", "t"), None);
    assert_eq!(held.says("two", "file"), None);
    assert_eq!(held.says("one", "count").as_deref(), Some("1"));
    assert_eq!(held.says("three", "t").as_deref(), Some("drawn"));
    breaks(&mut held, None);
    held.drawn("two", &text("t", "next"));
    assert_eq!(held.says("two", "t").as_deref(), Some("next"));
}

/// Whatever changes in an area has the window draw it, without anybody who asks for a frame.
#[gpui::test]
fn what_changes_in_an_area_is_drawn_by_itself(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    assert_eq!(held.drew("one", "file").as_deref(), Some("File"));
    held.drawn("one", &column(&[text("t", "drawn"), count()]));
    assert_eq!(held.drew("one", "t").as_deref(), Some("drawn"));
    held.asks("one", counts("1"));
    held.look();
    assert_eq!(held.drew("one", "count").as_deref(), Some("1"));
    let stop = held.plugins.send(Message::Stop(at("one").0));
    assert!(stop.is_ok());
    held.follow();
    assert_eq!(held.drew("one", "file").as_deref(), Some("File"));
    held.revokes("one");
    held.follow();
    assert_eq!(held.drew("one", "file"), None);
}

/// What was being prepared when the window heard that the plugin was stopped, updated or closed
/// there belongs to what is over: the area shows the view file, or nothing, and never that tree or
/// those values.
#[gpui::test]
fn a_tree_prepared_before_a_stop_is_never_shown(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.asks("one", counts("1"));
    held.drawn("one", &column(&[text("t", "shown"), count()]));
    assert_eq!(held.says("one", "count").as_deref(), Some("1"));
    prepared(&mut held);
    held.asks("one", counts("2"));
    held.draws("one", &column(&[text("t", "over"), count()]));
    let mut reports = vec![told(&mut held)];
    assert_eq!(trees(&reports[0]).len(), 1);
    // This waits while that is prepared.
    held.asks("one", counts("3"));
    reports.push(told(&mut held));
    let stop = held.plugins.send(Message::Stop(at("one").0));
    assert!(stop.is_ok());
    held.host.settle();
    reports.push(held.plugins.take());
    at_once(&mut held, reports, |areas, _| {
        assert_eq!(areas.prepared, [(surface("one"), false)], "it goes on");
    });
    assert_eq!(showed(&mut held), [false, false, true], "the view file");
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    assert_eq!(held.says("one", "t"), None);
    // Nor do the values come back with what the next run draws, there or once it is opened again.
    let resumed = held.plugins.send(Message::Resume(at("one").0));
    assert!(resumed.is_ok());
    held.follow();
    for opened_again in [false, true] {
        if opened_again {
            held.wants(&[]);
            held.shows(&["one"]);
        }
        held.drawn("one", &column(&[text("t", "again"), count()]));
        assert_eq!(held.says("one", "t").as_deref(), Some("again"));
        assert_eq!(held.says("one", "count"), None, "nothing is set");
    }
}

/// The same when the area is closed meanwhile, by the window or by the host.
#[gpui::test]
fn a_tree_prepared_for_an_area_that_closes_is_never_shown(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.draws("one", &text("t", "over"));
    let report = told(&mut held);
    prepared(&mut held);
    at_once(&mut held, vec![report], |areas, cx| {
        areas.want(&BTreeMap::new(), cx);
        areas.want(&BTreeMap::from([(at("one"), Placement::Shown)]), cx);
    });
    assert_eq!(showed(&mut held), [false, false, true], "the view file");
    held.follow();
    assert_eq!(held.says("one", "t"), None);
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));

    held.draws("one", &text("t", "over"));
    let report = told(&mut held);
    held.revokes("one");
    let closed = held.plugins.take();
    at_once(&mut held, vec![report, closed], |_, _| {});
    assert_eq!(held.says("one", "t"), None);
    assert_eq!(held.says("one", "file"), None, "it may not be there");
}

/// To let go of a large tree takes time, which is not the interface's: whatever leaves an area goes
/// on another thread, after the step in which it left. So does what never came to one.
#[gpui::test]
fn what_leaves_an_area_is_let_go_of_off_the_interface(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    let mut views = Vec::new();
    // The host keeps the latest one of each area itself: another comes after each.
    for says in ["first", "second", "third"] {
        held.draws("one", &text("t", says));
        let report = told(&mut held);
        let [tree]: [Weak<Tree>; 1] = trees(&report).try_into().expect("one tree");
        views.push((tree, report));
    }
    let (first, reports): (Vec<_>, Vec<_>) = views.into_iter().unzip();
    let [first, second, third]: [Weak<Tree>; 3] = first.try_into().expect("three trees");
    let there = |tree: &Weak<Tree>| tree.strong_count() > 0;
    // Two of them were replaced before they were shown.
    at_once(&mut held, reports, |_, _| {
        assert!(there(&first) && there(&second), "not in this step");
    });
    assert!(!there(&first) && !there(&second) && there(&third));

    // One that shows, as the plugin is stopped.
    let stop = held.plugins.send(Message::Stop(at("one").0));
    assert!(stop.is_ok());
    held.host.settle();
    let over = held.plugins.take();
    at_once(&mut held, vec![over], |_, _| {
        assert!(there(&third), "not in this step");
    });
    assert!(!there(&third));

    // One that the host closed the area of, and one that comes to an area which is closed.
    let resumed = held.plugins.send(Message::Resume(at("one").0));
    assert!(resumed.is_ok());
    held.wants(&[]);
    held.shows(&["one"]);
    held.draws("one", &text("t", "fourth"));
    let report = told(&mut held);
    let [fourth]: [Weak<Tree>; 1] = trees(&report).try_into().expect("one tree");
    held.revokes("one");
    let closed = held.plugins.take();
    at_once(&mut held, vec![report, closed], |_, _| {
        assert!(there(&fourth), "not in this step");
    });
    assert!(!there(&fourth));

    held.gives("one");
    held.follow();
    held.shows(&["one"]);
    held.draws("one", &text("t", "fifth"));
    let report = told(&mut held);
    let [fifth]: [Weak<Tree>; 1] = trees(&report).try_into().expect("one tree");
    held.asks_for(&[]);
    held.host.settle();
    at_once(&mut held, vec![report], |_, _| {
        assert!(there(&fifth), "not in this step");
    });
    assert!(!there(&fifth));
}

/// What the timed scenarios count is what shows. A tree that is over before it was prepared, and
/// values that no area is there for, are no frame of the plugin's.
#[gpui::test]
fn only_what_shows_is_timed(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    let paints = held
        .app
        .read(|shell, cx| shell.areas.read(cx).paints.clone());
    let timed = |held: &mut Held| {
        held.app.update(|_, window, _| window.refresh());
        let since = paints.since_input().expect("there was an input");
        since.shown.iter().any(|(what, _)| *what == Shown::Plugin)
    };
    // The area closes while what it was to show is prepared.
    paints.input();
    held.draws("one", &column(&[text("t", "late"), count()]));
    held.asks("one", counts("1"));
    let report = told(&mut held);
    at_once(&mut held, vec![report], |areas, cx| {
        assert!(areas.under.is_some());
        areas.want(&BTreeMap::new(), cx);
    });
    assert!(!timed(&mut held));
    // It opens again, with its view file; and then a value alone changes what shows.
    held.shows(&["one"]);
    assert!(timed(&mut held));
    paints.input();
    assert!(!timed(&mut held));
    held.asks("one", counts("2"));
    held.look();
    assert!(timed(&mut held));
}

/// Values and trees that come while something is prepared go with the next tree, the last of each:
/// what a plugin sets is worked out once however often it sets it.
#[gpui::test]
fn what_comes_meanwhile_is_merged(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    let mut reports = Vec::new();
    for says in ["1", "2", "3"] {
        held.draws("one", &column(&[text("t", says), count()]));
        held.asks("one", counts(says));
        reports.push(told(&mut held));
    }
    prepared(&mut held);
    at_once(&mut held, reports, |_, _| {});
    assert_eq!(prepared(&mut held), in_turn(&["one", "one"]));
    assert_eq!(held.says("one", "t").as_deref(), Some("3"));
    assert_eq!(held.says("one", "count").as_deref(), Some("3"));
    // Values alone draw what shows them, and no tree is prepared again.
    held.asks("one", counts("4"));
    held.look();
    assert_eq!(held.says("one", "count").as_deref(), Some("4"));
    assert!(prepared(&mut held).is_empty());
}
