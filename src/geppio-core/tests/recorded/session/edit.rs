//! Edit-session rules that need no recorded result: whole intentions, recovery, bars,
//! organization guards, region chrome, local state and layout import.

use geppio_core::workbench::MemoryStore;

use crate::common::model::test_surfaces;
use crate::common::{pt, pt_text};

#[test]
fn remove_view_is_one_undoable_intention() {
    use geppio_core::layout::{PerRegion, Size};
    use geppio_core::workbench::{EditSession, SessionSurfaces, samples};
    let mut session = EditSession::open(samples::widgets(&[]), None);
    let surfaces = SessionSurfaces {
        sizes: PerRegion {
            main: Size::new(927.0, 494.0),
            sidebar: Size::new(253.0, 661.0),
            bottom: Size::new(903.0, 147.0),
        },
        expanded: false,
    };
    assert!(
        session.remove_view("summary").is_err(),
        "needs an edit session"
    );
    session.begin(&surfaces).unwrap();
    let id = session.draft().placements[0].id.clone();
    let count = session.draft().placements.len();
    session.remove_view(&id).unwrap();
    assert_eq!(session.draft().placements.len(), count - 1);
    assert!(session.can_undo());
    assert!(session.undo());
    assert_eq!(session.draft().placements.len(), count);
    assert!(session.remove_view("missing").is_err());
}

#[test]
fn catalog_moves_and_drags_are_whole_intentions() {
    use geppio_core::layout::Region;
    use geppio_core::workbench::{EditSession, samples};
    let surfaces = test_surfaces();
    let mut session = EditSession::open(samples::widgets(&[]), None);
    // The move mode needs Edit.
    let first = session.draft().placements[0].id.clone();
    assert!(
        session
            .transfer_view(&first, Region::Main, None, &surfaces)
            .is_err()
    );
    assert_eq!(
        pt_text(session.message()),
        "Região sem espaço disponível. Reabra ou amplie a região antes de transferir."
    );
    session.begin(&surfaces).unwrap();
    // Every refusal names the region; an accepted move is one undoable intention.
    let mut accepted = 0;
    for p in session.draft().placements.clone() {
        for region in Region::ALL.into_iter().filter(|r| *r != p.region) {
            let mut trial = session.clone();
            let label = geppio_core::freeform::region_label(region);
            match trial.transfer_view(&p.id, region, None, &surfaces) {
                Ok(()) => {
                    accepted += 1;
                    assert_eq!(
                        pt_text(trial.message()),
                        format!(
                            "Widget transferido para {} na prévia. Salve ou cancele.",
                            pt(label)
                        )
                    );
                    assert_eq!(trial.draft().placement(&p.id).unwrap().region, region);
                    assert!(trial.undo());
                    assert_eq!(trial.draft().placement(&p.id).unwrap().region, p.region);
                }
                Err(_) => assert!(
                    pt_text(trial.message())
                        .starts_with(&format!("Transferência para {}", pt(label)))
                        || pt_text(trial.message()).starts_with("Região sem espaço"),
                    "{}",
                    pt_text(trial.message())
                ),
            }
        }
    }
    assert!(accepted > 0, "some demo widget can move to another region");
    // A catalog drag opens one history gesture: an accepted drop is one intention, a
    // refused one restores the draft.
    let registry = session.registry().clone();
    let (type_id, region) = registry
        .types()
        .iter()
        .flat_map(|t| Region::ALL.map(|r| (t.id.clone(), r)))
        .find(|(t, r)| {
            session
                .clone()
                .add_widget(t, *r, None, &surfaces, &[])
                .is_ok()
        })
        .expect("a widget that fits");
    let before = session.draft().clone();
    let undo_before = session.can_undo();
    session.begin_catalog_drag();
    session
        .add_widget(&type_id, region, None, &surfaces, &[])
        .unwrap();
    session.finish_catalog_drag(false);
    assert_eq!(session.draft(), &before);
    assert_eq!(session.can_undo(), undo_before);
    session.begin_catalog_drag();
    session
        .add_widget(&type_id, region, None, &surfaces, &[])
        .unwrap();
    session.finish_catalog_drag(true);
    assert_ne!(session.draft(), &before);
    assert!(session.undo());
    assert_eq!(session.draft(), &before);
    // Hovering a bar switches only during a drag, and only to another active bar.
    let active = session.draft().organization.active_bar.clone();
    assert!(!session.hover_bar("bar:missing"));
    session.begin_catalog_drag();
    assert!(!session.hover_bar(&active));
    assert!(!session.hover_bar("bar:missing"));
    session.finish_catalog_drag(false);
}

#[test]
fn unreadable_store_opens_in_recovery_and_never_edits() {
    use geppio_core::layout::{PerRegion, Size};
    use geppio_core::workbench::{EditSession, SessionError, SessionSurfaces, samples};
    let surfaces = SessionSurfaces {
        sizes: PerRegion {
            main: Size::new(927.0, 494.0),
            sidebar: Size::new(253.0, 661.0),
            bottom: Size::new(903.0, 147.0),
        },
        expanded: false,
    };
    let mut session = EditSession::open_unreadable(samples::widgets(&[]));
    assert!(session.recovery());
    assert_eq!(session.stored(), None);
    assert!(matches!(
        session.begin(&surfaces),
        Err(SessionError::Recovery)
    ));
    session.cancel();
    assert!(session.recovery(), "cancel keeps recovery");
    assert!(matches!(
        session.begin(&surfaces),
        Err(SessionError::Recovery)
    ));
}

#[test]
fn bars_commit_outside_edit_and_record_inside_it() {
    use geppio_core::workbench::{EditSession, HOME, UserBar, samples, update_bar};
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(samples::widgets(&[]), None);
    let surfaces = test_surfaces();
    // Create a bar from the form: saved at once, active, persisted.
    let bar = UserBar {
        id: "bar:test".into(),
        name: "Foco".into(),
        user_named: true,
        icon: "widgets".into(),
        archived: false,
        members: Vec::new(),
        positions: Default::default(),
    };
    session.save_bar(&bar, &surfaces, &[], &mut store).unwrap();
    assert_eq!(pt_text(session.message()), "Barra salva.");
    assert!(session.stored().is_some_and(|raw| raw.contains("bar:test")));
    // Activate Home again outside Edit: a committed organization change.
    let mut next = session.draft().clone();
    next.organization.active_bar = HOME.into();
    session.commit_organization(next, &mut store).unwrap();
    assert_eq!(pt_text(session.message()), "Preferência salva.");
    assert_eq!(session.committed().organization.active_bar, HOME);
    // Inside Edit the form applies to the draft as one undoable intention (`App.saveBar`):
    // nothing is stored until Save, undo removes it and redo brings it back.
    session.begin(&surfaces).unwrap();
    let stored = session.stored().map(str::to_owned);
    let fresh = UserBar {
        id: "bar:edit".into(),
        name: "Em edição".into(),
        ..bar.clone()
    };
    session
        .save_bar(&fresh, &surfaces, &[], &mut store)
        .unwrap();
    let has = |s: &EditSession| {
        s.draft()
            .organization
            .bars
            .iter()
            .any(|b| b.id == "bar:edit")
    };
    assert!(has(&session));
    assert_eq!(session.draft().organization.active_bar, "bar:edit");
    assert_eq!(session.stored().map(str::to_owned), stored);
    assert!(session.undo());
    assert!(!has(&session));
    assert!(session.redo());
    assert!(has(&session));
    session.save(&surfaces, &mut store).unwrap();
    assert!(session.stored().is_some_and(|raw| raw.contains("bar:edit")));
    let archived = update_bar(
        session.draft(),
        &UserBar {
            archived: true,
            ..bar.clone()
        },
    )
    .unwrap();
    session.commit_organization(archived, &mut store).unwrap();
    assert!(session.can_undo());
    assert!(session.undo());
    assert!(
        !session
            .draft()
            .organization
            .bars
            .iter()
            .any(|b| b.id == "bar:test" && b.archived)
    );
}

#[test]
fn recovery_blocks_bars_until_a_settings_preview_is_saved() {
    use geppio_core::workbench::{EditSession, SessionError, WorkbenchStore, samples};
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(samples::widgets(&[]), Some("{not json"));
    assert!(session.recovery());
    let mut next = session.draft().clone();
    next.organization.active_bar = "missing".into();
    assert!(matches!(
        session.commit_organization(next, &mut store),
        Err(SessionError::Recovery)
    ));
    // "Prévia da composição inicial" opens Edit without touching the stored bytes…
    session.reset_preview();
    assert!(session.editing() && session.recovery());
    assert_eq!(session.stored(), Some("{not json"));
    // …Cancel keeps recovery, and Save adopts the preview and leaves it.
    session.cancel();
    assert!(session.recovery());
    session.reset_preview();
    let surfaces = test_surfaces();
    // The stored bytes are the corrupt ones the session observed, so the save goes through.
    store.set("{not json").unwrap();
    session.conclude(&surfaces, &mut store).unwrap();
    assert!(!session.recovery() && !session.editing());
}

#[test]
fn layout_import_previews_envelopes_and_refuses_other_files() {
    use geppio_core::workbench::{EditSession, samples, serialize_workbench};
    let registry = samples::registry(&[]);
    let raw = serialize_workbench(&samples::start(), &registry).unwrap();
    let mut session = EditSession::open(samples::widgets(&[]), None);
    assert!(!session.import_preview("plain text"));
    assert_eq!(
        pt_text(session.message()),
        "Arquivo incompatível. Dados anteriores preservados."
    );
    assert!(!session.import_preview(&" ".repeat(64 * 1024 + 1)));
    assert_eq!(
        pt_text(session.message()),
        "A composição deve ter até 64 KiB."
    );
    assert!(session.import_preview(&raw));
    assert!(session.editing());
    assert_eq!(
        pt_text(session.message()),
        "Composição importada na prévia. Salvar adota sem alterar originais."
    );
    // A second import is refused while the preview is open.
    assert!(!session.import_preview(&raw));
}

#[test]
fn bar_and_organization_guards_hold() {
    use geppio_core::workbench::{EditSession, SessionError, UserBar, samples};
    let surfaces = test_surfaces();
    let bar = UserBar {
        id: "bar:guard".into(),
        name: "Guarda".into(),
        user_named: true,
        icon: "widgets".into(),
        archived: false,
        members: Vec::new(),
        positions: Default::default(),
    };
    // In recovery the form is refused and nothing is written.
    let mut store = MemoryStore {
        raw: Some("{broken".into()),
    };
    let mut recovering = EditSession::open(samples::widgets(&[]), Some("{broken"));
    assert!(
        recovering
            .save_bar(&bar, &surfaces, &[], &mut store)
            .is_err()
    );
    assert_eq!(store.raw.as_deref(), Some("{broken"));
    // An import preview in recovery is cancelled without touching the stored bytes.
    let raw = geppio_core::workbench::serialize_workbench(&samples::start(), recovering.registry())
        .unwrap();
    assert!(recovering.import_preview(&raw));
    recovering.cancel();
    assert!(recovering.recovery());
    assert_eq!(store.raw.as_deref(), Some("{broken"));
    // Outside Edit an organization change that moves placements is refused.
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(samples::widgets(&[]), None);
    let mut moved = session.draft().clone();
    moved.placements[0].x += 10.0;
    assert!(matches!(
        session.commit_organization(moved, &mut store),
        Err(SessionError::Rejected)
    ));
    assert!(store.raw.is_none());
}

#[test]
fn region_chrome_follows_the_document() {
    use geppio_core::workbench::chrome::default_chrome;
    use geppio_core::workbench::{EditSession, SessionError, samples};
    let surfaces = test_surfaces();
    // Outside Edit a chrome change is committed to the stored document.
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(samples::widgets(&[]), None);
    let mut next = session.draft().clone();
    next.organization.chrome.sidebar.size = 238.0;
    next.organization.chrome.bottom.visible = false;
    session.commit_organization(next, &mut store).unwrap();
    assert_eq!(pt_text(session.message()), "Preferência salva.");
    assert_eq!(session.committed().organization.chrome.sidebar.size, 238.0);
    let stored = store.raw.clone().expect("written");
    assert!(stored.contains("238"), "{stored}");
    // Reopening the stored bytes keeps the regions.
    let reopened = EditSession::open(samples::widgets(&[]), Some(&stored));
    assert_eq!(reopened.committed().organization.chrome.sidebar.size, 238.0);
    assert!(!reopened.committed().organization.chrome.bottom.visible);
    // Inside Edit it is one more undoable intention and Cancel restores the checkpoint.
    session.begin(&surfaces).unwrap();
    let mut wider = session.draft().clone();
    wider.organization.chrome.sidebar.size = 300.0;
    session.commit_organization(wider, &mut store).unwrap();
    assert_eq!(session.draft().organization.chrome.sidebar.size, 300.0);
    assert_eq!(
        store.raw.as_deref(),
        Some(stored.as_str()),
        "not written in Edit"
    );
    assert!(session.undo());
    assert_eq!(session.draft().organization.chrome.sidebar.size, 238.0);
    assert!(session.redo());
    session.cancel();
    assert_eq!(session.draft().organization.chrome.sidebar.size, 238.0);
    // In recovery the change is refused and the stored bytes stay.
    let mut broken = MemoryStore {
        raw: Some("{broken".into()),
    };
    let mut recovering = EditSession::open(samples::widgets(&[]), Some("{broken"));
    let mut next = recovering.draft().clone();
    next.organization.chrome.sidebar.size = 238.0;
    assert!(matches!(
        recovering.commit_organization(next, &mut broken),
        Err(SessionError::Recovery)
    ));
    assert_eq!(broken.raw.as_deref(), Some("{broken"));
    assert_eq!(recovering.draft().organization.chrome, default_chrome());
}

#[test]
fn local_state_is_part_of_the_edit_draft() {
    use geppio_core::workbench::{EditSession, LocalState, samples};
    let surfaces = test_surfaces();
    let theme = |dark_theme: bool| LocalState {
        dark_theme,
        ..LocalState::default()
    };
    let mut session = EditSession::open(samples::widgets(&[]), None);
    assert_eq!(session.local(), None);
    // Outside Edit it is applied as is, with no history.
    session.change_local(theme(true));
    assert_eq!(session.local(), Some(&theme(true)));
    assert!(!session.can_undo());
    // Inside Edit each change is an intention; undo, redo and Cancel restore it.
    session.begin(&surfaces).unwrap();
    session.change_local(theme(false));
    assert!(session.can_undo());
    assert!(session.undo());
    assert_eq!(session.local(), Some(&theme(true)));
    assert!(session.redo());
    assert_eq!(session.local(), Some(&theme(false)));
    session.cancel();
    assert_eq!(session.local(), Some(&theme(true)));
    // The same settings again are no intention.
    session.begin(&surfaces).unwrap();
    session.change_local(theme(true));
    assert!(!session.can_undo());
    // A saved checkpoint keeps the local state it confirmed.
    let mut store = MemoryStore::default();
    session.change_local(theme(false));
    session.save(&surfaces, &mut store).unwrap();
    session.cancel();
    assert_eq!(session.local(), Some(&theme(false)));
}
