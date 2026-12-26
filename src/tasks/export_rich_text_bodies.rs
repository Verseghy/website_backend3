//! `export_rich_text_bodies`: writes the stored body of every post and page
//! into one private file, for the check that the admin's editor returns each
//! of them byte for byte (editor.md §13.4; data-migration.md §7.1 N9, §10
//! V13).
//!
//! ```sh
//! backend3-cli task export_rich_text_bodies dir:/data/backend3/editor-corpus/run-1
//! ```
//!
//! It reads the database and writes nothing to it. The check itself is a
//! Node.js program over the file, `admin/scripts/editor-corpus/`, because the
//! editor is TypeScript. The argument, the form of the file and the text that
//! the task prints are `domain::rich_text_export`'s.
//!
//! **The bodies are private.** The file holds drafts and trashed records. So
//! the task writes it into the directory that the operator names and nowhere
//! else, readable by the owner only (mode `0600`); that directory must be new
//! or empty, and outside `settings.media.root`, which the media server
//! publishes. What the task prints, logs or fails with names the file, the
//! argument and row counts, never anything of a row. The operator removes the
//! directory after the check.
//!
//! What a run does, all of its database work under the task lock (ADR 0016
//! §4):
//!
//! 1. It checks the directory, on the canonical form of its nearest existing
//!    ancestor, and creates it when it is missing; before the lock, and again
//!    under it, because another run may have filled it meanwhile.
//! 2. It reads the posts and then the pages, by id, every row of each: live
//!    or in the trash, published or not, with a body or without one. All
//!    batches read one snapshot, in one `REPEATABLE READ`, `READ ONLY`
//!    transaction ([`snapshot`]), so a save during the run is in the file
//!    whole or not at all, and PostgreSQL refuses any write. A batch has at
//!    most 100 rows and 16 MiB of bodies (`ReadBatches::TASK`) and is written
//!    before the next one is read, so the memory stays flat.
//! 3. It writes to a temporary name, ends the file with a line that counts
//!    the rows, syncs it and gives it its name last. So a file named
//!    `bodies.jsonl` is whole. A run that fails removes what it wrote, under
//!    either name, and leaves the directory empty, ready for the next run;
//!    where that is impossible, its error says that the file is still there.
//! 4. It prints one line. An export whose line stdout does not take is whole
//!    and stays, and the error says where it is.
//!
//! A run that finds the lock held prints one line, exports nothing and exits
//! 0, as every task but one does. It has checked its directory before, so
//! that directory holds no older export either, and the program that reads
//! the export fails without a file: a skipped export cannot look like a
//! passed check.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

use loco_rs::prelude::*;
use sea_orm::{AccessMode, DatabaseTransaction, IsolationLevel, TransactionTrait};

use crate::{
    domain::{
        rich_text::integrity::ContentEntity,
        rich_text_export::{
            BODIES_FILE, ExportOptions, ExportedRow, ExportedRows, SKIPPED, TASK_NAME,
            UNFINISHED_FILE, check_dir_outside_media_root, push_end_line, push_row_line,
            render_done,
        },
    },
    models::{
        content_normalize::{ReadBatches, StoredRow, read_batch_of_every_row},
        private_dir,
        task_lock::{TaskLockOutcome, with_task_lock},
    },
    settings::Settings,
};

/// The task: `backend3-cli task export_rich_text_bodies dir:<directory>`.
pub struct ExportRichTextBodies;

#[async_trait]
impl Task for ExportRichTextBodies {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Writes the stored body of every post and page, drafts and trashed ones \
                     included, as JSON lines into dir:<a new or empty private directory>, for \
                     the editor's round trip (editor.md §13.4); reads the database only"
                .to_owned(),
        }
    }

    /// Checks the argument, then runs [`export`] under the task lock and
    /// prints how many rows it wrote.
    ///
    /// - `ctx`: the application context: the database and
    ///   `settings.media.root`.
    /// - `vars`: the `key:value` arguments, both as Loco reads them
    ///   (`Vars::cli`) and as they were given (`Vars::args`), from which an
    ///   argument given twice is told.
    ///
    /// # Errors
    ///
    /// Every refusal of `ExportOptions::from_arguments`, settings that do
    /// not read and a directory that [`export`] refuses, before the lock is
    /// taken; the errors of [`with_task_lock`] and of [`export`]; and a
    /// stdout that does not take the last line, after which the export is
    /// there all the same ([`report`]). A run that finds the lock held
    /// returns `Ok(())`.
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let options = ExportOptions::from_arguments(&vars.cli, vars.args())
            .map_err(|refusal| Error::Message(refusal.to_string()))?;
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        let (dir, media_root) = (options.dir.as_path(), settings.media.root.as_path());
        // Also for a run that the lock then skips: it exits 0, so an older
        // export in its directory would be read as its own.
        prepare_dir(dir, media_root).await?;
        let outcome = with_task_lock(&ctx.db, &self.task().name, || {
            export(&ctx.db, dir, media_root, ReadBatches::TASK)
        })
        .await?;
        report(&mut io::stdout(), &outcome, &dir.join(BODIES_FILE))
    }
}

/// Writes the last line of a run to `out` and flushes it.
///
/// - `out`: stdout, or a test's buffer.
/// - `outcome`: what the run did.
/// - `file`: the export's file.
///
/// # Errors
///
/// An output that does not take the line. The export is not removed for it,
/// because it is whole; so the message names the file and what it holds, as
/// the line would have.
fn report(
    out: &mut (dyn Write + Send),
    outcome: &TaskLockOutcome<ExportedRows>,
    file: &Path,
) -> Result<()> {
    let line = match outcome {
        TaskLockOutcome::Ran(rows) => render_done(file, *rows),
        TaskLockOutcome::AlreadyRunning => SKIPPED.to_owned(),
    };
    out.write_all(line.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|error| {
            let left = match outcome {
                TaskLockOutcome::Ran(_) => format!(
                    "The export itself is complete: {:?} holds private content, so remove it after \
                     use.",
                    file.to_string_lossy()
                ),
                TaskLockOutcome::AlreadyRunning => {
                    "Another run of this task holds its lock, so this one exported nothing."
                        .to_owned()
                }
            };
            Error::Message(format!(
                "{TASK_NAME}: the last line could not be written to stdout ({error}). {left}"
            ))
        })
}

/// One export, as [`ExportRichTextBodies`] runs it under its lock (the
/// module documentation).
///
/// - `db`: the application's pool; every read is in one transaction of its
///   own ([`snapshot`]).
/// - `dir`: the directory of the export, absolute and plain, as
///   `ExportOptions::from_arguments` checked it.
/// - `media_root`: `settings.media.root`, which `dir` must lie outside.
/// - `batches`: the bound on one read ([`ReadBatches::TASK`] for the task).
///
/// Returns how many rows the file holds.
///
/// # Errors
///
/// Before anything is read, a directory inside the media root, not a
/// directory, not empty, or that cannot be created or listed, each naming
/// the argument `dir`. Then a failed query and a file that cannot be
/// written: what was written is removed, so the directory is empty again. If
/// it cannot be removed, the error says that too, because it holds bodies.
pub async fn export(
    db: &DatabaseConnection,
    dir: &Path,
    media_root: &Path,
    batches: ReadBatches,
) -> Result<ExportedRows> {
    prepare_dir(dir, media_root).await?;
    let written = write_bodies(db, dir, batches).await;
    let Err(error) = &written else {
        return written;
    };
    let dir = dir.to_path_buf();
    match blocking(move || remove_files(&dir)).await {
        Ok(()) => written,
        Err(left) => Err(Error::Message(format!("{error}; {left}"))),
    }
}

/// Opens the transaction that the whole export reads in: `REPEATABLE READ`,
/// so that every batch sees the rows as they were at its first query, and
/// `READ ONLY`, so that PostgreSQL refuses any write in it.
///
/// - `db`: the application's pool.
///
/// # Errors
///
/// A database error.
pub async fn snapshot(db: &DatabaseConnection) -> Result<DatabaseTransaction> {
    Ok(db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?)
}

/// Checks the directory of the export and creates it when it is missing,
/// on a blocking thread.
///
/// - `dir`, `media_root`: as for [`export`].
///
/// # Errors
///
/// An [`Error::Message`] that names the argument `dir` and the path.
async fn prepare_dir(dir: &Path, media_root: &Path) -> Result<()> {
    let (dir, media_root) = (dir.to_path_buf(), media_root.to_path_buf());
    blocking(move || check_dir(&dir, &media_root)).await
}

/// [`prepare_dir`], blocking.
fn check_dir(dir: &Path, media_root: &Path) -> Result<()> {
    let refuse = |problem: String| {
        Error::Message(format!(
            "Refusing to run task `{TASK_NAME}`: the argument `dir` is {:?}, {problem}. Nothing \
             was read or written.",
            dir.to_string_lossy()
        ))
    };
    // Before anything is created, so that no part of the path appears below
    // the published root.
    let (resolved_dir, resolved_root) =
        private_dir::resolve_beside_media_root(dir, media_root).map_err(refuse)?;
    check_dir_outside_media_root(&resolved_dir, &resolved_root)
        .map_err(|refusal| Error::Message(refusal.to_string()))?;
    private_dir::create_or_check_empty(dir).map_err(refuse)
}

/// Writes every row and the last line to the temporary name, and gives the
/// file its name.
///
/// - `db`, `batches`: as for [`export`].
/// - `dir`: the directory, which exists and is empty.
///
/// # Errors
///
/// A failed query or file operation; the caller removes the file, which may
/// have its name already ([`finish`]).
async fn write_bodies(
    db: &DatabaseConnection,
    dir: &Path,
    batches: ReadBatches,
) -> Result<ExportedRows> {
    let unfinished = dir.join(UNFINISHED_FILE);
    let mut file =
        blocking(move || private_dir::create_file(&unfinished).map_err(|error| file_error(&error)))
            .await?;
    let mut rows = ExportedRows::default();
    let txn = snapshot(db).await?;
    for entity in ContentEntity::ALL {
        let mut after = i64::MIN;
        loop {
            let batch = read_batch_of_every_row(&txn, entity, after, batches).await?;
            let Some(last) = batch.last() else {
                break;
            };
            after = last.id;
            for _ in &batch {
                rows.count(entity);
            }
            file = blocking(move || write_batch(file, entity, &batch)).await?;
        }
    }
    // Nothing to keep: ending it frees the connection at once.
    txn.rollback().await?;
    let dir = dir.to_path_buf();
    blocking(move || finish(file, &dir, rows)).await?;
    Ok(rows)
}

/// Writes the lines of one batch and returns the file for the next one.
///
/// - `file`: the unfinished file, at its end.
/// - `entity`: the table of the rows.
/// - `batch`: the rows as read.
///
/// # Errors
///
/// A line that cannot be made or written.
fn write_batch(mut file: File, entity: ContentEntity, batch: &[StoredRow]) -> Result<File> {
    let mut lines = Vec::new();
    for row in batch {
        push_row_line(
            &mut lines,
            &ExportedRow {
                resource: entity.as_str(),
                id: row.id,
                policy: row.content_policy.as_deref(),
                body: row.content.as_deref(),
            },
        )
        .map_err(|error| file_error(&error.into()))?;
    }
    file.write_all(&lines).map_err(|error| file_error(&error))?;
    Ok(file)
}

/// Ends the file with the line that counts its rows, syncs it to disk and
/// gives it its name, so that a file of that name is whole, also after a
/// crash.
///
/// - `file`: the unfinished file with every row.
/// - `dir`: its directory.
/// - `rows`: the number of its rows.
///
/// # Errors
///
/// A line that cannot be made or written, and a sync or rename that fails.
/// The sync of the directory comes after the rename, so a file of either name
/// may be left.
fn finish(mut file: File, dir: &Path, rows: ExportedRows) -> Result<()> {
    let mut line = Vec::new();
    push_end_line(&mut line, rows).map_err(|error| file_error(&error.into()))?;
    file.write_all(&line)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(dir.join(UNFINISHED_FILE), dir.join(BODIES_FILE)))
        // The directory too, so that the new name outlives a crash.
        .and_then(|()| File::open(dir)?.sync_all())
        .map_err(|error| file_error(&error))
}

/// Removes what a failed run wrote: its file under the unfinished and under
/// the final name, whichever is there. The directory was empty when the run
/// began, so neither is another run's.
///
/// - `dir`: the directory of the export.
///
/// # Errors
///
/// An [`Error::Message`] that names the file that is still there, which holds
/// bodies.
fn remove_files(dir: &Path) -> Result<()> {
    for name in [UNFINISHED_FILE, BODIES_FILE] {
        let path = dir.join(name);
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(Error::Message(format!(
                    "what it wrote is still in {:?}, because it could not be removed ({error}); \
                     it holds private content, so remove the directory",
                    path.to_string_lossy()
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The error of a file operation, with what the run leaves behind. The
/// operating system's text names no content.
fn file_error(error: &io::Error) -> Error {
    Error::Message(format!(
        "{TASK_NAME}: the export could not be written ({error}); nothing was exported"
    ))
}

/// Runs file-system work on tokio's blocking pool, which the task awaits.
///
/// - `work`: the work.
///
/// # Errors
///
/// The work's own error, and an [`Error::Message`] when it panicked. The
/// panic's own text is left out: it could quote what the work held.
async fn blocking<T, F>(work: F) -> Result<T>
where
    F: FnOnce() -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(work).await.map_err(|_| {
        Error::Message(format!(
            "{TASK_NAME}: the file-system work did not finish; nothing was exported"
        ))
    })?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An output that takes nothing, as a closed pipe.
    struct Closed;

    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_last_line_that_cannot_be_written_says_what_the_run_left() {
        let file = Path::new("/data/corpus/bodies.jsonl");
        for (outcome, line, left) in [
            (
                TaskLockOutcome::Ran(ExportedRows { posts: 2, pages: 1 }),
                render_done(file, ExportedRows { posts: 2, pages: 1 }),
                "The export itself is complete: \"/data/corpus/bodies.jsonl\" holds private \
                 content, so remove it after use.",
            ),
            (
                TaskLockOutcome::AlreadyRunning,
                SKIPPED.to_owned(),
                "Another run of this task holds its lock, so this one exported nothing.",
            ),
        ] {
            let mut buffer = Vec::new();
            report(&mut buffer, &outcome, file).expect("a buffer takes it");
            assert_eq!(buffer, line.as_bytes());
            let error = report(&mut Closed, &outcome, file)
                .expect_err("a closed pipe")
                .to_string();
            assert!(
                error.contains("the last line could not be written to stdout"),
                "{error}"
            );
            assert!(error.ends_with(left), "{error}");
        }
    }
}
