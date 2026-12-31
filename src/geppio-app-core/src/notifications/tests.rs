//! The list behind the bell: its order, its limit and what leaves, and what the person does in it.
use super::*;

/// GeppIO's own about `subject`.
fn own(subject: &str) -> Notification {
    let text = Text::new(Msg::CommonOptionsNamed).arg("Contador");
    Notification::own(subject, Level::Warning, Msg::NotificationsTitle, text, 0.0)
}

/// What the plugin `id` says about `subject`.
fn plugins(id: &str, subject: &str) -> Notification {
    Notification::of_plugin(id, "Notes", subject, Level::Info, "Saved", 0.0)
}

fn plugin(id: &str) -> Owner {
    Owner::Plugin(id.into())
}

fn list(items: impl IntoIterator<Item = Notification>) -> Notifications {
    let mut list = Notifications::default();
    items.into_iter().for_each(|item| list.post(item));
    list
}

fn subjects(list: &Notifications) -> Vec<&str> {
    let items = list.items().iter();
    items.map(|item| item.subject.as_str()).collect()
}

/// How many `owner` has in the list.
fn count(list: &Notifications, owner: &Owner) -> usize {
    let items = list.items().iter();
    items.filter(|item| item.owner == *owner).count()
}

#[test]
fn the_newest_is_first_and_the_oldest_leaves_a_full_list() {
    let list = list((0..25).map(|i| own(&i.to_string())));
    let kept: Vec<String> = (5..25).rev().map(|i: i32| i.to_string()).collect();
    assert_eq!(kept.len(), MAX_NOTIFICATIONS);
    assert_eq!(subjects(&list), kept);
}

#[test]
fn one_that_posts_without_end_takes_no_more_than_an_equal_share() {
    let mut list = list((0..19).map(|i| own(&i.to_string())));
    for i in 0..100 {
        list.post(plugins("loud", &i.to_string()));
    }
    let owners = [Owner::Geppio, plugin("loud")];
    assert_eq!(owners.map(|owner| count(&list, &owner)), [10, 10]);
    assert_eq!(
        list.items()[0].subject,
        "99",
        "of each the newest ones stay"
    );
    assert_eq!(list.items()[MAX_NOTIFICATIONS - 1].subject, "9");
}

#[test]
fn what_others_have_less_of_stays() {
    let mut list = list([own("first"), plugins("quiet", "kept"), own("second")]);
    for i in 0..100 {
        list.post(plugins("loud", &i.to_string()));
    }
    assert_eq!(list.items().len(), MAX_NOTIFICATIONS);
    assert_eq!(count(&list, &plugin("loud")), MAX_NOTIFICATIONS - 3);
    assert_eq!(list.items()[0].subject, "99", "its newest ones stay");
    assert_eq!(list.items()[MAX_NOTIFICATIONS - 4].subject, "83");
    // Between two that have as many, the oldest entry leaves: here one of GeppIO's.
    let (mine, theirs) = (
        |i: i32| own(&i.to_string()),
        |i: i32| plugins("loud", &i.to_string()),
    );
    let mut even = self::list((0..9).map(mine).chain((0..9).map(theirs)));
    for subject in ["a", "b", "c"] {
        even.post(plugins("quiet", subject));
    }
    let owners = [Owner::Geppio, plugin("loud"), plugin("quiet")];
    assert_eq!(owners.map(|owner| count(&even, &owner)), [8, 9, 3]);
}

/// Twenty others after one that stays: the oldest of them leaves in its place.
#[test]
fn what_stays_is_pushed_out_by_no_other() {
    let others = || (0..MAX_NOTIFICATIONS).map(|i| own(&i.to_string()));
    let mut full = list(std::iter::once(own("stays").staying()).chain(others()));
    assert_eq!(full.items().len(), MAX_NOTIFICATIONS);
    assert_eq!(subjects(&full)[MAX_NOTIFICATIONS - 2..], ["1", "stays"]);
    // It goes as any other when it is so no more.
    full.remove(&Owner::Geppio, "stays");
    assert_eq!(subjects(&full).last(), Some(&"1"));
    // A plugin's own words stay for nobody's sake but GeppIO's.
    let loud = (0..MAX_NOTIFICATIONS).map(|i| plugins("a", &i.to_string()));
    let full = list(std::iter::once(plugins("a", "stays").staying()).chain(loud));
    assert!(!subjects(&full).contains(&"stays"));
    // Of nothing but such the list is no longer than of others.
    let full = list(others().chain([own("last")]).map(Notification::staying));
    assert_eq!(full.items().len(), MAX_NOTIFICATIONS);
    assert_eq!(
        (subjects(&full)[0], subjects(&full).last()),
        ("last", Some(&"1"))
    );
}

#[test]
fn a_subject_posted_again_into_a_full_list_takes_nobody_elses_place() {
    let mut list = list((0..20).map(|i| own(&i.to_string())));
    assert_eq!(list.items().len(), MAX_NOTIFICATIONS);
    list.post(own("5"));
    let others = (0..20).rev().filter(|i| *i != 5);
    let kept: Vec<String> = std::iter::once(5)
        .chain(others)
        .map(|i: i32| i.to_string())
        .collect();
    assert_eq!(kept.len(), MAX_NOTIFICATIONS);
    assert_eq!(subjects(&list), kept);
}

#[test]
fn a_subject_posted_again_takes_the_place_of_its_owners_earlier_one() {
    let mut list = list([own("file"), plugins("a", "file"), plugins("b", "file")]);
    let number = |list: &Notifications, at: usize| list.items()[at].number;
    let (b, a, geppio) = (number(&list, 0), number(&list, 1), number(&list, 2));
    list.act(Action::ReadAll);
    list.post(own("file").detailed("again"));
    assert_eq!(
        list.items().len(),
        3,
        "a plugin's stays, about the same too"
    );
    let top = &list.items()[0];
    assert_eq!((&top.owner, top.read), (&Owner::Geppio, false));
    assert_eq!(top.detail.as_deref(), Some("again"));
    assert!(top.number > b.max(a).max(geppio), "no number comes back");
    assert_eq!((number(&list, 1), number(&list, 2)), (b, a));
    assert_eq!(list.unread(), 1);
}

#[test]
fn the_person_reads_and_takes_away_by_number() {
    let mut list = list([own("0"), plugins("a", "1"), own("2")]);
    assert_eq!(list.unread(), 3);
    let one = list.items()[1].number;
    list.act(Action::Read(one));
    assert_eq!(list.unread(), 2);
    let read: Vec<bool> = list.items().iter().map(|item| item.read).collect();
    assert_eq!(read, [false, true, false]);
    list.act(Action::Dismiss(one));
    assert_eq!(subjects(&list), ["2", "0"]);
    // It went meanwhile.
    list.act(Action::Read(one));
    list.act(Action::Dismiss(one));
    assert_eq!((list.items().len(), list.unread()), (2, 2));
    list.act(Action::ReadAll);
    assert_eq!((list.items().len(), list.unread()), (2, 0));
    let last = list.items()[0].number;
    list.act(Action::Clear);
    assert!(list.items().is_empty());
    list.post(own("3"));
    assert!(list.items()[0].number > last, "no number comes back");
}

#[test]
fn what_one_owner_posted_goes_with_it() {
    let mut list = list([own("0"), plugins("a", "1"), plugins("b", "2"), own("3")]);
    list.post(plugins("a", "4"));
    list.remove_owner(&plugin("a"));
    assert_eq!(subjects(&list), ["3", "2", "0"]);
    list.remove_owner(&Owner::Geppio);
    assert_eq!(subjects(&list), ["2"]);
}

/// What is solved goes, and nothing else that its owner said, nor what another said of the same.
#[test]
fn what_is_so_no_more_goes_alone() {
    let mut list = list([own("0"), own("1"), plugins("a", "1")]);
    list.remove(&Owner::Geppio, "1");
    assert_eq!(subjects(&list), ["1", "0"]);
    assert_eq!(count(&list, &plugin("a")), 1);
    list.remove(&Owner::Geppio, "1");
    assert_eq!(list.items().len(), 2, "it went already");
}

/// A plugin's words are its own, and its title is the name that the person knows it by.
#[test]
fn a_plugins_notification_names_it() {
    let item = Notification::of_plugin("p.id", "Notes", "sync", Level::Error, "Failed", 7.0);
    assert_eq!(item.owner, plugin("p.id"));
    assert_eq!(item.title, TextArg::Plain("Notes".into()));
    assert_eq!(item.message, TextArg::Plain("Failed".into()));
    assert_eq!((item.level, item.at, item.read), (Level::Error, 7.0, false));
    let own = own("file");
    assert_eq!(own.owner, Owner::Geppio);
    assert_eq!(own.title, Msg::NotificationsTitle.into());
}
