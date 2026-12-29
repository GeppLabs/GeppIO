//! Which widgets the window hears of, and when. None of it starts a plugin, but for what is given
//! by an act of a plugin that runs.

use super::*;

/// The widgets that are listed, by name, in that order.
fn names(held: &Held) -> Vec<String> {
    held.areas(|areas| {
        let listed = areas.listed().iter();
        listed.map(|own| own.key.1.as_str().to_owned()).collect()
    })
}

/// How many times the window hears of a list, while the subscription lives.
fn heard(held: &mut Held) -> (Rc<Cell<usize>>, Subscription) {
    let count = Rc::new(Cell::new(0));
    let own = Rc::clone(&count);
    let subscription = held.app.update(|shell, _, cx| {
        cx.subscribe(&shell.areas, move |_, _, _: &ListChanged, _| {
            own.set(own.get() + 1);
        })
    });
    (count, subscription)
}

/// All of them, as their plugins are installed ([`reads`]).
const ALL: [&str; 6] = ["five", "six", "three", "four", "one", "two"];
/// The same without those of the first plugin.
const OTHERS: [&str; 4] = ["five", "six", "three", "four"];

#[gpui::test]
fn the_widgets_are_in_the_order_of_the_installed_plugins(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    assert_eq!(names(&held), ALL);
    let plugins: Vec<_> = held.areas(|areas| {
        let listed = areas.listed().iter();
        listed.map(|own| own.plugin.to_string()).collect()
    });
    assert_eq!(plugins, ["Notes"; 6]);
    // One that is updated keeps its place.
    held.updates("one", "2.0.0");
    held.follow();
    assert_eq!(names(&held), ALL);
    assert_eq!(held.ran.starts(), 0);
}

/// The person decides which plugin has its widgets in the catalog, whether or not it ever ran.
#[gpui::test]
fn what_a_plugin_may_not_have_is_not_listed(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    let of = id(owner("one"));
    held.revokes("one");
    held.follow();
    assert_eq!(names(&held), OTHERS);
    held.gives("one");
    held.follow();
    assert_eq!(names(&held), ALL);
    let off = held.host.host().control().disable(of);
    off.expect("it is there");
    held.follow();
    assert_eq!(names(&held), OTHERS, "as if it were not there");
    let on = held.host.host().control().resume(of);
    on.expect("it is there");
    held.follow();
    assert_eq!(names(&held), ALL);
    // To pause one takes nothing away.
    let paused = held.host.host().control().pause(of);
    paused.expect("it is there");
    held.follow();
    assert_eq!(names(&held), ALL);
    assert_eq!(held.ran.starts(), 0);
}

/// While the files of an update are read the window goes on with the list that it has: one that is
/// made again for nothing would show, for a moment, that the plugin is not there.
#[gpui::test]
fn an_update_takes_no_widget_away_meanwhile(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    let (count, subscription) = heard(&mut held);
    held.updates("one", "2.0.0");
    held.follow();
    assert_eq!((names(&held).len(), count.get()), (ALL.len(), 0));
    // One whose files cannot be read has none.
    folder(&held.views).without_tables = true;
    held.updates("one", "3.0.0");
    held.follow();
    assert_eq!(
        (names(&held), count.get()),
        (OTHERS.map(String::from).to_vec(), 1)
    );
    drop(subscription);
}

/// The window hears of the list once, however much of it moved, and has it in the language of now.
#[gpui::test]
fn the_list_is_in_the_language_of_the_person(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    let (count, subscription) = heard(&mut held);
    held.app.update(|_, _, cx| speaks(Preference::PtBr, cx));
    held.follow();
    assert_eq!(count.get(), 1);
    let (plugin, title) = held.areas(|areas| {
        let own = &areas.listed()[0];
        (own.plugin.clone(), own.widget.declared.title.clone())
    });
    assert_eq!(plugin, "Notas");
    assert_eq!(title, "\u{c1}rea".to_owned().into());
    drop(subscription);
}

/// A thread that starts after the other one was over is followed as that one was.
#[gpui::test]
fn the_list_follows_the_thread_that_started_since(cx: &mut TestAppContext) {
    let mut held = Held::new(cx).another(|_| {});
    held.follow();
    assert_eq!(names(&held), ALL);
    held.revokes("one");
    held.follow();
    assert_eq!(names(&held), OTHERS);
}

/// The list is part of what stays once the plugins' thread is over: nothing says that a plugin is
/// not there any more.
#[gpui::test]
fn the_list_stays_when_the_plugins_thread_is_over(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    let (count, subscription) = heard(&mut held);
    held.follows(Report {
        over: Some(Over::Ended),
        ..Report::default()
    });
    assert_eq!((names(&held).len(), count.get()), (ALL.len(), 0));
    // Nor when the list would be made again.
    held.app.update(|_, _, cx| speaks(Preference::PtBr, cx));
    assert_eq!((names(&held).len(), count.get()), (ALL.len(), 0));
    drop(subscription);
}
