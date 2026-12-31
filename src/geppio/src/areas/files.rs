//! What an area needs of its plugin's own files, beside what the plugin draws, and how they are
//! read: never on the interface's thread, nor in the place where trees are prepared, which is one
//! for the whole window. A disk that takes its time over a file holds back its plugin's other files
//! and nothing else, and a defect in the reading is contained as one of the plugins'.

use std::collections::BTreeMap;
use std::sync::Arc;

use geppio_app_core::contributor;
use geppio_plugin_api::contribute::{Shown, Widget};
use geppio_plugin_api::{DataPath, LocalText, Manifest, SurfaceName, Texts, Tree};
use geppio_plugin_host::broker::Edition;
use geppio_plugin_host::{Installation, InstallationId};
use gpui::Context;

use super::Areas;
use super::record::View;
use crate::crash;

/// What the window needs of a plugin's folder, read and checked. It is of one edition of it, and
/// [`Files::of`] alone makes it.
pub(crate) struct Files {
    /// Its place among the installed plugins.
    pub(super) place: usize,
    /// Whose the widgets are.
    pub(super) owner: contributor::Owner,
    /// What the person knows the plugin as.
    pub(super) name: LocalText,
    /// Its text tables.
    pub(super) texts: Arc<Texts>,
    /// The widgets that it declares, with what the catalog says of each.
    pub(super) widgets: Vec<(Widget, Shown)>,
    /// What reads its view files.
    pub(super) view: ReadView,
}

impl Files {
    /// What `read` has of the plugin that is in the `place` of the installed ones, by its
    /// `manifest`; `None` when a text table that it names is not there, or does not fit it. One that
    /// names none contributes nothing, so it has no widget.
    ///
    /// No name here can be GeppIO's: that of the plugin comes from the manifest, whose reader
    /// refuses it, and the titles of the widgets from [`Manifest::shown`], which does too.
    pub(crate) fn of(
        place: usize,
        (installation, manifest): (&Installation, &Manifest),
        read: ReadFile,
    ) -> Option<Files> {
        let texts = match manifest.texts() {
            Some(tables) => {
                let pt_br = match tables.pt_br() {
                    Some(path) => Some(read(path)?),
                    None => None,
                };
                Texts::parse(&read(tables.en())?, pt_br.as_deref()).ok()?
            }
            None => Texts::none(),
        };
        let mut shown = manifest.shown(&texts).ok()?;
        let contributes = manifest.contributions();
        let widgets = contributes.widgets().iter();
        let widgets: Vec<_> = widgets
            .filter_map(|widget| Some((widget.clone(), shown.remove(widget.name())?)))
            .collect();
        let views = widgets.iter();
        let views = views.filter_map(|(own, _)| Some((own.name().clone(), own.view()?.clone())));
        let (views, level): (BTreeMap<_, _>, _) = (views.collect(), manifest.level());
        let view = move |of: &SurfaceName| {
            let bytes = read(views.get(of)?)?;
            Tree::parse_file(&bytes, level).ok().map(Arc::new)
        };
        Some(Files {
            place,
            owner: contributor::Owner::of(installation),
            name: manifest.name().clone(),
            texts: Arc::new(texts),
            widgets,
            view: Arc::new(view),
        })
    }
}

/// Reads a file of a plugin's folder by its path there; `None` when it cannot be read.
pub(crate) type ReadFile = Arc<dyn Fn(&DataPath) -> Option<Vec<u8>> + Send + Sync>;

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
                (owner.files, owner.awaited) = (files, false);
                self.relist = true;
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
                    let may = self.standing.may(&of);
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
