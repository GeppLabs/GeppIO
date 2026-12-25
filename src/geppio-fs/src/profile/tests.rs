use std::path::Path;

use super::*;
use crate::atomic::Staging;
use crate::disk::memory::MemoryDisk;

const APP_DATA: &str = r"C:\Users\x\AppData\Roaming";
const OWN: &str = r"C:\Users\x\AppData\Roaming\GeppLabs\GeppIO";
const TEMP: &str = r"C:\Temp";

fn disk() -> MemoryDisk {
    let disk = MemoryDisk::new();
    disk.add_folders(APP_DATA).unwrap();
    disk.add_folders(TEMP).unwrap();
    // Both foreign folders exist, with content.
    for foreign in locate::FOREIGN {
        disk.add_folders(&format!(r"{APP_DATA}\{foreign}")).unwrap();
        disk.add_file(&format!(r"{APP_DATA}\{foreign}\settings.json"), b"{}")
            .unwrap();
    }
    disk
}

fn owner(disk: &MemoryDisk) -> Result<Profile<MemoryDisk>, FsError> {
    let location = locate::owner(disk, Some(APP_DATA))?;
    Profile::unbound(disk.clone(), location)
}

fn foreign_touched(disk: &MemoryDisk) -> Vec<String> {
    disk.touched()
        .into_iter()
        .filter(|path| {
            locate::FOREIGN.iter().any(|foreign| {
                let folder = format!(r"{APP_DATA}\{foreign}").to_lowercase();
                let path = path.to_lowercase();
                path == folder || path.starts_with(&format!(r"{folder}\"))
            })
        })
        .collect()
}

#[test]
fn the_owner_folder_is_used_and_created_without_reaching_foreign_folders() {
    let disk = disk();
    let profile = owner(&disk).unwrap();
    assert_eq!(profile.path().as_str(), OWN);
    assert_eq!(profile.kind(), ProfileKind::Owner);
    // Nothing exists yet: reads find nothing and create nothing.
    assert_eq!(profile.read(ProfileFile::Preferences, 64), Ok(None));
    assert!(!disk.exists(&format!(r"{APP_DATA}\GeppLabs")));
    // The first write creates the vendor and application folders.
    profile
        .write(ProfileFile::Preferences, b"{}", &Expect::Any, 64)
        .unwrap();
    assert_eq!(
        disk.file(&format!(r"{OWN}\preferences.json")).unwrap(),
        b"{}"
    );
    let read = profile.read(ProfileFile::Preferences, 64).unwrap().unwrap();
    assert_eq!(read.bytes, b"{}");
    assert_eq!(
        profile.file_path(ProfileFile::Workbench).unwrap().as_str(),
        format!(r"{OWN}\workbench.json")
    );
    assert!(
        foreign_touched(&disk).is_empty(),
        "{:?}",
        foreign_touched(&disk)
    );
}

#[test]
fn links_and_junctions_in_the_owner_folders_are_refused_unopened() {
    for (vendor_link, app_link) in [(true, false), (false, true)] {
        let disk = disk();
        let vendor = format!(r"{APP_DATA}\GeppLabs");
        if vendor_link {
            disk.add_link(&vendor, &format!(r"{APP_DATA}\geppio"))
                .unwrap();
        } else {
            disk.add_folders(&vendor).unwrap();
            disk.add_link(OWN, &format!(r"{APP_DATA}\geppio-native"))
                .unwrap();
        }
        assert_eq!(
            owner(&disk).err(),
            Some(FsError::Link),
            "{vendor_link} {app_link}"
        );
        assert!(
            foreign_touched(&disk).is_empty(),
            "{:?}",
            foreign_touched(&disk)
        );
    }
    // A file where a folder goes, and a placeholder.
    let disk = disk();
    disk.add_file(&format!(r"{APP_DATA}\GeppLabs"), b"x")
        .unwrap();
    assert_eq!(owner(&disk).err(), Some(FsError::Kind));
    let disk = disk_with_placeholder();
    assert_eq!(owner(&disk).err(), Some(FsError::Link));
    // No APPDATA, or a relative one: no data folder.
    assert_eq!(locate::owner(&disk, None).err(), Some(FsError::Profile));
    assert_eq!(
        locate::owner(&disk, Some("Roaming")).err(),
        Some(FsError::Profile)
    );
}

fn disk_with_placeholder() -> MemoryDisk {
    let disk = disk();
    disk.add_folders(&format!(r"{APP_DATA}\GeppLabs")).unwrap();
    disk.add_placeholder(OWN).unwrap();
    disk
}

#[test]
fn a_folder_swapped_after_it_was_found_is_refused() {
    let disk = disk();
    let profile = owner(&disk).unwrap();
    profile
        .write(ProfileFile::Workbench, b"um", &Expect::Any, 64)
        .unwrap();
    // Another folder under the same name: the identity fixed first no longer matches.
    disk.rename_entry(OWN, &format!(r"{APP_DATA}\GeppLabs\velho"))
        .unwrap();
    disk.add_folders(OWN).unwrap();
    assert_eq!(
        profile.read(ProfileFile::Workbench, 64).err(),
        Some(FsError::Changed)
    );
    // A clone shares what was fixed.
    let clone = profile.clone();
    assert_eq!(
        clone
            .write(ProfileFile::Workbench, b"dois", &Expect::Any, 64)
            .err(),
        Some(FsError::Changed)
    );
    // The folder swapped for a junction into a foreign folder.
    disk.remove_entry(OWN).unwrap();
    disk.add_link(OWN, &format!(r"{APP_DATA}\geppio")).unwrap();
    disk.forget_touched();
    assert_eq!(
        profile.read(ProfileFile::Workbench, 64).err(),
        Some(FsError::Link)
    );
    assert!(
        foreign_touched(&disk).is_empty(),
        "{:?}",
        foreign_touched(&disk)
    );
    assert_eq!(
        disk.names(&format!(r"{APP_DATA}\geppio")),
        ["settings.json"]
    );
}

#[test]
fn files_are_created_renamed_and_removed_by_their_layout_names() {
    let disk = disk();
    let profile = owner(&disk).unwrap();
    let primary = profile
        .create(ProfileFile::DraftRecoveryStaging, b"novo")
        .unwrap();
    assert_eq!(
        profile
            .create(ProfileFile::DraftRecoveryStaging, b"x")
            .err(),
        Some(FsError::Exists)
    );
    profile
        .rename(
            ProfileFile::DraftRecoveryStaging,
            &primary,
            ProfileFile::DraftRecovery,
            true,
        )
        .unwrap();
    assert_eq!(
        disk.file(&format!(r"{OWN}\draft-recovery")).unwrap(),
        b"novo"
    );
    let entry = profile.entry(ProfileFile::DraftRecovery).unwrap().unwrap();
    profile
        .remove(ProfileFile::DraftRecovery, &entry.witness)
        .unwrap();
    assert_eq!(profile.entry(ProfileFile::DraftRecovery), Ok(None));
    // The remembered project stages in its one fixed slot.
    disk.add_file(&format!(r"{OWN}\.workspace-session.tmp"), b"meio")
        .unwrap();
    assert_eq!(
        profile
            .write(ProfileFile::WorkspaceSession, b"{}", &Expect::Any, 64)
            .err(),
        Some(FsError::Exists)
    );
    // A file set aside under a name beside it.
    let prefs = profile
        .write(ProfileFile::Preferences, b"?", &Expect::Any, 64)
        .unwrap();
    let aside = FileName::new("preferences.unrecognized-1.json").unwrap();
    profile
        .rename_to(ProfileFile::Preferences, &prefs, &aside, false)
        .unwrap();
    assert!(disk.exists(&format!(r"{OWN}\preferences.unrecognized-1.json")));
    // Diagnostics: created on the first report, listed and trimmed.
    let report = FileName::new("crash-1.txt").unwrap();
    let written = profile
        .create_in(ProfileFolder::Diagnostics, &report, b"r")
        .unwrap();
    let mut listed = Vec::new();
    profile
        .list_in(ProfileFolder::Diagnostics, &mut |entry| {
            listed.push(entry.unwrap().name);
            true
        })
        .unwrap();
    assert_eq!(
        listed,
        [crate::disk::ListedName::Text("crash-1.txt".into())]
    );
    profile
        .remove_in(ProfileFolder::Diagnostics, &report, &written)
        .unwrap();
    assert_eq!(
        profile.entry_in(ProfileFolder::Diagnostics, &report),
        Ok(None)
    );
    let mut none = 0;
    profile
        .list_in(ProfileFolder::PluginData, &mut |_| {
            none += 1;
            true
        })
        .unwrap();
    assert_eq!(none, 0, "a missing folder lists nothing and is not created");
    assert!(!disk.exists(&format!(r"{OWN}\plugin-data")));
}

#[test]
fn a_plugins_data_file_is_read_and_replaced_atomically_in_its_folder() {
    let disk = disk();
    let profile = owner(&disk).unwrap();
    let name = plugin_data_name(b"local\0acme.notes\0").unwrap();
    assert_eq!(
        profile.read_in(ProfileFolder::PluginData, &name, 64),
        Ok(None),
        "nothing there yet, and nothing created"
    );
    assert!(!disk.exists(&format!(r"{OWN}\plugin-data")));
    let first = profile
        .write_in(
            ProfileFolder::PluginData,
            &name,
            b"one",
            &Expect::Absent,
            64,
        )
        .unwrap();
    let path = format!(r"{OWN}\plugin-data\{}", name.as_str());
    assert_eq!(disk.file(&path).unwrap(), b"one");
    let read = profile
        .read_in(ProfileFolder::PluginData, &name, 64)
        .unwrap()
        .unwrap();
    assert_eq!((read.bytes.as_slice(), read.witness), (&b"one"[..], first));
    profile
        .write_in(
            ProfileFolder::PluginData,
            &name,
            b"two",
            &Expect::Unchanged(first),
            64,
        )
        .unwrap();
    assert_eq!(disk.file(&path).unwrap(), b"two");
    // A write that expects what is no longer there leaves the file alone.
    assert_eq!(
        profile.write_in(
            ProfileFolder::PluginData,
            &name,
            b"three",
            &Expect::Unchanged(first),
            64
        ),
        Err(FsError::Changed)
    );
    assert_eq!(disk.file(&path).unwrap(), b"two");
    assert_eq!(
        profile.read_in(ProfileFolder::PluginData, &name, 2),
        Err(FsError::TooLarge)
    );
    // A staging file an interrupted write left there is cleared like those of the folder.
    let left = format!(r"{OWN}\plugin-data\.geppio-staged-0123456789abcdef.tmp");
    disk.add_file(&left, b"x").unwrap();
    profile.clear_staging();
    assert!(!disk.exists(&left));
    assert_eq!(disk.file(&path).unwrap(), b"two");
}

#[test]
fn a_plugins_data_file_is_named_by_the_digest_of_its_identity() {
    let name = plugin_data_name(b"abc").unwrap();
    // The SHA-256 of "abc".
    assert_eq!(
        name.as_str(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad.json"
    );
    let other = plugin_data_name(b"abd").unwrap();
    assert_ne!(name, other);
    let (digest, extension) = other.as_str().split_at(64);
    assert_eq!(extension, ".json");
    assert!(
        digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
}

#[test]
fn the_layout_names_are_file_names() {
    for file in ProfileFile::ALL {
        assert!(file.file_name().is_ok(), "{file:?}");
    }
    for folder in [ProfileFolder::Diagnostics, ProfileFolder::PluginData] {
        assert!(folder.file_name().is_ok(), "{folder:?}");
    }
    assert_eq!(
        ProfileFile::WorkspaceSession.staging(),
        Ok(Staging::Fixed(
            ProfileFile::WorkspaceSessionStaging.file_name().unwrap()
        ))
    );
    assert_eq!(ProfileFile::Workbench.staging(), Ok(Staging::Unique));
    assert_eq!(ProfileFile::Projects.staging(), Ok(Staging::Unique));
    assert_eq!(ProfileFile::Projects.name(), "projects.json");
    assert_eq!(ProfileFile::PluginGrants.staging(), Ok(Staging::Unique));
    assert_eq!(ProfileFile::PluginGrants.name(), "plugin-grants.json");
}

fn test_disk() -> MemoryDisk {
    let disk = disk();
    disk.add_folders(r"C:\Temp\geppio-test-a").unwrap();
    disk.add_folders(r"C:\Temp\geppio-test-p").unwrap();
    disk.add_folders(r"C:\Temp\geppio-smoke-a").unwrap();
    disk.add_folders(r"C:\Temp\geppio-test-a\data").unwrap();
    disk.add_folders(r"C:\Temp2\geppio-test-a").unwrap();
    disk
}

#[test]
fn test_folders_are_confined_to_temp() {
    let disk = test_disk();
    let temp = Path::new(TEMP);
    let ok = |value: &str| locate::test(&disk, value, temp, Some(APP_DATA)).is_ok();
    assert!(ok(r"C:\Temp\geppio-test-a"));
    assert!(ok(r"c:\temp\GEPPIO-TEST-a"), "without regard to ASCII case");
    assert!(
        locate::test(
            &disk,
            r"C:\Temp\geppio-test-a",
            Path::new(r"C:\Temp\"),
            Some(APP_DATA)
        )
        .is_ok(),
        "the temp folder as the system gives it"
    );
    for bad in [
        r"C:\Temp\geppio-test-a\data",
        r"C:\Temp\geppio-test-",
        r"C:\Temp\geppio-test-a.b",
        r"C:\Temp2\geppio-test-a",
        r"C:\Temp\geppio-smoke-a",
        r"C:\Temp\geppio-test-a\..\..\x",
        r"C:\Temp\geppio-test-missing",
        APP_DATA,
        "relative",
        "geppio-test-a",
    ] {
        assert!(!ok(bad), "{bad}");
    }
    let long = format!(r"C:\Temp\geppio-test-{}", "a".repeat(65));
    disk.add_folders(&long).unwrap();
    assert!(!ok(&long));
    let profile = Profile::unbound(
        disk.clone(),
        locate::test(&disk, r"C:\Temp\geppio-test-a", temp, Some(APP_DATA)).unwrap(),
    )
    .unwrap();
    assert_eq!(profile.kind(), ProfileKind::Test);
    assert_eq!(profile.path().as_str(), r"C:\Temp\geppio-test-a");
}

#[test]
fn a_test_folder_that_resolves_elsewhere_is_refused() {
    let disk = test_disk();
    let temp = Path::new(TEMP);
    // A junction at the test folder, into a foreign folder: refused unfollowed.
    disk.add_link(r"C:\Temp\geppio-test-j", &format!(r"{APP_DATA}\geppio"))
        .unwrap();
    disk.forget_touched();
    assert!(locate::test(&disk, r"C:\Temp\geppio-test-j", temp, Some(APP_DATA)).is_err());
    assert!(
        foreign_touched(&disk).is_empty(),
        "{:?}",
        foreign_touched(&disk)
    );
    // The temp folder redirected into the roaming folder.
    let redirected = format!(r"{APP_DATA}\temp");
    disk.add_folders(&format!(r"{redirected}\geppio-test-r"))
        .unwrap();
    assert!(
        locate::test(
            &disk,
            &format!(r"{redirected}\geppio-test-r"),
            Path::new(&redirected),
            Some(APP_DATA)
        )
        .is_err()
    );
    // A temp folder behind a junction elsewhere is fine when both resolve the same way.
    disk.add_volume(r"D:\");
    disk.add_folders(r"D:\tmp\geppio-test-d").unwrap();
    disk.add_link(r"C:\tmpd", r"D:\tmp").unwrap();
    let tmpd = Path::new(r"C:\tmpd");
    assert!(locate::test(&disk, r"C:\tmpd\geppio-test-d", tmpd, Some(APP_DATA)).is_ok());
    // A test folder is never created: removed, it is gone for good.
    let profile = Profile::unbound(
        disk.clone(),
        locate::test(&disk, r"C:\Temp\geppio-test-p", temp, Some(APP_DATA)).unwrap(),
    )
    .unwrap();
    disk.remove_entry(r"C:\Temp\geppio-test-p").unwrap();
    assert_eq!(
        profile
            .write(ProfileFile::Preferences, b"{}", &Expect::Any, 64)
            .err(),
        Some(FsError::Missing)
    );
    assert!(!disk.exists(r"C:\Temp\geppio-test-p"));
}

/// A write killed before its rename leaves its staging file; clearing the staging leftovers
/// (what the next process's writer does first) removes it and nothing else.
#[test]
fn staging_files_an_interrupted_write_left_are_cleared() {
    use crate::disk::memory::Step;
    let disk = disk();
    let first = owner(&disk).unwrap();
    first
        .write(ProfileFile::Workbench, b"um", &Expect::Any, 64)
        .unwrap();
    disk.kill(Step::Replace, disk.count(Step::Replace) + 1);
    assert!(
        first
            .write(ProfileFile::Workbench, b"dois", &Expect::Any, 64)
            .is_err()
    );
    disk.revive();
    let left: Vec<String> = disk
        .names(OWN)
        .into_iter()
        .filter(|name| crate::atomic::is_unique_staging(name))
        .collect();
    assert_eq!(left.len(), 1, "the killed write left its staging file");
    // Things that only look like it stay.
    let keep = [
        ".geppio-staged-zz.tmp",
        "notes.tmp",
        ".workspace-session.tmp",
        ".geppio-staged-00000000000000aa.tmp",
    ];
    for name in &keep[..3] {
        disk.add_file(&format!(r"{OWN}\{name}"), b"x").unwrap();
    }
    disk.add_folders(&format!(r"{OWN}\{}", keep[3])).unwrap();
    disk.add_file(&format!(r"{OWN}\.geppio-staged-00000000000000bb.tmp"), b"x")
        .unwrap();
    disk.add_hard_link(
        &format!(r"{OWN}\.geppio-staged-00000000000000bb.tmp"),
        &format!(r"{OWN}\alias"),
    )
    .unwrap();
    // The next process's writer clears them first.
    let next = owner(&disk).unwrap();
    next.clear_staging();
    assert_eq!(
        next.read(ProfileFile::Workbench, 64)
            .unwrap()
            .unwrap()
            .bytes,
        b"um"
    );
    let names = disk.names(OWN);
    assert!(!names.contains(&left[0]), "{names:?}");
    for name in keep {
        assert!(names.contains(&name.to_owned()), "{name}: {names:?}");
    }
    assert!(names.contains(&".geppio-staged-00000000000000bb.tmp".to_owned()));
}

/// Without a roaming folder that resolves, a test folder cannot be checked against it and
/// is refused (fail closed).
#[test]
fn a_test_folder_without_a_resolvable_roaming_folder_is_refused() {
    let disk = test_disk();
    let temp = Path::new(TEMP);
    let value = r"C:\Temp\geppio-test-a";
    assert!(locate::test(&disk, value, temp, Some(APP_DATA)).is_ok());
    for app_data in [None, Some("relative"), Some(r"C:\Users\x\Missing")] {
        assert_eq!(
            locate::test(&disk, value, temp, app_data).err(),
            Some(FsError::Profile),
            "{app_data:?}"
        );
        assert_eq!(
            locate::disposable(&disk, value, temp, app_data).err(),
            Some(FsError::Profile),
            "{app_data:?}"
        );
    }
}

#[cfg(windows)]
#[test]
fn the_real_owner_folder_refuses_a_junction_and_writes_atomically() {
    use crate::disk::RealDisk;
    let mut scratch = crate::testing::Scratch::new("profile");
    std::fs::create_dir(scratch.text("roaming")).unwrap();
    std::fs::create_dir(scratch.text("elsewhere")).unwrap();
    let app_data = scratch.text("roaming");
    let location = locate::owner(&RealDisk, Some(&app_data)).unwrap();
    let profile = Profile::unbound(RealDisk, location).unwrap();
    assert_eq!(profile.read(ProfileFile::Preferences, 64), Ok(None));
    profile
        .write(ProfileFile::Preferences, b"{}", &Expect::Absent, 64)
        .unwrap();
    assert_eq!(
        std::fs::read(scratch.text(r"roaming\GeppLabs\GeppIO\preferences.json")).unwrap(),
        b"{}"
    );
    // The application's folder replaced by a junction: refused at once and afterwards.
    std::fs::rename(
        scratch.text(r"roaming\GeppLabs\GeppIO"),
        scratch.text(r"roaming\GeppLabs\velho"),
    )
    .unwrap();
    assert!(
        scratch.junction(r"roaming\GeppLabs\GeppIO", "elsewhere"),
        "mklink /J must succeed"
    );
    assert_eq!(
        locate::owner(&RealDisk, Some(&app_data)).err(),
        Some(FsError::Link)
    );
    assert_eq!(
        profile.read(ProfileFile::Preferences, 64).err(),
        Some(FsError::Link)
    );
    assert!(
        std::fs::read_dir(scratch.text("elsewhere"))
            .unwrap()
            .next()
            .is_none()
    );
}

/// A data folder no writer serves yet: its writes are bound to a writer that has not started.
fn bound_owner(disk: &MemoryDisk) -> Profile<MemoryDisk> {
    Profile::new(disk.clone(), locate::owner(disk, Some(APP_DATA)).unwrap()).unwrap()
}

#[test]
fn writes_outside_the_writer_thread_are_refused_in_every_build() {
    let disk = disk();
    let profile = bound_owner(&disk);
    assert!(!profile.may_write());
    let name = FileName::new("crash-1.txt").unwrap();
    let attempts: [&dyn Fn() -> Result<Witness, FsError>; 3] = [
        &|| profile.write(ProfileFile::Preferences, b"p", &Expect::Any, 64),
        &|| profile.create(ProfileFile::Workbench, b"w"),
        &|| profile.create_in(ProfileFolder::Diagnostics, &name, b"r"),
    ];
    for attempt in attempts {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(attempt));
        if cfg!(debug_assertions) {
            // A debug build stops at the assertion, before the check refuses the write.
            assert!(outcome.is_err(), "the assertion fails first");
        } else {
            assert_eq!(outcome.unwrap().err(), Some(FsError::Refused));
        }
    }
    // Neither build wrote anything: the data folder was not even created.
    assert!(!disk.exists(OWN));
}

#[test]
fn the_diagnostics_handle_writes_from_any_thread_and_only_there() {
    let disk = disk();
    let profile = bound_owner(&disk);
    let diagnostics = profile.diagnostics();
    assert_eq!(
        diagnostics.path().unwrap().as_str(),
        format!(r"{OWN}\diagnostics")
    );
    let report = FileName::new("crash-1.txt").unwrap();
    let written = std::thread::scope(|scope| {
        scope
            .spawn(|| diagnostics.create(&report, b"r"))
            .join()
            .unwrap()
    })
    .unwrap();
    assert_eq!(
        disk.file(&format!(r"{OWN}\diagnostics\crash-1.txt"))
            .unwrap(),
        b"r"
    );
    let mut listed = Vec::new();
    diagnostics
        .list(&mut |entry| {
            listed.push(entry.unwrap().name);
            true
        })
        .unwrap();
    assert_eq!(
        listed,
        [crate::disk::ListedName::Text("crash-1.txt".into())]
    );
    assert_eq!(
        diagnostics.entry(&report).unwrap().unwrap().witness,
        written
    );
    diagnostics.remove(&report, &written).unwrap();
    assert_eq!(diagnostics.entry(&report), Ok(None));
    // The data folder's own files stay out of its reach: they are written by the writer.
    assert!(!profile.may_write());
}
