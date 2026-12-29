use geppio_plugin_host::authority::Policy;

use super::*;
use crate::plugins_ui::files_of;
use crate::testkit;

fn names() -> String {
    let all: Vec<_> = PLUGINS.iter().map(|one| one.name).collect();
    all.join(",")
}

/// Every one can be named, all of them together too, and has each file that its manifest names: the
/// window reads its texts, its widgets and its view files from them.
#[test]
fn a_test_plugin_has_the_files_that_it_names() {
    let had = had(&names()).expect("they are test plugins");
    assert!(had.runs());
    assert_eq!(had.installed.len(), PLUGINS.len());
    let read = files_of(&had);
    let known = had.known.all().expect("what they are is known");
    for (one, known) in had.installed.iter().zip(known) {
        assert_eq!(one.installation, *known);
        let named = one.manifest.files();
        let there = &had.files[&known.id()];
        assert_eq!(there.len(), named.len());
        assert!(named.iter().all(|path| there.contains_key(*path)));
        assert!(read(known.id()).is_some(), "{known:?}");
    }
    assert!(read(InstallationId::from_bytes([1; 16])).is_none());
}

#[test]
fn a_name_that_is_no_test_plugin_is_refused() {
    let first = PLUGINS[0].name;
    for (names, wrong) in [
        ("", ""),
        ("ticker", "ticker"),
        (&*format!("{first},"), ""),
        (&*format!("{first} "), &*format!("{first} ")),
        (&*format!("{first},{first}"), first),
    ] {
        assert_eq!(had(names), Err(Problem::Name(wrong.to_owned())), "{names}");
    }
}

/// What the file has for them before the thread starts, once and again over the same folder. It is
/// read as if everything were allowed, or what is there in excess would be left out here too.
#[test]
fn a_test_plugin_may_have_its_widgets_and_nothing_else() {
    let root = testkit::Profile::create();
    let profile = testkit::served_profile(&root.0);
    let mut options = Options {
        writes: crate::writes::Writes::start(&profile),
        profile: Some(profile.clone()),
        test_plugins: Some(names()),
        ..Options::default()
    };
    for start in 1..=2 {
        self::start(&mut options).expect("they are allowed");
        let had = &options.plugins;
        let file = GrantsFile::new(profile.clone(), None);
        let now = Time::from_millis(0);
        let known = had.known.all().expect("what they are is known");
        let store = file.load(known, &Policy::open(), now);
        let store = store.expect("the file of the permissions");
        let given: Vec<_> = store.grants().collect();
        assert_eq!(given.len(), had.installed.len(), "start {start}");
        for (grant, one) in given.iter().zip(&had.installed) {
            assert_eq!(grant.holder(), &one.installation);
            let widget = geppio_plugin_host::Subject::Capability(Capability::Widget);
            assert_eq!(*grant.subject(), widget);
        }
        assert_eq!(store.advanced_modes().count(), 0);
    }
}

/// Nobody's own data folder has a permission written in it for them, whatever let the names through.
#[test]
fn test_plugins_need_a_disposable_data_folder() {
    let root = testkit::Profile::create();
    let own = geppio_fs::profile::locate::owner(&geppio_fs::RealDisk, root.0.to_str());
    let own = own.expect("a folder that nothing is in");
    let profile = geppio_fs::Profile::new(geppio_fs::RealDisk, own).expect("a data folder");
    let mut options = Options {
        writes: crate::writes::Writes::start(&profile),
        profile: Some(profile),
        test_plugins: Some(names()),
        ..Options::default()
    };
    assert_eq!(start(&mut options), Err(Problem::Owned));
    assert_eq!(options.plugins, Had::default());
    drop(options);
    let mut there = std::fs::read_dir(&root.0).expect("the folder");
    assert!(there.next().is_none(), "nothing was written");
}

/// Without a folder to write in, or without being asked for, a start has none of them.
#[test]
fn test_plugins_need_a_data_folder_and_a_name() {
    let mut options = Options::default();
    assert_eq!(start(&mut options), Ok(()));
    assert_eq!(options.plugins, Had::default());
    options.test_plugins = Some(names());
    assert_eq!(start(&mut options), Err(Problem::Folder));
    assert_eq!(options.plugins, Had::default());
}
