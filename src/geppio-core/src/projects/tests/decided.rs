//! What the person decides about a project: the trust and who may see it, given together for the
//! folder that was looked at, and taken away by the project's id.

use super::*;

/// The project 1, of a folder the person opened, and the project 2, of the installation 1.
fn two() -> Index {
    let mut index = Index::default();
    enter(&mut index, app(), 1);
    assert!(ask(&mut index, agents(), 2).unwrap().added);
    index
}

fn app() -> Inspected {
    folder(r"C:\work\app", 11)
}

fn agents() -> Inspected {
    folder(r"C:\work\agents", 12)
}

/// Which of the installations 1 to 3 see the project at `at`.
fn who_sees(index: &Index, at: usize) -> Vec<u64> {
    let project = &index.projects()[at];
    (1..=3).filter(|n| project.seen_by(&plugin(*n))).collect()
}

/// Another plugin with the installation id 1.
fn other_with_that_id() -> PluginInstallation {
    PluginInstallation::new("local", "acme.other", &format!("{:032x}", 1)).unwrap()
}

/// What is written is read back, so a decision never makes a list that the next start refuses.
fn reads_back(index: &Index) {
    let text = index.serialize().unwrap();
    assert_eq!(Index::read(text.as_bytes()).as_ref(), Ok(index));
}

#[test]
fn only_who_was_chosen_sees_a_project() {
    let mut index = two();
    let nobody = Vec::<u64>::new();
    assert_eq!(who_sees(&index, 0), nobody, "opened, nothing decided");
    assert_eq!(who_sees(&index, 1), [1], "who created it");
    for (who, sees) in [
        (chosen(&[2]), vec![2]),
        (chosen(&[1, 3]), vec![1, 3]),
        (Visibility::All, vec![1, 2, 3]),
        (Visibility::Core, vec![]),
    ] {
        for (at, folder) in [app(), agents()].into_iter().enumerate() {
            assert_eq!(index.allow(&folder, who.clone()), Ok(()));
            assert_eq!(who_sees(&index, at), sees, "{at} {who:?}");
            reads_back(&index);
        }
    }
    assert_eq!(index.allow(&agents(), Visibility::Creator), Ok(()));
    assert_eq!(who_sees(&index, 1), [1]);
    // The three parts of an identity count, and the entry's creator is no reader by that alone.
    assert_eq!(index.allow(&agents(), chosen(&[2])), Ok(()));
    assert_eq!(who_sees(&index, 1), [2]);
    assert_eq!(index.allow(&app(), chosen(&[1])), Ok(()));
    assert!(!index.projects()[0].seen_by(&other_with_that_id()));
}

/// Nobody comes to see a project that is not trusted in the same step.
#[test]
fn trust_and_sharing_are_given_together() {
    let mut index = two();
    let before = index.clone();
    assert_eq!(index.allow(&app(), chosen(&[2])), Ok(()));
    let given = &index.projects()[0];
    assert!(given.trusted_at(&app()));
    assert_eq!(given.visibility(), &chosen(&[2]));
    let mut expected = before;
    expected.projects[0].trust = Trust::Trusted;
    expected.projects[0].visibility = chosen(&[2]);
    assert_eq!(index, expected, "and nothing else changes");
}

/// Between the question and the answer the folder can be another one, or inside others.
#[test]
fn nothing_is_given_to_a_folder_that_is_not_the_entrys() {
    let mut index = two();
    let before = index.clone();
    let here = r"C:\work\app";
    for (now, why) in [
        (folder(here, 99), Undecided::NotListed),
        (
            seen(here, "7:11:11000/7:19:1000/7:5:1000"),
            Undecided::OtherFolder,
        ),
        (
            seen(r"C:\work\in\app", "7:11:11000/7:4:1000/7:6:1000/7:5:1000"),
            Undecided::OtherFolder,
        ),
        // The same folder inside the same ones: renamed, or on a copied drive.
        (
            seen(r"D:\work\app", app().folder().chain()),
            Undecided::OtherFolder,
        ),
    ] {
        assert_eq!(index.allow(&now, Visibility::All), Err(why));
        assert_eq!(index, before);
    }
    // A path in other letter cases is the same path.
    let cased = seen(r"C:\Work\APP", app().folder().chain());
    assert_eq!(index.allow(&cased, Visibility::Core), Ok(()));
}

#[test]
fn what_no_list_may_hold_is_not_given() {
    let mut index = two();
    let before = index.clone();
    let alone = |plugin| Visibility::Chosen(Chosen::new(vec![plugin]).unwrap());
    let both = Chosen::new(vec![plugin(1), other_with_that_id()]).unwrap();
    for (who, why) in [
        (Visibility::Creator, Invalid::Visibility),
        (alone(other_with_that_id()), Invalid::DuplicateInstallation),
        (Visibility::Chosen(both), Invalid::DuplicateInstallation),
    ] {
        let refused = index.allow(&app(), who);
        assert_eq!(refused, Err(Undecided::Invalid(why)));
        assert_eq!(index, before);
    }
    // Nor does it come of taking away: what everybody sees may be narrowed to anybody.
    assert_eq!(index.allow(&app(), Visibility::All), Ok(()));
    let everybody = index.clone();
    let refused = index.narrow(&id(1), alone(other_with_that_id()));
    let why = Undecided::Invalid(Invalid::DuplicateInstallation);
    assert_eq!((refused, &index), (Err(why), &everybody));
    assert_eq!(index.narrow(&id(1), chosen(&[1])), Ok(()));
    // Whom the project itself was shared with before does not count: they are replaced.
    let mut index = Index::default();
    enter(&mut index, app(), 1);
    assert_eq!(index.allow(&app(), chosen(&[1])), Ok(()));
    assert_eq!(index.allow(&app(), alone(other_with_that_id())), Ok(()));
    reads_back(&index);
}

/// Every pair of who sees a project now and who should: it is done exactly when nobody comes to
/// see it, and the trust is as it was.
#[test]
fn narrowing_never_lets_anybody_see_more() {
    let all = [
        Visibility::Core,
        Visibility::Creator,
        Visibility::All,
        chosen(&[1]),
        chosen(&[2]),
        chosen(&[1, 2]),
        chosen(&[2, 3]),
    ];
    let mut done = 0;
    for at in [0, 1] {
        for trust in [Trust::Restricted, Trust::Trusted] {
            for (now, to) in all
                .iter()
                .flat_map(|now| all.iter().map(move |to| (now, to)))
            {
                let own = at == 1;
                if *now == Visibility::Creator && !own {
                    continue;
                }
                let mut index = two();
                index.projects[at].visibility = now.clone();
                index.projects[at].trust = trust;
                let before = index.clone();
                let id = before.projects()[at].id().clone();
                let answer = index.narrow(&id, to.clone());
                let mut wanted = before.clone();
                wanted.projects[at].visibility = to.clone();
                // The installation 9 stands for those that come later, which only `All` counts.
                let sees = |index: &Index| -> Vec<u64> {
                    let project = &index.projects()[at];
                    [1, 2, 3, 9]
                        .into_iter()
                        .filter(|n| project.seen_by(&plugin(*n)))
                        .collect()
                };
                let (had, has) = (sees(&before), sees(&wanted));
                let narrower = has.iter().all(|n| had.contains(n));
                let form = own || *to != Visibility::Creator;
                if narrower && form {
                    assert_eq!((answer, &index), (Ok(()), &wanted), "{now:?} {to:?}");
                    reads_back(&index);
                    done += 1;
                } else {
                    let refused = (answer, &index);
                    assert_eq!(refused, (Err(Undecided::Wider), &before), "{now:?} {to:?}");
                }
            }
        }
    }
    assert_eq!(
        done,
        2 * (18 + 24),
        "the pairs that narrow, counted by hand"
    );
    let mut index = two();
    let refused = index.narrow(&id(9), Visibility::Core);
    assert_eq!((refused, index), (Err(Undecided::NotListed), two()));
}

/// Whoever may see it now, and whoever is chosen: what is left is never more than either.
#[test]
fn what_is_left_of_a_choice_is_seen_by_those_in_both() {
    let each = [
        Visibility::Core,
        Visibility::Creator,
        Visibility::All,
        chosen(&[1]),
        chosen(&[2]),
        chosen(&[1, 3]),
        chosen(&[1, 2, 3]),
    ];
    let sees = |who: &Visibility| {
        let mut index = two();
        assert_eq!(index.allow(&agents(), who.clone()), Ok(()));
        who_sees(&index, 1)
    };
    for now in &each {
        for who in &each {
            let mut index = two();
            assert_eq!(index.allow(&agents(), now.clone()), Ok(()));
            let project = &index.projects()[1];
            let (id, left) = (project.id().clone(), project.left_of(who));
            assert_eq!(index.narrow(&id, left), Ok(()), "{now:?} {who:?}");
            let (before, chosen) = (sees(now), sees(who));
            let both: Vec<u64> = before.into_iter().filter(|n| chosen.contains(n)).collect();
            assert_eq!(who_sees(&index, 1), both, "{now:?} {who:?}");
            reads_back(&index);
        }
    }
    // A project of the person's own has no creator to be left.
    assert_eq!(
        two().projects()[0].left_of(&Visibility::Creator),
        Visibility::Core
    );
}

/// Its folder, opened again, is a new project with nothing decided.
#[test]
fn a_removed_project_is_gone_with_all_that_was_decided() {
    let mut index = two();
    assert_eq!(index.allow(&app(), Visibility::All), Ok(()));
    assert!(index.remove(&id(1)));
    assert_eq!(ids(&index), [id(2)]);
    assert!(!index.remove(&id(1)), "it is not there any more");
    enter(&mut index, app(), 3);
    assert_eq!(ids(&index), [id(2), id(3)]);
    let again = &index.projects()[1];
    assert_eq!(again.visibility(), &Visibility::Core);
    assert_eq!(again.recorded_trust(), Trust::Restricted);
}

/// Another installation can have the id of one that was uninstalled: nothing that was given to the
/// first is there for it.
#[test]
fn an_installation_that_is_gone_sees_nothing_when_it_comes_back() {
    let mut index = two();
    assert_eq!(index.allow(&app(), chosen(&[1, 2])), Ok(()));
    let shared = index.clone();
    assert!(!index.keep_installations(|_| true));
    assert_eq!(index, shared);

    // Two of the choice, then the last of them; the creator with the first.
    assert!(index.keep_installations(|known| *known != plugin(1)));
    let left = |index: &Index| [0, 1].map(|at| index.projects()[at].visibility().clone());
    assert_eq!(left(&index), [chosen(&[2]), Visibility::Core]);
    assert_eq!(index.projects()[1].creator(), &Creator::Plugin(plugin(1)));
    assert!(index.keep_installations(|_| false));
    assert_eq!(left(&index), [Visibility::Core, Visibility::Core]);
    assert!(index.projects()[0].trusted_at(&app()), "the trust stays");
    reads_back(&index);

    // What everybody sees is nobody's in particular.
    assert_eq!(index.allow(&app(), Visibility::All), Ok(()));
    assert!(!index.keep_installations(|_| false));
    assert_eq!(who_sees(&index, 0), [1, 2, 3]);
}
