//! What an area needs of its plugin's own files, beside what the plugin draws, and how they are
//! read: never on the interface's thread, nor in the place where trees are prepared, which is one
//! for the whole window. A disk that takes its time over a file holds back its plugin's other files
//! and nothing else, and a defect in the reading is contained as one of the plugins'.

use std::sync::Arc;

use geppio_plugin_api::{LocalText, SurfaceName, Texts, Tree};
use geppio_plugin_host::InstallationId;
use geppio_plugin_host::broker::Edition;
use gpui::Context;

use super::Areas;
use super::record::View;
use crate::crash;

/// The files of a plugin that its areas show, read and checked. They are of one edition of it.
pub(crate) struct Files {
    /// What the person knows the plugin as, by its manifest.
    pub(crate) name: LocalText,
    /// Its text tables.
    pub(crate) texts: Arc<Texts>,
    /// What reads its view files.
    pub(crate) view: ReadView,
}

/// Reads the view file of a widget or a panel, which its area shows until the plugin draws there;
/// `None` when it has none, or when it cannot be read any more as that edition had it. It is called
/// at most once each time that the area opens, never on the interface's thread.
pub(crate) type ReadView = Arc<dyn Fn(&SurfaceName) -> Option<Arc<Tree>> + Send + Sync>;

/// Reads the files of a plugin, as it is installed when this is called; `None` when they cannot be
/// read, which leaves its areas empty. It is called once for each installation and for each update,
/// never on the interface's thread, and starts nothing.
pub(crate) type ReadFiles = Arc<dyn Fn(InstallationId) -> Option<Files> + Send + Sync>;

impl Areas {
    /// Has the files of `edition` read.
    pub(super) fn reads(
        &self,
        installation: InstallationId,
        edition: Edition,
        cx: &mut Context<Self>,
    ) {
        let read = self.read.clone();
        let reading = async move { crash::contained(|| read(installation)).flatten() };
        let reading = cx.background_executor().spawn(reading);
        cx.spawn(async move |this, cx| {
            let files = reading.await;
            let _ = this.update(cx, |areas, cx| areas.has(installation, edition, files, cx));
        })
        .detach();
    }

    /// The files of `edition` are read, or could not be.
    fn has(
        &mut self,
        installation: InstallationId,
        edition: Edition,
        files: Option<Files>,
        cx: &mut Context<Self>,
    ) {
        let owner = self.owners.get_mut(&installation);
        match owner.filter(|owner| owner.edition == Some(edition)) {
            // Another edition came meanwhile, whose files are being read.
            None => self.left.add(files),
            Some(owner) => {
                owner.files = files;
                let open: Vec<_> = owner.areas.keys().cloned().collect();
                for surface in open {
                    self.fills(&(installation, surface), cx);
                }
            }
        }
        self.go_on(cx);
    }

    /// Has the view files read that areas wait for, one at a time for each plugin.
    pub(super) fn reads_views(&mut self, cx: &mut Context<Self>) {
        for (&of, owner) in &mut self.owners {
            let (Some(edition), Some((surface, view))) = (owner.edition, owner.next_unread())
            else {
                continue;
            };
            let named = surface.clone();
            let reading = async move { crash::contained(|| view(&named)).flatten() };
            let reading = cx.background_executor().spawn(reading);
            cx.spawn(async move |this, cx| {
                let tree = reading.await;
                let _ = this.update(cx, |areas, cx| {
                    areas.has_view((of, edition), &surface, tree, cx);
                });
            })
            .detach();
        }
    }

    /// The view file of `surface` is read; `None` when that edition of its plugin has none.
    fn has_view(
        &mut self,
        (of, edition): (InstallationId, Edition),
        surface: &SurfaceName,
        tree: Option<Arc<Tree>>,
        cx: &mut Context<Self>,
    ) {
        let owner = self.owners.get_mut(&of);
        if let Some(owner) = owner.filter(|owner| owner.edition == Some(edition)) {
            owner.reading = false;
            let area = owner.areas.get_mut(surface);
            match area.filter(|area| matches!(area.view, View::Asked)) {
                Some(area) => {
                    area.view = View::Read(tree);
                    let may = self.allowed.contains(&of);
                    owner.shows_file(surface, may, &mut self.left);
                }
                // It was closed meanwhile.
                None => self.left.add(tree),
            }
        } else {
            self.left.add(tree);
        }
        self.go_on(cx);
    }
}
