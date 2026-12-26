//! Where the terminal's shell starts, and with what.
use std::time::Duration;

use geppio_app_core::project;
use geppio_core::explorer::{NodeId, RootGrant};
use geppio_core::terminal::{self as model, Shell};
use gpui::{AsyncApp, FutureExt, WeakEntity};

use crate::host_fs::HostFs;
use crate::i18n::Msg;
use crate::workbench::Workbench;

/// How long a start waits while an operation of the Explorer has the grant: before it looks for
/// the shell and the folder, and again before the shell starts.
const GRANT_WAIT: Duration = Duration::from_secs(5);

/// The open folder: its id and a copy of the grant that holds it alone. `None`: none is open.
type Witness = Option<(NodeId, RootGrant)>;

/// The resolved launch: the shell, its environment and the startup folder.
pub(super) struct Launch {
    pub(super) shell: Shell,
    pub(super) shell_path: String,
    pub(super) environment: Vec<(String, String)>,
    pub(super) directory: String,
    pub(super) note: Option<Msg>,
}

/// The launch of a start that was asked for while `root` was open. `None`: no shell starts,
/// because another folder is open by now, or the same one opened again; because an operation of
/// the Explorer has the grant, or the second look at the folder takes, for too long; or because
/// there is no shell, or no folder to start it in.
///
/// The window answers last, and the shell starts in the same turn, with no wait between. Where
/// that answer had to wait, time went by since the folder was looked at on the disk: it is looked
/// at again, in the time that is left, and the window is asked again.
pub(super) async fn find(
    this: &WeakEntity<Workbench>,
    root: Option<NodeId>,
    #[cfg(test)] gate: Option<std::sync::Arc<crate::signal::Signal>>,
    cx: &mut AsyncApp,
) -> Option<Launch> {
    let executor = cx.background_executor().clone();
    let resolve = |witness: Witness| {
        #[cfg(test)]
        let gate = gate.clone();
        executor.spawn(async move {
            #[cfg(test)]
            if let Some(gate) = gate {
                gate.wait().await;
            }
            let (root, grant) = witness.unzip();
            resolve_launch(grant, root)
        })
    };
    // The project the click saw, revalidated through its grant.
    let (witness, _) = open_folder(this, GRANT_WAIT, cx).await?;
    let captured = known(&witness);
    if captured.map(|(id, _)| id) != root {
        return None;
    }
    let mut launch = resolve(witness).await?;
    // `directory.current()` right before the native spawn.
    let last = executor.now() + GRANT_WAIT;
    let left = || last.saturating_duration_since(executor.now());
    loop {
        let (witness, waited) = open_folder(this, left(), cx).await?;
        if known(&witness) != captured {
            return None;
        }
        if !waited {
            return Some(launch);
        }
        launch = resolve(witness)
            .with_timeout(left(), &executor)
            .await
            .ok()??;
    }
}

/// The open folder, once no operation of the Explorer has the grant; and whether one had it.
async fn open_folder(
    this: &WeakEntity<Workbench>,
    limit: Duration,
    cx: &mut AsyncApp,
) -> Option<(Witness, bool)> {
    let mut looks = 0;
    let look = |this: &mut Workbench, _: &mut gpui::Context<Workbench>| {
        looks += 1;
        this.project.grant()
    };
    let witness = project::wait(this, Some(limit), cx, look).await?;
    Some((witness, looks > 1))
}

/// What tells one opening of a folder from another: its id and the grant's generation.
fn known(witness: &Witness) -> Option<(NodeId, u64)> {
    let (id, grant) = witness.as_ref()?;
    Some((*id, grant.generation()))
}

/// Resolves the launch off the UI thread (`startupDirectory().resolve()` and the shell
/// lookup): the first shell that exists, the environment without the test hooks (a variable
/// whose name or value is not Unicode cannot be passed on), and the project folder
/// revalidated through the grant, else the user's folder (with a note when the
/// project folder could not be revalidated, or when Win32 would open another folder for its
/// path: a trailing dot or space, a DOS device name, `MAX_PATH`).
pub(super) fn resolve_launch(witness: Option<RootGrant>, root: Option<NodeId>) -> Option<Launch> {
    let program_files = std::env::var("ProgramFiles").ok();
    let system_root = std::env::var("SystemRoot").ok();
    let (shell, shell_path) =
        model::shell_candidates(program_files.as_deref(), system_root.as_deref())
            .into_iter()
            .find(|(_, path)| std::path::Path::new(path).is_file())?;
    let vars = geppio_platform::environment::inherited()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)));
    let environment = model::environment(vars);
    let home = || {
        std::env::home_dir()
            .and_then(|p| p.to_str().map(str::to_owned))
            .filter(|p| model::win32_directory(p))
    };
    let (directory, note) = match (witness, root) {
        (Some(store), Some(root)) => match store.folder(root, &mut HostFs) {
            Ok(folder) if model::win32_directory(&folder) => (folder, None),
            _ => (home()?, Some(model::PROJECT_UNAVAILABLE)),
        },
        _ => (home()?, None),
    };
    Some(Launch {
        shell,
        shell_path,
        environment,
        directory,
        note,
    })
}
