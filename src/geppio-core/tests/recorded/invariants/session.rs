//! Invariants of the edit session over generated gestures from the samples' start, at a
//! wide and a compact window: after a committed gesture each feasible region of the view
//! keeps the layout invariants and the draft survives the codec's round trips; undo then
//! redo returns to the same state; a transfer between regions conserves the widgets.

use geppio_core::layout::{Direction, Gesture, PerRegion, Region, Size};
use geppio_core::workbench::model::active_placements;
use geppio_core::workbench::{
    EditSession, PointerFrame, SessionSurfaces, WorkbenchSnapshot, samples, serialize_workbench,
    snapshot_constraints,
};

use super::codec::{unexplained, written_round_trip};
use super::{Lcg, SCENES, violations};
use crate::common::model::test_surfaces;

pub(crate) fn wide() -> SessionSurfaces {
    SessionSurfaces {
        sizes: PerRegion {
            main: Size::new(1567.0, 774.0),
            sidebar: Size::new(253.0, 950.0),
            bottom: Size::new(1543.0, 147.0),
        },
        expanded: false,
    }
}

/// The broken layout invariants of the session's view, in each region that fits.
fn view_violations(session: &EditSession, surfaces: &SessionSurfaces) -> Vec<String> {
    let (view, feasible) = session.view(surfaces);
    let shown = active_placements(&view, true);
    let cs = snapshot_constraints(&view, session.registry());
    Region::ALL
        .into_iter()
        .filter(|region| *feasible.get(*region))
        .flat_map(|region| violations(&shown, &surfaces.surface(region), &cs))
        .collect()
}

fn ids(snapshot: &WorkbenchSnapshot) -> Vec<String> {
    let mut ids: Vec<String> = snapshot.placements.iter().map(|p| p.id.clone()).collect();
    ids.sort();
    ids
}

/// One random gesture of the view: picked up, moved by one to three frames, then committed
/// (or, one time in five, cancelled). Returns whether a gesture was committed.
pub(super) fn gesture(
    rng: &mut Lcg,
    session: &mut EditSession,
    surfaces: &SessionSurfaces,
) -> bool {
    let (view, _) = session.view(surfaces);
    let shown = active_placements(&view, true);
    if shown.is_empty() {
        return false;
    }
    let id = shown[rng.int(0, shown.len() as i64 - 1) as usize]
        .id
        .clone();
    let kind = if rng.chance(2) {
        Gesture::Move
    } else {
        Gesture::Resize(rng.pick(&Direction::ALL))
    };
    if session.pickup(&id, kind, surfaces).is_err() {
        return false;
    }
    for _ in 0..rng.int(1, 3) {
        let frame = PointerFrame {
            dx: rng.number(-300, 300),
            dy: rng.number(-200, 200),
            over_origin: false,
        };
        // A refused frame keeps the last valid preview.
        let _ = session.preview(frame, surfaces);
    }
    if rng.chance(5) {
        session.cancel_gesture().expect("an open gesture cancels");
        return false;
    }
    session.commit_gesture().is_ok()
}

/// Undo then redo returns to the same draft and the same undo and redo state.
fn undo_redo(session: &mut EditSession) -> Option<String> {
    let before = session.draft().clone();
    let flags = (session.can_undo(), session.can_redo());
    if !session.undo() {
        return None;
    }
    session.redo();
    (session.draft() != &before || (session.can_undo(), session.can_redo()) != flags)
        .then(|| "undo then redo changed the draft".to_owned())
}

/// Moves a random view to another region; an accepted move keeps every widget and puts the
/// view in the region, a refused one keeps the draft.
pub(super) fn transfer(
    rng: &mut Lcg,
    session: &mut EditSession,
    surfaces: &SessionSurfaces,
) -> Option<String> {
    let before = session.draft().clone();
    let p = before
        .placements
        .get(rng.int(0, before.placements.len() as i64 - 1) as usize)?;
    let region = rng.pick(&Region::ALL);
    if region == p.region {
        return None;
    }
    let moved = session.transfer_view(&p.id, region, None, surfaces);
    let draft = session.draft();
    match moved {
        Ok(()) if ids(draft) != ids(&before) => Some(format!(
            "moving {} to {} changed the widgets",
            p.id,
            region.as_str()
        )),
        Ok(()) if draft.placement(&p.id).map(|q| q.region) != Some(region) => {
            Some(format!("{} did not reach {}", p.id, region.as_str()))
        }
        Err(_) if draft != &before => Some(format!("a refused move of {} changed the draft", p.id)),
        _ => None,
    }
}

#[test]
fn edit_sessions_keep_the_invariants() {
    let mut broken = Vec::new();
    let (mut committed, mut transfers, mut explained) = (0, 0, 0);
    for seed in 0..SCENES {
        let mut rng = Lcg::new(seed);
        let surfaces = if rng.chance(2) {
            wide()
        } else {
            test_surfaces()
        };
        let mut session = EditSession::open(samples::widgets(), None);
        session.begin(&surfaces).expect("Edit opens");
        let mut found = Vec::new();
        for _ in 0..6 {
            if gesture(&mut rng, &mut session, &surfaces) {
                committed += 1;
                found.extend(view_violations(&session, &surfaces));
                found.extend(undo_redo(&mut session));
                let written = serialize_workbench(session.draft(), session.registry())
                    .expect("a committed draft is written");
                let trip = written_round_trip(session.draft(), &written, session.registry());
                found.extend(unexplained(trip, &mut explained));
            }
            if rng.chance(3) {
                transfers += 1;
                found.extend(transfer(&mut rng, &mut session, &surfaces));
            }
        }
        // Undoing every intention, then redoing them all, returns to the last draft.
        let last = session.draft().clone();
        let mut undone = 0;
        while session.undo() {
            undone += 1;
        }
        for _ in 0..undone {
            session.redo();
        }
        if session.draft() != &last {
            found.push(format!("{undone} undos and redos changed the draft"));
        }
        if !found.is_empty() {
            broken.push(format!("seed {seed}: {}", found.join("; ")));
        }
    }
    assert!(
        broken.is_empty(),
        "{} of {SCENES} sessions broke an invariant\n{}",
        broken.len(),
        broken.join("\n")
    );
    assert!(
        committed >= SCENES as usize && transfers >= 100,
        "{committed} gestures, {transfers} transfers, {explained} differences of known gaps"
    );
}
