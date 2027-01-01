use alloc::collections::BTreeSet;

use super::*;
use crate::id::is_capability_name;

#[test]
fn every_name_is_grammatical_and_in_one_list_only() {
    let mut seen = BTreeSet::new();
    let known = Capability::ALL.iter().map(|c| c.name());
    for name in known
        .chain(RESERVED.iter().copied())
        .chain(NEVER.iter().copied())
    {
        assert!(is_capability_name(name), "{name}");
        assert!(seen.insert(name), "{name} appears twice");
    }
    for capability in Capability::ALL.iter().copied() {
        assert_eq!(lookup(capability.name()), Lookup::Known(capability));
    }
    for name in RESERVED {
        assert_eq!(lookup(name), Lookup::Reserved, "{name}");
    }
    for name in NEVER {
        assert_eq!(lookup(name), Lookup::Never, "{name}");
    }
}

#[test]
fn the_never_list_is_consulted_first() {
    // A never name is no known capability and not reserved, and the lookup answers `Never`
    // for it before it reads the grammar or any other list.
    for name in NEVER {
        assert!(!RESERVED.contains(name), "{name}");
        assert!(!Capability::ALL.iter().any(|c| c.name() == *name), "{name}");
        assert_eq!(lookup(name), Lookup::Never, "{name}");
    }
    // Near spellings of a never name are not on the list: unknown, never a near match.
    for name in [
        "process.Run",
        "process.run ",
        "process",
        "process.run.x",
        "shell",
    ] {
        assert_eq!(lookup(name), Lookup::Unknown, "{name:?}");
    }
}

#[test]
fn a_name_outside_the_vocabulary_is_unknown_never_a_near_one() {
    for name in [
        "background.persistant",
        "Storage",
        "storage ",
        "budget",
        "budget.memory.x",
        "net",
        "net.fetch2",
        "editor.surface",
        "terminal.input",
        "terminal.output",
        "git.run",
        "documents",
        "",
        "ui.overlay2",
        "clipboard",
    ] {
        assert_eq!(lookup(name), Lookup::Unknown, "{name:?}");
    }
}

#[test]
fn the_tiers_and_scopes_are_the_design_table() {
    let table = [
        (Capability::Storage, Tier::Builtin, ScopeKind::None),
        (Capability::Log, Tier::Builtin, ScopeKind::None),
        (Capability::Timer, Tier::Builtin, ScopeKind::None),
        (
            Capability::BackgroundPersistent,
            Tier::Advanced,
            ScopeKind::None,
        ),
        (Capability::BudgetMemory, Tier::Advanced, ScopeKind::Memory),
        (Capability::BudgetTime, Tier::Advanced, ScopeKind::Time),
        (Capability::Surface, Tier::Builtin, ScopeKind::None),
        (Capability::Widget, Tier::Standard, ScopeKind::None),
        (Capability::Panel, Tier::Standard, ScopeKind::None),
        (Capability::StatusItem, Tier::Standard, ScopeKind::None),
        (Capability::ProjectsRead, Tier::Standard, ScopeKind::None),
        (Capability::ProgramsRun, Tier::Advanced, ScopeKind::Programs),
    ];
    assert_eq!(table.len(), Capability::ALL.len());
    for (capability, tier, scope) in table {
        assert_eq!(capability.tier(), tier, "{}", capability.name());
        assert_eq!(capability.scope_kind(), scope, "{}", capability.name());
        assert_eq!(capability.implicit(), tier == Tier::Builtin);
        let current = crate::level::ApiLevel::CURRENT;
        assert!(crate::level::available(capability.since(), current));
    }
    assert_eq!(
        [
            Tier::Builtin,
            Tier::Standard,
            Tier::Sensitive,
            Tier::Advanced
        ]
        .map(Tier::number),
        [0, 1, 2, 3]
    );
}

#[test]
fn the_interface_capabilities_came_with_1_1_and_were_reserved_before() {
    for (name, capability) in [
        ("ui.surface", Capability::Surface),
        ("ui.widget", Capability::Widget),
        ("ui.panel", Capability::Panel),
        ("status.item", Capability::StatusItem),
    ] {
        assert_eq!(lookup(name), Lookup::Known(capability), "{name}");
        assert_eq!(capability.since(), 1, "{name}");
        assert!(capability.once_reserved(), "{name}");
    }
    // Those of 1.0 were never reserved; no other is above 1.0.
    let first = Capability::ALL.iter().filter(|c| c.since() == 0);
    assert_eq!(first.clone().count(), 6);
    assert!(first.clone().all(|c| !c.once_reserved()));
}

/// `projects.read` came with 1.1 too, but its name was never kept: a manifest of 1.0 that declares
/// it has a name nobody knows, as a host of 1.0 says.
#[test]
fn reading_projects_came_with_1_1_and_was_never_reserved() {
    let read = Capability::ProjectsRead;
    assert_eq!(lookup("projects.read"), Lookup::Known(read));
    assert_eq!((read.since(), read.once_reserved()), (1, false));
    // The files of a project are another thing, kept for later under names of their own.
    assert_eq!(lookup("project.files.read"), Lookup::Reserved);
    // Nothing gives a sharing, a trust or the list to a plugin.
    for name in ["projects.write", "projects.share", "projects.trust"] {
        assert_eq!(lookup(name), Lookup::Unknown, "{name}");
    }
}

/// Only starting programs is kept for GeppIO's own plugins and allowed one by one. A name that
/// would run anything at all stays on the never-list.
#[test]
fn starting_programs_is_its_own_kind_of_capability() {
    let run = Capability::ProgramsRun;
    assert_eq!(lookup("programs.run"), Lookup::Known(run));
    assert_eq!((run.since(), run.once_reserved()), (1, false));
    for capability in Capability::ALL.iter().copied() {
        let expected = capability == run;
        assert_eq!(capability.pinned_only(), expected, "{}", capability.name());
        assert_eq!(capability.one_by_one(), expected, "{}", capability.name());
    }
    assert_eq!(lookup("process.run"), Lookup::Never);
    // One letter apart from a capability: these names were changed so that none is.
    for name in ["project.read", "project.list", "program.run"] {
        assert_eq!(lookup(name), Lookup::Unknown, "{name}");
    }
}

#[test]
fn the_official_engines_are_reserved_by_their_exact_names() {
    for name in [
        "documents.view",
        "documents.read",
        "documents.write",
        "project.open",
        "project.files.list",
        "project.files.read",
        "project.write",
        "git.read",
        "git.write",
        "terminal.session",
        "search.project",
        "search.replace",
        "reports.read",
        "viewer.open",
        "ui.command",
        "ui.template",
        "ui.app",
        "notifications",
    ] {
        assert_eq!(lookup(name), Lookup::Reserved, "{name}");
    }
}

#[test]
fn every_capability_has_its_texts() {
    for capability in Capability::ALL.iter().copied() {
        assert!(crate::messages::ALL.contains(&capability.display_message()));
        assert!(crate::messages::ALL.contains(&capability.grant_message()));
    }
}
