//! `seed_release1`: puts what the public site has in its code today into the
//! release-1 tables, once, right after the cut-over import: the partner
//! banners with their pictures, the site settings and one Diáktoll issue (ADR
//! 0019 §5, ADR 0142; data-migration.md §13 item 7, cutover.md P14).
//!
//! ```sh
//! backend3-cli task seed_release1 report:<the import's report directory>
//! ```
//!
//! An operator or the nightly rehearsal runs it by hand (`oc exec`) in a
//! backend3 pod, which mounts the uploads volume. It is in every build: it has
//! nothing of MySQL. The PR that removes the importer removes it too
//! (data-migration.md §13 item 9). What it writes is in the reviewed files of
//! `data/seed/release1/`; `domain::release1_seed` reads them, says when the task
//! may run and tells its rows from an editor's. This module does the rest, in
//! this order:
//!
//! 1. The arguments, before the task lock.
//! 2. Whether the import has run, in the transaction that everything below
//!    shares; then the seed file with its pictures, and the report directory,
//!    which has to be the one of the import's `apply` run
//!    ([`Report::prepare`]).
//! 3. What the release-1 tables hold, with every other writer kept out of them
//!    until the end; whether each picture's place is free or has that picture;
//!    and whether the library has the issue's PDF, by the check of an editor's
//!    save (`diaktoll_issues::check_pdf_file`). **Until here nothing is
//!    written**, so every refusal leaves everything as it was.
//! 4. The pictures that are missing, each flushed to the disk.
//! 5. The rows, through the models of an editor's save, by
//!    [`Actor::Import`]: an `import` revision each, and one `import` entry per
//!    table. Then the tables are read again, and only if they now hold exactly
//!    the seed, as a second run would find it, does the transaction commit.
//! 6. The report, after the commit. So a directory with a
//!    [`release1_seed::REPORT_FILE`] says that the rows are committed.
//!
//! # Run it again
//!
//! A second run over the untouched result writes nothing: no row, no
//! revision, no entry and no file. A run that did not end well is mended by the
//! next one, whatever stopped it:
//!
//! - **Stopped in step 4 or 5**, by an error or because the process was killed:
//!   the database rolls back every row. Pictures that are in place stay
//!   there: no row names them, and the media library shows them as ordinary
//!   files. The next run finds them with the same bytes and writes the rest.
//!   The rows come after them for that reason: no committed row ever names a
//!   picture that is not there.
//! - **A commit whose answer is lost** leaves either all rows or none, and the
//!   run cannot tell which. The next run can: it writes them, or finds them.
//! - **Stopped in step 6**: the next run finds the rows and writes the report,
//!   which has the same bytes whichever run writes it.
//!
//! A picture that is gone while the rows are untouched, as after a restore of an
//! older copy of the uploads, comes back in the same way.
//!
//! A run that finds the task lock held prints one line, writes no report and
//! exits with 0, as every task but one does (ADR 0016 §4). So a script that has
//! to know whether the seed is in place looks for the report too, not only at
//! the exit code.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read as _, Write},
    os::unix::fs::OpenOptionsExt as _,
    path::{Path, PathBuf},
};

use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DatabaseTransaction, EntityTrait, PaginatorTrait, QueryOrder};

use crate::{
    domain::{
        activity::{Action, Actor},
        import_mysql::{report::SUMMARY_FILE, resolutions::FileDigest, target::lock_statement},
        input::FieldRule,
        media_paths::UploadsPath,
        release1_seed::{
            self, ComparedRow, Found, MAX_PICTURE_BYTES, MAX_SEED_BYTES, NOTICES, PICTURE_FOLDER,
            Plan, REPORT_FILE, Rows, SEED_FILE, SEEDED_TABLES, SKIPPED_RUN, Seed, SeedOptions,
            TASK_NAME, check_import_report, check_imported, check_report_outside_media_root,
            entry_details, import_tables, plan,
        },
        site_settings::NEVER_SAVED_VERSION,
        stale_save::BasedOn,
    },
    models::{
        activity_log::{self, EntityRef},
        banners, diaktoll_issues,
        media_library::shipped::{self, ShippedImage},
        notices, revisions, site_settings,
        task_lock::{TaskLockOutcome, with_task_lock},
    },
    settings::{ImageOptimisationSettings, MediaSettings, Settings},
};

/// Whose saves these are: the importer's. The seed is the last step of the
/// import, and the history shows it as one (ADR 0142).
const ACTOR: Actor = Actor::Import;

/// How long the task waits for the lock on the tables, which an open save in
/// the admin can hold. In the cut-over nobody is signed in yet.
const LOCK_TIMEOUT: &str = "SET LOCAL lock_timeout = '10s'";

/// The mode of the report: for the task's own user only, like the import's.
const REPORT_MODE: u32 = 0o600;

/// The task: `backend3-cli task seed_release1`.
pub struct SeedRelease1;

#[async_trait]
impl Task for SeedRelease1 {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail:
                "Writes the release-1 seed after the cut-over import: the partner banners, the \
                     site settings and one Diáktoll issue; report:<the import's report directory> \
                     [seed:<directory>]; a second run writes nothing, and one over an editor's \
                     work is refused (ADR 0142)"
                    .to_owned(),
        }
    }

    /// Checks the arguments, then runs [`seed`] under the task lock and prints
    /// what it did to stdout.
    ///
    /// - `ctx`: the application context: the database and the settings.
    /// - `vars`: the `key:value` arguments, both as Loco reads them
    ///   (`Vars::cli`) and as they were given (`Vars::args`), from which an
    ///   argument given twice is told.
    ///
    /// # Errors
    ///
    /// Every refusal of [`SeedOptions::from_arguments`], before the lock and
    /// before any query; settings that do not read; the errors of
    /// [`with_task_lock`] and [`seed`]; and a stdout that takes no line. A run
    /// that finds the lock held returns `Ok(())` and writes nothing.
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let options = SeedOptions::from_arguments(&vars.cli, vars.args()).map_err(Error::msg)?;
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        let outcome = with_task_lock(&ctx.db, &self.task().name, || async {
            seed(
                &ctx.db,
                &settings.media,
                &settings.image_optimisation,
                &options,
            )
            .await
        })
        .await?;
        let line = match outcome {
            TaskLockOutcome::Ran(line) => line,
            TaskLockOutcome::AlreadyRunning => SKIPPED_RUN.to_owned(),
        };
        let mut out = io::stdout();
        out.write_all(line.as_bytes())
            .and_then(|()| out.flush())
            .map_err(|error| {
                Error::Message(format!(
                    "{TASK_NAME}: stdout did not take the last line ({error}), which was: {line}"
                ))
            })
    }
}

/// Runs the seed (the module documentation, steps 2 to 6) and returns the line
/// for the operator.
///
/// - `db`: the application's pool.
/// - `media`: the media settings: the library of `root` gets the pictures.
/// - `images`: the image settings, for the checks of every image upload.
/// - `options`: the run's checked arguments.
///
/// # Errors
///
/// A seed file, a picture or a report directory that is not in order, and
/// every refusal of [`release1_seed::check_imported`] and
/// [`release1_seed::plan`], with nothing written; a failure of the later
/// steps, whose message says what is there; and a commit that was not
/// confirmed. After each, run the task again once the cause is mended.
pub async fn seed(
    db: &DatabaseConnection,
    media: &MediaSettings,
    images: &ImageOptimisationSettings,
    options: &SeedOptions,
) -> Result<String> {
    // `READ COMMITTED`: a row that another session commits while the lock
    // below waits for it has to be seen, and the settings' save asks for it.
    let txn = site_settings::begin_save(db).await?;
    let done = match write(&txn, media, images, options).await {
        Ok(done) => done,
        Err(error) => {
            roll_back(txn).await;
            return Err(error);
        }
    };
    txn.commit().await.map_err(|error| {
        Error::Message(format!(
            "{TASK_NAME}: the commit was not confirmed ({error}), so the rows may or may not be \
             there: the database may have committed them before the connection broke. Run the task \
             again: it finds them, or writes them."
        ))
    })?;
    done.report.write()?;
    let what = match done.plan {
        Plan::Write => "wrote the release-1 seed",
        Plan::Nothing => "the release-1 seed is there unchanged, so no row was written",
    };
    tracing::info!(
        task = TASK_NAME,
        wrote_rows = done.plan == Plan::Write,
        pictures = done.pictures,
        "the release-1 seed is in place"
    );
    Ok(format!(
        "{TASK_NAME}: {what} ({}; pictures stored by this run: {}). Report: {}\n",
        done.rows,
        done.pictures,
        done.report.path.display()
    ))
}

/// Rolls back the transaction of a run that is refused or failed.
///
/// - `txn`: the transaction.
///
/// A rollback that fails is logged and not returned: the error to fix is the
/// run's, and PostgreSQL ends the transaction with its connection too.
async fn roll_back(txn: DatabaseTransaction) {
    if let Err(rollback) = txn.rollback().await {
        tracing::error!(
            task = TASK_NAME,
            %rollback,
            "the run's transaction could not be rolled back"
        );
    }
}

/// What a run did.
struct Done {
    /// Whether it wrote the rows.
    plan: Plan,
    /// How many pictures it stored.
    pictures: usize,
    /// How many rows of the seed each table holds, for the operator's line.
    rows: String,
    /// The report to write after the commit.
    report: Report,
}

/// Steps 2 to 5 of the module documentation, in the run's transaction.
///
/// - `txn`: the transaction, under `READ COMMITTED`; the caller commits it, or
///   rolls it back on any error.
/// - `media`, `images`, `options`: as for [`seed`].
///
/// # Errors
///
/// Those of [`seed`] up to the commit.
async fn write(
    txn: &DatabaseTransaction,
    media: &MediaSettings,
    images: &ImageOptimisationSettings,
    options: &SeedOptions,
) -> Result<Done> {
    let required: Vec<&str> = import_tables().collect();
    check_imported(&activity_log::imported_tables(txn, &required).await?).map_err(Error::msg)?;

    let shipment = Shipment::read(&options.seed)?;
    let seed = &shipment.seed;
    let report = Report::prepare(&options.report, &media.root, seed.report(shipment.digest))?;

    lock_tables(txn).await?;
    let plan = state(txn, seed).await?;
    for picture in &shipment.pictures {
        shipped::is_stored(media, picture)
            .await
            .map_err(|error| Error::Message(refused(&error)))?;
    }
    check_pdf(media, seed).await?;

    // Everything is as it has to be: from here on the run writes.
    let mut stored = 0;
    for picture in &shipment.pictures {
        let new = shipped::store_if_absent(media, images, picture)
            .await
            .map_err(|error| failed(&error))?;
        stored += usize::from(new);
    }
    if plan == Plan::Write {
        write_rows(txn, seed, shipment.digest)
            .await
            .map_err(|error| failed(&error))?;
        if state(txn, seed).await.map_err(|error| failed(&error))? != Plan::Nothing {
            return Err(failed(&"the tables do not hold the seed that was written"));
        }
    }
    let mut rows: Vec<String> = seed
        .row_counts()
        .iter()
        .map(|(table, rows)| format!("{table} {rows}"))
        .collect();
    rows.push(format!("{NOTICES} 0"));
    Ok(Done {
        plan,
        pictures: stored,
        rows: rows.join(", "),
        report,
    })
}

/// The message of a refusal before anything was written.
///
/// - `reason`: what is in the way, as a sentence.
fn refused(reason: &impl std::fmt::Display) -> String {
    format!("Refusing to run {TASK_NAME}: {reason}. Nothing was written.")
}

/// The error of a run that failed after its checks, when pictures may be in
/// place already.
///
/// - `reason`: what failed.
fn failed(reason: &impl std::fmt::Display) -> Error {
    Error::Message(format!(
        "{TASK_NAME} failed, and its one transaction was rolled back, so no row was written: \
         {reason}. A picture that it stored may be in the media library's {PICTURE_FOLDER}, where \
         no row names it. Run the task again once the cause is mended: it takes the picture as it \
         is and writes the rest."
    ))
}

/// Holds the release-1 tables against every other writer until the transaction
/// ends. Others can still read them.
///
/// - `txn`: the run's transaction.
///
/// An editor's save has written its row and its entry or neither by the time
/// that the lock is there, so [`state`] never sees one without the other.
///
/// # Errors
///
/// [`Error::Message`] when another session keeps one of the tables for the
/// whole [`LOCK_TIMEOUT`], or a table is missing.
async fn lock_tables(txn: &DatabaseTransaction) -> Result<()> {
    let [banners, settings, issues] = SEEDED_TABLES;
    txn.execute_unprepared(LOCK_TIMEOUT).await?;
    if let Some(statement) = lock_statement(&[banners, settings, issues, NOTICES]) {
        txn.execute_unprepared(&statement).await.map_err(|error| {
            Error::Message(refused(&format!(
                "the release-1 tables could not be locked ({error}); somebody is saving in the \
                 admin, or the database is not migrated"
            )))
        })?;
    }
    Ok(())
}

/// What the run has to write, from what the locked tables hold.
///
/// - `txn`: the run's transaction, after [`lock_tables`].
/// - `seed`: the seed to compare with.
///
/// # Errors
///
/// Every refusal of [`release1_seed::plan`], a stored row that cannot be read,
/// and a failed query.
async fn state(txn: &DatabaseTransaction, seed: &Seed) -> Result<Plan> {
    // Every row, the trashed ones included, which is why no finder of live
    // rows is used here.
    let banners = banners::Entity::find()
        .order_by_asc(banners::Column::Position)
        .order_by_asc(banners::Column::Id)
        .all(txn)
        .await?
        .iter()
        .map(|banner| ComparedRow {
            trashed: banner.deleted_at.is_some(),
            fields: banner.revision_snapshot(),
        })
        .collect::<Vec<_>>();
    let settings = site_settings::Entity::find()
        .all(txn)
        .await?
        .iter()
        .map(|record| {
            Ok(ComparedRow {
                trashed: false,
                fields: record.revision_snapshot()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let issues = diaktoll_issues::Entity::find()
        .all(txn)
        .await?
        .iter()
        .map(|issue| {
            Ok(ComparedRow {
                trashed: issue.deleted_at.is_some(),
                fields: issue.revision_snapshot()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let notice_exists = notices::Entity::find().count(txn).await? > 0;

    let rows = [
        Rows::of(&banners, &seed.banner_rows()),
        Rows::of(&settings, &seed.settings_rows()),
        Rows::of(&issues, &seed.issue_rows()),
    ];
    let entries = activity_log::imported_tables(txn, &SEEDED_TABLES).await?;
    let mut found = SEEDED_TABLES.map(|table| Found {
        table,
        rows: Rows::None,
        entries: 0,
        seed_entry: entries.contains(table),
    });
    for (found, rows) in found.iter_mut().zip(rows) {
        found.rows = rows;
        found.entries = activity_log::count_about(txn, found.table).await?;
    }
    plan(&found, notice_exists).map_err(Error::msg)
}

/// Asks the media library for the issue's PDF, with the check that an editor's
/// save makes, and says which path is wrong.
///
/// - `media`: the media settings; `root` is used.
/// - `seed`: the seed.
///
/// # Errors
///
/// [`Error::Message`] with the path when the library has no file there or its
/// content is no PDF, and with the library's own error when it cannot be read.
async fn check_pdf(media: &MediaSettings, seed: &Seed) -> Result<()> {
    let Err(error) = diaktoll_issues::check_pdf_file(media, &seed.diaktoll).await else {
        return Ok(());
    };
    let pdf = seed.diaktoll.pdf();
    let reason = match revisions::refused_field(&error).map(|refusal| refusal.rule) {
        Some(FieldRule::MissingLibraryFile) => format!(
            "the media library has no file {pdf}, the Diáktoll issue's PDF ({error}). The uploads \
             of the old site have it: check that settings.media.root is that volume"
        ),
        _ => format!("the Diáktoll issue's PDF {pdf} cannot be used ({error})"),
    };
    Err(Error::Message(refused(&reason)))
}

/// Writes the seed's rows with their `import` revisions, and the one `import`
/// entry of each table.
///
/// - `txn`: the run's transaction.
/// - `seed`: the seed.
/// - `digest`: the digest of its file, for the entries.
///
/// # Errors
///
/// Every error of the models and of the activity log.
async fn write_rows(txn: &DatabaseTransaction, seed: &Seed, digest: FileDigest) -> Result<()> {
    for banner in &seed.banners {
        banners::Model::create(txn, ACTOR, &banner.input, None).await?;
    }
    let first_save = BasedOn::new(NEVER_SAVED_VERSION, false);
    site_settings::Model::save(txn, ACTOR, &seed.site_settings, first_save, None, None).await?;
    diaktoll_issues::Model::create(txn, ACTOR, &seed.diaktoll, None).await?;
    for (table, rows) in seed.row_counts() {
        let entry = activity_log::Entry {
            entity: Some(EntityRef::table(table)),
            details: Some(entry_details(digest, rows)),
            ..activity_log::Entry::new(Action::Import)
        };
        activity_log::record(txn, ACTOR, entry).await?;
    }
    Ok(())
}

/// The seed file and its pictures, read and checked.
struct Shipment {
    /// The seed.
    seed: Seed,
    /// The digest of its file, for the activity entries and the report.
    digest: FileDigest,
    /// The pictures of the banners, in their order, with their places in the
    /// library.
    pictures: Vec<ShippedImage>,
}

impl Shipment {
    /// Reads the seed file and every picture that it names, and checks both.
    ///
    /// - `directory`: the directory that holds them.
    ///
    /// # Errors
    ///
    /// [`Error::Message`] with the file and the reason: it cannot be read, is
    /// larger than its limit, breaks a rule of the seed file, or is not the
    /// picture that the seed file means.
    fn read(directory: &Path) -> Result<Self> {
        let path = directory.join(SEED_FILE);
        let bytes = read_limited(&path, MAX_SEED_BYTES)?;
        let refuse = |path: &Path, reason: &dyn std::fmt::Display| {
            Error::Message(refused(&format!("the file {}: {reason}", path.display())))
        };
        let text = str::from_utf8(&bytes).map_err(|error| refuse(&path, &error))?;
        let seed = release1_seed::parse(text).map_err(|error| refuse(&path, &error))?;
        let folder = UploadsPath::parse(PICTURE_FOLDER).map_err(Error::msg)?;
        let mut pictures = Vec::with_capacity(seed.banners.len());
        for banner in &seed.banners {
            let picture = &banner.picture;
            let path = directory.join(picture.name.as_str());
            let bytes = read_limited(&path, MAX_PICTURE_BYTES)?;
            picture
                .check_bytes(&bytes)
                .map_err(|error| refuse(&path, &error))?;
            pictures.push(ShippedImage::new(
                folder.clone(),
                picture.name.clone(),
                bytes,
            ));
        }
        Ok(Self {
            digest: FileDigest::of(&bytes),
            seed,
            pictures,
        })
    }
}

/// The content of the file at `path`, at most `limit` bytes.
///
/// - `path`: the file.
/// - `limit`: the most bytes that it may have; one more is never read.
///
/// # Errors
///
/// [`Error::Message`] with the path when it cannot be read or is larger.
fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let refuse = |reason: String| {
        Error::Message(refused(&format!(
            "the file {} {reason}; the argument `{}` names the directory of the seed files, by \
             default {}",
            path.display(),
            release1_seed::SEED,
            release1_seed::DEFAULT_SEED_DIR
        )))
    };
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|error| refuse(format!("cannot be read ({error})")))?;
    if u64::try_from(bytes.len()).map_or(true, |length| length > limit) {
        return Err(refuse(format!("is larger than {limit} bytes")));
    }
    Ok(bytes)
}

/// The run's report, whose content is known before the run writes anything
/// ([`Seed::report`]).
struct Report {
    /// The file.
    path: PathBuf,
    /// Its content.
    text: String,
    /// Whether an earlier run has written it already.
    written: bool,
}

impl Report {
    /// Checks the place of the report, without writing.
    ///
    /// - `directory`: the argument `report`: the directory with the report of
    ///   the import's `apply` run, of which only the [`SUMMARY_FILE`] is read
    ///   ([`check_import_report`]).
    /// - `media_root`: `settings.media.root`, which it must be outside of.
    /// - `text`: the report.
    ///
    /// # Errors
    ///
    /// [`Error::Message`] when either directory is not there, the report's is
    /// inside the media root or does not have the import's report, such as the
    /// dry run's, and when the file is there with another content: no report
    /// overwrites one, and that one belongs to another seed.
    fn prepare(directory: &Path, media_root: &Path, text: String) -> Result<Self> {
        let resolved = |what: &str, path: &Path| {
            fs::canonicalize(path)
                .and_then(|resolved| fs::read_dir(&resolved).map(|_| resolved))
                .map_err(|error| {
                    Error::Message(refused(&format!(
                        "{what} is {}, which is no directory that can be read ({error})",
                        path.display()
                    )))
                })
        };
        let directory = resolved("the argument `report`", directory)?;
        let root = resolved("settings.media.root", media_root)?;
        check_report_outside_media_root(&directory, &root).map_err(Error::msg)?;
        let summary = directory.join(SUMMARY_FILE);
        // The import writes this file last, so without it there is no report
        // of a run that ended.
        fs::read(&summary)
            .map_err(|error| format!("cannot be read ({error})"))
            .and_then(|bytes| check_import_report(&bytes).map_err(|error| error.to_string()))
            .map_err(|reason| {
                Error::Message(refused(&format!(
                    "{} {reason}; the argument `report` is the report directory of the import's \
                     `mode:apply` run, which this run completes",
                    summary.display()
                )))
            })?;
        let path = directory.join(REPORT_FILE);
        let written = match fs::read(&path) {
            Ok(found) if found == text.as_bytes() => true,
            Ok(_) => {
                return Err(Error::Message(refused(&format!(
                    "{} is the report of another seed; give the report directory of the import \
                     that this run completes",
                    path.display()
                ))));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => {
                return Err(Error::Message(refused(&format!(
                    "{} cannot be read ({error})",
                    path.display()
                ))));
            }
        };
        Ok(Self {
            path,
            text,
            written,
        })
    }

    /// Writes the report unless an earlier run has. It gets its name only when
    /// it is whole and on the disk, so a run that is cut off leaves no part of
    /// one.
    ///
    /// # Errors
    ///
    /// [`Error::Message`], which says that the rows are committed.
    fn write(&self) -> Result<()> {
        if self.written {
            return Ok(());
        }
        let unfinished = self.path.with_extension("json.part");
        // Left by a run that was cut off. The task lock keeps others away.
        let removed = match fs::remove_file(&unfinished) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
        removed
            .and_then(|()| {
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(REPORT_MODE)
                    .open(&unfinished)
            })
            .and_then(|mut file| {
                file.write_all(self.text.as_bytes())?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&unfinished, &self.path))
            .map_err(|error| {
                Error::Message(format!(
                    "{TASK_NAME}: the seed is committed, but its report {} could not be written \
                     ({error}). Run the task again once the cause is mended: it writes the report \
                     and nothing else.",
                    self.path.display()
                ))
            })
    }
}
