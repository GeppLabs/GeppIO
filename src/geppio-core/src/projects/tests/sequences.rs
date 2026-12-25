//! Many registrations one after another, by the person and by plugins, against a second reading
//! of what each one has to do.

use std::collections::HashSet;

use super::leaving::decisions;
use super::*;

/// Whether the person decided nothing about a project GeppIO Code created.
fn undecided(project: &Project) -> bool {
    project.recorded_trust() == Trust::Restricted
        && project.creator() == &Creator::GeppioCode
        && project.visibility() == &Visibility::Core
        && project.given_name.is_none()
}

/// The projects that have to leave for `folder`, in order, or `None` when it has no place.
fn leaving(
    before: &Index,
    folder: &Folder,
    by: &Creator,
    open: &[ProjectId],
) -> Option<Vec<ProjectId>> {
    let projects = before.projects();
    let known = before.find(folder.identity()).is_some();
    if by != &Creator::GeppioCode {
        let created = projects
            .iter()
            .filter(|p| p.creator() != &Creator::GeppioCode);
        let place = projects.len() < 256 && created.count() < 128;
        return (known || place).then(Vec::new);
    }
    let mut waiting: Vec<&Project> = projects
        .iter()
        .filter(|project| undecided(project) && !open.contains(project.id()))
        .collect();
    let there = |project: &&&Project| {
        project.folder().identity() != folder.identity() && project.folder().path() == folder.path()
    };
    let replaced: Vec<_> = waiting
        .iter()
        .filter(there)
        .map(|p| p.id().clone())
        .collect();
    if known || projects.len() - replaced.len() < 256 {
        return Some(replaced);
    }
    // A stable sort: of two opened at one moment, the first of the list.
    waiting.sort_by_key(|project| project.opened_ms());
    waiting.first().map(|oldest| vec![oldest.id().clone()])
}

/// The identities of the folders above.
fn above(folder: &Folder) -> &str {
    folder.chain().split_once('/').unwrap().1
}

/// What the registrations of the test went through.
#[derive(Debug, Default, PartialEq)]
struct Counts {
    added: u32,
    added_by_a_plugin: u32,
    left_its_path: u32,
    gave_its_place: u32,
    moved: u32,
    only_opened: u32,
    unchanged: u32,
    trust_kept: u32,
    trust_ended: u32,
    kept_open: u32,
    full: u32,
    full_for_a_plugin: u32,
}

/// 4,000 registrations of 700 folders at 400 paths inside four others, half of them by one of
/// three plugin installations, one in ten of a project as it is, with two projects open and at
/// moments in any order. The person decides something after every fourth one and takes the
/// decisions about a project back after every third. The numbers come from a fixed seed, so
/// every run is the same, and the counts were computed apart from this code.
#[test]
fn any_registrations_keep_what_the_list_promises() {
    let mut state = 1_u64;
    let mut below = |limit: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % limit as u64
    };
    let mut index = Index::default();
    let mut counts = Counts::default();
    for step in 0..4_000 {
        let before = index.clone();
        let size = before.projects().len().max(1);
        let (own, parent, place) = (100 + below(700), 10 + below(4), below(100));
        let now = NOW + below(1_000);
        let asks = below(2) == 0;
        let installation = plugin(1 + below(3));
        let by = if asks {
            Creator::Plugin(installation)
        } else {
            Creator::GeppioCode
        };
        let in_use = [below(size), below(size)].map(|at| before.projects().get(at as usize));
        let in_use: Vec<_> = in_use
            .into_iter()
            .flatten()
            .map(|p| p.id().clone())
            .collect();
        let listed = before.projects().get(below(size) as usize);
        let folder = match listed.map(Project::folder) {
            Some(listed) if step % 10 == 9 => seen(listed.path(), listed.chain()),
            _ => seen(
                &format!(r"C:\in{parent}\p{place}"),
                &format!("7:{own}:1/7:{parent}:1/7:5:1"),
            ),
        };
        let now_there = folder.folder().clone();
        let known = before.find(now_there.identity());
        let expected = leaving(&before, &now_there, &by, &in_use);
        let result = index.register(folder.clone(), by.clone(), &in_use, id(step), now);
        if let Some(expected) = expected {
            let done = result.unwrap_or_else(|refused| panic!("step {step}: {refused:?}"));
            assert_eq!(done.dropped, expected, "step {step}");
            assert_eq!(done.changed, index != before, "step {step}");
            assert_eq!(done.added, known.is_none(), "step {step}");
            let project = index.find(now_there.identity()).unwrap();
            assert_eq!(project.id(), &done.id, "step {step}");
            assert!(project.folder() == &now_there, "step {step}");
            let count = done.dropped.len() as u32;
            if let Some(known) = known {
                let inside = above(known.folder()) == above(&now_there);
                let trusted = known.recorded_trust() == Trust::Trusted;
                let mut same = known.clone();
                same.folder = now_there.clone();
                same.trust = project.recorded_trust();
                same.opened_ms = known.opened_ms().max((!asks).then_some(now));
                assert!(project == &same, "step {step}: nothing else changed");
                assert_eq!(
                    project.trusted_at(&folder),
                    trusted && inside,
                    "step {step}"
                );
                assert_eq!(done.trust_ended, trusted && !inside, "step {step}");
                let moved = known.folder().path() != now_there.path();
                let had = moved.then_some(known.folder());
                assert!(done.previous.as_ref() == had, "step {step}");
                counts.moved += u32::from(moved);
                counts.only_opened += u32::from(done.changed && !moved && count == 0);
                counts.unchanged += u32::from(!done.changed);
                counts.trust_kept += u32::from(moved && trusted && inside);
                counts.trust_ended += u32::from(done.trust_ended);
                counts.left_its_path += count;
            } else {
                assert_eq!(done.id, id(step), "step {step}");
                assert_eq!(done.previous, None, "step {step}");
                assert!(!done.trust_ended, "step {step}");
                assert_eq!(project.creator(), &by, "step {step}");
                assert_eq!(project.recorded_trust(), Trust::Restricted, "step {step}");
                assert_eq!(
                    (project.created_ms(), project.name()),
                    (now, now_there.name())
                );
                assert_eq!(project.opened_ms(), (!asks).then_some(now), "step {step}");
                counts.added += u32::from(!asks);
                counts.added_by_a_plugin += u32::from(asks);
                let there = |p: &&Project| p.folder().path() == now_there.path();
                let left = before
                    .projects()
                    .iter()
                    .filter(|p| done.dropped.contains(p.id()));
                let replaced = left.filter(there).count() as u32;
                counts.left_its_path += replaced;
                counts.gave_its_place += count - replaced;
            }
            let unheeded = leaving(&before, &now_there, &by, &[]);
            counts.kept_open += u32::from(unheeded.as_ref() != Some(&done.dropped));
            // Every other project is where it was and as it was.
            let stays = |p: &&Project| !done.dropped.contains(p.id()) && p.id() != &done.id;
            let stayed = before.projects().iter().filter(stays);
            let others = index.projects().iter().filter(|p| p.id() != &done.id);
            assert!(others.eq(stayed), "step {step}");
            let left = |id: &ProjectId| done.dropped.contains(id);
            let mut places = ids(&before);
            places.retain(|id| !left(id));
            places.extend(done.added.then(|| done.id.clone()));
            assert_eq!(ids(&index), places, "step {step}");
        } else {
            assert_eq!(result, Err(IndexError::Full), "step {step}");
            assert!(index == before, "step {step}: a refusal changes nothing");
            counts.full += u32::from(!asks);
            counts.full_for_a_plugin += u32::from(asks);
        }
        let folders = index.projects().iter().map(|p| p.folder().identity());
        let size = index.projects().len();
        assert_eq!(folders.collect::<HashSet<_>>().len(), size, "step {step}");
        assert!(size <= PROJECTS, "step {step}: {size}");
        if step % 4 == 0 {
            let decide = decisions()[below(4) as usize].1;
            let mut waiting = index.projects.iter_mut().filter(|p| undecided(p));
            waiting.next().into_iter().for_each(decide);
        }
        if step % 3 == 0 {
            let project = &mut index.projects[below(size) as usize];
            project.trust = Trust::Restricted;
            project.given_name = None;
            project.visibility = match project.creator() {
                Creator::GeppioCode => Visibility::Core,
                Creator::Plugin(_) => Visibility::Creator,
            };
        }
        if step % 50 == 0 {
            let written = index.serialize().unwrap();
            assert!(Index::read(written.as_bytes()).is_ok_and(|read| read == index));
        }
    }
    let expected = Counts {
        added: 823,
        added_by_a_plugin: 128,
        left_its_path: 36,
        gave_its_place: 659,
        moved: 1_290,
        only_opened: 91,
        unchanged: 307,
        trust_kept: 25,
        trust_ended: 85,
        kept_open: 5,
        full: 323,
        full_for_a_plugin: 1_034,
    };
    assert_eq!(counts, expected);
}
