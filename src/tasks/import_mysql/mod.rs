//! The `import_mysql` task: the legacy import of ADR 0017, specified by
//! docs/design/data-migration.md.
//!
//! ```sh
//! backend3-cli task import_mysql mode:dry-run snapshot_at:2026-10-23T17:01:02Z \
//!   resolutions:data/import/resolutions.toml storage_root:<dir> report:<empty dir>
//! ```
//!
//! This module is the only code of the import that touches `AppContext`
//! (ADR 0008 rules 2 and 3, data-migration.md §4.1). [`ImportMysql::run`]
//! takes the run apart in this order, and refuses with a message that names
//! what to fix at the first problem:
//!
//! 1. reads the start of the run from the app clock (ADR 0010 point 7);
//! 2. parses and validates the arguments into an [`ImportOptions`]
//!    (`domain::import_mysql::options`);
//! 3. reads the source setting, `settings.import.source_database_url`, and
//!    refuses an unset one (empty, or the placeholder `disabled`), one that
//!    is not a MySQL URL, and, in the `test`, `development` and `e2e`
//!    environments, one that is not local (the source guard of ADR 0024 §4,
//!    layer 3), naming the setting and never showing its value ([`source`]);
//! 4. checks the paths: the resolution file can be read, `storage_root` is a
//!    directory, and `report` is an empty directory outside `storage_root`
//!    ([`paths`]);
//! 5. reads the resolution file (at most 1 MiB of UTF-8) and validates it,
//!    naming the entry and the field of every problem, and keeps the
//!    SHA-256 of the bytes it validated ([`resolutions`],
//!    `domain::import_mysql::resolutions`, data-migration.md §8.2);
//! 6. then, under the task lock (ADR 0016 §4; a run that finds the lock
//!    held exits 0 and writes nothing), builds the source pool, calls
//!    [`run`] with the source, the target and the options, reads the end of
//!    the run from the app clock and writes the report, also for a run that
//!    failed ([`report`]).
//!
//! [`run`] is where the import steps go, one slice at a time (ADR 0025
//! class d). It runs in one transaction on the target, which `apply`
//! commits and `dry-run` rolls back ([`target`]):
//!
//! 1. checks that the target's `roles` and its `user_permissions` CHECK
//!    agree with the code, which the import maps the legacy roles and
//!    grants onto ([`target::check_code_tables`]);
//! 2. refuses a target in which any table the import writes holds a row,
//!    naming the first ([`target::refuse_non_empty`]);
//! 3. reads the source in one locked session: the schema fingerprint,
//!    every table's `AUTO_INCREMENT` and the latest timestamp, which
//!    `snapshot_at` must not precede, and every row of the tables that the
//!    steps import ([`session`]);
//! 4. decodes the rows of every step, before any is written ([`row`]: a value
//!    that breaks a global rule of §5.3, a post's gallery of a shape that
//!    §6.1 does not know, a page that breaks an assertion of §6.10 about a
//!    column that the import drops, or a menu that breaks a rule of §6.11
//!    about its shape or, in `apply`, has an item that points at nothing,
//!    stops the run), and runs the table
//!    steps in the insert order of data-migration.md §4.3: the accounts
//!    with their roles and grants ([`accounts`], with V10, and V3 of the
//!    sequence of `roles`), the authors ([`authors`], after D2 has said
//!    which author each published post without one gets, because the generic
//!    one may have to be added), the labels ([`labels`], with D8's merge of
//!    duplicate names), the posts ([`posts`], with the gallery, date and
//!    preview-token rules of §6.1, after D1 and D5 resolve the dates that
//!    are one day early or the 1970 sentinel, and with the bodies
//!    normalised by the content write service, §7, which D4 and N7 judge,
//!    and their inline images written as files below `storage_root` before
//!    the first row of `posts`, [`bodies`], [`inline_images`]),
//!    the labels on the posts ([`post_labels`], re-pointed by D8), the
//!    dishes, canteen days and their dishes ([`canteen`], whose dates become
//!    Budapest midnights and whose audit values `canteen_audit_local_before`
//!    reads, with D7, the days with fewer than two dishes, listed and
//!    imported unchanged), the events ([`events`], whose Budapest wall times
//!    become instants by ADR 0010 point 6), the colleagues
//!    ([`colleagues`], whose photos V7 looks for), the pages ([`pages`],
//!    whose bodies go the way of the posts', with D10, the pages linked from
//!    nowhere, which the editors may import as hidden) and, last, the menu
//!    ([`menu_items`], in the order that the live site serves, which D9 pins
//!    for the items without a position and V9 checks). A step builds the
//!    target rows with pure functions and hands them to the shared [`writer`],
//!    which writes them with their revisions and activity entry, sets the
//!    sequence, runs the checks V1 to V4 (and V11 for the dishes, the canteen
//!    days, the events, the pages and the menu), and looks for the files that
//!    the rows name below `storage_root` (V7, [`files`]);
//! 5. concludes the run, last: a run that collected a defect problem, a row
//!    that a rule of the target refuses or a missing file fails here, naming
//!    every one (`ReportParts::conclude`). Only a dry run can collect the
//!    first two, because `apply` stops at the first (ADR 0047,
//!    data-migration.md §4.2, §11.1); a missing file fails both modes here
//!    (§10).
//!
//! Every table that the import writes has its step. Each brings the defect
//! rules of its tables, as the labels step brings D8, the posts step D1 to D5
//! and N7, the canteen step D6 and D7, the pages step D10 and, for its own
//! bodies, N7 again, and the menu step D9, and runs them through the run's one
//! `DefectDetector`, built from its mode and the validated resolution file
//! (`domain::import_mysql::defects`). The rows of a legacy table are read with
//! [`source::select_rows`] on the session's connection, the source query
//! layer (the menu's with [`source::select_rows_in_physical_order`], because
//! the order in which they are stored is imported too), which reads only the
//! tables of the source allow-list
//! (`domain::import_mysql::source_tables`; the newsletter is never read,
//! NWS-01). `tests/architecture.rs` fails when a file of this module other
//! than `source.rs` and `session.rs` builds or sends a statement to the
//! source or opens a connection to it.
//!
//! The whole module, and the MySQL driver, exist only with the default Cargo
//! feature `import-mysql` (data-migration.md §3.3).

pub mod accounts;
pub mod authors;
pub mod bodies;
pub mod canteen;
pub mod colleagues;
pub mod events;
pub mod expected_schema;
pub mod files;
pub mod inline_images;
pub mod labels;
pub mod menu_items;
pub mod pages;
mod paths;
pub mod post_labels;
pub mod posts;
mod read_back;
pub mod report;
pub mod resolutions;
pub mod row;
pub mod session;
pub mod source;
pub mod target;
pub mod writer;

use loco_rs::{
    Error, Result,
    app::AppContext,
    prelude::Uuid,
    task::{Task, TaskInfo, Vars},
};
use sea_orm::DatabaseConnection;
use sqlx::MySqlPool;

use self::{
    bodies::BodyImport, posts::PostReferences, resolutions::LoadedResolutions, writer::TableWriter,
};
use crate::{
    app,
    domain::import_mysql::{
        defects::DefectDetector,
        labels::PostLinks,
        options::{ImportOptions, format_instant},
        report::{ReportParts, TASK_NAME},
    },
    models::{content::ContentSanitising, posts::new_preview_token, task_lock::with_task_lock},
    settings::Settings,
};

/// The `import_mysql` task.
pub struct ImportMysql;

#[async_trait::async_trait]
impl Task for ImportMysql {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Import the legacy MySQL data (data-migration.md): mode:dry-run (the \
                     default) rolls back, mode:apply commits; needs snapshot_at, storage_root \
                     and report"
                .to_owned(),
        }
    }

    /// Runs the import as the module documentation describes.
    ///
    /// # Errors
    ///
    /// A refused argument, an unset or unusable source setting, a path that
    /// fails its check, a resolution file that fails validation, a failed
    /// step of the import or a report that cannot be written. Every message
    /// names what to fix and never shows the source URL. These checks, the
    /// resolution file's included, run before the task lock, so a run that
    /// finds the lock held still fails on them; the held lock itself is not
    /// an error.
    async fn run(&self, ctx: &AppContext, vars: &Vars) -> Result<()> {
        let clock = app::clock(ctx)?;
        let started_at = clock.now();
        // `vars.args()` keeps every argument as it was typed, so a key given
        // twice is refused rather than read as its last value.
        let options = ImportOptions::from_arguments(&vars.cli, vars.args(), started_at)
            .map_err(Error::msg)?;
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        let source_options = source::connect_options(
            &settings.import.source_database_url,
            &ctx.environment.to_string(),
        )?;
        paths::check(&options)?;
        // The service that every admin save uses, with the deployment's
        // sanitiser and MAC key, so that an imported body is stored and
        // served as a saved one is (ADR 0013 §6).
        let content = ctx.shared_store.get::<ContentSanitising>().ok_or_else(|| {
            Error::string(
                "the content write service is missing from the shared store; App::after_context \
                 registers it",
            )
        })?;
        // Validated before the lock and before the source is read
        // (data-migration.md §4.3), so a broken list fails the nightly at
        // once, even while another run holds the lock. The defect detectors
        // of the steps take their entries from it, and the activity entries
        // its digest.
        let loaded = resolutions::load(&options.resolutions)?;

        with_task_lock(&ctx.db, &self.task().name, || async {
            tracing::info!(
                task = TASK_NAME,
                mode = options.mode.as_str(),
                snapshot_at = %format_instant(options.snapshot_at),
                report = %options.report.display(),
                resolution_entries = loaded.file.entry_count(),
                resolutions_signed_off = %loaded
                    .file
                    .signed_off
                    .map_or_else(|| "no".to_owned(), |date| date.to_string()),
                resolutions_sha256 = %loaded.digest,
                "the import run starts"
            );
            let source_db = source::pool(source_options);
            let mut parts = ReportParts::default();
            let result = run(&source_db, &ctx.db, &options, &loaded, &content, &mut parts).await;
            source_db.close().await;
            // The end is read after the source is closed, so the run time
            // covers the whole run; `finish` writes the report, also for a
            // failed run, and returns the run's own error first.
            report::finish(&options, started_at, clock.now(), parts, result)
        })
        .await?;
        Ok(())
    }
}

/// Imports the legacy data from `source_db` into `target_db`
/// (data-migration.md §4.3).
///
/// - `source_db`: the pool of the legacy MySQL source: one connection,
///   opened on first use, for the one locked session that reads the source
///   (data-migration.md §3.3).
/// - `target_db`: backend3's own database, the application pool.
/// - `options`: the run's validated arguments.
/// - `resolutions`: the resolution file that [`ImportMysql::run`] validated
///   before the task lock, with its digest, which every activity entry of
///   the import records.
/// - `content`: the content write service, which normalises, sanitises and
///   tags every body (§7, ADR 0013 §6).
/// - `parts`: the report's parts, which each step fills as it ends, so the
///   report of a run that fails later still shows them.
///
/// Everything runs in one transaction on the target ([`target`]): the
/// checks of the code tables, the refusal of a target that holds data, the
/// source session ([`session::read`]), the table steps, and, last, the
/// conclusion of the run, which fails a dry run that collected a problem
/// (ADR 0047) and any run that misses a file (V7). `apply` commits it,
/// `dry-run` rolls it back, and a failed run always rolls back. Every step
/// runs its defect rules through the same [`DefectDetector`] and adds its
/// part of the report.
///
/// # Errors
///
/// The refusals of data-migration.md §4.2 that the steps make: a
/// `roles` table or a permission CHECK that differs from the code, a
/// target table that holds a row, a source whose schema differs from the
/// expected DDL, a `snapshot_at` earlier than the latest timestamp in the
/// source, a legacy value that breaks a global rule (§5.3), a page that breaks
/// an assertion of §6.10 about a column that the import drops, a menu that
/// breaks a rule of §6.11 about its shape or, in `apply`, has an item that
/// points at nothing (ADR 0139), legacy accounts, roles or permissions that
/// break a rule of §6.12-§6.15, a defect problem, N7's among them, or a row
/// that a rule of the target refuses (`apply`), an inline image whose path is
/// taken ([`inline_images`]), a failed check of §10, and the problems that the
/// run collected (`RunProblems`); and any failed exchange with either database.
pub async fn run(
    source_db: &MySqlPool,
    target_db: &DatabaseConnection,
    options: &ImportOptions,
    resolutions: &LoadedResolutions,
    content: &ContentSanitising,
    parts: &mut ReportParts,
) -> Result<()> {
    target::in_import_transaction(target_db, options.mode, async |txn| {
        target::check_code_tables(txn).await?;
        target::refuse_non_empty(txn).await?;
        let read = session::read(source_db, options).await?;
        // Reported before the rows are decoded, so that a run which a
        // legacy value stops still shows the source it read.
        parts.source = Some(read.facts.clone());
        let writer = TableWriter {
            txn,
            mode: options.mode,
            snapshot_at: options.snapshot_at,
            resolutions: resolutions.digest,
            source: &read.facts,
            storage_root: &options.storage_root,
        };
        let detector = DefectDetector::new(options.mode, &resolutions.file);
        // Decoded before the first table is written, so that a legacy value
        // which no mode can import stops the run at once.
        let legacy_accounts = accounts::decode(&read)?;
        let legacy_authors = authors::decode(&read)?;
        let legacy_labels = labels::decode(&read)?;
        let legacy_links = labels::decode_links(&read.post_labels)?;
        let legacy_posts = posts::decode(&read)?;
        let legacy_canteen = canteen::decode(&read)?;
        let legacy_events = events::decode(&read)?;
        let legacy_colleagues = colleagues::decode(&read)?;
        let legacy_pages = pages::decode(&read)?;
        let legacy_menu = menu_items::decode(&read, options.mode)?;
        // In the insert order of data-migration.md §4.3.
        accounts::import(&writer, &legacy_accounts, Uuid::new_v4, parts).await?;
        // D2, before the authors: a post may need the generic author.
        let chosen = posts::choose_authors(&detector, &legacy_posts.rows, parts)?;
        let needs_generic = chosen.needs_generic();
        let imported = authors::import(&writer, &legacy_authors, needs_generic, parts).await?;
        let post_authors = chosen.resolve(&imported);
        let merges = labels::import(&writer, &detector, &legacy_labels, parts).await?;
        // The labels of the posts after D8, for the snapshots of the posts
        // and for `post_labels` alike.
        let links = PostLinks::new(&legacy_links, &merges);
        // Boxed: the state of the bodies' normalisation is most of this
        // future, which every caller would otherwise hold on its stack.
        Box::pin(posts::import(
            &writer,
            &detector,
            &legacy_posts,
            PostReferences {
                links: &links,
                authors: &post_authors,
            },
            BodyImport { content, options },
            new_preview_token,
            parts,
        ))
        .await?;
        post_labels::import(&writer, &links, parts).await?;
        canteen::import(
            &writer,
            &detector,
            &legacy_canteen,
            options.canteen_audit_local_before,
            parts,
        )
        .await?;
        events::import(&writer, &legacy_events, parts).await?;
        colleagues::import(&writer, &legacy_colleagues, parts).await?;
        // Boxed for the same reason as the posts.
        Box::pin(pages::import(
            &writer,
            &detector,
            &legacy_pages,
            BodyImport { content, options },
            parts,
        ))
        .await?;
        // After the pages, which its items link to.
        menu_items::import(
            &writer,
            &detector,
            &legacy_menu,
            &legacy_pages.rows.pages,
            parts,
        )
        .await?;
        // Last, so that a dry run has gone through every step before it
        // fails on the problems it collected (`apply` stopped at the first),
        // and V7 over every table before a missing file fails either mode.
        parts.conclude().map_err(Error::msg)
    })
    .await
}
