//! The draft recovery queue's writes: each runs on the writer's thread (`crate::writes`),
//! waited for from a background thread, with the authority check between the staging and the
//! promotion on the interface's thread.
use std::sync::{Arc, Mutex};

use geppio_core::document::recovery::RecoveryStatus;
use geppio_core::document::recovery::coordinator::Write;
use geppio_core::document::recovery::storage::StorageError;
use geppio_fs::Disk;
use gpui::{AsyncApp, WeakEntity};

use crate::draft_fs::Io;
use crate::recovery_view::{lock, token};
use crate::workbench::Workbench;

/// Runs `job` on the draft storage where its writes may run: on the writer's thread, waiting
/// for it (callers run on a background thread already). Without a writer it runs here only
/// where the storage may write from this thread (no data folder, where nothing is written,
/// or a test's); a data folder bound to a writer that did not start refuses it
/// (`crate::writes::run`).
pub(crate) fn on_writer<D: Disk, T: Send + 'static>(
    writer: Option<&geppio_fs::Writer<D>>,
    io: &Arc<Mutex<Io<D>>>,
    job: impl FnOnce(&mut Io<D>) -> T + Send + 'static,
) -> Result<T, geppio_fs::FsError> {
    let io = Arc::clone(io);
    match writer {
        Some(writer) => writer.run(geppio_fs::ProfileFile::DraftRecovery, move |_| {
            job(&mut lock(&io))
        }),
        None => {
            let mut io = lock(&io);
            if io.may_write() {
                Ok(job(&mut io))
            } else {
                Err(geppio_fs::FsError::Refused)
            }
        }
    }
}

/// Executes a coordinator write and reports its outcome: the staging phase off the UI
/// thread, the authority check, then the promotion (or the abandonment) off the UI thread.
/// Every path that does not promote leaves no staging file or backup of its own
/// ([`Io::prepare`], [`Io::promote`] and [`Io::abandon`] remove them).
pub(crate) async fn finish_write(
    this: WeakEntity<Workbench>,
    write: Write,
    cx: &mut AsyncApp,
) -> Option<RecoveryStatus> {
    let (io, writer) = this
        .update(cx, |this, _| {
            let r = &this.documents.recovery;
            (r.io.clone(), r.writer.clone())
        })
        .ok()?;
    let (generation, reset) = (write.generation().clone(), write.reset());
    let (staged, staging_writer) = (io.clone(), writer.clone());
    let prepared = cx
        .background_executor()
        .spawn(async move {
            on_writer(staging_writer.as_ref(), &staged, move |io| {
                io.prepare(&generation, reset)
            })
            .unwrap_or(Err(StorageError::Invalid))
        })
        .await;
    let outcome = match prepared {
        Err(error) => Err(error),
        Ok(prepared) => {
            // A window that went meanwhile has no authority: the staged files are removed.
            let current = this
                .update(cx, |this, _| {
                    this.with_recovery(|r, _, live, _| {
                        r.coordinator
                            .as_ref()
                            .is_some_and(|c| c.is_current(&write, live))
                    })
                })
                .unwrap_or(false);
            cx.background_executor()
                .spawn(async move {
                    on_writer(writer.as_ref(), &io, move |io| {
                        if current {
                            io.promote(&prepared)
                        } else {
                            Err(io.abandon(&prepared))
                        }
                    })
                    .unwrap_or(Err(StorageError::Invalid))
                })
                .await
        }
    };
    this.update(cx, |this, _| {
        this.with_recovery(|r, _, live, _| {
            r.coordinator
                .as_mut()
                .map(|c| c.written(write, outcome, live, &mut token))
        })
    })
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{MEMORY_APP_DATA, MemoryDisk, memory_profile};

    #[test]
    fn without_a_writer_the_drafts_are_written_only_where_the_data_folder_allows() {
        let run =
            |io: Io<MemoryDisk>| on_writer(None, &Arc::new(Mutex::new(io)), |io| io.may_write());
        // No data folder: nothing is written, the job runs.
        assert_eq!(run(Io::new(None)), Ok(true));
        // A test's data folder, written from any thread.
        assert_eq!(run(Io::new(Some(memory_profile("drafts").1))), Ok(true));
        // A data folder bound to a writer that did not start: refused, the job never runs.
        let disk = MemoryDisk::new();
        let path = r"C:\Temp\geppio-test-drafts";
        for folder in [path, MEMORY_APP_DATA] {
            disk.add_folders(folder).unwrap();
        }
        let temp = std::path::Path::new(r"C:\Temp");
        let location =
            geppio_fs::profile::locate::test(&disk, path, temp, Some(MEMORY_APP_DATA)).unwrap();
        let bound = geppio_fs::Profile::new(disk, location).unwrap();
        assert_eq!(run(Io::new(Some(bound))), Err(geppio_fs::FsError::Refused));
    }
}
