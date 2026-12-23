//! A status with what the views show of it: made once, off the interface's thread, and shared
//! by its address. The views tell one from another by that address, and draw from the listed
//! rows alone.

use super::labels::{Decorations, Group, decorations, groups};
use super::status::{GitChange, GitStatus, listed};

/// A status, the groups of its list and the Explorer's badges. None of the three changes after
/// it is made, so the same address is the same snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitSnapshot {
    status: GitStatus,
    groups: Vec<Group>,
    badges: Decorations,
}

impl GitSnapshot {
    pub fn new(status: GitStatus) -> Self {
        Self {
            groups: groups(&status.changes),
            badges: decorations(&status.changes),
            status,
        }
    }

    pub fn status(&self) -> &GitStatus {
        &self.status
    }

    /// The groups that have a change, each with those of its changes that the panel lists.
    pub fn groups(&self) -> impl Iterator<Item = (&Group, impl Iterator<Item = &GitChange>)> {
        let changes = &self.status.changes;
        let groups = self.groups.iter().filter(|group| group.count > 0);
        groups.map(move |group| {
            let rows = group.listed.iter().filter_map(|at| changes.get(*at));
            (group, rows)
        })
    }

    pub fn badges(&self) -> &Decorations {
        &self.badges
    }

    /// The change `id`, listed or not.
    pub fn change(&self, id: u64) -> Option<&GitChange> {
        self.status.changes.iter().find(|change| change.id == id)
    }

    /// The changes that the panel lists.
    pub fn listed(&self) -> impl Iterator<Item = &GitChange> {
        listed(&self.status.changes).map(|(_, change)| change)
    }

    /// Whether the panel lists the change `id`.
    pub fn lists(&self, id: u64) -> bool {
        self.listed().any(|change| change.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::super::limits::LISTED;
    use super::super::status::tests::{answer, rows};
    use super::*;

    fn snapshot(short: &str) -> GitSnapshot {
        GitSnapshot::new(GitStatus {
            name: "repo-teste".to_owned(),
            branch: "main".to_owned(),
            detached: false,
            changes: rows(&answer(short), 1).expect("an answer"),
            more: false,
        })
    }

    /// The panel lists some of the changes and the Explorer marks them all.
    #[test]
    fn a_change_past_the_list_is_counted_and_has_its_badge() {
        let many: String = (0..LISTED).map(|i| format!(" M a/f{i:03}|")).collect();
        let shared = snapshot(&format!("{many}?? z/new.txt|"));
        assert!(shared.lists(1) && shared.lists(LISTED as u64));
        let last = LISTED as u64 + 1;
        assert_eq!(shared.change(last).unwrap().name, "z/new.txt");
        assert!(!shared.lists(last) && !shared.lists(last + 1));
        assert!(shared.badges().files.contains_key("z/new.txt"));
        assert!(shared.badges().folders.contains_key("z"));
        assert_eq!(shared.listed().count(), LISTED);
        // Its group is there too, with its number and no row.
        let groups = shared
            .groups()
            .map(|(group, rows)| (group.count, rows.count()));
        assert_eq!(groups.collect::<Vec<_>>(), [(LISTED, LISTED), (1, 0)]);
        assert_eq!(snapshot("").groups().count(), 0);
    }
}
