//! Editor groups: which tabs each of the two groups shows, the focused group, the split and
//! the pinned tabs, and the decisions the editor session takes over them.
//!
//! - [`EditorGroups`]: presentation membership only; the [`super::registry::Registry`] still owns drafts,
//!   limits and the opening order.
//! - [`TabArrangement`], [`valid_tab_arrangement`] and [`map_tab_arrangement`] cover the
//!   persisted tab arrangement.
//! - The `plan_*`/`apply_*` pairs hold the pure parts of the editor session's group and tab
//!   steps (focus, close, pin, reorder, send to the other group, merge). A plan says what the host must do (activate a
//!   document, release one after its unsaved-changes decision); the matching `apply_*` then
//!   finishes the step and runs the session's `view()` synchronisation
//!   ([`EditorGroups::sync`]) with the registry's ids in opening order.
//! - [`tab_actions`] is the "Organizar abas" menu and [`GroupTools`] the group tools row;
//!   [`SplitGeometry`] is its divider.
//!
//! Ids are generic: the host uses [`super::registry::DocumentId`]; the differential tests use
//! strings. Ids are never empty, so `Some` is the only "present".
use geppio_i18n::{Msg, Text, plural};

use crate::js;
use crate::json::Json;

use super::SESSION_COUNT;

/// One of the two editor groups (`GroupIndex`, `0 | 1`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    /// Group 0, the only one without a split.
    #[default]
    Left,
    /// Group 1.
    Right,
}

impl Side {
    /// Both groups, in order.
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];

    /// `0` or `1`.
    pub fn index(self) -> usize {
        match self {
            Side::Left => 0,
            Side::Right => 1,
        }
    }
    /// The group of index `0` or `1`.
    pub fn from_index(index: usize) -> Option<Side> {
        match index {
            0 => Some(Side::Left),
            1 => Some(Side::Right),
            _ => None,
        }
    }
    pub fn opposite(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
    /// The group's accessible name (`GroupPane` `aria-label`).
    pub fn label(self) -> Msg {
        match self {
            Side::Left => Msg::DocumentsGroupLeft,
            Side::Right => Msg::DocumentsGroupRight,
        }
    }
    /// The tab list's accessible name: per group with a split, else "Arquivos abertos".
    pub fn tablist_label(self, split: bool) -> Text {
        if split {
            Text::new(Msg::DocumentsGroupFiles).arg(self.index() + 1)
        } else {
            Text::new(Msg::DocumentsOpenFiles)
        }
    }
}

pub fn opposite_group(side: Side) -> Side {
    side.opposite()
}

/// One group's tabs in display order and its selected tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group<T> {
    pub tabs: Vec<T>,
    pub selected: Option<T>,
}

impl<T> Default for Group<T> {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            selected: None,
        }
    }
}

/// `TabArrangement<T>`: both groups' tabs and selections, the focused group, the split and
/// the pinned tabs (in pinning order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabArrangement<T> {
    pub split: bool,
    pub active: Side,
    pub sides: [Vec<T>; 2],
    pub selected: [Option<T>; 2],
    pub pinned: Vec<T>,
}

impl<T> TabArrangement<T> {
    /// The arrangement as `EditorGroups.snapshot()` builds it: `active`, `split`, `sides`,
    /// `selected`, `pinned`, each id written by `item`.
    pub fn to_json(&self, item: impl Fn(&T) -> Json) -> Json {
        let list = |items: &[T]| Json::Array(items.iter().map(&item).collect());
        let chosen = |id: &Option<T>| id.as_ref().map_or(Json::Null, &item);
        crate::json::JsonObject::new()
            .with("active", (self.active.index() as f64).into())
            .with("split", self.split.into())
            .with(
                "sides",
                Json::Array(vec![list(&self.sides[0]), list(&self.sides[1])]),
            )
            .with(
                "selected",
                Json::Array(vec![chosen(&self.selected[0]), chosen(&self.selected[1])]),
            )
            .with("pinned", list(&self.pinned))
            .into()
    }
}

/// Exactly the five fields; a boolean split; group
/// `0` or `1`; two id lists and pinned ids, each at most [`SESSION_COUNT`] distinct
/// available ids; a second group only with a split; every available id in a group; each
/// non-empty group's selection among its tabs and an empty group's selection `null`.
///
/// `item` reads one id from JSON; a value it cannot read is not available. It must be
/// injective, as `SameValueZero` comparisons are.
pub fn valid_tab_arrangement<T: Clone + PartialEq>(
    value: &Json,
    available: &[T],
    item: impl Fn(&Json) -> Option<T>,
) -> Option<TabArrangement<T>> {
    let object = value.as_object()?;
    if !object
        .keys()
        .all(|key| ["split", "active", "sides", "selected", "pinned"].contains(&key))
    {
        return None;
    }
    let split = object.get("split")?.as_bool()?;
    // `value.active !== 0 && value.active !== 1` (so `-0` is group 0).
    let active = object.get("active")?.as_f64()?;
    let active = if active == 0.0 {
        Side::Left
    } else if active == 1.0 {
        Side::Right
    } else {
        return None;
    };
    let sides = object.get("sides")?.as_array()?;
    let selected = object.get("selected")?.as_array()?;
    if sides.len() != 2 || selected.len() != 2 {
        return None;
    }
    let distinct = |value: &Json| -> Option<Vec<T>> {
        let items = value.as_array()?;
        if items.len() > SESSION_COUNT {
            return None;
        }
        let mut out: Vec<T> = Vec::with_capacity(items.len());
        for value in items {
            let id = item(value).filter(|id| available.contains(id))?;
            if out.contains(&id) {
                return None;
            }
            out.push(id);
        }
        Some(out)
    };
    let left = distinct(&sides[0])?;
    let right = distinct(&sides[1])?;
    let pinned = distinct(object.get("pinned")?)?;
    if !(split || active == Side::Left && right.is_empty()) {
        return None;
    }
    if !available
        .iter()
        .all(|id| left.contains(id) || right.contains(id))
    {
        return None;
    }
    let mut chosen = [None, None];
    for (index, side) in [&left, &right].into_iter().enumerate() {
        if side.is_empty() {
            if selected[index] != Json::Null {
                return None;
            }
        } else {
            let id = item(&selected[index]).filter(|id| side.contains(id))?;
            chosen[index] = Some(id);
        }
    }
    Some(TabArrangement {
        split,
        active,
        sides: [left, right],
        selected: chosen,
        pinned,
    })
}

/// The arrangement with every id mapped (unmapped
/// ids dropped), every id of `all` that no group shows appended to the focused group, and a
/// selection that no longer maps replaced by its group's first tab.
pub fn map_tab_arrangement<A, B: Clone + PartialEq>(
    input: &TabArrangement<A>,
    mapping: impl Fn(&A) -> Option<B>,
    all: &[B],
) -> TabArrangement<B> {
    let map = |ids: &[A]| ids.iter().filter_map(&mapping).collect::<Vec<B>>();
    let mut sides = [map(&input.sides[0]), map(&input.sides[1])];
    for id in all {
        if !sides.iter().any(|group| group.contains(id)) {
            sides[input.active.index()].push(id.clone());
        }
    }
    let selected = |side: usize| {
        input.selected[side]
            .as_ref()
            .and_then(&mapping)
            .or_else(|| sides[side].first().cloned())
    };
    TabArrangement {
        active: input.active,
        split: input.split,
        selected: [selected(0), selected(1)],
        pinned: map(&input.pinned),
        sides,
    }
}

/// Which tabs a bulk close covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CloseScope {
    /// "Fechar outras abas": the focused group except its selected tab.
    Others,
    /// "Fechar grupo": the focused group.
    Group,
    /// "Fechar todas as abas": both groups.
    All,
}

/// One focus step: the host activates `id` in the registry first when
/// `activate` is set (stopping if that fails), then calls [`EditorGroups::apply_focus`].
/// Afterwards the session's active document is `id` (none for an empty group).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Focus<T> {
    pub side: Side,
    pub id: Option<T>,
    pub activate: bool,
}

/// How a tab closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Close<T> {
    /// No other group shows `id`: the document itself closes. The host releases it (the
    /// unsaved-changes decision for a dirty draft, then the registry close). After a
    /// release it calls [`EditorGroups::apply_release`] with the registry's new active
    /// document (the session's document becomes that one) and, when `then` is set and still
    /// open, focuses it in `side` ([`EditorGroups::plan_focus`]); that focus is the step's
    /// outcome. A canceled decision fails the step without closing, but the
    /// session is still viewed, so the host calls [`EditorGroups::apply_release`] with the session's
    /// current document.
    Release { side: Side, id: T, then: Option<T> },
    /// The other group still shows `id`, so only this occurrence goes. When `focus` is set
    /// the host focuses it first and stops if that fails; then it calls
    /// [`EditorGroups::apply_occurrence`].
    Occurrence {
        side: Side,
        id: T,
        focus: Option<(Side, T)>,
    },
}

/// When `activate` is set the host activates `selected` first (stopping if
/// that fails), then calls [`EditorGroups::apply_merge`]. The active document becomes
/// `selected`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merge<T> {
    pub selected: Option<T>,
    pub activate: bool,
}

/// `EditorGroups`: the two groups, the focused one, the split, the divider ratio and the
/// pinned tabs.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorGroups<T> {
    pub sides: [Group<T>; 2],
    pub active: Side,
    pub split: bool,
    /// The first group's share of the usable width (see [`SplitGeometry`]); not part of
    /// the arrangement.
    pub ratio: f64,
    pinned: Vec<T>,
}

impl<T> Default for EditorGroups<T> {
    fn default() -> Self {
        Self {
            sides: [Group::default(), Group::default()],
            active: Side::Left,
            split: false,
            ratio: 0.5,
            pinned: Vec::new(),
        }
    }
}

impl<T: Clone + PartialEq> EditorGroups<T> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn group(&self, side: Side) -> &Group<T> {
        &self.sides[side.index()]
    }
    /// The focused group.
    pub fn focused(&self) -> &Group<T> {
        self.group(self.active)
    }
    /// The pinned tabs in pinning order.
    pub fn pinned(&self) -> &[T] {
        &self.pinned
    }
    pub fn is_pinned(&self, id: &T) -> bool {
        self.pinned.contains(id)
    }
    /// Whether any group shows `id`.
    pub fn shows(&self, id: &T) -> bool {
        self.sides.iter().any(|group| group.tabs.contains(id))
    }

    /// `snapshot()`.
    pub fn snapshot(&self) -> TabArrangement<T> {
        TabArrangement {
            active: self.active,
            split: self.split,
            sides: [self.sides[0].tabs.clone(), self.sides[1].tabs.clone()],
            selected: [
                self.sides[0].selected.clone(),
                self.sides[1].selected.clone(),
            ],
            pinned: self.pinned.clone(),
        }
    }

    /// `restore(value)` (a valid arrangement; the ratio stays).
    pub fn restore(&mut self, value: &TabArrangement<T>) {
        self.active = value.active;
        self.split = value.split;
        self.pinned.clear();
        for id in &value.pinned {
            if !self.pinned.contains(id) {
                self.pinned.push(id.clone());
            }
        }
        for side in Side::BOTH {
            self.sides[side.index()] = Group {
                tabs: value.sides[side.index()].clone(),
                selected: value.selected[side.index()].clone(),
            };
        }
    }

    /// `reorder(side, id, index)`: moves `id` to `index` within its group. False when `id`
    /// is not there, `index` is outside the group or already its place.
    pub fn reorder(&mut self, side: Side, id: &T, index: usize) -> bool {
        let tabs = &mut self.sides[side.index()].tabs;
        let Some(from) = tabs.iter().position(|tab| tab == id) else {
            return false;
        };
        if index >= tabs.len() || from == index {
            return false;
        }
        let tab = tabs.remove(from);
        tabs.insert(index, tab);
        true
    }

    /// `sync(ids, selected)`: forgets closed documents (pins, tabs; a selection that closed
    /// falls back to its group's first tab), appends every open document that no group shows
    /// to the focused group and selects `selected` there, appending it if needed.
    pub fn sync(&mut self, ids: &[T], selected: Option<&T>) {
        self.pinned.retain(|id| ids.contains(id));
        for group in &mut self.sides {
            group.tabs.retain(|id| ids.contains(id));
            if group
                .selected
                .as_ref()
                .is_some_and(|id| !group.tabs.contains(id))
            {
                group.selected = group.tabs.first().cloned();
            }
        }
        for id in ids {
            if !self.shows(id) {
                self.sides[self.active.index()].tabs.push(id.clone());
            }
        }
        if let Some(selected) = selected.filter(|id| ids.contains(id)) {
            let focused = &mut self.sides[self.active.index()];
            if !focused.tabs.contains(selected) {
                focused.tabs.push(selected.clone());
            }
            focused.selected = Some(selected.clone());
        }
    }

    /// `remove(side, id)`: drops one occurrence; a selected tab passes the selection to the
    /// previous tab, else the next.
    pub fn remove(&mut self, side: Side, id: &T) {
        let group = &mut self.sides[side.index()];
        let Some(index) = group.tabs.iter().position(|tab| tab == id) else {
            return;
        };
        group.tabs.remove(index);
        if group.selected.as_ref() == Some(id) {
            group.selected = group.tabs.get(index.saturating_sub(1)).cloned();
        }
    }

    /// `send(id, move)`: shows `id` in the other group (moving it when `move_tab`), splits
    /// and focuses that group.
    pub fn send(&mut self, id: &T, move_tab: bool) {
        let source = self.active;
        let destination = source.opposite();
        self.split = true;
        if move_tab {
            self.remove(source, id);
        }
        let group = &mut self.sides[destination.index()];
        if !group.tabs.contains(id) {
            group.tabs.push(id.clone());
        }
        group.selected = Some(id.clone());
        self.active = destination;
    }

    /// `merge()`: one group with the left tabs then the right ones (each once), selecting
    /// the focused group's selection.
    pub fn merge(&mut self) {
        let selected = self.sides[self.active.index()].selected.clone();
        let right = std::mem::take(&mut self.sides[1]);
        let left = &mut self.sides[0];
        // `[...new Set([...left, ...right])]`: each id once, at its first position.
        let mut tabs: Vec<T> = Vec::with_capacity(left.tabs.len() + right.tabs.len());
        for id in left.tabs.drain(..).chain(right.tabs) {
            if !tabs.contains(&id) {
                tabs.push(id);
            }
        }
        left.tabs = tabs;
        left.selected = selected.or_else(|| left.tabs.first().cloned());
        self.split = false;
        self.active = Side::Left;
    }

    /// Pins or unpins `id` without the view: a new pin goes last.
    pub fn toggle_pin(&mut self, id: &T) {
        if let Some(at) = self.pinned.iter().position(|pinned| pinned == id) {
            self.pinned.remove(at);
        } else {
            self.pinned.push(id.clone());
        }
    }

    /// Sets the divider ratio, clamped to 0.15..0.85.
    pub fn set_ratio(&mut self, ratio: f64) {
        self.ratio = clamp_ratio(ratio);
    }

    // ----- session decisions -------------------------------------------

    /// Focuses a group with `id` given (`None` focuses an empty group). `current` is
    /// the session's active document. `None` when the second group is asked for without a
    /// split; the host also refuses while locked or busy (outside a bulk close).
    pub fn plan_focus(&self, side: Side, id: Option<T>, current: Option<&T>) -> Option<Focus<T>> {
        if side == Side::Right && !self.split {
            return None;
        }
        let activate = id.as_ref().is_some_and(|id| Some(id) != current);
        Some(Focus { side, id, activate })
    }

    /// Focuses the group's selected tab.
    pub fn plan_focus_selected(&self, side: Side, current: Option<&T>) -> Option<Focus<T>> {
        self.plan_focus(side, self.group(side).selected.clone(), current)
    }

    /// Finishes a focus step: focuses the group and synchronises with `focus.id` active.
    pub fn apply_focus(&mut self, focus: &Focus<T>, ids: &[T]) {
        self.active = focus.side;
        self.sync(ids, focus.id.as_ref());
    }

    /// Closes one tab occurrence; `id` `None` closes the group's selected tab. `None` when
    /// there is nothing to close there.
    pub fn plan_close(&self, side: Side, id: Option<T>) -> Option<Close<T>> {
        let group = self.group(side);
        let id = id.or_else(|| group.selected.clone())?;
        let index = group.tabs.iter().position(|tab| *tab == id)?;
        let neighbour = index
            .checked_sub(1)
            .and_then(|i| group.tabs.get(i))
            .or_else(|| group.tabs.get(index + 1))
            .cloned();
        let selected_here = side == self.active && group.selected.as_ref() == Some(&id);
        if !self.group(side.opposite()).tabs.contains(&id) {
            return Some(Close::Release {
                side,
                id,
                then: neighbour.filter(|_| selected_here),
            });
        }
        let focus = selected_here.then(|| match neighbour {
            Some(next) => (side, next),
            None => (side.opposite(), id.clone()),
        });
        Some(Close::Occurrence { side, id, focus })
    }

    /// After a confirmed release: focuses the other group when only it shows the registry's
    /// new `active` document, then synchronises with it (the release branch of `run`).
    pub fn apply_release(&mut self, ids: &[T], active: Option<&T>) {
        if let Some(id) = active
            && !self.focused().tabs.contains(id)
            && self.group(self.active.opposite()).tabs.contains(id)
        {
            self.active = self.active.opposite();
        }
        self.sync(ids, active);
    }

    /// Removes an occurrence still shown in the other group and synchronises.
    pub fn apply_occurrence(&mut self, side: Side, id: &T, ids: &[T], current: Option<&T>) {
        self.remove(side, id);
        self.sync(ids, current);
    }

    /// The unpinned occurrences to close, in order (left group first),
    /// keeping the focused group's selection for [`CloseScope::Others`]. The host closes
    /// them one by one with [`EditorGroups::plan_close`], counts an occurrence as closed when
    /// its group no longer shows it, and stops at the first step that does not complete;
    /// [`close_tabs_feedback`] reports the outcome.
    pub fn plan_close_tabs(&self, scope: CloseScope) -> Vec<(Side, T)> {
        let keep = self.focused().selected.as_ref();
        let mut plan = Vec::new();
        for side in Side::BOTH {
            if scope != CloseScope::All && side != self.active {
                continue;
            }
            for id in &self.group(side).tabs {
                if !self.is_pinned(id) && (scope != CloseScope::Others || Some(id) != keep) {
                    plan.push((side, id.clone()));
                }
            }
        }
        plan
    }

    /// Toggles the pin of an open document, then the view.
    pub fn pin(&mut self, id: &T, ids: &[T], current: Option<&T>) {
        if !ids.contains(id) {
            return;
        }
        self.toggle_pin(id);
        self.sync(ids, current);
    }

    /// Reorders a tab, then the view when it moved.
    pub fn move_tab(
        &mut self,
        side: Side,
        id: &T,
        index: usize,
        ids: &[T],
        current: Option<&T>,
    ) -> bool {
        if !self.reorder(side, id, index) {
            return false;
        }
        self.sync(ids, current);
        true
    }

    /// Sends the active document (or only splits without one),
    /// then the view.
    pub fn send_current(&mut self, move_tab: bool, ids: &[T], current: Option<&T>) {
        match current {
            Some(id) => self.send(id, move_tab),
            None => self.split = true,
        }
        self.sync(ids, current);
    }

    /// The document the merged group selects, and whether it needs an
    /// activation first.
    pub fn plan_merge(&self, current: Option<&T>) -> Merge<T> {
        let selected = current
            .cloned()
            .or_else(|| self.group(self.active.opposite()).selected.clone());
        let activate = selected.as_ref().is_some_and(|id| Some(id) != current);
        Merge { selected, activate }
    }

    /// Finishes a merge: the activation's own view (when there was one), the merge and the
    /// view with `plan.selected` active.
    pub fn apply_merge(&mut self, plan: &Merge<T>, ids: &[T]) {
        if plan.activate {
            self.sync(ids, plan.selected.as_ref());
        }
        self.merge();
        self.sync(ids, plan.selected.as_ref());
    }
}

/// The feedback after a bulk close: `[Fechamento interrompido. ]{closed} de {planned} abas
/// fechadas.[ {notice}]`, the notice (the session's last one) only when stopped.
pub fn close_tabs_feedback(
    closed: usize,
    planned: usize,
    stopped: bool,
    notice: Option<&Text>,
) -> Text {
    let one = Msg::DocumentsTabsClosedOne;
    let count = Text::new(plural(planned, one, Msg::DocumentsTabsClosedOther));
    let count = count.arg(closed).arg(planned);
    match (stopped, notice) {
        (false, _) => count,
        (true, None) => Text::new(Msg::DocumentsClosingStopped).arg(count),
        (true, Some(notice)) => {
            Text::with(Msg::DocumentsClosingStoppedNotice, [count, notice.clone()])
        }
    }
}

// ----- "Organizar abas" -----------------------------------

/// The "Organizar abas" button and its popover title.
pub const ORGANIZE_TABS: Msg = Msg::DocumentsOrganizeTabs;
/// Every disabled item's title while the editor is locked or busy.
pub const WAIT: Msg = Msg::CommonWaitOperation;

/// One "Organizar abas" item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabAction {
    MoveLeft,
    MoveRight,
    TogglePin,
    CloseOthers,
    CloseGroup,
    CloseAll,
}

/// A menu item's state: `disabled = busy || !allowed`, and the title is the wait message
/// while busy, the label when allowed, else the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub action: TabAction,
    pub label: Msg,
    pub enabled: bool,
    pub title: Msg,
}

/// The six items for the focused group, in order; `busy` is `locked || busy`.
pub fn tab_actions<T: Clone + PartialEq>(groups: &EditorGroups<T>, busy: bool) -> [MenuItem; 6] {
    let group = groups.focused();
    let current = group.selected.as_ref();
    let tabs = &group.tabs;
    let index = current.and_then(|id| tabs.iter().position(|tab| tab == id));
    let unpinned = |id: &T| !groups.is_pinned(id);
    let item = |action: TabAction, label: Msg, allowed: bool, reason: Msg| MenuItem {
        action,
        label,
        enabled: !busy && allowed,
        title: if busy {
            WAIT
        } else if allowed {
            label
        } else {
            reason
        },
    };
    [
        item(
            TabAction::MoveLeft,
            Msg::DocumentsMoveTabLeft,
            index.is_some_and(|i| i > 0),
            Msg::DocumentsTabAtStart,
        ),
        item(
            TabAction::MoveRight,
            Msg::DocumentsMoveTabRight,
            index.is_some_and(|i| i + 1 < tabs.len()),
            Msg::DocumentsTabAtEnd,
        ),
        item(
            TabAction::TogglePin,
            if current.is_some_and(|id| groups.is_pinned(id)) {
                Msg::DocumentsUnpinTab
            } else {
                Msg::DocumentsPinTab
            },
            current.is_some(),
            Msg::DocumentsSelectTab,
        ),
        item(
            TabAction::CloseOthers,
            Msg::DocumentsCloseOtherTabs,
            tabs.iter().any(|id| Some(id) != current && unpinned(id)),
            Msg::DocumentsCloseOtherTabsReason,
        ),
        item(
            TabAction::CloseGroup,
            Msg::DocumentsCloseGroup,
            tabs.iter().any(unpinned),
            Msg::DocumentsCloseGroupReason,
        ),
        item(
            TabAction::CloseAll,
            Msg::DocumentsCloseAllTabs,
            groups.sides.iter().any(|g| g.tabs.iter().any(unpinned)),
            Msg::DocumentsCloseAllTabsReason,
        ),
    ]
}

// ----- The group tools row and the panes -------------------------------

/// The tools row's accessible name.
pub const GROUP_TOOLS: Msg = Msg::DocumentsGroupTools;
pub const SPLIT: Msg = Msg::DocumentsSplitEditor;
pub const MERGE: Msg = Msg::DocumentsMergeGroups;
pub const OPEN_IN_OTHER: Msg = Msg::DocumentsOpenInOther;
pub const OPEN_IN_OTHER_TITLE: Msg = Msg::DocumentsOpenInOtherTitle;
pub const MOVE_TO_OTHER: Msg = Msg::DocumentsMoveToOther;
pub const MOVE_TO_OTHER_TITLE: Msg = Msg::DocumentsMoveToOtherTitle;
/// The title of the send buttons without an active document.
pub const SELECT_DOCUMENT: Msg = Msg::DocumentsSelectDocument;
/// Narrow layouts show one group at a time.
pub const SHOW_OTHER: Msg = Msg::DocumentsShowOtherGroup;
/// An empty group of a split.
pub const EMPTY_GROUP: Msg = Msg::DocumentsEmptyGroup;
pub const OPEN_HERE: Msg = Msg::DocumentsOpenHere;
pub const CREATE_HERE: Msg = Msg::DocumentsCreateHere;
/// The editor without documents (no split).
pub const FIRST_DOCUMENT: Msg = Msg::DocumentsFirstDocument;
pub const FIRST_DOCUMENT_HINT: Msg = Msg::DocumentsFirstDocumentHint;
/// A pinned tab's accessible description and its glyph.
pub const PINNED_TAB: Msg = Msg::DocumentsPinnedTab;
pub const PIN_GLYPH: &str = "◆";
/// The tabs' reorder shortcuts (`aria-keyshortcuts`: key names, not text).
pub const REORDER_SHORTCUTS: &str = "Alt+Shift+ArrowLeft Alt+Shift+ArrowRight";
/// The divider's accessible name.
pub const DIVIDER: Msg = Msg::DocumentsDivider;

/// A tab close button's accessible name.
pub fn close_tab_label(name: &str) -> Text {
    Text::new(Msg::DocumentsCloseTabNamed).arg(name)
}

/// Below this content width a split shows only the focused group.
pub const NARROW: f64 = 468.0;

/// A tools row button: its label, whether it is enabled and its title (if any).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolButton {
    pub label: Msg,
    pub enabled: bool,
    pub title: Option<Msg>,
}

/// The group tools row after "Organizar abas" and the recovery control: the split toggle,
/// then with a split the two send buttons and, when narrow, "Mostrar outro grupo".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupTools {
    pub toggle: ToolButton,
    pub open_in_other: Option<ToolButton>,
    pub move_to_other: Option<ToolButton>,
    pub show_other: Option<ToolButton>,
}

impl GroupTools {
    /// `busy` is `locked || busy`; `active` whether a document is active; `width` the
    /// groups area's width.
    pub fn new(split: bool, busy: bool, active: bool, width: f64) -> Self {
        let send = |label, title| ToolButton {
            label,
            enabled: active && !busy,
            title: Some(if active { title } else { SELECT_DOCUMENT }),
        };
        Self {
            toggle: ToolButton {
                label: if split { MERGE } else { SPLIT },
                enabled: !busy,
                title: None,
            },
            open_in_other: split.then(|| send(OPEN_IN_OTHER, OPEN_IN_OTHER_TITLE)),
            move_to_other: split.then(|| send(MOVE_TO_OTHER, MOVE_TO_OTHER_TITLE)),
            show_other: (split && width < NARROW).then_some(ToolButton {
                label: SHOW_OTHER,
                enabled: !busy,
                title: None,
            }),
        }
    }
}

/// The empty group's two buttons: (open enabled, create enabled). Creating needs a free
/// document slot.
pub fn empty_group_buttons(busy: bool, open: usize) -> (bool, bool) {
    (!busy, !busy && open < SESSION_COUNT)
}

// ----- The divider --------------------------------------------------------------------------

/// The divider's width between the groups.
pub const DIVIDER_WIDTH: f64 = 8.0;
/// Each group's minimum width.
pub const GROUP_MIN: f64 = 230.0;
/// The divider's keyboard step.
pub const DIVIDER_STEP: f64 = 16.0;

/// `Math.min(0.85, Math.max(0.15, ratio))`.
pub fn clamp_ratio(ratio: f64) -> f64 {
    js::min(0.85, js::max(0.15, ratio))
}

/// `Math.round`: halves round up.
fn round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// The split's columns for a groups area `width` wide: `first` px, the 8 px divider, then
/// the rest; and the divider's ARIA values in percent of the usable width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitGeometry {
    /// `max(1, width - 8)`.
    pub usable: f64,
    /// `max(230, min(usable - 230, usable * ratio))`.
    pub first: f64,
    pub value_min: f64,
    pub value_max: f64,
    pub value_now: f64,
}

/// A divider key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DividerKey {
    Left,
    Right,
    Home,
    End,
}

impl SplitGeometry {
    pub fn new(width: f64, ratio: f64) -> Self {
        let usable = js::max(1.0, width - DIVIDER_WIDTH);
        let first = js::max(GROUP_MIN, js::min(usable - GROUP_MIN, usable * ratio));
        Self {
            usable,
            first,
            value_min: round(GROUP_MIN / usable * 100.0),
            value_max: round((usable - GROUP_MIN) / usable * 100.0),
            value_now: round(first / usable * 100.0),
        }
    }
    /// The second group's width.
    pub fn second(&self, width: f64) -> f64 {
        width - self.first - DIVIDER_WIDTH
    }
    /// The clamped ratio a key sets: ±16 px, Home 230 px, End `usable - 230` px.
    pub fn key(&self, key: DividerKey) -> f64 {
        let first = match key {
            DividerKey::Home => GROUP_MIN,
            DividerKey::End => self.usable - GROUP_MIN,
            DividerKey::Left => self.first - DIVIDER_STEP,
            DividerKey::Right => self.first + DIVIDER_STEP,
        };
        clamp_ratio(first / self.usable)
    }
    /// The clamped ratio of a drag whose pointer is `offset` px right of the groups area's
    /// left edge (`clientX - left - 4`).
    pub fn drag(&self, offset: f64) -> f64 {
        clamp_ratio((offset - DIVIDER_WIDTH / 2.0) / self.usable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }
    fn s(id: &str) -> String {
        id.to_owned()
    }

    #[test]
    fn sync_send_merge_and_remove_follow_the_recorded_results() {
        let all = ids(&["a", "b", "c"]);
        let mut g = EditorGroups::<String>::new();
        g.sync(&all, Some(&s("b")));
        assert_eq!(g.sides[0].tabs, all);
        assert_eq!(g.sides[0].selected.as_deref(), Some("b"));
        g.send(&s("b"), false);
        assert!(g.split);
        assert_eq!(g.active, Side::Right);
        assert_eq!(g.sides[1].tabs, ids(&["b"]));
        g.send(&s("b"), true);
        assert_eq!(g.active, Side::Left);
        assert_eq!(g.sides[1].tabs, Vec::<String>::new());
        assert_eq!(g.sides[1].selected, None);
        g.send(&s("c"), true);
        assert_eq!(g.sides[0].tabs, ids(&["a", "b"]));
        assert_eq!(g.sides[0].selected.as_deref(), Some("b"));
        g.merge();
        assert_eq!(g.sides[0].tabs, ids(&["a", "b", "c"]));
        assert_eq!(
            g.sides[0].selected.as_deref(),
            Some("c"),
            "the focused selection"
        );
        g.remove(Side::Left, &s("a"));
        assert_eq!(g.sides[0].selected.as_deref(), Some("c"));
        g.remove(Side::Left, &s("c"));
        assert_eq!(
            g.sides[0].selected.as_deref(),
            Some("b"),
            "the previous tab"
        );
        assert!(!g.reorder(Side::Left, &s("b"), 0));
        g.toggle_pin(&s("b"));
        g.sync(&ids(&["x"]), None);
        assert_eq!(g.pinned(), &[] as &[String]);
        assert_eq!(g.sides[0].tabs, ids(&["x"]));
        assert_eq!(g.sides[0].selected, None, "nothing selected a new tab");
    }

    #[test]
    fn arrangements_validate_like_the_recorded_results() {
        let parse = |text: &str, available: &[usize]| {
            valid_tab_arrangement(&crate::json::parse(text).unwrap(), available, |v| {
                v.as_f64()
                    .filter(|n| n.fract() == 0.0 && *n >= 0.0)
                    .map(|n| n as usize)
            })
        };
        let ok = r#"{"split":true,"active":1,"sides":[[0],[1]],"selected":[0,1],"pinned":[1]}"#;
        let value = parse(ok, &[0, 1]).unwrap();
        assert_eq!(value.active, Side::Right);
        assert_eq!(value.selected, [Some(0), Some(1)]);
        for bad in [
            r#"{"split":false,"active":1,"sides":[[0],[1]],"selected":[0,1],"pinned":[]}"#,
            r#"{"split":true,"active":0,"sides":[[0],[1]],"selected":[1,1],"pinned":[]}"#,
            r#"{"split":true,"active":0,"sides":[[0,0],[1]],"selected":[0,1],"pinned":[]}"#,
            r#"{"split":true,"active":0,"sides":[[0],[]],"selected":[0,0],"pinned":[]}"#,
            r#"{"split":true,"active":0,"sides":[[0],[1]],"selected":[0,1],"pinned":[],"x":1}"#,
            r#"{"split":true,"active":0,"sides":[[0],[1]],"selected":[0,1]}"#,
        ] {
            assert_eq!(parse(bad, &[0, 1]), None, "{bad}");
        }
        assert_eq!(parse(ok, &[0]), None, "an unavailable id");
        assert_eq!(parse(ok, &[0, 1, 2]), None, "an id no group shows");
        let mapped = map_tab_arrangement(&value, |i| (*i == 1).then_some("b"), &["b", "z"]);
        assert_eq!(mapped.sides, [vec![], vec!["b", "z"]]);
        assert_eq!(mapped.selected, [None, Some("b")]);
    }

    #[test]
    fn session_plans_close_focus_and_merge() {
        let all = ids(&["a", "b", "c"]);
        let mut g = EditorGroups::<String>::new();
        g.sync(&all, Some(&s("b")));
        assert_eq!(
            g.plan_close(Side::Left, None),
            Some(Close::Release {
                side: Side::Left,
                id: s("b"),
                then: Some(s("a"))
            })
        );
        assert_eq!(g.plan_focus(Side::Right, None, None), None, "no split");
        g.send(&s("b"), false);
        assert_eq!(
            g.plan_close(Side::Right, None),
            Some(Close::Occurrence {
                side: Side::Right,
                id: s("b"),
                focus: Some((Side::Left, s("b")))
            })
        );
        let focus = g
            .plan_focus(Side::Left, Some(s("b")), Some(&s("b")))
            .unwrap();
        assert!(!focus.activate);
        g.apply_focus(&focus, &all);
        g.apply_occurrence(Side::Right, &s("b"), &all, Some(&s("b")));
        assert_eq!(g.sides[1].tabs, Vec::<String>::new());
        assert_eq!(g.active, Side::Left);
        g.toggle_pin(&s("a"));
        assert_eq!(
            g.plan_close_tabs(CloseScope::Others),
            vec![(Side::Left, s("c"))]
        );
        assert_eq!(g.plan_close_tabs(CloseScope::All).len(), 2);
        let merge = g.plan_merge(None);
        assert_eq!(merge.selected, None);
        let pt = |text: Text| text.render(geppio_i18n::Locale::PtBr);
        let x = Text::new(Msg::DocumentsSelectTab);
        assert_eq!(
            pt(close_tabs_feedback(1, 3, true, Some(&x))),
            "Fechamento interrompido. 1 de 3 abas fechadas. Selecione uma aba."
        );
        assert_eq!(
            pt(close_tabs_feedback(1, 3, true, None)),
            "Fechamento interrompido. 1 de 3 abas fechadas."
        );
        assert_eq!(
            pt(close_tabs_feedback(2, 2, false, Some(&x))),
            "2 de 2 abas fechadas."
        );
        assert_eq!(
            pt(close_tabs_feedback(1, 1, false, None)),
            "1 de 1 aba fechada."
        );
        assert_eq!(pt(close_tab_label("a.md")), "Fechar aba a.md");
        assert_eq!(pt(Side::Right.tablist_label(true)), "Arquivos do grupo 2");
    }

    #[test]
    fn menu_tools_and_divider() {
        let mut g = EditorGroups::<String>::new();
        let items = tab_actions(&g, false);
        assert!(items.iter().all(|i| !i.enabled));
        assert_eq!(items[2].title, Msg::DocumentsSelectTab);
        g.sync(&ids(&["a", "b"]), Some(&s("a")));
        g.toggle_pin(&s("a"));
        let items = tab_actions(&g, false);
        assert_eq!(
            items.iter().map(|i| i.enabled).collect::<Vec<_>>(),
            [false, true, true, true, true, true]
        );
        assert_eq!(items[2].label, Msg::DocumentsUnpinTab);
        assert!(
            tab_actions(&g, true)
                .iter()
                .all(|i| !i.enabled && i.title == WAIT)
        );
        let tools = GroupTools::new(true, false, false, 400.0);
        assert_eq!(tools.toggle.label, MERGE);
        assert_eq!(tools.open_in_other.unwrap().title, Some(SELECT_DOCUMENT));
        assert!(tools.show_other.is_some());
        assert!(
            GroupTools::new(false, false, true, 400.0)
                .show_other
                .is_none()
        );
        let geometry = SplitGeometry::new(1008.0, 0.5);
        assert_eq!((geometry.usable, geometry.first), (1000.0, 500.0));
        assert_eq!(
            (geometry.value_min, geometry.value_max, geometry.value_now),
            (23.0, 77.0, 50.0)
        );
        assert_eq!(geometry.key(DividerKey::Right), 0.516);
        assert_eq!(geometry.key(DividerKey::Home), 0.23);
        let narrow = SplitGeometry::new(300.0, 0.9);
        assert_eq!(narrow.first, 230.0, "the minimum wins");
        assert_eq!(clamp_ratio(0.99), 0.85);
    }
}
