//! What a session saves opens again, whatever the contributors of its widgets declare then: the
//! sizes and the regions that a plugin asks for can change, a plugin can go and come back, and so
//! can a type of a later GeppIO, in the middle of an edit too.

use geppio_core::layout::{Region, Size};
use geppio_core::workbench::compositions::capture_current_composition;
use geppio_core::workbench::registry::plugin_may_declare;
use geppio_core::workbench::{
    ApplyMode, EditSession, MemoryStore, Registry, WidgetType, product, serialize_workbench,
};

use super::session::{gesture, transfer, wide};
use super::{Lcg, SCENES};
use crate::common::model::{plugin_widget, test_surfaces};

const PLUGINS: [&str; 3] = ["ant", "bee", "cat"];

/// One of GeppIO's own types that only a later version has.
fn later() -> WidgetType {
    let mut later = plugin_widget("later", Size::new(230.0, 140.0), &Region::ALL);
    later.id = "host:later".to_owned();
    later
}

/// Some contributors: each plugin declares its widget in a way of its own or is away, and GeppIO
/// has its later type or not.
fn contributors(rng: &mut Lcg) -> Registry {
    let mut own = product::types().to_vec();
    if !rng.chance(3) {
        own.push(later());
    }
    let mut plugins = Vec::new();
    for name in PLUGINS {
        if rng.chance(4) {
            continue;
        }
        let min = Size::new(rng.number(180, 420), rng.number(105, 300));
        let mut regions = Region::ALL.to_vec();
        regions.retain(|_| !rng.chance(3));
        let declared = plugin_widget(name, min, &regions);
        assert!(plugin_may_declare(&declared));
        plugins.push(declared);
    }
    Registry::with_plugins(own, plugins)
}

/// One step of a person who edits, or a change of the contributors between two of them.
fn step(rng: &mut Lcg, session: &mut EditSession, saved: &mut usize, store: &mut MemoryStore) {
    let surfaces = if rng.chance(3) {
        test_surfaces()
    } else {
        wide()
    };
    match rng.int(0, 12) {
        0..=2 => {
            let types = session.registry().types().to_vec();
            let own = &types[rng.int(0, types.len() as i64 - 1) as usize];
            let region = rng.pick(&Region::ALL);
            let _ = session.add_widget(&own.id, region, None, &surfaces);
        }
        3..=5 => {
            gesture(rng, session, &surfaces);
        }
        6 => {
            if !session.draft().placements.is_empty() {
                assert_eq!(transfer(rng, session, &surfaces), None);
            }
        }
        7 => {
            let placed = &session.draft().placements;
            if !placed.is_empty() && rng.chance(2) {
                let id = placed[rng.int(0, placed.len() as i64 - 1) as usize]
                    .id
                    .clone();
                let _ = session.remove_view(&id);
            }
        }
        8 => {
            session.undo();
        }
        9 => {
            session.redo();
        }
        10 if *saved < 4 => {
            *saved += 1;
            let id = format!("composition:{saved}");
            let scopes = [Region::Main, Region::Bottom];
            let (draft, slots) = (session.draft(), session.slots());
            let mine = capture_current_composition(draft, &id, &id, &scopes, false, slots);
            let _ = session.save_composition(mine, store);
        }
        10 => {
            let item = session.composition(&format!("composition:{}", rng.int(1, 4)));
            let mode = rng.pick(&[ApplyMode::Widgets, ApplyMode::Format]);
            if let Some(item) = item {
                let _ = session.apply_composition(&item, mode, &surfaces);
            }
        }
        11 => {
            let types = session.registry().types();
            let own = &types[rng.int(0, types.len() as i64 - 1) as usize].id;
            let mut home = session.draft().organization.bars[0].clone();
            match home.members.iter().position(|m| m == own) {
                Some(at) => drop(home.members.remove(at)),
                None => home.members.push(own.clone()),
            }
            let _ = session.save_bar(&home, &surfaces, store);
        }
        _ => {
            let changed = contributors(rng);
            session
                .set_registry(&changed)
                .expect("nothing is being dragged");
        }
    }
}

#[test]
fn what_is_saved_opens_again_whatever_the_contributor_says() {
    let (mut kept, mut broken) = (0, Vec::new());
    for seed in 0..SCENES {
        let mut rng = Lcg::new(seed ^ 0x5eed);
        let first = contributors(&mut rng);
        let mut session = EditSession::open(product::widgets_of(first), None);
        let mut store = MemoryStore::default();
        session.begin(&wide()).expect("Edit opens");
        let mut saved = 0;
        for _ in 0..24 {
            step(&mut rng, &mut session, &mut saved, &mut store);
            // So the types of the one are held with those of the other.
            assert_eq!(session.checkpoint(), session.committed(), "seed {seed}");
        }
        if let Err(error) = session.conclude(&wide(), &mut store) {
            // A format with an empty slot is filled or left first, whoever contributes.
            if !session.slots().is_empty() {
                continue;
            }
            broken.push(format!("seed {seed}: not saved, {error:?}"));
            continue;
        }
        let raw = store.raw.expect("stored");
        let everybody = contributors(&mut Lcg::new(1));
        let nobody = Registry::new(product::types());
        let others = (0..6).map(|_| contributors(&mut rng));
        for registry in others.chain([everybody, nobody]) {
            let again = EditSession::open(product::widgets_of(registry.clone()), Some(&raw));
            if again.recovery() {
                let types = registry.types().len();
                broken.push(format!("seed {seed}: not read with {types} types"));
                continue;
            }
            // What nobody can see is the only thing to go, of a type that is not GeppIO's own: a
            // widget of the Sidebar that no bar has, and a view without a place.
            let committed = session.committed();
            let mut expected = committed.clone();
            expected.placements.retain(|p| {
                let own = committed.type_of(&p.id).expect("a view").to_owned();
                let mut bars = committed.organization.bars.iter();
                p.region != Region::Sidebar
                    || registry.own(&own).is_some()
                    || bars.any(|b| b.members.contains(&own))
            });
            let placed: Vec<String> = expected.placements.iter().map(|p| p.id.clone()).collect();
            let views = &mut expected.organization.views;
            views.retain(|v| registry.own(&v.type_id).is_some() || placed.contains(&v.id));
            if *again.draft() != expected {
                broken.push(format!("seed {seed}: read as another"));
                continue;
            }
            kept += again.draft().placements.len();
            let written = serialize_workbench(again.draft(), again.registry());
            if expected == *session.committed() && written.as_deref() != Ok(raw.as_str()) {
                broken.push(format!("seed {seed}: other bytes"));
            }
        }
    }
    assert!(
        broken.is_empty(),
        "{} layouts were not kept\n{}",
        broken.len(),
        broken.join("\n")
    );
    assert!(kept >= 8 * SCENES as usize, "{kept} widgets");
}
