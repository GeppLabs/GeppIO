use super::*;
use crate::disk::memory::MemoryDisk;
use crate::disk::{Kind, ListedName};

fn abs(text: &str) -> AbsPath {
    AbsPath::parse(text).unwrap()
}

fn rel(text: &str) -> RelPath {
    RelPath::parse(text).unwrap()
}

#[test]
fn a_root_needs_plain_folders_all_the_way_down() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\projetos\app").unwrap();
    disk.add_folders(r"C:\outro\app").unwrap();
    disk.add_link(r"C:\atalho", r"C:\projetos").unwrap();
    disk.add_placeholder(r"C:\nuvem").unwrap();
    disk.add_file(r"C:\arquivo", b"x").unwrap();
    assert!(Root::open(disk.clone(), abs(r"C:\projetos\app")).is_ok());
    assert!(Root::open(disk.clone(), abs(r"C:\")).is_ok());
    for (path, error) in [
        (r"C:\atalho\app", FsError::Link),
        // Refused for the link, before anything is asked about what lies below it.
        (r"C:\atalho\faltando", FsError::Link),
        (r"C:\atalho", FsError::Link),
        (r"C:\nuvem", FsError::Link),
        (r"C:\arquivo", FsError::Kind),
        (r"C:\faltando", FsError::Missing),
    ] {
        assert_eq!(
            Root::open(disk.clone(), abs(path)).err(),
            Some(error),
            "{path}"
        );
    }
}

#[test]
fn a_replaced_root_is_never_held_again() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\projetos\app").unwrap();
    let root = Root::open(disk.clone(), abs(r"C:\projetos\app")).unwrap();
    {
        let held = root.hold().unwrap();
        // Held: it cannot be renamed away meanwhile.
        assert_eq!(
            disk.rename_entry(r"C:\projetos\app", r"C:\projetos\velho"),
            Err(FsError::Refused)
        );
        assert_eq!(held.identity(), root.identity());
    }
    disk.rename_entry(r"C:\projetos\app", r"C:\projetos\velho")
        .unwrap();
    disk.add_folders(r"C:\projetos\app").unwrap();
    assert_eq!(root.hold().err(), Some(FsError::Changed));
    // Swapped for a link to the original: still refused, the link is never followed.
    disk.remove_entry(r"C:\projetos\app").unwrap();
    disk.add_link(r"C:\projetos\app", r"C:\projetos\velho")
        .unwrap();
    assert_eq!(root.hold().err(), Some(FsError::Link));
}

/// The same root folder reached through a junction swapped in above it is refused: its
/// name on its volume is no longer the one recorded at opening.
#[test]
fn a_root_reached_through_a_junction_swapped_in_above_it_is_refused() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\p\root").unwrap();
    let root = Root::open(disk.clone(), abs(r"C:\p\root")).unwrap();
    assert!(root.hold().is_ok());
    disk.rename_entry(r"C:\p", r"C:\q").unwrap();
    disk.add_link(r"C:\p", r"C:\q").unwrap();
    assert_eq!(root.hold().err(), Some(FsError::Changed));
}

#[test]
fn operations_name_objects_below_the_root_only() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\p\src").unwrap();
    disk.add_folders(r"C:\fora").unwrap();
    disk.add_file(r"C:\fora\segredo.txt", b"segredo").unwrap();
    disk.add_link(r"C:\p\via", r"C:\fora").unwrap();
    let root = Root::open(disk.clone(), abs(r"C:\p")).unwrap();
    let held = root.hold().unwrap();
    let limit = 64;
    held.write(&rel("src/a.txt"), b"um", &Expect::Absent, limit, false)
        .unwrap();
    assert_eq!(
        held.read(&rel("src/a.txt"), limit).unwrap().unwrap().bytes,
        b"um"
    );
    assert_eq!(held.read(&rel("src/b.txt"), limit), Ok(None));
    assert_eq!(held.read(&rel("faltando/b.txt"), limit), Ok(None));
    assert_eq!(held.entry(&rel("faltando/b.txt")), Ok(None));
    // A link on the way is refused, whatever the operation.
    assert_eq!(
        held.read(&rel("via/segredo.txt"), limit).err(),
        Some(FsError::Link)
    );
    assert_eq!(
        held.write(&rel("via/novo.txt"), b"x", &Expect::Any, limit, true)
            .err(),
        Some(FsError::Link)
    );
    assert_eq!(held.entry(&rel("via")).unwrap().unwrap().kind, Kind::Link);
    assert_eq!(disk.names(r"C:\fora"), ["segredo.txt"]);
    // Folders on the way are created on request, as plain folders inside the root.
    let created = held
        .create_new(&rel("capturas/a/1.png"), b"png", true)
        .unwrap();
    assert_eq!(disk.file(r"C:\p\capturas\a\1.png").unwrap(), b"png");
    assert_eq!(
        held.create_new(&rel("capturas/a/1.png"), b"png", true)
            .err(),
        Some(FsError::Exists)
    );
    held.remove(&rel("capturas/a/1.png"), &created).unwrap();
    assert!(!disk.exists(r"C:\p\capturas\a\1.png"));
    assert_eq!(
        held.create_new(&rel("faltando/1.png"), b"png", false).err(),
        Some(FsError::Missing)
    );
}

#[test]
fn a_folder_of_any_size_lists_one_entry_at_a_time() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\p\big").unwrap();
    for index in 0..100_000 {
        disk.add_file(&format!(r"C:\p\big\{index:06}"), b"")
            .unwrap();
    }
    let root = Root::open(disk.clone(), abs(r"C:\p")).unwrap();
    let held = root.hold().unwrap();
    let mut seen = 0;
    held.list(&[FileName::new("big").unwrap()], &mut |entry| {
        assert!(matches!(
            entry,
            Ok(Listed {
                name: ListedName::Text(_),
                kind: Kind::File
            })
        ));
        seen += 1;
        true
    })
    .unwrap();
    assert_eq!(seen, 100_000);
    // The caller stops whenever it likes: a batch.
    let mut batch = Vec::new();
    held.list(&[FileName::new("big").unwrap()], &mut |entry| {
        batch.push(entry);
        batch.len() < 256
    })
    .unwrap();
    assert_eq!(batch.len(), 256);
    let mut top = Vec::new();
    held.list(&[], &mut |entry| {
        top.push(entry.unwrap().name);
        true
    })
    .unwrap();
    assert_eq!(top, [ListedName::Text("big".into())]);
}

#[cfg(windows)]
#[test]
fn junctions_on_the_way_are_refused_on_the_real_disk() {
    let mut scratch = crate::testing::Scratch::new("root");
    for folder in ["p", r"p\src", "fora"] {
        std::fs::create_dir(scratch.text(folder)).unwrap();
    }
    std::fs::write(scratch.text(r"fora\segredo.txt"), b"segredo").unwrap();
    assert!(scratch.junction(r"p\via", "fora"), "mklink /J must succeed");
    assert!(scratch.junction("atalho", "p"), "mklink /J must succeed");
    // A folder that is there and one that is not: neither is asked about below the link.
    for below in [r"atalho\src", r"atalho\faltando"] {
        assert_eq!(
            Root::open(RealDisk, scratch.path(below)).err(),
            Some(FsError::Link),
            "{below}"
        );
    }
    let root = Root::open(RealDisk, scratch.path("p")).unwrap();
    let held = root.hold().unwrap();
    assert_eq!(
        held.read(&rel(r"via\segredo.txt"), 64).err(),
        Some(FsError::Link)
    );
    assert_eq!(
        held.create_new(&rel(r"via\novo.txt"), b"x", true).err(),
        Some(FsError::Link)
    );
    assert!(std::fs::symlink_metadata(scratch.text(r"fora\novo.txt")).is_err());
    held.create_new(&rel(r"capturas\a\1.png"), b"png", true)
        .unwrap();
    assert_eq!(
        std::fs::read(scratch.text(r"p\capturas\a\1.png")).unwrap(),
        b"png"
    );
    held.write(&rel(r"src\a.txt"), b"um", &Expect::Absent, 64, false)
        .unwrap();
    assert_eq!(
        held.read(&rel(r"src\a.txt"), 64).unwrap().unwrap().bytes,
        b"um"
    );
    drop(held);
    // The root's parent moved away and a junction put in its place, leading to the same
    // root folder: refused at the next hold.
    std::fs::rename(scratch.text("p"), scratch.text("p-moved")).unwrap();
    assert!(scratch.junction("p", "p-moved"), "mklink /J must succeed");
    let nested = Root::open(RealDisk, scratch.path(r"p-moved\src")).unwrap();
    assert!(nested.hold().is_ok());
    std::fs::rename(scratch.text("p-moved"), scratch.text("p-elsewhere")).unwrap();
    assert!(
        scratch.junction("p-moved", "p-elsewhere"),
        "mklink /J must succeed"
    );
    assert_eq!(nested.hold().err(), Some(FsError::Changed));
}
