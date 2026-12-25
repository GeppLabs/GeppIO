//! The two jobs over the project in memory: what they find, their limits, how they end and what
//! the window takes from them. The walk itself: [`walk`].

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use super::*;
use crate::explorer::listing::StatKind;
use crate::search::{Filters, SEARCH_LIMITS, SearchLimits};

pub(in crate::search) mod fake;
mod walk;
use fake::{Fake, ROOT, clock};

fn search(fake: &mut Fake, query: &str, case: bool, limits: SearchLimits) -> SearchJob<usize> {
    search_with(fake, query, case, Filters::default(), limits)
}

fn search_with(
    fake: &mut Fake,
    query: &str,
    case: bool,
    filters: Filters,
    limits: SearchLimits,
) -> SearchJob<usize> {
    let job = Job::search(1, query, case, filters, limits, clock().0).expect("valid");
    let chain = fake.chain(ROOT);
    job.run(fake, Some((ROOT, &chain)));
    job
}

/// The `projeto-busca` capture project.
fn project() -> Fake {
    let mut f = Fake::new();
    f.dir("dist");
    f.file(r"dist\main.js", "var valor = 1\n");
    f.dir("docs");
    f.file(
        r"docs\guia.md",
        "# Guia\n\nAltere o valor em config.ts antes de rodar.\n",
    );
    f.file(
        "LEIA-ME.md",
        "# Projeto de busca\n\nO valor inicial fica em src/config.ts.\n",
    );
    f.dir("node_modules");
    f.dir(r"node_modules\pacote");
    f.file(
        r"node_modules\pacote\index.js",
        "module.exports = { valor: 0 }\n",
    );
    f.file("notas.txt", "Acentuação: Valor, valor e VALOR.\n");
    f.file("package.json", "{ \"name\": \"projeto-busca\" }\n");
    f.dir("src");
    f.file(
        r"src\config.ts",
        "export const valor = 1\nexport const VALOR_MAXIMO = 10\n",
    );
    f.file(
        r"src\main.ts",
        "import { valor } from './config'\n\nexport function main() {\n  return valor * 2\n}\n",
    );
    f.dir(r"src\util");
    f.file(
        r"src\util\formatar.ts",
        "export function formatar(valor: number) {\n  return `Valor: ${valor}`\n}\n",
    );
    f.file(r"src\util\manual.txt", "Manual sem o termo.\n");
    f
}

fn where_(job: &SearchJob<usize>) -> Vec<String> {
    job.batch(0)
        .items
        .iter()
        .map(|m| format!("{} {}:{}", m.file, m.line, m.column))
        .collect()
}

#[test]
fn the_capture_project_finds_twelve_matches_in_eight_files() {
    let mut fake = project();
    let job = search(&mut fake, "valor", false, SEARCH_LIMITS);
    let page = job.batch(0);
    assert_eq!(page.status, Status::Complete);
    assert_eq!((page.found, page.files, page.skipped), (12, 8, 0));
    assert_eq!(page.reason, None);
    assert_eq!(
        where_(&job),
        [
            "docs/guia.md 3:10",
            "LEIA-ME.md 3:3",
            "notas.txt 1:13",
            "notas.txt 1:20",
            "notas.txt 1:28",
            "src/config.ts 1:14",
            "src/config.ts 2:14",
            "src/main.ts 1:10",
            "src/main.ts 4:10",
            "src/util/formatar.ts 1:26",
            "src/util/formatar.ts 2:11",
            "src/util/formatar.ts 2:20",
        ]
    );
    // Excluded folders are never read.
    assert!(
        fake.reads
            .iter()
            .all(|p| !p.contains("node_modules") && !p.contains("dist"))
    );
    // The case toggle changes the counts.
    let job = search(&mut project(), "valor", true, SEARCH_LIMITS);
    assert_eq!(job.batch(0).found, 8);
}

#[test]
fn filters_apply_before_reads() {
    let mut fake = project();
    let job = search_with(
        &mut fake,
        "valor",
        false,
        Filters::new("src/", "ts"),
        SEARCH_LIMITS,
    );
    let page = job.batch(0);
    assert_eq!((page.found, page.files), (7, 3));
    assert!(
        fake.reads
            .iter()
            .all(|p| p.contains(r"\src\") && p.ends_with(".ts"))
    );
    assert!(
        Job::<SearchData<usize>>::search(
            1,
            "x",
            false,
            Filters::new("/abs", ""),
            SEARCH_LIMITS,
            clock().0
        )
        .is_none()
    );
    assert!(
        Job::<SearchData<usize>>::search(
            1,
            "",
            false,
            Filters::default(),
            SEARCH_LIMITS,
            clock().0
        )
        .is_none()
    );
}

#[test]
fn git_excluded_folders_links_and_refused_names() {
    let mut f = Fake::new();
    f.dir(".GIT");
    f.file(r".GIT\config", "valor");
    f.file(".git", "valor");
    f.dir("Node_Modules");
    f.file(r"Node_Modules\a.js", "valor");
    // A file named like an excluded folder is searched.
    f.file("build", "valor");
    f.file(".env", "valor");
    f.link("junction");
    f.file("con.txt", "valor");
    let job = search(&mut f, "valor", false, SEARCH_LIMITS);
    let page = job.batch(0);
    assert_eq!(where_(&job), [".env 1:1", "build 1:1"]);
    // The link and the refused name are counted; `.git` and the excluded folder are not.
    assert_eq!((page.visited, page.skipped), (4, 2));
    assert_eq!(page.status, Status::Partial);
    assert_eq!(page.reason, Some(reason::SKIPPED));
}

#[test]
fn traversal_budgets_and_reasons() {
    // Depth: a folder at the limit is skipped.
    let mut f = Fake::new();
    f.dir("a");
    f.dir(r"a\b");
    f.file(r"a\b\deep.txt", "valor");
    f.file(r"a\top.txt", "valor");
    let limits = SearchLimits {
        depth: 2,
        ..SEARCH_LIMITS
    };
    let page = search(&mut f, "valor", false, limits).batch(0);
    assert_eq!(
        (page.found, page.skipped, page.status),
        (1, 1, Status::Partial)
    );

    // Entries: the scan stops once the folder is done.
    let limits = SearchLimits {
        entries: 2,
        ..SEARCH_LIMITS
    };
    let mut f = Fake::new();
    for i in 0..5 {
        f.file(&format!("f{i}.txt"), "valor");
    }
    let page = search(&mut f, "valor", false, limits).batch(0);
    assert_eq!(
        (page.found, page.visited, page.status),
        (2, 2, Status::Partial)
    );
    assert_eq!(page.reason, Some(reason::ENTRIES));

    // Per-file bytes: an oversized file is skipped.
    let limits = SearchLimits {
        file_bytes: 4,
        ..SEARCH_LIMITS
    };
    let mut f = Fake::new();
    f.file("big.txt", "valor valor");
    f.file("ok.txt", "val");
    let page = search(&mut f, "val", false, limits).batch(0);
    assert_eq!((page.found, page.skipped, page.files), (1, 1, 1));

    // Scan bytes: the budget stops the scan.
    let limits = SearchLimits {
        source_bytes: 8,
        ..SEARCH_LIMITS
    };
    let mut f = Fake::new();
    f.file("a.txt", "valor");
    f.file("b.txt", "valor");
    let page = search(&mut f, "valor", false, limits).batch(0);
    assert_eq!(
        (page.found, page.bytes, page.status),
        (1, 5, Status::Partial)
    );
    assert_eq!(page.reason, Some(reason::READ_BUDGET));

    // Matches: reaching the limit stops at once.
    let limits = SearchLimits {
        matches: 3,
        ..SEARCH_LIMITS
    };
    let mut f = Fake::new();
    f.file("a.txt", "valor valor valor valor");
    let page = search(&mut f, "valor", false, limits).batch(0);
    assert_eq!((page.found, page.status), (3, Status::Partial));
    assert_eq!(page.reason, Some(reason::RESULTS));

    // Unsupported text (binary, invalid UTF-8) is skipped.
    let mut f = Fake::new();
    f.add("bin.dat", EntryKind::File, StatKind::File, b"valor\0");
    f.add("latin.txt", EntryKind::File, StatKind::File, b"valor \xe9");
    let page = search(&mut f, "valor", false, SEARCH_LIMITS).batch(0);
    assert_eq!((page.found, page.skipped, page.files), (0, 2, 0));
}

/// The job the window follows and what it saw at each push.
type Seen = Arc<Mutex<(Option<Arc<SearchJob<usize>>>, Vec<usize>)>>;

#[test]
fn matches_are_pushed_in_batches_and_taken_in_order() {
    let mut f = Fake::new();
    f.file("a.txt", &"valor\n".repeat(250));
    // What the window would see at each push.
    let seen: Seen = Arc::default();
    let at_push = seen.clone();
    let job = Job::search(
        1,
        "valor",
        false,
        Filters::default(),
        SEARCH_LIMITS,
        clock().0,
    )
    .unwrap()
    .pushing(Arc::new(move || {
        let mut seen = at_push.lock().unwrap();
        let found = seen.0.as_ref().map_or(0, |job| job.batch(0).found);
        seen.1.push(found);
    }));
    let job = Arc::new(job);
    seen.lock().unwrap().0 = Some(job.clone());
    assert_eq!(job.batch(0).found, 0, "nothing is pushed before the scan");
    let chain = f.chain(ROOT);
    job.run(&mut f, Some((ROOT, &chain)));
    // Two whole batches while the scan runs, then the rest with the final status.
    assert_eq!(seen.lock().unwrap().1, [100, 200, 250]);
    seen.lock().unwrap().0 = None;
    let first = job.batch(0);
    assert_eq!(
        (
            first.status,
            first.found,
            first.items.len(),
            first.next,
            first.more
        ),
        (Status::Complete, 250, 100, 100, true)
    );
    let last = job.batch(200);
    assert_eq!((last.items.len(), last.next, last.more), (50, 250, false));
    assert_eq!(last.items[0].line, 201);
    // Taken batch after batch, the matches keep the order they were found in.
    let (mut lines, mut offset) = (Vec::new(), 0);
    loop {
        let batch = job.batch(offset);
        lines.extend(batch.items.iter().map(|m| m.line));
        offset = batch.next;
        if !batch.more {
            break;
        }
    }
    assert_eq!(lines, (1..=250).collect::<Vec<_>>());
}

#[test]
fn deadline_cancel_and_revocation() {
    let mut f = project();
    let (clock, time) = clock();
    let job: SearchJob<usize> =
        Job::search(1, "valor", false, Filters::default(), SEARCH_LIMITS, clock).unwrap();
    time.store(30_000, Ordering::SeqCst);
    let chain = f.chain(ROOT);
    job.run(&mut f, Some((ROOT, &chain)));
    let page = job.batch(0);
    assert_eq!(
        (page.status, page.reason, page.found),
        (Status::Partial, Some(reason::TIME), 0)
    );

    // Cancel keeps what was found; a canceled job stays canceled.
    let job = search(&mut project(), "valor", false, SEARCH_LIMITS);
    job.cancel();
    assert_eq!(job.batch(0).status, Status::Complete);
    let (clock, _) = fake::clock();
    let job: SearchJob<usize> =
        Job::search(2, "valor", false, Filters::default(), SEARCH_LIMITS, clock).unwrap();
    job.cancel();
    let mut f = project();
    let chain = f.chain(ROOT);
    job.run(&mut f, Some((ROOT, &chain)));
    let page = job.batch(0);
    assert_eq!(
        (page.status, page.reason),
        (Status::Canceled, Some(reason::CANCELED))
    );
    assert!(f.reads.is_empty());

    // A revoked job stops at its next check and keeps running status (expired).
    let (clock, _) = fake::clock();
    let job: SearchJob<usize> =
        Job::search(3, "valor", false, Filters::default(), SEARCH_LIMITS, clock).unwrap();
    job.revoke();
    let mut f = project();
    let chain = f.chain(ROOT);
    job.run(&mut f, Some((ROOT, &chain)));
    assert!(!job.current());
    assert!(f.reads.is_empty());
    assert_eq!(job.batch(0).found, 0);
}

#[test]
fn a_root_that_fails_validation_fails_the_scan() {
    let mut f = project();
    let job = Job::search(
        1,
        "valor",
        false,
        Filters::default(),
        SEARCH_LIMITS,
        clock().0,
    )
    .unwrap();
    job.run(&mut f, None);
    assert_eq!(job.progress().status, Status::Failed);
    assert_eq!(job.progress().reason, Some(reason::ROOT));
    // A root whose chain changed fails too, and one whose chain names no object.
    let another = f.chain(r"C:\p\src");
    for chain in [another.as_str(), "0"] {
        let job: SearchJob<usize> = Job::search(
            2,
            "valor",
            false,
            Filters::default(),
            SEARCH_LIMITS,
            clock().0,
        )
        .unwrap();
        job.run(&mut f, Some((ROOT, chain)));
        assert_eq!(job.progress().status, Status::Failed);
        assert_eq!((job.batch(0).visited, f.reads.len()), (0, 0));
    }
    // A subfolder that fails is skipped.
    let mut f = project();
    f.broken.push(r"C:\p\src".into());
    let job = search(&mut f, "valor", false, SEARCH_LIMITS);
    let page = job.batch(0);
    assert_eq!(
        (page.found, page.skipped, page.status),
        (5, 1, Status::Partial)
    );
}

/// A folder that is another one only while it is opened, which no inspection of the path
/// before or after can see: it lists nothing, and only it is skipped.
#[test]
fn a_folder_replaced_only_while_it_is_opened_is_skipped() {
    let mut f = project();
    f.replaced_while_opened = Some(r"C:\p\src\util".into());
    let job = search(&mut f, "valor", false, SEARCH_LIMITS);
    let page = job.batch(0);
    assert_eq!((page.skipped, page.status), (1, Status::Partial));
    let found = where_(&job);
    assert!(found.iter().any(|w| w.starts_with("src/main.ts")));
    assert!(found.iter().all(|w| !w.starts_with("src/util/")));
}

#[test]
fn a_file_replaced_during_its_read_is_skipped() {
    let mut f = project();
    f.replaced_after_read = Some(r"C:\p\notas.txt".into());
    let job = search(&mut f, "valor", false, SEARCH_LIMITS);
    let page = job.batch(0);
    assert_eq!((page.found, page.skipped), (9, 1));
    assert!(where_(&job).iter().all(|w| !w.starts_with("notas.txt")));
    // The witness of a kept match names its file.
    let first = job.batch(0).items[0].clone();
    let (found, target) = job.target(first.id).unwrap();
    assert_eq!(found, first);
    assert_eq!(target.0, r"C:\p\docs\guia.md");
    assert!(job.target(9999).is_none());
}

#[test]
fn one_scanner_per_slot_and_revocation_when_it_goes() {
    let mut slot: Slot<SearchData<usize>> = Slot::default();
    let first = Arc::new(
        Job::search(
            1,
            "valor",
            false,
            Filters::default(),
            SEARCH_LIMITS,
            clock().0,
        )
        .unwrap(),
    );
    assert!(slot.begin(first.clone()));
    assert!(slot.scanning());
    // A second scan waits for the first task to return, even once the first is revoked.
    let second = Arc::new(
        Job::search(
            2,
            "valor",
            false,
            Filters::default(),
            SEARCH_LIMITS,
            clock().0,
        )
        .unwrap(),
    );
    slot.revoke();
    assert!(!first.current());
    assert!(slot.current().is_none());
    assert!(!slot.begin(second.clone()));
    assert!(slot.current().is_none());
    slot.finished();
    assert!(slot.begin(second.clone()));
    assert_eq!(slot.current().map(|j| j.id), Some(2));
    // A revoked search lets go of its matches; the window closing revokes the job.
    let mut fake = project();
    let chain = fake.chain(ROOT);
    second.run(&mut fake, Some((ROOT, &chain)));
    assert_eq!(second.batch(0).found, 12);
    drop(slot);
    assert!(!second.current());
    assert_eq!(second.batch(0).found, 0);
    // The same for an inventory.
    let mut slot: Slot<QuickData> = Slot::default();
    let inventory = Arc::new(Job::quick(3, SEARCH_LIMITS, clock().0));
    assert!(slot.begin(inventory.clone()));
    let mut fake = project();
    inventory.run(&mut fake, Some((ROOT, &chain)));
    assert_eq!(inventory.quick_page("ma").total, 8);
    drop(slot);
    assert!(!inventory.current());
    assert_eq!(inventory.quick_page("ma").total, 0);
}

#[test]
fn the_inventory_never_reads_and_keeps_within_the_entries() {
    let mut f = project();
    let job = Job::quick(1, SEARCH_LIMITS, clock().0);
    let chain = f.chain(ROOT);
    job.run(&mut f, Some((ROOT, &chain)));
    assert!(f.reads.is_empty());
    let page = job.quick_page("ma");
    assert_eq!(page.status, Status::Complete);
    assert_eq!(page.total, 8);
    let names: Vec<&str> = page.items.iter().map(|(_, f)| f.as_str()).collect();
    assert_eq!(
        names,
        ["src/main.ts", "src/util/manual.txt", "src/util/formatar.ts"]
    );
    let id = page.items[0].0;
    assert_eq!(job.quick_target(id).unwrap().file, "src/main.ts");
    // The traversal's entries bound the inventory.
    let mut f = project();
    let limits = SearchLimits {
        entries: 3,
        ..SEARCH_LIMITS
    };
    let job = Job::quick(2, limits, clock().0);
    let chain = f.chain(ROOT);
    job.run(&mut f, Some((ROOT, &chain)));
    // `docs`, which no longer lists, and the two files beside it.
    let page = job.quick_page("a");
    assert_eq!((page.total, page.visited), (2, 3));
    assert_eq!(
        (page.status, job.progress().reason),
        (Status::Partial, Some(reason::ENTRIES))
    );
    job.revoke_all();
    assert_eq!(job.quick_page("a").total, 0);
}
