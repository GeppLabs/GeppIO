//! How often a plugin that draws without end is drawn, and that nothing which the person waits for
//! waits for that.

use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_ui::{Happened, Seen};

use super::*;

/// How many trees go at once when none went for a while.
const RUN: usize = 30;
/// One more goes after this long.
const NEXT: Duration = Duration::from_millis(66);

/// Time passes for the interface, and what waited for it goes on.
fn passes(held: &mut Held, time: Duration) {
    held.app.cx().executor().advance_clock(time);
    held.app.settle();
}

/// How often the area `widget` was drawn.
fn draws(held: &Held, widget: &str) -> usize {
    let area = held.areas(|areas| areas.area(&at(widget)));
    let area = area.expect("it is open");
    held.app.read(|_, cx| area.drawn(cx).0)
}

/// Whether a timer runs for what waits.
fn waits(held: &Held) -> bool {
    held.areas(|areas| areas.later.is_some())
}

/// A text that says the number of its tree, what the plugin set, a field and a button.
fn view(says: usize) -> Value {
    let (field, button) = (control("textField", "note"), control("button", "send"));
    column(&[text("t", &says.to_string()), count(), field, button])
}

/// `widget` was drawn by its plugin once, and that plugin set as many values as a pace has saved.
fn set_out(cx: &mut TestAppContext, widget: &str) -> Held {
    let mut held = Held::new(cx);
    held.shows(&[widget]);
    held.drawn(widget, &view(0));
    for says in 1..=RUN {
        assert!(!waits(&held), "{says}");
        held.asks(widget, counts(&says.to_string()));
        held.look();
    }
    held
}

/// `widgets` in view, each drawn by its plugin once, and then as often as a pace has saved.
fn drawn_out(cx: &mut TestAppContext, widgets: &[&str]) -> Held {
    let mut held = Held::new(cx);
    held.shows(widgets);
    for says in 0..=RUN {
        assert!(!waits(&held), "{says}");
        for widget in widgets {
            held.draws(widget, &view(says));
        }
        held.look();
    }
    held
}

/// How much ten seconds are for each of `widgets`, sixty times in one of which the plugins ask what
/// `asks` says: how often it was drawn, and how many trees it showed.
fn ten_seconds(
    cx: &mut TestAppContext,
    widgets: &[&str],
    asks: impl Fn(&mut Held, usize),
) -> (Held, Vec<(usize, usize)>) {
    let mut held = Held::new(cx);
    held.shows(widgets);
    for widget in widgets {
        held.drawn(widget, &view(0));
    }
    let count = |held: &Held, widget: &&str| {
        let own = (surface(widget), true);
        let log = held.areas(|areas| areas.prepared.iter().filter(|one| **one == own).count());
        (draws(held, widget), log)
    };
    let before: Vec<_> = widgets.iter().map(|own| count(&held, own)).collect();
    for step in 1..=600 {
        asks(&mut held, step);
        held.look();
        passes(&mut held, Duration::from_micros(16_667));
    }
    let after = widgets.iter().map(|own| count(&held, own));
    let took = after.zip(before);
    let took = took.map(|(after, before)| (after.0 - before.0, after.1 - before.1));
    let took = took.collect();
    // The last of it is there soon, and then nothing runs.
    passes(&mut held, NEXT);
    assert!(!waits(&held));
    (held, took)
}

/// A first run, and then fifteen in each of ten seconds.
const PACED: std::ops::RangeInclusive<usize> = 176..=184;

/// Six hundred trees in ten seconds are a first run and then fifteen drawings a second, of the
/// latest there is each time.
#[gpui::test]
fn an_area_is_drawn_fifteen_times_a_second_at_most(cx: &mut TestAppContext) {
    let (mut held, took) = ten_seconds(cx, &["one"], |held, step| held.draws("one", &view(step)));
    let (drawn, trees) = took[0];
    assert!(PACED.contains(&drawn) && drawn == trees, "{took:?}");
    assert_eq!(held.says("one", "t").as_deref(), Some("600"));
}

/// What a plugin sets, by itself or beside what it draws, has an area drawn no more often.
#[gpui::test]
fn what_a_plugin_sets_is_drawn_fifteen_times_a_second_at_most(cx: &mut TestAppContext) {
    for draws_too in [false, true] {
        let (mut held, took) = ten_seconds(cx, &["one"], |held, step| {
            held.asks("one", counts(&step.to_string()));
            if draws_too {
                held.draws("one", &view(step));
            }
        });
        assert!(PACED.contains(&took[0].0), "{draws_too}: {took:?}");
        assert_eq!(held.says("one", "count").as_deref(), Some("600"));
        let text = if draws_too { "600" } else { "0" };
        assert_eq!(held.says("one", "t").as_deref(), Some(text));
    }
}

/// An area shows as many trees beside others that are drawn without end as alone, whether they are
/// of its plugin, which sets something each time too, or of another one.
#[gpui::test]
fn areas_that_draw_without_end_do_not_slow_each_other(cx: &mut TestAppContext) {
    let widgets = ["one", "two", "three"];
    let (mut held, took) = ten_seconds(cx, &widgets, |held, step| {
        held.asks("one", counts(&step.to_string()));
        for widget in widgets {
            held.draws(widget, &view(step));
        }
    });
    for (widget, (_, trees)) in widgets.iter().zip(&took) {
        assert!(PACED.contains(trees), "{widget}: {took:?}");
        assert_eq!(held.says(widget, "t").as_deref(), Some("600"));
    }
}

/// The answer to what the person does waits for nothing, in any area of that plugin, however much
/// it drew before; what another plugin draws waits as before.
#[gpui::test]
fn an_act_frees_the_areas_of_its_plugin(cx: &mut TestAppContext) {
    let widgets = ["one", "two", "three"];
    let mut held = drawn_out(cx, &widgets);
    let last = RUN.to_string();
    for widget in widgets {
        assert_eq!(held.says(widget, "t"), Some(last.clone()));
        held.draws(widget, &view(100));
    }
    held.look();
    for widget in widgets {
        assert_eq!(held.says(widget, "t"), Some(last.clone()), "it waits");
    }
    held.click("one", "send");
    for widget in ["one", "two"] {
        assert_eq!(held.says(widget, "t").as_deref(), Some("100"));
    }
    assert_eq!(held.says("three", "t"), Some(last.clone()));
    // As many as before go at once, of which that was one.
    for says in 101..=100 + RUN {
        held.drawn("one", &view(says));
    }
    let own = (100 + RUN - 1).to_string();
    assert_eq!(held.says("one", "t"), Some(own));
    assert!(waits(&held));
    passes(&mut held, NEXT);
    let own = (100 + RUN).to_string();
    assert_eq!(held.says("one", "t"), Some(own));
    assert_eq!(held.says("three", "t").as_deref(), Some("100"));
    assert!(!waits(&held));
}

/// A change of a text gives back one and no more: the tree that waits goes as the letter is typed, and
/// who writes beside a text that streams has it drawn no more than once more for each letter.
#[gpui::test]
fn a_letter_gives_back_one(cx: &mut TestAppContext) {
    let mut held = drawn_out(cx, &["one"]);
    held.click("one", "note");
    held.drawn("one", &view(100));
    assert_eq!(held.says("one", "t"), Some(RUN.to_string()), "it waits");
    held.app.type_text("a");
    assert_eq!(held.says("one", "t").as_deref(), Some("100"));
    held.drawn("one", &view(101));
    assert_eq!(held.says("one", "t").as_deref(), Some("100"), "it waits");
    // The button gives all of them.
    held.click("one", "send");
    for says in 102..=100 + RUN {
        held.drawn("one", &view(says));
        assert_eq!(held.says("one", "t"), Some(says.to_string()));
    }
    // Five letters a second.
    let (_, took) = ten_seconds(cx, &["one"], |held, step| {
        if step == 1 {
            held.click("one", "note");
        }
        if step % 12 == 0 {
            held.app.type_text("a");
        }
        held.draws("one", &view(step));
    });
    let most = PACED.start() + 50..=PACED.end() + 50;
    assert!(most.contains(&took[0].1), "{took:?}");
}

/// What the lock of the layout's editing holds back gives nothing back; the word that was being composed
/// as it came goes to the plugin, and gives one.
#[gpui::test]
fn an_act_that_the_lock_holds_back_gives_nothing_back(cx: &mut TestAppContext) {
    let mut held = drawn_out(cx, &["one"]);
    held.drawn("one", &view(100));
    held.app.update(|shell, _, cx| {
        shell.areas.update(cx, |areas, cx| areas.lock(true, cx));
    });
    for (what, shows) in [(pressed("send"), RUN), (typed("note", "word"), 100)] {
        held.app.update(|shell, _, cx| {
            shell.areas.update(cx, |areas, cx| {
                let owner = &areas.owners[&at("one").0];
                let edition = owner.edition.expect("it is there");
                let latest = owner.areas[&surface("one")].latest.as_ref();
                let seen = Seen {
                    kind: Kind::Button,
                    revision: None,
                    run: latest.expect("it was drawn").run.number,
                };
                let act = Happened { act: 1, what, seen };
                areas.happened(&at("one"), edition, &act, cx);
            });
        });
        assert_eq!(held.says("one", "t"), Some(shows.to_string()));
    }
}

/// What waits for less goes when its time comes, also while an area of another plugin waits longer.
#[gpui::test]
fn each_area_goes_on_when_its_own_time_comes(cx: &mut TestAppContext) {
    let mut held = drawn_out(cx, &["one"]);
    held.shows(&["one", "three"]);
    passes(&mut held, NEXT / 2);
    for says in 0..=RUN {
        held.drawn("three", &view(says));
    }
    for widget in ["one", "three"] {
        held.draws(widget, &view(100));
    }
    held.look();
    let last = RUN.to_string();
    for (one, three) in [("100", last.as_str()), ("100", "100")] {
        passes(&mut held, NEXT / 2);
        assert_eq!(held.says("one", "t").as_deref(), Some(one));
        assert_eq!(held.says("three", "t").as_deref(), Some(three));
    }
}

/// Trees and values that come in turns are drawn each at a pace of its own, so thirty times a second;
/// and no more than that however fast they come.
#[gpui::test]
fn trees_and_values_in_turns_are_drawn_thirty_times_a_second_at_most(cx: &mut TestAppContext) {
    // Of the frames of the window, one each 33 ms has something, and then each one has.
    for frames in [2, 1] {
        let (_, took) = ten_seconds(cx, &["one"], |held, step| {
            if step % (frames * 2) == 0 {
                held.draws("one", &view(step));
            } else if step % frames == 0 {
                held.asks("one", counts(&step.to_string()));
            }
        });
        let (drawn, trees) = took[0];
        assert!(drawn <= PACED.end() * 2, "{took:?}");
        if frames == 2 {
            assert_eq!((drawn, trees), (300, 150));
        }
    }
}

/// The first tree that a run draws in an area, its view file and the same tree in another language are
/// there at once after any number of trees, and leave the pace as it was.
#[gpui::test]
fn what_the_person_opens_or_reads_waits_for_no_pace(cx: &mut TestAppContext) {
    let mut held = drawn_out(cx, &["one"]);
    for (language, says) in [(Preference::PtBr, "Ir"), (Preference::En, "Go")] {
        held.app.update(|_, _, cx| speaks(language, cx));
        assert_eq!(held.says("one", "send").as_deref(), Some(says));
        held.follow();
    }
    let stop = held.plugins.send(Message::Stop(at("one").0));
    assert!(stop.is_ok());
    held.follow();
    assert_eq!(held.says("one", "file").as_deref(), Some("File"));
    let resumed = held.plugins.send(Message::Resume(at("one").0));
    assert!(resumed.is_ok());
    held.follow();
    held.drawn("one", &view(200));
    assert_eq!(held.says("one", "t").as_deref(), Some("200"));
    held.drawn("one", &view(201));
    assert_eq!(held.says("one", "t").as_deref(), Some("200"), "it waits");
    passes(&mut held, NEXT);
    assert_eq!(held.says("one", "t").as_deref(), Some("201"));
}

/// A tree is never there before what its plugin set before it: it waits with that.
#[gpui::test]
fn a_tree_waits_with_what_was_set_before_it(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "three"]);
    held.drawn("one", &view(0));
    held.click("one", "send");
    for says in 1..=RUN {
        held.asks("one", counts(&says.to_string()));
        held.look();
    }
    assert_eq!(held.says("one", "count"), Some(RUN.to_string()));
    held.asks("one", counts("100"));
    held.look();
    assert_eq!(held.says("one", "count"), Some(RUN.to_string()));
    // The person was here last, and another plugin has something that may go.
    held.draws("one", &view(1));
    held.draws("three", &view(1));
    held.look();
    assert_eq!(held.says("three", "t").as_deref(), Some("1"));
    assert_eq!(held.says("one", "t").as_deref(), Some("0"));
    assert_eq!(held.says("one", "count"), Some(RUN.to_string()));
    passes(&mut held, NEXT);
    assert_eq!(held.says("one", "t").as_deref(), Some("1"));
    assert_eq!(held.says("one", "count").as_deref(), Some("100"));
    // What is set waits no more than a tree once the person does something.
    held.asks("one", counts("101"));
    held.look();
    assert_eq!(held.says("one", "count").as_deref(), Some("100"));
    held.click("one", "send");
    assert_eq!(held.says("one", "count").as_deref(), Some("101"));
}

/// What is set goes with the first tree of any area, so another one of the plugin may show it a moment
/// before a tree that was drawn there earlier.
#[gpui::test]
fn what_is_set_goes_with_the_first_tree_of_any_area(cx: &mut TestAppContext) {
    let mut held = drawn_out(cx, &["one"]);
    held.shows(&["one", "two"]);
    held.drawn("one", &view(100));
    held.asks("one", counts("later"));
    held.draws("two", &view(1));
    held.look();
    for (widget, says) in [("one", RUN.to_string()), ("two", "1".to_owned())] {
        assert_eq!(held.says(widget, "t"), Some(says));
        assert_eq!(held.says(widget, "count").as_deref(), Some("later"));
    }
    passes(&mut held, NEXT);
    assert_eq!(held.says("one", "t").as_deref(), Some("100"));
}

/// An area that opens while what its plugin set waits has its view file and its first tree with that,
/// and one of another plugin at once.
#[gpui::test]
fn what_opens_waits_with_what_its_plugin_set(cx: &mut TestAppContext) {
    let mut held = set_out(cx, "one");
    held.asks("one", counts("100"));
    held.look();
    held.shows(&["one", "two", "three"]);
    assert_eq!(held.says("three", "file").as_deref(), Some("File"));
    assert_eq!(held.says("two", "file"), None);
    passes(&mut held, NEXT);
    assert_eq!(held.says("two", "file").as_deref(), Some("File"));
    assert_eq!(held.says("one", "count").as_deref(), Some("100"));
    held.asks("one", counts("101"));
    held.drawn("two", &view(1));
    assert_eq!(held.says("two", "file").as_deref(), Some("File"));
    passes(&mut held, NEXT);
    assert_eq!(held.says("two", "t").as_deref(), Some("1"));
    assert_eq!(held.says("two", "count").as_deref(), Some("101"));
    assert!(!waits(&held));
}

/// Where the work takes longer than a pace has between two, what is set meanwhile is merged and holds
/// back no tree for good: each area has its own, and the last value.
#[gpui::test]
fn what_is_set_without_end_holds_back_no_tree(cx: &mut TestAppContext) {
    const TAKES: Duration = Duration::from_millis(100);
    let mut held = Held::new(cx);
    held.shows(&["one", "two"]);
    for widget in ["one", "two"] {
        held.drawn(widget, &view(0));
    }
    held.app.update(|shell, _, cx| {
        shell.areas.update(cx, |areas, _| areas.takes = TAKES);
    });
    let before = draws(&held, "one");
    for step in 1..=60 {
        held.asks("one", counts(&step.to_string()));
        if step == 10 {
            held.draws("one", &view(1));
            held.draws("two", &view(1));
        }
        held.look();
        passes(&mut held, Duration::from_micros(16_667));
        if step == 40 {
            for widget in ["one", "two"] {
                assert_eq!(held.says(widget, "t").as_deref(), Some("1"), "{widget}");
            }
        }
    }
    let took = draws(&held, "one") - before;
    assert!((9..=11).contains(&took), "{took}");
    passes(&mut held, TAKES * 2);
    for widget in ["one", "two"] {
        assert_eq!(held.says(widget, "count").as_deref(), Some("60"));
    }
    assert!(!waits(&held));
}

/// What waits for its pace goes with the run that drew and set it, whether the person stops the plugin
/// or it is updated, and no timer runs for it any more.
#[gpui::test]
fn what_waits_goes_with_its_run(cx: &mut TestAppContext) {
    for is_updated in [false, true] {
        let mut held = drawn_out(cx, &["one"]);
        for says in 0..=RUN {
            held.asks("one", counts(&says.to_string()));
            held.look();
        }
        held.drawn("one", &view(100));
        assert!(waits(&held));
        if is_updated {
            held.updates("one", "2.0.0");
        } else {
            let stop = held.plugins.send(Message::Stop(at("one").0));
            assert!(stop.is_ok());
        }
        held.follow();
        assert!(!waits(&held));
        assert_eq!(held.says("one", "file").as_deref(), Some("File"));
        passes(&mut held, NEXT * 100);
        assert_eq!(held.says("one", "file").as_deref(), Some("File"));
        if !is_updated {
            let resumed = held.plugins.send(Message::Resume(at("one").0));
            assert!(resumed.is_ok());
            held.follow();
        }
        held.drawn("one", &view(1));
        assert_eq!(held.says("one", "t").as_deref(), Some("1"));
        assert_eq!(held.says("one", "count"), None, "{is_updated}");
    }
}

/// What waits as its area goes behind another tab is there when that is in view again.
#[gpui::test]
fn what_waits_is_there_when_its_area_comes_back(cx: &mut TestAppContext) {
    for passed in [Duration::ZERO, NEXT] {
        let mut held = drawn_out(cx, &["one"]);
        held.drawn("one", &view(100));
        assert!(waits(&held));
        held.wants(&[("one", Placement::Hidden)]);
        passes(&mut held, passed);
        held.shows(&["one"]);
        passes(&mut held, NEXT - passed);
        assert_eq!(held.says("one", "t").as_deref(), Some("100"));
        assert!(!waits(&held));
    }
}

/// A plugin that draws nothing for long may draw as many at once as at first, and no more.
#[gpui::test]
fn a_rest_gives_back_one_first_run(cx: &mut TestAppContext) {
    let mut held = drawn_out(cx, &["one"]);
    passes(&mut held, NEXT * 1_000);
    for says in 101..=100 + RUN {
        held.drawn("one", &view(says));
        assert_eq!(held.says("one", "t"), Some(says.to_string()));
    }
    held.drawn("one", &view(200));
    assert_eq!(held.says("one", "t"), Some((100 + RUN).to_string()));
}

/// A timer runs only while something waits: none once an area closed that something waited for.
#[gpui::test]
fn no_timer_runs_while_nothing_waits(cx: &mut TestAppContext) {
    let mut held = drawn_out(cx, &["one"]);
    assert!(!waits(&held));
    held.drawn("one", &view(100));
    assert!(waits(&held));
    // What comes meanwhile takes its place, and puts nothing off.
    passes(&mut held, NEXT / 2);
    held.drawn("one", &view(101));
    assert_eq!(held.says("one", "t"), Some(RUN.to_string()));
    passes(&mut held, NEXT / 2);
    assert_eq!(held.says("one", "t").as_deref(), Some("101"));
    assert!(!waits(&held));
    held.drawn("one", &view(102));
    assert!(waits(&held));
    held.wants(&[]);
    assert!(!waits(&held));
    passes(&mut held, NEXT * 100);
    assert!(!waits(&held));
}
