//! Editor groups (`cases/groups.json`): `EditorGroups` scripts, tab arrangement validation,
//! the tab arrangement mapping and the editor session's group and tab operations replayed
//! through the plan/apply API by a host that models the document store, the tab arrangement
//! menu and the divider geometry.

use crate::common::json::{Json, JsonExt};
use geppio_core::document::groups::{
    Close, CloseScope, DividerKey, EditorGroups, Focus, MenuItem, Side, SplitGeometry,
    StatedArrangement, TabArrangement, close_tabs_feedback, map_tab_arrangement, tab_actions,
    valid_tab_arrangement,
};

use crate::common::{Cases, EXACT, array, get, num, object, pt, pt_text, text, with_some};

fn side(v: &Json) -> Side {
    Side::from_index(v.as_f64().expect("side") as usize).expect("0 or 1")
}
fn id(v: &Json) -> String {
    v.as_str().expect("id").to_owned()
}
fn opt(v: &Json) -> Option<String> {
    v.as_str().map(str::to_owned)
}
fn ids(v: &Json) -> Vec<String> {
    v.as_array().expect("ids").iter().map(id).collect()
}
fn arrangement(v: &Json) -> TabArrangement<String> {
    let sides = array(v, "sides");
    let selected = array(v, "selected");
    TabArrangement {
        split: get(v, "split").as_bool().expect("split"),
        active: side(get(v, "active")),
        sides: [ids(&sides[0]), ids(&sides[1])],
        selected: [opt(&selected[0]), opt(&selected[1])],
        pinned: ids(get(v, "pinned")),
    }
}
/// An arrangement as the recorded results write it: its stated form.
fn arrangement_json(arrangement: &TabArrangement<String>) -> Json {
    let stated = arrangement.stated();
    let list =
        |items: &[String]| Json::Array(items.iter().map(|s| Json::from(s.as_str())).collect());
    let chosen = |id: &Option<String>| id.as_deref().map_or(Json::Null, Json::from);
    object([
        ("active", f64::from(stated.active).into()),
        ("split", stated.split.into()),
        (
            "sides",
            Json::Array(vec![list(&stated.sides[0]), list(&stated.sides[1])]),
        ),
        (
            "selected",
            Json::Array(vec![
                chosen(&stated.selected[0]),
                chosen(&stated.selected[1]),
            ]),
        ),
        ("pinned", list(&stated.pinned)),
    ])
}
fn snapshot(groups: &EditorGroups<String>) -> Json {
    arrangement_json(&groups.snapshot())
}
fn menu(items: &[MenuItem; 6]) -> Json {
    Json::Array(
        items
            .iter()
            .map(|i| {
                Json::Array(vec![
                    pt(i.label).into(),
                    i.enabled.into(),
                    pt(i.title).into(),
                ])
            })
            .collect(),
    )
}

#[test]
fn group_scripts_match() {
    let cases = Cases::load("groups");
    let mut golden = cases.golden("scripts", EXACT);
    let mut count = 0;
    for case in cases.section("scripts") {
        let mut groups = EditorGroups::<String>::new();
        let mut observed = Vec::new();
        for op in array(&case, "ops") {
            let op = op.as_array().expect("op");
            let mut moved = None;
            match op[0].as_str().expect("name") {
                "sync" => groups.sync(&ids(&op[1]), opt(&op[2]).as_ref()),
                "reorder" => {
                    let index = op[3].as_f64().expect("index");
                    moved = Some(
                        index >= 0.0 && groups.reorder(side(&op[1]), &id(&op[2]), index as usize),
                    );
                }
                "remove" => groups.remove(side(&op[1]), &id(&op[2])),
                "send" => groups.send(&id(&op[1]), op[2].as_bool().expect("move")),
                "merge" => groups.merge(),
                "pin" => groups.toggle_pin(&id(&op[1])),
                "restore" => groups.restore(&arrangement(&op[1])),
                "active" => groups.active = side(&op[1]),
                other => panic!("{other}"),
            }
            let result = object([("arrangement", snapshot(&groups))]);
            observed.push(with_some(result, "moved", moved.map(Json::Bool)));
            count += 1;
        }
        golden.record(&case, Json::Array(observed));
    }
    golden.finish();
    assert!(count >= 700, "{count}");
}

#[test]
fn arrangements_validate_and_map_as_recorded() {
    let cases = Cases::load("groups");
    let mut golden = cases.golden("arrangements", EXACT);
    for case in cases.section("arrangements") {
        let value = get(&case, "value");
        let available = array(&case, "available");
        // The value is read as a file states an arrangement, then validated.
        let text = value.stringify();
        let valid = if available.iter().all(|a| a.as_str().is_some()) {
            let names: Vec<String> = available.iter().map(id).collect();
            serde_json::from_str::<StatedArrangement<String>>(&text)
                .ok()
                .and_then(|stated| valid_tab_arrangement(stated, &names))
                .is_some()
        } else {
            let numbers: Vec<f64> = available
                .iter()
                .map(|a| a.as_f64().expect("number"))
                .collect();
            serde_json::from_str::<StatedArrangement<f64>>(&text)
                .ok()
                .and_then(|stated| valid_tab_arrangement(stated, &numbers))
                .is_some()
        };
        golden.record(&case, valid.into());
    }
    golden.finish();
    let mut golden = cases.golden("mapped", EXACT);
    for case in cases.section("mapped") {
        let input = arrangement(get(&case, "input"));
        let mapping: Vec<(String, String)> = array(&case, "mapping")
            .iter()
            .map(|pair| {
                let pair = pair.as_array().expect("pair");
                (id(&pair[0]), id(&pair[1]))
            })
            .collect();
        let all = ids(get(&case, "all"));
        let output = map_tab_arrangement(
            &input,
            |a| mapping.iter().find(|(k, _)| k == a).map(|(_, v)| v.clone()),
            &all,
        );
        golden.record(&case, arrangement_json(&output));
    }
    golden.finish();
}

/// The host side of `EditorSession` over the document store: the open ids in
/// opening order, the store's active document, the session's document and the notice.
#[derive(Default)]
struct Host {
    ids: Vec<String>,
    active: Option<String>,
    current: Option<String>,
    groups: EditorGroups<String>,
    canceled: Vec<String>,
    untitled: usize,
    notice: Option<geppio_i18n::Text>,
}

impl Host {
    fn create(&mut self) -> bool {
        self.untitled += 1;
        let name = format!("Sem título {}", self.untitled);
        self.ids.push(name.clone());
        self.active = Some(name.clone());
        self.notice = None;
        self.groups.sync(&self.ids, Some(&name));
        self.current = Some(name);
        true
    }
    fn focus(&mut self, plan: Option<Focus<String>>) -> bool {
        let Some(focus) = plan else { return false };
        if focus.activate {
            // `run('activate')`: the store activates it.
            self.active = focus.id.clone();
            self.notice = None;
        }
        self.groups.apply_focus(&focus, &self.ids);
        self.current = focus.id;
        true
    }
    fn close(&mut self, side: Side, id: Option<String>) -> bool {
        match self.groups.plan_close(side, id) {
            None => false,
            Some(Close::Release { side, id, then }) => {
                self.notice = None;
                if self.canceled.contains(&id) {
                    // A canceled decision keeps the document; `run` still views the
                    // session's document.
                    let current = self.current.clone();
                    self.groups.apply_release(&self.ids, current.as_ref());
                    return false;
                }
                let index = self.ids.iter().position(|x| *x == id).unwrap();
                self.ids.remove(index);
                if self.active.as_ref() == Some(&id) {
                    self.active = index
                        .checked_sub(1)
                        .map_or(self.ids.first(), |i| self.ids.get(i))
                        .cloned();
                }
                let active = self.active.clone();
                self.groups.apply_release(&self.ids, active.as_ref());
                self.current = active;
                match then {
                    Some(next) if self.ids.contains(&next) => {
                        let plan = self
                            .groups
                            .plan_focus(side, Some(next), self.current.as_ref());
                        self.focus(plan)
                    }
                    _ => true,
                }
            }
            Some(Close::Occurrence { side, id, focus }) => {
                if let Some((to, tab)) = focus {
                    let plan = self.groups.plan_focus(to, Some(tab), self.current.as_ref());
                    if !self.focus(plan) {
                        return false;
                    }
                }
                let current = self.current.clone();
                self.groups
                    .apply_occurrence(side, &id, &self.ids, current.as_ref());
                true
            }
        }
    }
    fn close_tabs(&mut self, scope: CloseScope) -> bool {
        let plan = self.groups.plan_close_tabs(scope);
        let (mut closed, mut stopped) = (0, false);
        for (side, id) in &plan {
            let done = self.close(*side, Some(id.clone()));
            if !self.groups.group(*side).tabs.contains(id) {
                closed += 1;
            }
            if !done {
                stopped = true;
                break;
            }
        }
        self.notice = Some(close_tabs_feedback(
            closed,
            plan.len(),
            stopped,
            self.notice.as_ref(),
        ));
        !stopped
    }
    fn merge(&mut self) {
        let plan = self.groups.plan_merge(self.current.as_ref());
        if plan.activate {
            self.active = plan.selected.clone();
            self.notice = None;
        }
        self.groups.apply_merge(&plan, &self.ids);
        self.current = plan.selected;
    }
}

/// Runs one session step and returns its result: whether it went through, or `null` for
/// steps that answer nothing.
fn session_step(host: &mut Host, op: &Json) -> Json {
    let explicit = |key: &str| op.get(key).map(opt);
    match text(op, "kind") {
        "create" => host.create().into(),
        "focus" => {
            let side = side(get(op, "side"));
            let current = host.current.clone();
            let plan = match explicit("id") {
                None => host.groups.plan_focus_selected(side, current.as_ref()),
                Some(id) => host.groups.plan_focus(side, id, current.as_ref()),
            };
            host.focus(plan).into()
        }
        "close" => host
            .close(side(get(op, "side")), explicit("id").flatten())
            .into(),
        "closeTabs" => host
            .close_tabs(match text(op, "scope") {
                "others" => CloseScope::Others,
                "group" => CloseScope::Group,
                _ => CloseScope::All,
            })
            .into(),
        "pin" => {
            let current = host.current.clone();
            host.groups
                .pin(&id(get(op, "id")), &host.ids, current.as_ref());
            Json::Null
        }
        "reorder" => {
            let index = num(op, "index");
            let current = host.current.clone();
            (index >= 0.0
                && host.groups.move_tab(
                    side(get(op, "side")),
                    &id(get(op, "id")),
                    index as usize,
                    &host.ids,
                    current.as_ref(),
                ))
            .into()
        }
        "send" => {
            let current = host.current.clone();
            host.groups.send_current(
                get(op, "move").as_bool().expect("move"),
                &host.ids,
                current.as_ref(),
            );
            Json::Null
        }
        "merge" => {
            host.merge();
            Json::Null
        }
        "cancel" => {
            let name = id(get(op, "id"));
            match host.canceled.iter().position(|c| *c == name) {
                Some(at) => {
                    host.canceled.remove(at);
                }
                None => host.canceled.push(name),
            }
            Json::Null
        }
        other => panic!("{other}"),
    }
}

#[test]
fn session_operations_match() {
    let cases = Cases::load("groups");
    let mut golden = cases.golden("sessions", EXACT);
    let mut steps = 0;
    for case in cases.section("sessions") {
        let mut host = Host::default();
        let mut observed = Vec::new();
        for op in array(&case, "steps") {
            let before = host.notice.as_ref().map(pt_text);
            let result = session_step(&mut host, op);
            let notice = host.notice.as_ref().map(pt_text);
            let state = object([
                ("result", result),
                (
                    "current",
                    host.current.as_deref().map_or(Json::Null, Json::from),
                ),
                ("arrangement", snapshot(&host.groups)),
                ("menu", menu(&tab_actions(&host.groups, false))),
            ]);
            // The notice is recorded when the step changed it.
            let changed = (notice != before).then(|| notice.map_or(Json::Null, Json::from));
            observed.push(with_some(state, "notice", changed));
            steps += 1;
        }
        golden.record(&case, Json::Array(observed));
    }
    golden.finish();
    assert!(steps >= 700, "{steps}");
}

#[test]
fn busy_menu_and_divider_match() {
    let cases = Cases::load("groups");
    let mut golden = cases.golden("busyMenu", EXACT);
    for case in cases.section("busyMenu") {
        let mut groups = EditorGroups::<String>::new();
        let all = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        groups.sync(&all, Some(&all[1]));
        groups.toggle_pin(&all[0]);
        golden.record(&case, menu(&tab_actions(&groups, true)));
    }
    golden.finish();
    let mut golden = cases.golden("split", EXACT);
    for case in cases.section("split") {
        let g = SplitGeometry::new(num(&case, "width"), num(&case, "ratio"));
        let keys = [
            DividerKey::Left,
            DividerKey::Right,
            DividerKey::Home,
            DividerKey::End,
        ]
        .map(|k| g.key(k).into())
        .to_vec();
        let drags = [0.0, 4.0, 120.5, 400.0, 5000.0]
            .map(|offset| g.drag(offset).into())
            .to_vec();
        let result = object([
            ("usable", g.usable.into()),
            ("first", g.first.into()),
            ("valueMin", g.value_min.into()),
            ("valueMax", g.value_max.into()),
            ("valueNow", g.value_now.into()),
            ("keys", Json::Array(keys)),
            ("drags", Json::Array(drags)),
        ]);
        golden.record(&case, result);
    }
    golden.finish();
}
