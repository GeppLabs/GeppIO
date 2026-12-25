//! What a comparison showed holds for the write after it ([`super`]).
use super::super::tests::{Fixture, status_of};
use super::super::tests_in_place::{change, plain};
use super::super::*;

const FILE: &str = "src/main.ts";

/// Stage of the change `id`.
fn stage(store: &mut GitStore, root: &Root, id: u64) -> R<Reply> {
    run(store, Request::Stage(id), root, &AtomicBool::new(false))
}

/// The person looked at the change and closed it; another program writes the file again, and a
/// status that nobody asked for says the same row. Stage does not take what nobody saw. It does
/// once the person looks again or asks Git, or the application writes the file itself.
#[test]
fn stage_takes_what_the_comparison_showed() {
    let Some(fixture) = Fixture::new("compared") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let shows = |store: &mut GitStore, id: u64, text: &str| {
        let shown = run(store, Request::Compare(id), &root, &AtomicBool::new(false));
        let Ok(Reply::Comparison(shown)) = shown else {
            panic!("{shown:?}");
        };
        assert_eq!(shown.modified, text);
    };
    let staged = || plain(&fixture, &["show", &format!(":{FILE}")]);
    let nothing = |_: &mut GitStore, _: u64| {};
    let looks_again = |store: &mut GitStore, id: u64| shows(store, id, "two\n");
    let asks = |store: &mut GitStore, _: u64| {
        store.asked();
        status_of(store, &root);
    };
    let writes = |store: &mut GitStore, _: u64| {
        fixture.write(FILE, "here\n");
        let paths = Request::Paths(vec![FILE.to_owned()]);
        let answer = run(store, paths, &root, &AtomicBool::new(false));
        assert!(matches!(answer, Ok(Reply::Status(_))), "{answer:?}");
    };
    let before = staged();
    type Does<'a> = &'a dyn Fn(&mut GitStore, u64);
    // Whether another program writes it, what is done here then, and what Stage takes.
    let cases: [(&str, bool, Does<'_>, Option<&str>); 5] = [
        ("the same file", false, &nothing, Some("one\n")),
        ("another program's", true, &nothing, None),
        ("looked at again", true, &looks_again, Some("two\n")),
        ("Git asked", true, &asks, Some("two\n")),
        ("written here", true, &writes, Some("here\n")),
    ];
    for (what, outside, does, expected) in cases {
        plain(&fixture, &["reset", "--quiet", "--", FILE]);
        fixture.write(FILE, "one\n");
        let mut store = GitStore::new();
        let id = change(&status_of(&mut store, &root), FILE).id;
        shows(&mut store, id, "one\n");
        if outside {
            fixture.write(FILE, "two\n");
        }
        let again = change(&status_of(&mut store, &root), FILE).id;
        assert_eq!(again, id, "{what}: the row is the same one");
        does(&mut store, id);
        let answer = stage(&mut store, &root, id);
        let wrote = match expected {
            Some(_) => Ok(Reply::Mutated),
            None => Err(GitFailure::stale()),
        };
        assert_eq!(answer, wrote, "{what}");
        assert_eq!(staged(), expected.unwrap_or(&before), "{what}");
    }
}
