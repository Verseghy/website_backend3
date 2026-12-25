//! V1 and V2 of every entity step of the `import_mysql` task compare the
//! target table with what the source session read of the step's legacy
//! table, never with what the step handed over (data-migration.md §10).
//!
//! Each test makes a legacy database of its own (`with_legacy_rows`), reads
//! it in the import's real locked session (`session::read`) and decodes the
//! step's rows with the step's own `decode`. Then it loses one decoded row
//! before the step runs: the seam that a step's mistake would open, a legacy
//! row that the step neither adds nor refuses nor drops. The step runs as the
//! task runs it, through the shared writer, in an import transaction of the
//! test's own database, and both checks fail, naming the row; the report
//! that the task writes names the checks. The same read without the loss
//! passes, with the deltas that §10 allows: a row that a rule of the target
//! refuses in a dry run, in every step, and D8's merge of two labels.
//!
//! These are the accounts' `users`, the authors, the labels, the posts, the
//! dishes, the canteen days, the events, the colleagues, the pages and the menu
//! items: every entity step of the import. The join tables' V1 counts the decoded
//! rows of the session's read (`writer::JoinTable::new`). Every name and address
//! is invented.

use std::{collections::BTreeSet, fs, num::NonZeroU32, path::Path};

use backend3::{
    controllers::admin::content_sanitising,
    domain::import_mysql::{
        defects::DefectDetector,
        labels::PostLinks,
        menu_items::{LegacyMenuItem, Menu},
        options::{CanteenAuditLocalBefore, ImportOptions, Mode},
        published_posts::PostAuthors,
        report::ReportParts,
        resolutions::{FileDigest, parse},
        tables::{CheckOutcome, TableReport},
    },
    models::posts::new_preview_token,
    tasks::import_mysql::{
        accounts, authors,
        bodies::BodyImport,
        canteen, colleagues, events, labels, menu_items, pages,
        posts::{self, PostReferences},
        report,
        session::{self, SourceRead},
        target::in_import_transaction,
        writer::TableWriter,
    },
};
use bcrypt::Version;
use loco_rs::{app::AppContext, prelude::Uuid};
use serde_json::Value;

use super::{import_mysql_source::task_pool, legacy_rows::with_legacy_rows};
use crate::support::{ScratchDir, with_app};

/// The resolution file of every run here: the empty list.
const RESOLUTIONS: &str = "version = 1\n";

/// An entity step of the import, with its target table.
#[derive(Debug, Clone, Copy)]
enum Step {
    Accounts,
    Authors,
    Labels,
    Posts,
    Dishes,
    CanteenDays,
    Events,
    Colleagues,
    Pages,
    MenuItems,
}

impl Step {
    /// The target table whose V1 and V2 the test watches.
    const fn table(self) -> &'static str {
        match self {
            Self::Accounts => "users",
            Self::Authors => "authors",
            Self::Labels => "labels",
            Self::Posts => "posts",
            Self::Dishes => "dishes",
            Self::CanteenDays => "canteen_days",
            Self::Events => "events",
            Self::Colleagues => "colleagues",
            Self::Pages => "pages",
            Self::MenuItems => "menu_items",
        }
    }
}

/// The options of a dry run whose `storage_root` and `report` are below
/// `root`. The source session reads only `snapshot_at` and the canteen cut-off.
fn options(root: &Path) -> ImportOptions {
    ImportOptions {
        mode: Mode::DryRun,
        snapshot_at: "2026-10-23T17:01:02Z".parse().expect("RFC 3339"),
        resolutions: root.join("resolutions.toml"),
        storage_root: root.join("storage"),
        report: root.join("report"),
        canteen_audit_local_before: CanteenAuditLocalBefore::default_cutoff(),
    }
}

/// Reads the legacy database at `url` in the import's locked source session,
/// as a run does.
async fn read_source(url: &str, options: &ImportOptions) -> SourceRead {
    let pool = task_pool(url);
    let read = session::read(&pool, options)
        .await
        .unwrap_or_else(|error| panic!("the session reads the source: {error}"));
    pool.close().await;
    read
}

/// What one run of a step left: its result and the report it wrote.
struct StepRun {
    error: Option<String>,
    table: TableReport,
    summary: Value,
}

/// Runs `step` in a dry run over `read`, after decoding its rows with the
/// step's own `decode` and losing the decoded row `lose`, if any, which the
/// step then never sees; then writes the run's report as the task does.
async fn run_step(ctx: &AppContext, read: &SourceRead, step: Step, lose: Option<u32>) -> StepRun {
    let scratch = ScratchDir::new("import-source-counts");
    fs::create_dir(scratch.path().join("storage")).expect("storage_root");
    fs::create_dir(scratch.path().join("report")).expect("report");
    let options = options(scratch.path());
    let file = parse(RESOLUTIONS).expect("the empty list");
    let detector = DefectDetector::new(Mode::DryRun, &file);
    let kept = |id: NonZeroU32| Some(id.get()) != lose;
    let content = content_sanitising(ctx).expect("App::after_context stores it");
    let bodies = BodyImport {
        content: &content,
        options: &options,
    };
    let mut parts = ReportParts::default();
    let result = in_import_transaction(&ctx.db, Mode::DryRun, async |txn| {
        let writer = TableWriter {
            txn,
            mode: Mode::DryRun,
            snapshot_at: options.snapshot_at,
            resolutions: FileDigest::of(RESOLUTIONS.as_bytes()),
            source: &read.facts,
            storage_root: &options.storage_root,
        };
        // The seam: the decoded rows lose one, the session's read keeps it.
        match step {
            Step::Accounts => {
                let mut source = accounts::decode(read)?;
                source.rows.users.retain(|user| kept(user.id));
                accounts::import(&writer, &source, Uuid::new_v4, &mut parts).await
            }
            Step::Authors => {
                let mut source = authors::decode(read)?;
                source.rows.retain(|author| kept(author.id));
                authors::import(&writer, &source, false, &mut parts)
                    .await
                    .map(|_| ())
            }
            Step::Labels => {
                let mut source = labels::decode(read)?;
                source.rows.labels.retain(|label| kept(label.id));
                labels::import(&writer, &detector, &source, &mut parts)
                    .await
                    .map(|_| ())
            }
            Step::Posts => {
                let mut source = posts::decode(read)?;
                source.rows.retain(|row| kept(row.post.id));
                let (links, no_authors) = (PostLinks::default(), PostAuthors::default());
                posts::import(
                    &writer,
                    &detector,
                    &source,
                    PostReferences {
                        links: &links,
                        authors: &no_authors,
                    },
                    bodies,
                    new_preview_token,
                    &mut parts,
                )
                .await
            }
            Step::Dishes => {
                let mut source = canteen::decode(read)?;
                source.dishes.rows.retain(|dish| kept(dish.id));
                let cutoff = options.canteen_audit_local_before;
                canteen::import(&writer, &detector, &source, cutoff, &mut parts).await
            }
            Step::CanteenDays => {
                let mut source = canteen::decode(read)?;
                source.days.rows.retain(|day| kept(day.id));
                let cutoff = options.canteen_audit_local_before;
                canteen::import(&writer, &detector, &source, cutoff, &mut parts).await
            }
            Step::Events => {
                let mut source = events::decode(read)?;
                source.rows.retain(|event| kept(event.id));
                events::import(&writer, &source, &mut parts).await
            }
            Step::Colleagues => {
                let mut source = colleagues::decode(read)?;
                source.rows.retain(|colleague| kept(colleague.id));
                colleagues::import(&writer, &source, &mut parts).await
            }
            Step::Pages => {
                let mut source = pages::decode(read)?;
                source.rows.pages.retain(|page| kept(page.id));
                pages::import(&writer, &detector, &source, bodies, &mut parts).await
            }
            Step::MenuItems => {
                let mut source = menu_items::decode(read, Mode::DryRun)?;
                source.rows = menu_of(&source.rows, kept);
                menu_items::import(&writer, &detector, &source, &[], &mut parts).await
            }
        }
    })
    .await
    .and_then(|()| conclude(&mut parts));
    finish(&options, step, parts, result)
}

/// The end of a run (`ReportParts::conclude`): a dry run fails on the
/// problems that it collected. The task concludes inside its transaction;
/// here it comes after the rollback, which a dry run does either way.
fn conclude(parts: &mut ReportParts) -> loco_rs::Result<()> {
    parts
        .conclude()
        .map_err(|problems| loco_rs::Error::Message(problems.to_string()))
}

/// The menu of the items of `menu` whose ids `kept` keeps, made again from
/// their legacy rows, because a checked menu gives no item away. No item may
/// link a page, and only its name may refuse a row.
fn menu_of(menu: &Menu, kept: impl Fn(NonZeroU32) -> bool) -> Menu {
    let rows: Vec<LegacyMenuItem> = menu
        .items()
        .iter()
        .filter(|item| kept(item.id))
        .map(|item| {
            let target = item.target.as_ref().expect("a known kind with its link");
            let parent = item.parent.as_ref().expect("a parent that is there");
            LegacyMenuItem {
                id: item.id,
                name: item.name.clone(),
                kind: Some(target.kind().as_str().to_owned()),
                link: target.link().map(ToOwned::to_owned),
                page_id: target.page_id(),
                parent_id: parent.map(|parent| parent.get().into()),
                lft: item.lft,
                created_at: item.created_at,
                updated_at: item.updated_at,
                deleted_at: None,
            }
        })
        .collect();
    Menu::new(&rows, &BTreeSet::new(), Mode::DryRun).expect("the menu without the lost row")
}

/// Writes the report of a run that ended in `step` with `result`, as the task
/// writes it, and reads it back.
///
/// - `options`: the options of the run.
/// - `step`: the entity step under test.
/// - `parts`: what the run reported.
/// - `result`: how it ended.
fn finish(
    options: &ImportOptions,
    step: Step,
    parts: ReportParts,
    result: loco_rs::Result<()>,
) -> StepRun {
    let table = parts
        .tables
        .iter()
        .find(|report| report.table == step.table())
        .cloned()
        .unwrap_or_else(|| panic!("no report of `{}`", step.table()));
    let start = options.snapshot_at;
    let returned = report::finish(
        options,
        start,
        start,
        FileDigest::of(RESOLUTIONS.as_bytes()),
        parts,
        result,
    );
    let text = fs::read_to_string(options.report.join("summary.json")).expect("summary.json");
    StepRun {
        error: returned.err().map(|error| error.to_string()),
        table,
        summary: serde_json::from_str(&text).expect("JSON"),
    }
}

/// Runs `step` over the legacy `rows` twice: as read, when V1 and V2 pass
/// with the deltas of the read, and once more with the decoded row `lost`
/// lost, when both fail on it and the report says so.
///
/// - `step`: the entity step under test.
/// - `rows`: the legacy rows, among them exactly one row that a rule of the
///   target refuses, which the dry run leaves out.
/// - `lost`: the id of a row that the first run writes, which the second
///   loses after decoding.
/// - `written`: how many rows the first run writes.
/// - `dropped`: the ids that a resolution drops in the first run, by a delta
///   that §10 documents for the table.
/// - `v1`: V1's failure in the second run, from its counts on (`it has ...`).
async fn assert_counts_the_read(
    step: Step,
    rows: &str,
    lost: u32,
    written: usize,
    dropped: &[i64],
    v1: &str,
) {
    with_legacy_rows(rows, |url| async move {
        with_app(|_router, ctx| async move {
            let read = read_source(&url, &options(Path::new("/unused"))).await;
            let table = step.table();
            let source_rows = written + dropped.len() + 1;

            let whole = run_step(&ctx, &read, step, None).await;
            let passed = (CheckOutcome::Passed, CheckOutcome::Passed);
            assert_eq!(
                (whole.table.checks.v1, whole.table.checks.v2),
                passed,
                "{table}"
            );
            assert_eq!(
                (
                    whole.table.source_rows,
                    whole.table.rows,
                    whole.table.refused.len()
                ),
                (source_rows, written, 1),
                "{table}"
            );
            assert_eq!(
                whole.table.dropped.iter().copied().collect::<Vec<_>>(),
                dropped,
                "{table}"
            );
            // The dry run fails at its end, on the refused row only.
            let error = whole.error.expect("a dry run with a refused row fails");
            assert!(!error.contains("V1") && !error.contains("V2"), "{error}");

            let losing = run_step(&ctx, &read, step, Some(lost)).await;
            let error = losing.error.expect("the lost row fails the run");
            assert_eq!(
                error,
                format!(
                    "refusing to import: V1 failed for `{table}`: it has {v1}; V2 failed for \
                     `{table}`: ids missing from the target: {lost}; ids that should not be \
                     there: none (data-migration.md §10)"
                )
            );
            assert_eq!(
                (losing.table.checks.v1, losing.table.checks.v2),
                (CheckOutcome::Failed, CheckOutcome::Failed),
                "{table}"
            );
            // The report counts what the session read, and names the checks.
            assert_eq!(losing.table.source_rows, source_rows, "{table}");
            assert_eq!(losing.summary["outcome"], "failed");
            assert_eq!(losing.summary["error"], error.as_str());
            let report = losing.summary["tables"]
                .as_array()
                .expect("tables")
                .iter()
                .find(|report| report["table"] == table)
                .cloned()
                .expect("the table's report");
            assert_eq!(report["checks"]["V1"], "failed", "{report}");
            assert_eq!(report["checks"]["V2"], "failed", "{report}");
            assert_eq!(report["checks"]["V3"], "passed", "{report}");
            assert_eq!(report["source_rows"], source_rows, "{report}");
        })
        .await;
    })
    .await;
}

/// A Laravel hash of an invented password, at the cost 10 that the import
/// takes (data-migration.md §6.12).
fn legacy_hash() -> String {
    bcrypt::hash_with_result("forrás próba jelszó", 10)
        .expect("bcrypt hash")
        .format_for_version(Version::TwoY)
}

#[tokio::test]
async fn the_users_are_checked_against_the_accounts_read() {
    let hash = legacy_hash();
    // Account 8's address is none that the sign-in takes.
    let rows = format!(
        "INSERT INTO users (id, name, email, password) VALUES \
         (3, 'Próba Egy', 'egy@example.test', '{hash}'), \
         (5, 'Próba Kettő', 'ketto@example.test', '{hash}'), \
         (8, 'Próba Három', 'nem cím', '{hash}');"
    );
    assert_counts_the_read(
        Step::Accounts,
        &rows,
        5,
        2,
        &[],
        "1 rows, expected 2 (3 in the source, 0 dropped by a resolution, 1 refused)",
    )
    .await;
}

#[tokio::test]
async fn the_authors_are_checked_against_the_authors_read() {
    // Author 9's name is blank.
    let rows = "INSERT INTO posts_authors (id, name) VALUES \
                (2, 'Próba Író'), (5, 'Másik Író'), (9, '  ');";
    assert_counts_the_read(
        Step::Authors,
        rows,
        5,
        2,
        &[],
        "1 rows, expected 2 (3 in the source, 0 dropped by a resolution, 1 refused)",
    )
    .await;
}

#[tokio::test]
async fn the_labels_are_checked_against_the_labels_read_less_d8_s_merges() {
    // Labels 1 and 4 have one name under the legacy collation, so D8's
    // default merges 4 into 1, the delta of `labels`; label 7's colour is off
    // the pattern.
    let rows = "INSERT INTO posts_labels (id, name, color) VALUES \
                (1, 'Hírek', '#111111'), (4, 'hírek', '#111111'), (5, 'Sport', '#222222'), \
                (7, 'Rossz szín', 'kék');";
    assert_counts_the_read(
        Step::Labels,
        rows,
        5,
        2,
        &[4],
        "1 rows, expected 2 (4 in the source, 1 dropped by a resolution, 1 refused)",
    )
    .await;
}

#[tokio::test]
async fn the_posts_are_checked_against_the_posts_read() {
    // Three drafts without an author, a date or an index image; post 8's
    // colour is off the pattern.
    let rows = "INSERT INTO posts_data (id, title, color, images, created_at, updated_at, \
                featured, published) VALUES \
                (3, 'Vázlat', '#111111', '[]', '2021-02-01 12:00:00', '2021-02-01 12:00:00', 0, 0), \
                (5, 'Másik', '#222222', '[]', '2021-02-02 12:00:00', '2021-02-02 12:00:00', 0, 0), \
                (8, 'Rossz szín', '#12345g', '[]', '2021-02-03 12:00:00', '2021-02-03 12:00:00', \
                0, 0);";
    assert_counts_the_read(
        Step::Posts,
        rows,
        5,
        2,
        &[],
        "1 rows, expected 2 (3 in the source, 0 dropped by a resolution, 1 refused)",
    )
    .await;
}

#[tokio::test]
async fn the_events_are_checked_against_the_events_read() {
    // Event 6 ends before it starts, which the table's CHECK refuses.
    let rows = "INSERT INTO events_data (id, date_from, date_to, title, color, created_at, \
                updated_at) VALUES \
                (1, '2019-05-02 10:00:00', '2019-05-02 11:00:00', 'Egy', '#111111', \
                '2019-04-01 08:00:00', '2019-04-01 08:00:00'), \
                (2, '2019-05-03 10:00:00', '2019-05-03 11:00:00', 'Kettő', '#111111', \
                '2019-04-01 08:00:00', '2019-04-01 08:00:00'), \
                (6, '2019-05-02 10:00:00', '2019-05-02 09:59:59', 'Fordított', '#111111', \
                '2019-04-01 08:00:00', '2019-04-01 08:00:00');";
    assert_counts_the_read(
        Step::Events,
        rows,
        2,
        2,
        &[],
        "1 rows, expected 2 (3 in the source, 0 dropped by a resolution, 1 refused)",
    )
    .await;
}

#[tokio::test]
async fn the_colleagues_are_checked_against_the_colleagues_read() {
    // Colleague 5's category code is none of the five.
    let rows = "INSERT INTO colleagues_data (id, name, image, category) VALUES \
                (1, 'Próba Péter', NULL, 1), (2, 'Másik Mária', NULL, 2), \
                (5, 'Ötös Kód', NULL, 5);";
    assert_counts_the_read(
        Step::Colleagues,
        rows,
        2,
        2,
        &[],
        "1 rows, expected 2 (3 in the source, 0 dropped by a resolution, 1 refused)",
    )
    .await;
}

#[tokio::test]
async fn the_pages_are_checked_against_the_pages_read() {
    // Page 6's slug is no address.
    let row = |id: u32, slug: &str| {
        format!(
            "({id}, 'page', 'Oldal {id}', 'Oldal {id}', '{slug}', '<p>Szöveg</p>', \
             '{{\"meta_title\": null, \"meta_keywords\": null, \"meta_description\": null}}', \
             '2020-01-08 09:00:00', '2020-01-08 09:00:00')"
        )
    };
    let rows = format!(
        "INSERT INTO pages (id, template, name, title, slug, content, extras, created_at, \
         updated_at) VALUES {}, {}, {};",
        row(1, "elso"),
        row(2, "masodik"),
        row(6, "Harmadik oldal")
    );
    assert_counts_the_read(
        Step::Pages,
        &rows,
        2,
        2,
        &[],
        "1 rows, expected 2 (3 in the source, 0 dropped by a resolution, 1 refused)",
    )
    .await;
}

#[tokio::test]
async fn the_menu_items_are_checked_against_the_menu_read() {
    // Item 6's name is blank; every item has its place.
    let rows = "INSERT INTO menu_items (id, name, type, link, lft) VALUES \
                (1, 'Egyik', 'internal_link', '/egy', 1), \
                (2, 'Másik', 'internal_link', '/ketto', 2), \
                (6, ' ', 'internal_link', '/harom', 3);";
    assert_counts_the_read(
        Step::MenuItems,
        rows,
        2,
        2,
        &[],
        "1 rows, expected 2 (3 in the source, 0 dropped by a resolution, 1 refused)",
    )
    .await;
}

#[tokio::test]
async fn the_dishes_are_checked_against_the_dishes_read() {
    // Dish 7's course code is none of the three; no day uses a dish, and
    // each is imported all the same (parity DSH-03).
    let rows = "INSERT INTO canteen_menus (id, menu, type, created_at, updated_at) VALUES \
                (2, 'Gulyásleves', 0, '2019-08-30 06:00:00', '2019-08-30 06:00:00'), \
                (4, 'Gulyásleves', 0, '2019-08-30 06:00:00', '2019-08-30 06:00:00'), \
                (7, 'Ismeretlen fogás', 3, '2019-08-30 06:00:00', '2019-08-30 06:00:00');";
    assert_counts_the_read(
        Step::Dishes,
        rows,
        4,
        2,
        &[],
        "1 rows, expected 2 (3 in the source, 0 dropped by a resolution, 1 refused)",
    )
    .await;
}

#[tokio::test]
async fn the_canteen_days_are_checked_against_the_days_read() {
    // Day 6 was created at 02:30 on the day on which the clocks skip that
    // hour, a Budapest wall time before the cut-off, so it cannot be stored.
    let rows = "INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
                (1, '2021-03-29', '2021-03-26 08:00:00', '2021-03-26 08:00:00'), \
                (3, '2021-03-30', '2021-03-26 08:00:00', '2021-03-26 08:00:00'), \
                (6, '2021-03-31', '2021-03-28 02:30:00', '2021-03-28 02:30:00');";
    assert_counts_the_read(
        Step::CanteenDays,
        rows,
        3,
        2,
        &[],
        "1 rows, expected 2 (3 in the source, 0 dropped by a resolution, 1 refused)",
    )
    .await;
}
