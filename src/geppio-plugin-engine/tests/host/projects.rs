//! A plugin that reads the projects (`plugins/shelf`), from the module its author writes to the
//! views that the application makes, which are the test's: it sees its own, hears that they
//! changed, finds one again by the key it kept, and learns nothing of another plugin's.

use geppio_plugin_api::{Capability, ProjectKey};
use geppio_plugin_host::{SeenProject, Views};

use super::*;

/// The shelf and what it sees.
struct Shelf {
    lab: Lab,
    id: InstallationId,
    place: ProjectViews,
    read: usize,
}

fn seen(n: u8, name: &str, trusted: bool) -> SeenProject {
    SeenProject {
        key: ProjectKey::from_bytes([n; 16]),
        name: name.to_owned(),
        trusted,
    }
}

impl Shelf {
    /// It is installed, with its own code or with `code`, and does not run.
    fn new(code: Option<&'static str>) -> Shelf {
        let place = ProjectViews::default();
        let mut lab = Lab::with(Options {
            setup: Setup {
                projects: place.clone(),
                ..setup(GrantStore::new())
            },
            ..Options::default()
        });
        let mut plugin = plugin!("shelf");
        plugin.code = code.map_or(plugin.code, str::as_bytes);
        let id = lab.install(plugin);
        Shelf {
            lab,
            id,
            place,
            read: 0,
        }
    }

    /// The person lets it read projects.
    fn permitted(mut self) -> Shelf {
        let give = Give::Capability {
            capability: Capability::ProjectsRead,
            scope: None,
            lifetime: Lifetime::UntilRevoked,
        };
        let given = self.lab.host.control().give(self.id, give);
        given.expect("it may have it");
        self
    }

    /// It sees `own` from here on, and the second installation `others`.
    fn share(&self, own: Vec<SeenProject>, others: Vec<SeenProject>) {
        let manifest = plugin!("shelf").manifest();
        let mut views = Views::default();
        views.give(installation_of(&manifest, 1), own);
        views.give(installation_of(&manifest, 2), others);
        self.place.set(views);
    }

    /// The lines of its log since the last look.
    fn says(&mut self) -> Vec<String> {
        self.lab.take_lines(self.id, &mut self.read)
    }
}

#[test]
fn a_plugin_lists_its_projects_and_hears_that_they_changed() {
    on_host_thread(|| {
        let mut shelf = Shelf::new(None).permitted();
        shelf.lab.start_up();
        assert_eq!(
            shelf.says(),
            ["no list"],
            "the application has not read it yet"
        );
        shelf.share(Vec::new(), Vec::new());
        shelf.lab.later(0);
        assert_eq!(shelf.says(), ["nothing"]);
        let site = seen(1, "Site", true);
        shelf.share(vec![site, seen(2, "Notes", false)], Vec::new());
        shelf.lab.later(0);
        assert_eq!(shelf.says(), ["Site, trusted; Notes, restricted"]);
        shelf.share(vec![seen(1, "Site", false)], Vec::new());
        shelf.lab.later(0);
        assert_eq!(shelf.says(), ["Site, restricted"]);
        shelf.lab.later(0);
        assert!(shelf.says().is_empty(), "nothing changed since");
        assert_eq!(shelf.lab.ends(shelf.id), []);
    });
}

/// What a plugin keeps of a project is its key: it is worth something for as long as the project is
/// shared, and nothing after.
#[test]
fn a_kept_key_finds_the_project_again_while_it_is_shared() {
    on_host_thread(|| {
        let mut shelf = Shelf::new(None).permitted();
        shelf.share(vec![seen(1, "Site", true)], Vec::new());
        shelf.lab.later(0);
        shelf.lab.start_up();
        assert_eq!(shelf.says(), ["Site, trusted"]);
        // The person gives it another name.
        shelf.share(vec![seen(1, "Shop", true)], Vec::new());
        shelf.lab.later(0);
        assert_eq!(shelf.says(), ["Shop, trusted"]);
        shelf.lab.restart(shelf.id);
        assert_eq!(shelf.says(), ["again: Shop, trusted", "Shop, trusted"]);
        // It is another plugin's now.
        shelf.share(Vec::new(), vec![seen(1, "Shop", true)]);
        shelf.lab.later(0);
        assert_eq!(shelf.says(), ["nothing"]);
        shelf.lab.restart(shelf.id);
        assert_eq!(shelf.says(), ["again: denied project", "nothing"]);
        // It kept the key all the same, which finds the project once it is shared again.
        let stopped = shelf.lab.host.control().stop(shelf.id);
        stopped.expect("stopped");
        shelf.share(vec![seen(1, "Shop", true)], Vec::new());
        shelf.lab.later(0);
        shelf.lab.start_up();
        assert_eq!(shelf.says(), ["again: Shop, trusted", "Shop, trusted"]);
    });
}

/// One that another installation sees, one that nobody does and one that never was are one to the
/// plugin; what is no key is its own mistake.
#[test]
fn a_project_of_another_plugin_is_one_that_is_not_there() {
    on_host_thread(|| {
        let mut shelf = Shelf::new(Some(
            r#"const all = { own: "01".repeat(16), other: "02".repeat(16),
              none: "03".repeat(16), empty: "", folder: "C:\\work\\site" };
            for (const [name, key] of Object.entries(all)) {
              try {
                geppio.log.info(name + ": " + JSON.stringify(await geppio.projects.get(key)));
              } catch (error) {
                const { code, reason, field } = error;
                geppio.log.info(name + ": " + JSON.stringify({ code, reason, field }));
              }
            }"#,
        ))
        .permitted();
        shelf.share(vec![seen(1, "Site", true)], vec![seen(2, "Secret", true)]);
        shelf.lab.start_up();
        let key = "01".repeat(16);
        let not_there = r#"{"code":"denied","reason":"project"}"#;
        let no_key = r#"{"code":"invalid","reason":"params","field":"/project"}"#;
        assert_eq!(
            shelf.says(),
            [
                format!(r#"own: {{"key":"{key}","name":"Site","trusted":true}}"#),
                format!("other: {not_there}"),
                format!("none: {not_there}"),
                format!("empty: {no_key}"),
                format!("folder: {no_key}"),
            ]
        );
    });
}

/// Without the permission it is not even told whether there are projects.
#[test]
fn a_plugin_that_may_not_read_projects_is_told_nothing_of_them() {
    on_host_thread(|| {
        let mut shelf = Shelf::new(Some(
            r#"const why = (error) => geppio.log.info(error.code + " " + error.reason);
            geppio.projects.on("changed", () => geppio.log.info("changed"));
            await geppio.projects.list().catch(why);
            await geppio.projects.get("01".repeat(16)).catch(why);
            await geppio.projects.get("02".repeat(16)).catch(why);"#,
        ));
        shelf.share(vec![seen(1, "Site", true)], Vec::new());
        shelf.lab.start_up();
        assert_eq!(shelf.says(), ["denied noGrant"; 3]);
        shelf.share(Vec::new(), Vec::new());
        shelf.lab.later(0);
        assert!(shelf.says().is_empty());
    });
}
