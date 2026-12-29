//! What a plugin asks about the projects (`projects.list`, `projects.get`) and what it is told of
//! them (`projects.changed`), out of its own view alone ([`Views`](crate::projects::Views)).
//!
//! **One look for one answer.** Before a request is decided the broker takes the latest views out
//! of their place, in `permit`, for every need that is about projects; the request is decided on
//! them and answered from them in the same step. One that waited, in the plugin or for its turn
//! here, is judged as it is read, never as it was made: once the person took a project back, no
//! answer made after that has it. An answer that already waits in the instance's outbox was true
//! when it was made, and stays.
//!
//! **What is refused says nothing:** another plugin's project, one that was never shared and one
//! that never was are not in the caller's view, so the three get the same bytes. While there is no
//! list the answer is `unavailable`, for any of them and for the list itself, and only for a plugin
//! that may read projects.
//!
//! **`changed`** goes to a running plugin whose own view is no longer the one it had, and that may
//! read projects; it says nothing else, and one that waits stands for all the changes until the
//! plugin takes it. It is decided again then, without spending a grant for once, which is for a
//! request. It goes to one that may read projects from now on, too, by a permission or by the
//! policy: what changed while it might not, it was not told. No plugin is started for it, and one
//! that waits does not count as something the plugin does: what a plugin does not run for, it reads
//! when it starts.

use std::collections::BTreeSet;

use geppio_fs::Disk;
use geppio_plugin_api::protocol::{DenyReason, Event, ReplyError, ToGuest};
use geppio_plugin_api::{Budget, Capability, Json, ProjectKey, limits};
use serde_json::{Value, json};

use super::Broker;
use super::chain::Chain;
use super::dispatch::need_of;
use super::instance::{Handling, InstanceId};
use crate::authority::Need;
use crate::projects::SeenProject;
use crate::time::Now;

impl<D: Disk> Broker<D> {
    /// `projects.list` of `instance`: its whole view, in its order.
    pub(super) fn projects_list(
        &mut self,
        instance: InstanceId,
        now: Now,
    ) -> Result<Json, ReplyError> {
        let (need, about) = need_of(Capability::ProjectsRead);
        let permit = self.gate(instance, need, about, now, |_| Ok(()))?;
        let view = self.seen.of(permit.caller());
        answer(Value::Array(view.iter().map(told).collect()))
    }

    /// `projects.get` of `instance`: the project it knows by `key`.
    pub(super) fn projects_get(
        &mut self,
        instance: InstanceId,
        key: ProjectKey,
        now: Now,
    ) -> Result<Json, ReplyError> {
        let (_, about) = need_of(Capability::ProjectsRead);
        let need = Need::Project {
            capability: Capability::ProjectsRead,
            project: key,
        };
        let permit = self.gate(instance, need, about, now, |_| Ok(()))?;
        match self.seen.one(permit.caller(), key) {
            Some(seen) => answer(told(seen)),
            None => Err(ReplyError::Denied(DenyReason::Project)),
        }
    }

    /// Looks at the latest views: from here on they are the ones that count, and each running
    /// plugin whose own view they change is to be told, once.
    pub(super) fn see_projects(&mut self, now: Now) {
        if !self.projects.newer_than(&self.seen) {
            return;
        }
        let latest = self.projects.latest();
        let before = std::mem::replace(&mut self.seen, latest);
        let changed: Vec<InstanceId> = self
            .instances
            .iter()
            .filter(|(_, instance)| !before.same_for(&self.seen, &instance.installation))
            .map(|(id, _)| *id)
            .collect();
        for id in changed {
            if self.reads_projects(id, now)
                && let Some(current) = self.instances.get_mut(&id)
            {
                current.queue_projects();
            }
        }
    }

    /// The running plugins that may read projects now, to be asked before something is allowed and
    /// given to [`Self::now_read_projects`] after.
    pub(super) fn readers(&self, now: Now) -> BTreeSet<InstanceId> {
        let running = self.instances.keys().copied();
        running.filter(|id| self.reads_projects(*id, now)).collect()
    }

    /// Something was allowed: each running plugin that may read projects now, and was not among
    /// `before`, is to be told that they changed.
    pub(super) fn now_read_projects(&mut self, before: &BTreeSet<InstanceId>, now: Now) {
        for id in self.readers(now).difference(before) {
            if let Some(current) = self.instances.get_mut(id) {
                current.queue_projects();
            }
        }
    }

    /// Whether the views in their place are newer than those looked at.
    pub(super) fn projects_moved(&self) -> bool {
        self.projects.newer_than(&self.seen)
    }

    /// `instance` takes its `changed`: `None` when it may not read projects any more.
    pub(super) fn deliver_projects(&mut self, instance: InstanceId, now: Now) -> Option<ToGuest> {
        if !self.reads_projects(instance, now) {
            return None;
        }
        let current = self.instances.get_mut(&instance)?;
        current.begin(Chain::new(), Handling::Projects, None);
        current.active = now.monotonic;
        Some(ToGuest::Event(Event::Projects))
    }

    /// Whether the plugin of `instance` may read projects now (decided; nothing spent).
    fn reads_projects(&self, instance: InstanceId, now: Now) -> bool {
        self.installation_of(instance)
            .is_some_and(|owner| self.may_use(owner, Capability::ProjectsRead, now).is_some())
    }
}

/// A project as a plugin is told of it: these three things, and no other.
fn told(seen: &SeenProject) -> Value {
    json!({
        "key": seen.key.to_string(),
        "name": seen.name,
        "trusted": seen.trusted,
    })
}

/// `value` as an answer. The fullest view there can be fits one (`geppio-app-core` holds it to
/// that); a larger one is refused as any answer that is too large, and never cut.
fn answer(value: Value) -> Result<Json, ReplyError> {
    let too_large = || ReplyError::BudgetExceeded(Budget::MessageSize);
    let answer = Json::from_host_value(value).map_err(|_| too_large())?;
    if answer.encoded_len() > limits::VALUE_BYTES {
        return Err(too_large());
    }
    Ok(answer)
}
