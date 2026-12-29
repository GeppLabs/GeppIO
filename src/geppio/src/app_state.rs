//! The application state the automated flows read: the trace's state lines
//! (`GEPPIO_TEST_TRACE`) and the automation channel's `state` command. Names, ids, counts,
//! phases, geometry and, in the test builds, durations only; never file content, and no path
//! but those of the files Git lists as changed, relative to the opened project.
use std::collections::HashMap;

use geppio_core::layout::Region;
use gpui::{Context, Window};

use crate::catalog::{self, Area};
use crate::edit::{GestureKind, area};
use crate::identity::kebab;
use crate::workbench::Workbench;

impl Workbench {
    /// Writes the state line of the trace when the state changed (`GEPPIO_TEST_TRACE` only).
    pub(crate) fn trace_edit_state(
        &mut self,
        now: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.app_state(now, window, cx);
        if let Some(trace) = self.automation.trace.as_mut() {
            trace.state(now, &state);
        }
    }

    /// The whole state: Edit and the catalog, then every feature's own part.
    pub(crate) fn app_state(
        &mut self,
        now: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> serde_json::Value {
        // Fields outside the macro below (its recursion limit).
        let mut state = self.edit_state(now, window, cx);
        state["panels"] = self.trace_panels();
        state["pairs"] = serde_json::json!(
            self.pairs()
                .1
                .iter()
                .map(|p| format!(
                    "{}|{}|{}",
                    p.first,
                    p.second,
                    if p.axis == geppio_core::layout::Axis::X {
                        "x"
                    } else {
                        "y"
                    }
                ))
                .collect::<Vec<_>>()
        );
        state["pairDrag"] =
            serde_json::json!(self.edit.pairs.drag.as_ref().map(|d| serde_json::json!({
                "first": d.pair.first,
                "second": d.pair.second,
                "delta": d.delta,
                "snapped": self.edit.pairs.snapped,
            })));
        state["swapSelected"] = serde_json::json!(self.edit.pairs.selected);
        state["swapSelection"] = serde_json::json!(self.edit.pairs.selection);
        state["swapDrag"] =
            serde_json::json!(self.edit.pairs.swap.as_ref().map(|d| serde_json::json!({
                "id": d.id,
                "started": d.started,
                "target": d.target,
            })));
        state["preview"] = serde_json::json!(self.session.shown() != self.session.draft());
        state["required"] = serde_json::json!(self.required.map(|(field, _)| format!("{field:?}")));
        let rename_empty = self.panels.rename_field.read(cx).text().is_empty();
        let name_empty = self.compositions.name_field.read(cx).text().is_empty();
        state["requiredShown"] = serde_json::json!([
            self.required_bubble(crate::workbench::RequiredField::Rename, rename_empty)
                .is_some(),
            self.required_bubble(crate::workbench::RequiredField::CompositionName, name_empty)
                .is_some(),
        ]);
        state["notificationTitles"] = serde_json::json!(
            self.panels
                .notifications
                .items()
                .iter()
                .map(|n| [&n.title, &n.message].map(|text| crate::i18n::current().arg(text)))
                .collect::<Vec<_>>()
        );
        state["theme"] = serde_json::json!(format!("{:?}", geppui::appearance(cx).theme_name()));
        state["catalogTypes"] = serde_json::json!(
            self.tiles()
                .iter()
                .map(|t| t.id.clone())
                .collect::<Vec<_>>()
        );
        // The App Host: the experience and GeppIO Code's session state (never a path).
        state["experience"] = serde_json::json!(self.apps.experience.id());
        state["codeActivity"] = serde_json::json!(self.apps.code.activity);
        state["codeSidebar"] = serde_json::json!(self.code_sidebar_presence().as_str());
        // The open folder's name and the visible tree (names only, never a path); in the
        // automation builds and the tests, where the tree is in its range and the listing in
        // flight (the folder's name and a count).
        state["project"] = serde_json::json!(self.explorer.root_name());
        state["explorer"] = self.trace_explorer();
        #[cfg(any(test, feature = "automation"))]
        {
            state["explorerTree"] = self.trace_explorer_tree();
            state["explorerListing"] = self.trace_explorer_listing();
        }
        // The documents (names, dirty marks, scopes, feedback and status; never a path).
        state["documents"] = self.trace_documents(cx);
        // Draft recovery: the control's phase (`data-draft-state`), whether it is enabled
        // and the copies waiting (names only).
        state["recovery"] = self.documents.recovery.trace();
        // Writes to the data folder queued or in progress (the writer's and the copies of
        // drafts): the automation channel waits for them before it calls the window idle.
        state["writes"] = serde_json::json!({ "busy": self.writing() });
        // The remembered project (names only), the name form and the maximized surface.
        state["workspace"] = self.trace_workspace();
        state["explorerForm"] = self.trace_form(cx);
        // The terminal: phase, shell name, size and exit code (never a path or output).
        state["terminal"] = self.trace_terminal(cx);
        state["maximized"] = serde_json::json!(self.maximized_surface());
        // Git: repository, branch, counts, the changed files by their path in the project, mode
        // and the floating window; in the automation builds and the tests, how the last status
        // query went (numbers, whether one is pending, a failure's code).
        state["git"] = self.trace_git();
        #[cfg(any(test, feature = "automation"))]
        {
            state["gitRun"] = self.trace_git_runs(cx);
            // The areas of plugins (the names of their widgets, and whose tree each shows).
            state["plugins"] = self.trace_plugins(cx);
        }
        // The project search, Quick Open and the floating windows' stack (names only).
        state["projectSearch"] = self.trace_search();
        state["quickOpen"] = self.trace_quick_open(window, cx);
        state["windows"] = self.trace_windows();
        // The project reports (titles and status; never a path).
        state["tools"] = self.trace_tools();
        state["maximizePhase"] = serde_json::json!(
            self.maximized_surface()
                .and(self.maximize.state.state())
                .map(|s| s.phase.as_str())
        );
        state
    }

    /// Edit mode and the catalog: the session's placements, the gesture, the focused control
    /// and the region ports.
    fn edit_state(
        &mut self,
        now: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> serde_json::Value {
        let tiles = self.tiles();
        let c = &self.edit.catalog;
        let visible: Vec<&str> = tiles
            .iter()
            .filter(|t| c.matches(t) && c.category.is_none_or(|k| t.category == k))
            .map(|t| t.id.as_ref())
            .collect();
        let destination = self.destination(&tiles).map(|d| {
            d.reasons
                .iter()
                .map(|r| r.as_ref().map(|r| r.to_string()))
                .collect::<Vec<_>>()
        });
        let mut candidates: Vec<String> = vec!["catalog-toggle".into()];
        candidates.extend(Area::ALL.map(|a| format!("catalog-place-{}", a.key())));
        candidates.extend(
            tiles
                .iter()
                .map(|t| format!("catalog-tile-{}", kebab(&t.id))),
        );
        candidates.extend(
            self.session_slots()
                .into_iter()
                .map(|s| format!("session-slot-{}", kebab(&s.id))),
        );
        candidates.extend([
            "catalog-tab-widgets".into(),
            "catalog-tab-compositions".into(),
        ]);
        let focused = if self.edit.search_focused {
            Some("catalog-search".to_owned())
        } else {
            candidates
                .into_iter()
                .find(|id| catalog::control_focus(id, window, cx).is_focused(window))
        };
        let gesture = self.edit.board.drag.as_ref().map(|g| {
            serde_json::json!({
                "kind": match &g.kind {
                    GestureKind::Move => "move".to_owned(),
                    GestureKind::Resize(d) => d.as_str().to_owned(),
                    GestureKind::External(t) => format!("catalog:{t}"),
                },
                "lifted": g.lifted,
                "zones": g.zones.iter().map(|r| area(*r).key()).collect::<Vec<_>>(),
                "slot": g.target,
                "moving": g.stands_for,
            })
        });
        let placements: Vec<serde_json::Value> = self
            .session
            .draft()
            .placements
            .iter()
            .map(|p| serde_json::json!([p.id, area(p.region).key(), p.x, p.y, p.width, p.height]))
            .collect();
        serde_json::json!({
            "editing": self.editing(),
            "open": self.edit.catalog_open,
            "tab": format!("{:?}", c.tab),
            "search": c.search,
            "areas": c.areas.iter().map(|a| a.key()).collect::<Vec<_>>(),
            "category": c.category.map(crate::i18n::t),
            "slot": c.slot,
            "destination": c.destination,
            "moving": c.moving,
            "reasons": destination,
            "visible": visible,
            "available": tiles.iter().map(|t| (t.id.as_ref(), t.available.iter().map(|a| a.key()).collect::<Vec<_>>())).collect::<HashMap<_, _>>(),
            "gesture": gesture,
            "blocked": self.edit.board.blocked,
            "removing": self.removing,
            "focused": focused,
            "toast": self.toasts.text(now, self.edit.feedback_active(now)).map(crate::i18n::text),
            "activeBar": self.session.draft().organization.active_bar,
            "undo": self.session.can_undo(),
            "redo": self.session.can_redo(),
            "flight": self.edit.board.flight.is_some(),
            "insertion": self.edit.board.insertion.map(|(_, line)| line),
            "peek": self.regions.peek,
            "sidebarScroll": -self.metrics.css(self.sidebar_scroll.offset().y),
            "mainScrollX": -self.metrics.css(self.main_scroll.offset().x),
            "gridScroll": -self.metrics.css(self.edit.grid_scroll.offset().y),
            "focus": self.focus_name(window, cx),
            "placements": placements,
            "ports": Region::ALL.map(|r| {
                let p = self.ports.port(r);
                (area(r).key(), [p.x, p.y, p.w, p.h])
            }).into_iter().collect::<HashMap<_, _>>(),
            "frames": self.frame_rects().into_iter().map(|(id, r)| (id, [r.x, r.y, r.w, r.h])).collect::<HashMap<_, _>>(),
        })
    }
}
