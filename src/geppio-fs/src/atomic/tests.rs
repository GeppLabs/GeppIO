use super::*;
use crate::disk::memory::{MemoryDisk, Step};
use crate::path::AbsPath;

const OLD: &[u8] = b"conteudo antigo";
const NEW: &[u8] = b"conteudo novo, maior";

fn name(text: &str) -> FileName {
    FileName::new(text).unwrap()
}

fn setup() -> (MemoryDisk, <MemoryDisk as Disk>::Held) {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\perfil").unwrap();
    disk.add_file(r"C:\perfil\alvo.json", OLD).unwrap();
    let path = AbsPath::parse(r"C:\perfil").unwrap();
    let entry = disk.status(&path).unwrap().unwrap();
    let folder = disk.hold(&path, &entry.witness.identity).unwrap();
    // Steps count from the write on.
    disk.revive();
    (disk, folder)
}

fn write_new(
    disk: &MemoryDisk,
    folder: &<MemoryDisk as Disk>::Held,
    staging: &Staging,
) -> Result<Witness, FsError> {
    write(
        disk,
        folder,
        &name("alvo.json"),
        NEW,
        &Expect::Any,
        staging,
        64,
    )
}

#[test]
fn a_write_replaces_the_file_and_leaves_nothing_else() {
    let (disk, folder) = setup();
    let witness = write_new(&disk, &folder, &Staging::Unique).unwrap();
    assert_eq!(disk.file(r"C:\perfil\alvo.json").unwrap(), NEW);
    assert_eq!(disk.names(r"C:\perfil"), ["alvo.json"]);
    assert_eq!(witness.size, NEW.len() as u64);
    // A new file, and the expectations.
    write(
        &disk,
        &folder,
        &name("novo.json"),
        OLD,
        &Expect::Absent,
        &Staging::Unique,
        64,
    )
    .unwrap();
    assert_eq!(
        write(
            &disk,
            &folder,
            &name("novo.json"),
            OLD,
            &Expect::Absent,
            &Staging::Unique,
            64
        ),
        Err(FsError::Changed)
    );
    assert_eq!(
        write(
            &disk,
            &folder,
            &name("alvo.json"),
            OLD,
            &Expect::Unchanged(witness),
            &Staging::Unique,
            64
        )
        .map(|w| w.size),
        Ok(OLD.len() as u64)
    );
    // The old witness no longer holds: refused, nothing written.
    assert_eq!(
        write(
            &disk,
            &folder,
            &name("alvo.json"),
            NEW,
            &Expect::Unchanged(witness),
            &Staging::Unique,
            64
        ),
        Err(FsError::Changed)
    );
    assert_eq!(disk.file(r"C:\perfil\alvo.json").unwrap(), OLD);
    assert_eq!(
        write(
            &disk,
            &folder,
            &name("alvo.json"),
            NEW,
            &Expect::Any,
            &Staging::Unique,
            4
        ),
        Err(FsError::TooLarge)
    );
    assert_eq!(disk.names(r"C:\perfil"), ["alvo.json", "novo.json"]);
}

#[test]
fn links_folders_and_hard_links_are_never_replaced() {
    let (disk, folder) = setup();
    disk.add_folders(r"C:\fora").unwrap();
    disk.add_file(r"C:\fora\segredo", b"segredo").unwrap();
    disk.add_link(r"C:\perfil\link.json", r"C:\fora\segredo")
        .unwrap();
    disk.add_folders(r"C:\perfil\pasta").unwrap();
    disk.add_hard_link(r"C:\perfil\alvo.json", r"C:\perfil\outro.json")
        .unwrap();
    for (target, error) in [
        ("link.json", FsError::Link),
        ("pasta", FsError::Kind),
        ("alvo.json", FsError::HardLinked),
    ] {
        assert_eq!(
            write(
                &disk,
                &folder,
                &name(target),
                NEW,
                &Expect::Any,
                &Staging::Unique,
                64
            ),
            Err(error),
            "{target}"
        );
    }
    assert_eq!(disk.file(r"C:\fora\segredo").unwrap(), b"segredo");
}

#[test]
fn a_fixed_staging_slot_left_behind_blocks_the_next_write() {
    let (disk, folder) = setup();
    let slot = Staging::Fixed(name(".alvo.tmp"));
    write_new(&disk, &folder, &slot).unwrap();
    assert!(!disk.exists(r"C:\perfil\.alvo.tmp"));
    disk.add_file(r"C:\perfil\.alvo.tmp", b"meio").unwrap();
    assert_eq!(write_new(&disk, &folder, &slot), Err(FsError::Exists));
    assert_eq!(disk.file(r"C:\perfil\.alvo.tmp").unwrap(), b"meio");
}

/// Every step of a write fails or ends the process: the file holds the old content or the
/// new one, whole; a failure before the rename leaves nothing behind.
#[test]
fn a_fault_at_any_step_leaves_the_old_or_the_new_content() {
    let steps = [
        Step::Status,
        Step::Create,
        Step::Write,
        Step::Flush,
        Step::Replace,
        Step::Read,
    ];
    for staging in [Staging::Unique, Staging::Fixed(name(".alvo.tmp"))] {
        for step in steps {
            let occurrences = {
                let (disk, folder) = setup();
                write_new(&disk, &folder, &staging).unwrap();
                disk.count(step)
            };
            assert!(occurrences > 0, "{step:?} never runs");
            for nth in 1..=occurrences {
                for kill in [false, true] {
                    let (disk, folder) = setup();
                    if kill {
                        disk.kill(step, nth);
                    } else {
                        disk.fail(step, nth);
                    }
                    let outcome = write_new(&disk, &folder, &staging);
                    disk.revive();
                    let content = disk.file(r"C:\perfil\alvo.json");
                    let case = format!("{staging:?} {step:?} #{nth} kill={kill}: {outcome:?}");
                    match &outcome {
                        Ok(_) => panic!("{case}: a faulted write cannot succeed"),
                        Err(_) => assert!(
                            content.as_deref() == Some(OLD) || content.as_deref() == Some(NEW),
                            "{case}: {content:?}"
                        ),
                    }
                    let leftovers: Vec<String> = disk
                        .names(r"C:\perfil")
                        .into_iter()
                        .filter(|n| n != "alvo.json")
                        .collect();
                    let renamed = content.as_deref() == Some(NEW);
                    if !kill && !renamed {
                        assert!(leftovers.is_empty(), "{case}: {leftovers:?}");
                    }
                    // A new content in place is reported as unconfirmed, never as refused.
                    if renamed {
                        assert_eq!(outcome, Err(FsError::Unconfirmed), "{case}");
                    }
                    // Whatever happened, the next process writes again (a fixed slot a
                    // crash left is the caller's to clear first).
                    for leftover in &leftovers {
                        disk.remove_entry(&format!(r"C:\perfil\{leftover}"))
                            .unwrap();
                    }
                    write_new(&disk, &folder, &staging).unwrap();
                    assert_eq!(disk.file(r"C:\perfil\alvo.json").unwrap(), NEW, "{case}");
                }
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn the_real_disk_replaces_atomically() {
    use crate::disk::RealDisk;
    let scratch = crate::testing::Scratch::new("atomic");
    std::fs::write(scratch.text("alvo.json"), OLD).unwrap();
    let entry = RealDisk.status(&scratch.root).unwrap().unwrap();
    let folder = RealDisk
        .hold(&scratch.root, &entry.witness.identity)
        .unwrap();
    let before = RealDisk
        .entry(&folder, &name("alvo.json"))
        .unwrap()
        .unwrap();
    let witness = write(
        &RealDisk,
        &folder,
        &name("alvo.json"),
        NEW,
        &Expect::Unchanged(before.witness),
        &Staging::Unique,
        64,
    )
    .unwrap();
    assert_eq!(std::fs::read(scratch.text("alvo.json")).unwrap(), NEW);
    assert!(
        !witness.same_object(&before.witness),
        "a new file took the name"
    );
    let names: Vec<String> = std::fs::read_dir(scratch.root.as_str())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["alvo.json"]);
    // Another writer since: refused, nothing written.
    std::fs::write(scratch.text("alvo.json"), OLD).unwrap();
    assert_eq!(
        write(
            &RealDisk,
            &folder,
            &name("alvo.json"),
            NEW,
            &Expect::Unchanged(witness),
            &Staging::Unique,
            64
        ),
        Err(FsError::Changed)
    );
    assert_eq!(std::fs::read(scratch.text("alvo.json")).unwrap(), OLD);
    // A fixed slot taken by an earlier write blocks.
    std::fs::write(scratch.text(".alvo.tmp"), b"meio").unwrap();
    assert_eq!(
        write(
            &RealDisk,
            &folder,
            &name("alvo.json"),
            NEW,
            &Expect::Any,
            &Staging::Fixed(name(".alvo.tmp")),
            64
        ),
        Err(FsError::Exists)
    );
}

/// The unique staging name does not depend on the target's: a name starting with a dot or
/// at the length limit is staged like any other, and leftovers are recognised exactly.
#[test]
fn any_valid_target_name_can_be_staged() {
    let (disk, folder) = setup();
    let long = "a".repeat(crate::name::MAX_UNITS);
    for target in [".gitignore", ".env", long.as_str()] {
        write(
            &disk,
            &folder,
            &name(target),
            NEW,
            &Expect::Any,
            &Staging::Unique,
            64,
        )
        .unwrap();
        assert_eq!(
            disk.file(&format!(r"C:\perfil\{target}")).unwrap(),
            NEW,
            "{}",
            &target[..target.len().min(12)]
        );
    }
    assert_eq!(disk.names(r"C:\perfil").len(), 4, "no staging file left");
    let staged = unique_staging(0x0123_4567_89ab_cdef).unwrap();
    assert_eq!(staged.as_str(), ".geppio-staged-0123456789abcdef.tmp");
    assert!(is_unique_staging(staged.as_str()));
    for other in [
        ".geppio-staged-0123456789abcde.tmp",
        ".geppio-staged-0123456789ABCDEF.tmp",
        ".geppio-staged-0123456789abcdef.tmp.x",
        "x.geppio-staged-0123456789abcdef.tmp",
        ".geppio-staged-0123456789abcdeg.tmp",
        ".workspace-session.tmp",
        "draft-recovery.tmp",
    ] {
        assert!(!is_unique_staging(other), "{other}");
    }
}
