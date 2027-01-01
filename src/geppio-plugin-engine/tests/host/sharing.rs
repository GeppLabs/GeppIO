//! Sharing between plugins (`plugins/provider`, `plugins/consumer`, `plugins/stranger`): a call
//! needs both declarations and the person's grant for that directed pair; without the grant it
//! is refused as if the provider were not installed, and the provider never sees it; with it,
//! the provider sees the true caller, and an identity written inside a value is only data. No
//! member or option of the `geppio` global carries an identity, so no frame a plugin can send
//! holds one (what the broker does with such a frame, which only a broken prelude could send,
//! is the host crate's frame-level test: it ends the instance). An edge either side did not
//! declare is refused, a grant for it read from the grants file on disk included.

use std::path::Path;

use geppio_fs::Profile;
use geppio_fs::profile::locate;
use geppio_plugin_api::{Channel, Received};
use geppio_plugin_host::GrantsFile;

use super::*;

#[test]
fn a_call_needs_a_grant_and_the_provider_sees_the_true_caller() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let consumer = lab.install(plugin!("consumer"));
        let mut read = 0;
        lab.start_up();
        let absent = lab.take_lines(consumer, &mut read);
        assert_eq!(absent[0], "plain: denied noGrant");

        // Installed but not granted: the same answers, and the provider never ran.
        let provider = lab.install(plugin!("provider"));
        lab.restart(consumer);
        assert_eq!(lab.take_lines(consumer, &mut read), absent);
        assert_eq!(lab.host.broker().instance_of(provider), None);
        assert!(lab.lines(provider).is_empty());

        lab.give_edge(consumer, provider, EndpointKind::Service, "whoami");
        lab.restart(consumer);
        let refused = "invalid params";
        assert_eq!(
            lab.take_lines(consumer, &mut read),
            [
                r#"plain: local:acme.consumer "hello""#.to_owned(),
                format!(
                    r#"in a value: local:acme.consumer {{"caller":{{"id":"acme.provider","publisher":"local"}},"installation":"{}"}}"#,
                    "0".repeat(32)
                ),
                r#"inherited: local:acme.consumer "hello""#.to_owned(),
                format!("member: {refused}"),
                format!("provider member: {refused}"),
                format!("option: {refused}"),
                format!("option beside a timeout: {refused}"),
                format!("emit member: {refused}"),
            ]
        );
        assert_eq!(
            lab.lines(provider),
            vec!["whoami from local:acme.consumer"; 3],
            "the true caller, whatever the value said"
        );

        // Every frame its instances sent reads, in order, through a channel as strict as the
        // broker's: a frame holds exactly the members of its type, and none is an identity.
        let instances = lab.seen.by_instance("acme.consumer");
        assert_eq!(instances.len(), 3);
        let requests = |frames: &[Vec<u8>]| {
            frames
                .iter()
                .filter(|bytes| String::from_utf8_lossy(bytes).contains(r#""type":"request""#))
                .count()
        };
        assert_eq!(
            requests(&instances[2]),
            3,
            "the refused attempts sent nothing"
        );
        for frames in instances {
            let mut channel = Channel::new(plugin!("consumer").manifest().level());
            for bytes in frames {
                let received = channel.receive(&bytes);
                assert!(
                    matches!(received, Ok(Received::Frame(_))),
                    "{received:?}: {}",
                    String::from_utf8_lossy(&bytes)
                );
            }
        }
        assert!(lab.ends(consumer).iter().all(|cause| !cause.failure()));
    });
}

/// Where the tests' grants file lives on the in-memory disk.
const DATA: &str = r"C:\Temp\geppio-test-sharing";
const APP_DATA: &str = r"C:\Users\x\AppData\Roaming";

/// A grants file holding grants for edges the manifests do not declare: the stranger's call to
/// `whoami`, which it never declared it consumes, and to `secret`, which the provider never
/// exposed. Written by hand, as something other than the host would write it.
fn forged(provider: &Installation, stranger: &Installation) -> String {
    let who = |installation: &Installation| {
        format!(
            r#"{{"publisher":"local","id":"{}","installation":"{}"}}"#,
            installation.plugin().id.as_str(),
            installation.id()
        )
    };
    let edge = |name: &str, purpose: &str, exposure: &str| {
        format!(
            r#"{{"holder":{},"provider":{},"kind":"service","name":"{name}","version":1,"protected":false,"purpose":{{"en":"{purpose}"}},"exposurePurpose":{{"en":"{exposure}"}},"source":"person","given":{WALL_MS},"used":{WALL_MS},"waiting":false}}"#,
            who(stranger),
            who(provider)
        )
    };
    format!(
        r#"{{"kind":"geppio-plugin-grants","version":2,"advanced":[],"capabilities":[],"edges":[{},{}],"programs":[],"folders":[]}}"#,
        edge("whoami", "Asks who it is.", "Tells a caller who it is."),
        edge("secret", "Reads a secret.", "Reads a secret.")
    )
}

/// The stranger's answers, the provider's log and whether it ever ran, and how many grants the
/// host holds, with the forged grants file on disk or without one.
fn stranger(with_file: bool) -> (Vec<String>, Vec<String>, bool, usize) {
    let provider_plugin = plugin!("provider");
    let stranger_plugin = plugin!("stranger");
    let installed = [
        installation_of(&provider_plugin.manifest(), 1),
        installation_of(&stranger_plugin.manifest(), 2),
    ];
    let mut setup = setup(GrantStore::new());
    if with_file {
        let disk = MemoryDisk::new();
        disk.add_folders(DATA).expect("a data folder");
        disk.add_folders(APP_DATA).expect("an app data folder");
        let file = format!(r"{DATA}\plugin-grants.json");
        let text = forged(&installed[0], &installed[1]);
        disk.add_file(&file, text.as_bytes())
            .expect("the forged file");
        let location = locate::test(&disk, DATA, Path::new(r"C:\Temp"), Some(APP_DATA))
            .expect("the data folder");
        let profile = Profile::unbound(disk.clone(), location).expect("a profile");
        let grants = GrantsFile::new(profile, None);
        setup.grants = grants
            .load(&installed, &Policy::open(), Time::from_millis(WALL_MS))
            .expect("the file reads");
        setup.file = Some(grants);
    }
    let mut lab = Lab::with(Options {
        setup,
        ..Options::default()
    });
    let provider = lab.install(provider_plugin);
    let stranger = lab.install(stranger_plugin);
    lab.start_up();
    let ran = !lab.seen.frames_of("acme.provider").is_empty();
    let grants = lab.host.broker().grants().grants().count();
    (lab.lines(stranger), lab.lines(provider), ran, grants)
}

#[test]
fn an_edge_either_side_did_not_declare_is_refused_even_with_a_grant_on_disk() {
    let (plain, with_file) = on_host_thread(|| (stranger(false), stranger(true)));
    let answers = ["whoami: denied notDeclared", "secret: denied noGrant"];
    assert_eq!(plain.0, answers);
    assert_eq!(with_file.0, answers, "the grants on disk change nothing");
    assert_eq!(
        with_file.3, 2,
        "the forged grants were read, and wait for the person"
    );
    for (_, provider_log, ran, _) in [plain, with_file] {
        assert!(provider_log.is_empty());
        assert!(!ran, "the provider never ran");
    }
}
