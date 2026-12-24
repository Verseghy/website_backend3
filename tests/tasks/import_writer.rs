//! The import's shared table writer (`tasks::import_mysql::writer`,
//! data-migration.md §4.2, §4.3, §5.1, §5.4, §10), on the test's own
//! migrated database: what it writes beside the rows, how each rule of the
//! target refuses a row in both modes, and where the identity sequence ends.
//!
//! The tests write into `labels`, and into `user_roles` for a join table, with
//! rows made here, so that a row can break a rule that the step itself would
//! have checked; no MySQL source is read. Every name is invented.

use std::{num::NonZeroU32, path::Path};

use backend3::{
    domain::{
        import_mysql::{
            accounts::USER_ROLE_DIGESTS,
            defects::DefectId,
            digests::{DigestColumn, DigestValue, DigestedTable, ExpectedCell, RowDetail},
            labels::LABEL_DIGESTS,
            options::Mode,
            resolutions::FileDigest,
            source_session::{AutoIncrement, SourceFacts},
            source_tables::SourceTable,
            tables::{
                CheckOutcome, ExemptedRow, Exemption, JoinDrops, SourceRows, TableChecks,
                TableKind, TableReport, TargetRule,
            },
            values::RowKey,
        },
        input::{FieldError, FieldRule},
        labels::LabelRevision,
    },
    models::{activity_log, labels, revisions, user_roles},
    tasks::import_mysql::{
        target::in_import_transaction,
        writer::{BATCH_ROWS, EntityRow, EntityTable, JoinRow, JoinTable, TableWriter},
    },
};
use chrono::{DateTime, Utc};
use loco_rs::Result;
use sea_orm::{
    ActiveValue::{NotSet, Set},
    ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, QueryOrder, Statement,
};
use serde_json::json;

use crate::support::with_app;

type LabelsTable = EntityTable<labels::ActiveModel, LabelRevision>;

fn id(number: u32) -> NonZeroU32 {
    NonZeroU32::new(number).expect("an id")
}

fn posts_labels() -> SourceTable {
    SourceTable::from_name("posts_labels").expect("allow-listed")
}

fn snapshot_at() -> DateTime<Utc> {
    "2026-10-23T17:01:02Z".parse().expect("RFC 3339")
}

/// A complete row for label `number`, as the labels step makes it.
fn label(number: u32, name: &str) -> EntityRow<labels::ActiveModel, LabelRevision> {
    let color = "#1e88e5".to_owned();
    let mut expected: Vec<ExpectedCell> = vec![
        DigestValue::Integer(number.into()).into(),
        DigestValue::text(name).into(),
        DigestValue::text(&color).into(),
        ExpectedCell::snapshot_at(snapshot_at()),
        ExpectedCell::snapshot_at(snapshot_at()),
    ];
    expected.extend(ExpectedCell::unset_audit());
    EntityRow {
        id: id(number),
        row: labels::ActiveModel {
            id: Set(number.into()),
            name: Set(name.to_owned()),
            color: Set(color.clone()),
            created_at: Set(snapshot_at().into()),
            updated_at: Set(snapshot_at().into()),
            created_by: Set(None),
            updated_by: Set(None),
            deleted_at: Set(None),
            deleted_by: Set(None),
        },
        snapshot: LabelRevision {
            name: name.to_owned(),
            color,
        },
        expected: expected.into(),
    }
}

/// A table of the given rows, from a source session that read exactly them.
fn table(
    rows: impl IntoIterator<Item = EntityRow<labels::ActiveModel, LabelRevision>>,
) -> LabelsTable {
    table_reading(&[], rows)
}

/// A table of the given rows, from a source session that read them and the
/// legacy rows `others` of `posts_labels`, which the test refuses, drops or
/// leaves out.
fn table_reading(
    others: &[u32],
    rows: impl IntoIterator<Item = EntityRow<labels::ActiveModel, LabelRevision>>,
) -> LabelsTable {
    let rows: Vec<_> = rows.into_iter().collect();
    let read = rows
        .iter()
        .map(|row| row.id.get())
        .chain(others.iter().copied())
        .map(i64::from);
    let mut table = EntityTable::new(SourceRows::new(posts_labels(), read), &LABEL_DIGESTS);
    for row in rows {
        table.add(row);
    }
    table
}

/// Writes `table` in an import transaction of `mode`, from a source whose
/// `posts_labels` has the given `AUTO_INCREMENT`, and returns what the writer
/// returned with the table's report.
async fn write(
    db: &DatabaseConnection,
    mode: Mode,
    auto_increment: Option<u64>,
    table: LabelsTable,
) -> (Result<()>, TableReport) {
    let source = SourceFacts::checked(
        vec![AutoIncrement {
            table: posts_labels(),
            next_id: auto_increment,
        }],
        None,
        snapshot_at(),
    )
    .expect("no timestamp");
    let mut reports = Vec::new();
    let result = in_import_transaction(db, mode, async |txn| {
        TableWriter {
            txn,
            mode,
            snapshot_at: snapshot_at(),
            resolutions: FileDigest::of(b"version = 1\n"),
            source: &source,
            // No column of `labels` names a file, so V7 looks for none.
            storage_root: Path::new("no-such-storage-root"),
        }
        .write(table, None, &mut reports)
        .await
    })
    .await;
    assert_eq!(reports.len(), 1, "one report, also for a failed table");
    (result, reports.remove(0))
}

/// The single value in the first column of the first row of `sql`.
async fn scalar<T: sea_orm::TryGetable>(db: &DatabaseConnection, sql: &str) -> T {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("a value")
}

/// The ids of the committed labels.
async fn label_ids(db: &DatabaseConnection) -> Vec<i64> {
    labels::Entity::find()
        .order_by_asc(labels::Column::Id)
        .all(db)
        .await
        .expect("the labels")
        .iter()
        .map(|label| label.id)
        .collect()
}

/// The id that the next admin save of a label would get; it is taken.
async fn take_next_id(db: &DatabaseConnection) -> i64 {
    scalar(db, "SELECT nextval(pg_get_serial_sequence('labels', 'id'))").await
}

/// The refused rows of `report`, as text.
fn refused(report: &TableReport) -> Vec<String> {
    report.refused.iter().map(ToString::to_string).collect()
}

const PASSED: TableChecks = TableChecks {
    v1: CheckOutcome::Passed,
    v2: CheckOutcome::Passed,
    v3: CheckOutcome::Passed,
};

const NOT_RUN: TableChecks = TableChecks {
    v1: CheckOutcome::NotRun,
    v2: CheckOutcome::NotRun,
    v3: CheckOutcome::NotRun,
};

/// More rows than one batch, a dropped row, a merged one and a resolved one:
/// every written row gets its revision, and the table one activity entry with
/// ids and counts. A merged row is a dropped one whose report names the kept
/// row.
#[tokio::test]
async fn a_table_is_written_with_its_revisions_one_entry_and_its_sequence() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let count = u32::try_from(BATCH_ROWS).expect("small") + 2;
        let mut table = table_reading(
            &[count + 1, count + 2],
            (1..=count).map(|number| label(number, &format!("Címke {number}"))),
        );
        table.drop_row(id(count + 1), DefectId::D8);
        table.merge_row(id(count + 2), 1);
        table
            .resolved
            .insert(DefectId::D8, [1, i64::from(count) + 2].into());
        let (result, report) = write(db, Mode::Apply, Some(900), table).await;
        result.expect("apply");

        let rows = usize::try_from(count).expect("small");
        assert_eq!((report.source_rows, report.rows), (rows + 2, rows));
        let last = i64::from(count);
        assert_eq!(report.dropped, [last + 1, last + 2].into());
        assert_eq!(report.merged, [(last + 2, 1)].into());
        assert_eq!(report.next_id, Some(900));
        assert_eq!(report.checks, PASSED);
        assert_eq!(
            label_ids(db).await,
            (1..=i64::from(count)).collect::<Vec<_>>()
        );
        let matching: i64 = scalar(
            db,
            "SELECT count(*) FROM revisions r JOIN labels l ON l.id = r.entity_id WHERE \
             r.entity_type = 'labels' AND r.revision_no = 1 AND r.reason = 'import' AND \
             r.created_by IS NULL AND r.snapshot = jsonb_build_object('name', l.name, 'color', \
             l.color)",
        )
        .await;
        assert_eq!(matching, i64::from(count), "one import revision per row");
        assert_eq!(
            scalar::<i64>(db, "SELECT count(*) FROM revisions").await,
            i64::from(count)
        );

        let entries = activity_log::Entity::find().all(db).await.expect("entries");
        assert_eq!(entries.len(), 1, "one entry per table");
        let entry = &entries[0];
        assert_eq!(
            (
                entry.action.as_str(),
                entry.actor_kind.as_str(),
                entry.entity_type.as_deref(),
                entry.entity_id
            ),
            ("import", "import", Some("labels"), None)
        );
        assert_eq!(
            entry.details,
            Some(json!({
                "source_table": "posts_labels",
                "source_rows": rows + 2,
                "rows": rows,
                "snapshot_at": "2026-10-23T17:01:02Z",
                "resolutions_sha256": FileDigest::of(b"version = 1\n").to_string(),
                "resolved": { "D8": [1, count + 2] },
            }))
        );
    })
    .await;
}

/// data-migration.md §5.1: the next id is above every id of the source, the
/// dropped ones included, and not below MySQL's `AUTO_INCREMENT`. A dry run
/// and a failed run leave the sequence where it was.
#[tokio::test]
async fn the_sequence_goes_on_above_the_ids_and_the_auto_increment() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let (result, report) = write(db, Mode::DryRun, Some(621), table([label(5, "Hírek")])).await;
        result.expect("a dry run");
        assert_eq!(report.next_id, Some(621));
        assert_eq!(take_next_id(db).await, 1, "the dry run rolled it back");

        // AUTO_INCREMENT behind the greatest id, which a resolution drops.
        let mut dropping = table_reading(&[40], [label(5, "Hírek")]);
        dropping.drop_row(id(40), DefectId::D8);
        let (result, report) = write(db, Mode::DryRun, Some(6), dropping).await;
        result.expect("a dry run");
        assert_eq!(report.next_id, Some(41));

        let (result, report) = write(db, Mode::DryRun, None, table([label(5, "Hírek")])).await;
        assert_eq!(
            result.expect_err("no AUTO_INCREMENT").to_string(),
            "refusing to import: the source reports no AUTO_INCREMENT for `posts_labels`, so the \
             ids that MySQL issued cannot be kept from being issued again (data-migration.md §5.1)"
        );
        assert_eq!((report.next_id, report.checks), (None, NOT_RUN));

        // No row at all: the table still gets its entry and its sequence.
        let (result, report) = write(db, Mode::Apply, Some(8), table([])).await;
        result.expect("an empty table");
        assert_eq!((report.rows, report.checks), (0, PASSED));
        assert_eq!(take_next_id(db).await, 8);
        assert_eq!(
            scalar::<i64>(db, "SELECT count(*) FROM activity_log").await,
            1
        );
    })
    .await;
}

/// Each kind of constraint refuses a row with its table, id and rule. A dry
/// run collects every refused row of a batch and writes the others; `apply`
/// stops at the first and leaves nothing.
#[tokio::test]
async fn a_dry_run_collects_every_refused_row_and_apply_stops_at_the_first() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let bad_rows = || {
            let mut check = label(2, "Rossz szín");
            check.row.color = Set("kék".to_owned());
            let mut foreign_key = label(4, "Ismeretlen szerző");
            foreign_key.row.created_by = Set(Some(999));
            let mut table = table_reading(
                &[6, 7],
                [
                    label(1, "Hírek"),
                    check,
                    // The live-name index compares without regard to case.
                    label(3, "HÍREK"),
                    foreign_key,
                    label(5, "Sport"),
                ],
            );
            table.refuse(
                id(6),
                TargetRule::Field(FieldError::new("name", FieldRule::Required)),
            );
            let null = TargetRule::not_null("name", None::<String>).expect_err("a NULL");
            table.refuse(id(7), null);
            table
        };
        let (result, report) = write(db, Mode::DryRun, Some(8), bad_rows()).await;
        result.expect("the writer goes on; the run fails at its end");
        assert_eq!(
            refused(&report),
            [
                "`labels` id 6 is refused by field rule: name is required, but it is empty or \
                 only white space",
                "`labels` id 7 is refused by NOT NULL name",
                "`labels` id 2 is refused by CHECK labels_color_format",
                "`labels` id 3 is refused by UNIQUE labels_live_lower_name_key",
                "`labels` id 4 is refused by FOREIGN KEY labels_created_by_fkey",
            ]
        );
        // The checks describe what the dry run wrote: labels 1 and 5.
        assert_eq!((report.source_rows, report.rows), (7, 2));
        assert_eq!(report.checks, PASSED);

        let (result, report) = write(db, Mode::Apply, Some(8), bad_rows()).await;
        assert!(
            result
                .expect_err("label 6")
                .to_string()
                .starts_with("refusing to import: `labels` id 6 is refused by field rule: name"),
        );
        assert_eq!(report.refused.len(), 1);
        let duplicates = table([label(1, "Hírek"), label(3, "HÍREK"), label(8, "hírek")]);
        let (result, report) = write(db, Mode::Apply, Some(9), duplicates).await;
        assert_eq!(
            result.expect_err("label 3").to_string(),
            "refusing to import: `labels` id 3 is refused by UNIQUE labels_live_lower_name_key \
             (data-migration.md §4.2). The editors fix the row in the current admin before the \
             final dump, or the importer gets a rule or a resolution entry for it (§8). Never edit \
             the legacy database (ADR 0017 §4)"
        );
        assert_eq!(refused(&report).len(), 1, "apply stops at the first");
        assert_eq!((report.rows, report.checks), (0, NOT_RUN));
        assert_eq!(label_ids(db).await, Vec::<i64>::new());
        assert_eq!(scalar::<i64>(db, "SELECT count(*) FROM revisions").await, 0);
    })
    .await;
}

/// data-migration.md §5.4: a row that the step rewrote gets the legacy
/// values as revision 1, `import_original`, and the written ones as revision
/// 2, `import`; the rows beside it get `import` alone. A rewritten row that
/// the database refuses gets neither.
#[tokio::test]
async fn a_rewritten_row_gets_its_original_as_its_first_revision() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let rows = || {
            let mut table = table_reading(&[2, 3], [label(1, "Hírek")]);
            table.add_rewritten(label(2, "Sport"), label(2, "Sp&ouml;rt").snapshot);
            table.add_rewritten(label(3, "SPORT"), label(3, "Sp&ouml;rt").snapshot);
            table
        };
        let (result, report) = write(db, Mode::DryRun, Some(4), rows()).await;
        result.expect("a dry run goes on");
        assert_eq!(
            refused(&report),
            ["`labels` id 3 is refused by UNIQUE labels_live_lower_name_key"]
        );

        let mut table = table_reading(&[2], [label(1, "Hírek")]);
        table.add_rewritten(label(2, "Sport"), label(2, "Sp&ouml;rt").snapshot);
        let (result, report) = write(db, Mode::Apply, Some(3), table).await;
        result.expect("apply");
        assert_eq!((report.rows, report.checks), (2, PASSED));
        let mut written: Vec<(i64, i32, String, serde_json::Value)> = revisions::Entity::find()
            .all(db)
            .await
            .expect("the revisions")
            .into_iter()
            .map(|revision| {
                let name = revision.snapshot["name"].clone();
                (
                    revision.entity_id,
                    revision.revision_no,
                    revision.reason,
                    name,
                )
            })
            .collect();
        written.sort_by_key(|(entity, number, ..)| (*entity, *number));
        assert_eq!(
            written,
            [
                (1, 1, "import".to_owned(), json!("Hírek")),
                (2, 1, "import_original".to_owned(), json!("Sp&ouml;rt")),
                (2, 2, "import".to_owned(), json!("Sport")),
            ]
        );
    })
    .await;
}

/// The report lists an exempted row only when it was written: one that the
/// database refuses was not imported, and a run that stopped imported none.
#[tokio::test]
async fn a_refused_row_is_not_listed_as_exempted() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let long = "Ő".repeat(70);
        let exempted = |number| ExemptedRow {
            key: RowKey::id(number),
            field: "name",
            exemption: Exemption::LengthLimit { chars: 70, max: 64 },
        };
        let rows = || {
            let mut table = table([label(1, &long), label(2, &long)]);
            table.exempted = vec![exempted(1), exempted(2)];
            table
        };
        let (result, report) = write(db, Mode::DryRun, Some(3), rows()).await;
        result.expect("a dry run goes on");
        assert_eq!(
            refused(&report),
            ["`labels` id 2 is refused by UNIQUE labels_live_lower_name_key"]
        );
        assert_eq!(report.exempted, [exempted(1)]);

        let (result, report) = write(db, Mode::Apply, Some(3), rows()).await;
        result.expect_err("label 2");
        assert_eq!((report.rows, report.exempted), (0, Vec::new()));
    })
    .await;
}

/// A `NOT NULL` refusal names the column, because PostgreSQL names no
/// constraint for it.
#[tokio::test]
async fn a_not_null_refusal_names_the_column() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared("ALTER TABLE labels ALTER COLUMN created_by SET NOT NULL")
            .await
            .expect("a stricter target");
        let (result, report) = write(db, Mode::DryRun, Some(2), table([label(1, "Hírek")])).await;
        result.expect("a dry run goes on");
        assert_eq!(
            refused(&report),
            ["`labels` id 1 is refused by NOT NULL created_by"]
        );
    })
    .await;
}

/// An error that is no constraint refusal stops a dry run too, and names the
/// row.
#[tokio::test]
async fn an_error_that_is_no_rule_of_the_target_stops_a_dry_run() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "CREATE FUNCTION refuse_sport() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF \
             NEW.name = 'Sport' THEN RAISE EXCEPTION 'the trigger says no'; END IF; RETURN NEW; \
             END $$; CREATE TRIGGER refuse_sport BEFORE INSERT ON labels FOR EACH ROW EXECUTE \
             FUNCTION refuse_sport()",
        )
        .await
        .expect("a trigger");
        let (result, report) = write(
            db,
            Mode::DryRun,
            Some(3),
            table([label(1, "Hírek"), label(2, "Sport")]),
        )
        .await;
        let message = result.expect_err("the trigger's error").to_string();
        assert!(
            message.starts_with("writing `labels` id 2 failed: ")
                && message.contains("the trigger says no"),
            "{message}"
        );
        assert_eq!(refused(&report), Vec::<String>::new());
    })
    .await;
}

/// A step's own mistakes: a column left to the database's default, and a row
/// written under another id than its legacy row's.
#[tokio::test]
async fn an_unset_column_and_a_changed_id_stop_the_run() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let mut unset = label(1, "Hírek");
        unset.row.updated_at = NotSet;
        let (result, _) = write(db, Mode::DryRun, Some(2), table([unset])).await;
        assert_eq!(
            result.expect_err("an unset column").to_string(),
            "the import step of `labels` leaves the column `updated_at` of id 1 unset: set every \
             column explicitly, NULL included (data-migration.md §4.3)"
        );

        let mut moved = label(2, "Sport");
        moved.row.id = Set(3);
        let rows = table([label(1, "Hírek"), moved]);
        let (result, report) = write(db, Mode::DryRun, Some(4), rows).await;
        let message = result.expect_err("a revision of label 2").to_string();
        assert!(
            message.contains("there is no labels row with id 2 to write a revision of"),
            "{message}"
        );
        assert_eq!(report.checks, NOT_RUN);
        assert_eq!(
            revisions::Entity::find().all(db).await.expect("none"),
            Vec::new()
        );
    })
    .await;
}

/// The checks fail when the target does not hold exactly what the source
/// session read, but for the documented deltas. Here a trigger adds a row, so
/// the database reports no error.
#[tokio::test]
async fn a_failed_check_stops_the_run_and_shows_in_the_report() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "CREATE FUNCTION add_a_label() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF \
             NEW.id = 1 THEN INSERT INTO labels (id, name, color) VALUES (77, 'Többlet', \
             '#000000'); END IF; RETURN NULL; END $$; CREATE TRIGGER add_a_label AFTER INSERT ON \
             labels FOR EACH ROW EXECUTE FUNCTION add_a_label()",
        )
        .await
        .expect("a trigger");
        let (result, report) = write(db, Mode::Apply, Some(2), table([label(1, "Hírek")])).await;
        assert_eq!(
            result.expect_err("V1, V2 and V3").to_string(),
            "refusing to import: V1 failed for `labels`: it has 2 rows, expected 1 (1 in the \
             source, 0 dropped by a resolution, 0 refused); V2 failed for `labels`: ids missing \
             from the target: none; ids that should not be there: 77; V3 failed for `labels`: its \
             sequence gives 2 next, but the greatest id is 77 and the legacy AUTO_INCREMENT is 2 \
             (data-migration.md §10)"
        );
        assert_eq!(
            report.checks,
            TableChecks {
                v1: CheckOutcome::Failed,
                v2: CheckOutcome::Failed,
                v3: CheckOutcome::Failed,
            }
        );
        assert_eq!(label_ids(db).await, Vec::<i64>::new(), "rolled back");
        assert_eq!(take_next_id(db).await, 1, "the sequence too");
    })
    .await;
}

/// The gap that V1 and V2 close (data-migration.md §10): the session read
/// label 2, and the step neither adds nor refuses nor drops it. Both modes
/// fail on it, naming the checks and the missing id, and the report shows
/// the count of the read, not the step's.
#[tokio::test]
async fn a_row_that_the_step_loses_fails_v1_and_v2_in_both_modes() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for mode in [Mode::DryRun, Mode::Apply] {
            let lost = table_reading(&[2], [label(1, "Hírek"), label(3, "Sport")]);
            let (result, report) = write(db, mode, Some(4), lost).await;
            assert_eq!(
                result.expect_err("label 2 is lost").to_string(),
                "refusing to import: V1 failed for `labels`: it has 2 rows, expected 3 (3 in the \
                 source, 0 dropped by a resolution, 0 refused); V2 failed for `labels`: ids \
                 missing from the target: 2; ids that should not be there: none \
                 (data-migration.md §10)",
                "{mode:?}"
            );
            assert_eq!(
                report.checks,
                TableChecks {
                    v1: CheckOutcome::Failed,
                    v2: CheckOutcome::Failed,
                    v3: CheckOutcome::Passed,
                },
                "{mode:?}"
            );
            assert_eq!((report.source_rows, report.rows), (3, 2), "{mode:?}");
            assert_eq!(label_ids(db).await, Vec::<i64>::new(), "rolled back");
        }
    })
    .await;
}

/// A drop is a delta only where §10 documents it for the table: D8 merges
/// labels, D6 drops canteen days. A label that a step drops by D6 is still
/// expected, so the run fails, while the report still lists the drop.
#[tokio::test]
async fn a_drop_that_section_10_does_not_document_for_the_table_fails_v1_and_v2() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let mut dropping = table_reading(&[2], [label(1, "Hírek")]);
        dropping.drop_row(id(2), DefectId::D6);
        let (result, report) = write(db, Mode::DryRun, Some(3), dropping).await;
        assert_eq!(
            result.expect_err("D6 drops no label").to_string(),
            "refusing to import: V1 failed for `labels`: it has 1 rows, expected 2 (2 in the \
             source, 0 dropped by a resolution, 0 refused; still expected, because \
             data-migration.md §10 documents no such delta for the table: 2 dropped by D6); V2 \
             failed for `labels`: ids missing from the target: 2; ids that should not be there: \
             none (data-migration.md §10)"
        );
        assert_eq!(report.dropped, [2].into());
        assert_eq!(
            (report.checks.v1, report.checks.v2),
            (CheckOutcome::Failed, CheckOutcome::Failed)
        );

        // The same drop by D8, the delta of `labels`, passes.
        let mut merging = table_reading(&[2], [label(1, "Hírek")]);
        merging.merge_row(id(2), 1);
        let (result, report) = write(db, Mode::DryRun, Some(3), merging).await;
        result.expect("D8 merges labels");
        assert_eq!(report.checks, PASSED);
    })
    .await;
}

/// A row that a resolution creates has the id that the sequence would give
/// first, above every id of the source and not below MySQL's
/// `AUTO_INCREMENT` (data-migration.md §5.1), and the sequence goes on after
/// it. A table whose ids reach the end of the legacy range has no such id, and
/// one without an `AUTO_INCREMENT` does not say which ids are new: both stop
/// the run. §10 documents one such row, D2's in `authors`, so a label that a step
/// creates is written and reported, but V1 and V2 do not expect it.
/// `import_published_posts` has the documented one.
#[tokio::test]
async fn a_created_row_takes_the_first_new_id_and_fails_v1_and_v2_where_undocumented() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let no_id_left = Err(
            "refusing to import: `labels` needs a row that the legacy table does not have, and its \
             next id, 4294967296, is above the greatest legacy id (data-migration.md §5.1)"
                .to_owned(),
        );
        let greatest = i64::from(u32::MAX);
        for (last, auto_increment, expected) in [
            (5, Some(9), Ok(id(9))),
            (5, Some(2), Ok(id(6))),
            (5, Some(4_294_967_295), Ok(id(u32::MAX))),
            (5, Some(4_294_967_296), no_id_left.clone()),
            (greatest, Some(2), no_id_left),
            (
                5,
                None,
                Err(
                    "refusing to import: the source reports no AUTO_INCREMENT for `posts_labels`, \
                     so the ids that MySQL issued cannot be kept from being issued again \
                     (data-migration.md §5.1)"
                        .to_owned(),
                ),
            ),
        ] {
            let source = SourceFacts::checked(
                vec![AutoIncrement {
                    table: posts_labels(),
                    next_id: auto_increment,
                }],
                None,
                snapshot_at(),
            )
            .expect("no timestamp");
            let new_id = in_import_transaction(db, Mode::DryRun, async |txn| {
                TableWriter {
                    txn,
                    mode: Mode::DryRun,
                    snapshot_at: snapshot_at(),
                    resolutions: FileDigest::of(b"version = 1\n"),
                    source: &source,
                    storage_root: Path::new("no-such-storage-root"),
                }
                .new_row_id(&SourceRows::new(posts_labels(), [3, last]), "labels")
            })
            .await;
            assert_eq!(
                new_id.map_err(|error| error.to_string()),
                expected,
                "{last}, {auto_increment:?}"
            );
        }

        let mut creating = table([label(5, "Hírek")]);
        creating.create(label(9, "Új"), DefectId::D2);
        let (result, report) = write(db, Mode::DryRun, Some(9), creating).await;
        assert_eq!(
            result.expect_err("D2 creates no label").to_string(),
            "refusing to import: V1 failed for `labels`: it has 2 rows, expected 1 (1 in the \
             source, 0 dropped by a resolution, 0 refused; not expected, because \
             data-migration.md §10 documents no such row for the table, or MySQL may have issued \
             its id (§5.1): 9 created by D2); V2 failed for `labels`: ids missing from the \
             target: none; ids that should not be there: 9 (data-migration.md §10)"
        );
        assert_eq!(report.created, [(9, DefectId::D2)].into());
        assert_eq!((report.rows, report.next_id), (2, Some(10)));
        assert_eq!(take_next_id(db).await, 1, "the dry run rolled it back");
    })
    .await;
}

/// data-migration.md §10 V4: one cell that is changed after the write fails
/// the run at once, in both modes, naming the table, the column and the row,
/// and never a value. V1 to V3 see nothing of it. Here a trigger changes the
/// colour of label 2 once its row is written.
#[tokio::test]
async fn v4_names_the_row_and_the_column_of_a_cell_that_changed_after_the_write() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "CREATE FUNCTION repaint() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.id = 2 \
             THEN UPDATE labels SET color = '#abcdef' WHERE id = 2; END IF; RETURN NULL; END $$; \
             CREATE TRIGGER repaint AFTER INSERT ON labels FOR EACH ROW EXECUTE FUNCTION repaint()",
        )
        .await
        .expect("a trigger");
        for mode in [Mode::DryRun, Mode::Apply] {
            let rows = table([label(1, "Hírek"), label(2, "Sport"), label(3, "Zene")]);
            let (result, report) = write(db, mode, Some(4), rows).await;
            let message = result.expect_err("V4").to_string();
            assert_eq!(
                message,
                "refusing to import: V4 failed for `labels`: column `color` holds other values \
                 than the import computed from the source (id 2) (data-migration.md §10)",
                "{mode:?}"
            );
            assert_eq!(report.checks, PASSED, "{mode:?}: V1 to V3 see no change");
            assert_eq!(report.digests.outcome(), CheckOutcome::Failed, "{mode:?}");
            assert_eq!(report.digests.listed_rows(), None, "{mode:?}");
            let differing: Vec<(&str, String)> = report
                .digests
                .columns
                .iter()
                .filter(|column| column.outcome() == CheckOutcome::Failed)
                .map(|column| (column.column, column.differing_text()))
                .collect();
            assert_eq!(differing, [("color", "id 2".to_owned())], "{mode:?}");
            assert_eq!(label_ids(db).await, Vec::<i64>::new(), "rolled back");
        }
    })
    .await;
}

/// V4 compares a value of the run like every other one, although no digest of
/// the report covers it: a `snapshot_at` that is not the run's fails the run.
#[tokio::test]
async fn v4_compares_a_value_of_the_run_that_no_digest_covers() {
    with_app(|_router, ctx| async move {
        let mut moved = label(2, "Sport");
        moved.row.created_at = Set((snapshot_at() + chrono::TimeDelta::seconds(1)).into());
        let rows = table([label(1, "Hírek"), moved]);
        let (result, report) = write(&ctx.db, Mode::DryRun, Some(3), rows).await;
        let message = result.expect_err("V4").to_string();
        assert!(
            message.contains("`created_at`") && message.contains("(id 2)"),
            "{message}"
        );
        assert!(!message.contains("2026-10-23"), "{message}");
        assert_eq!(report.digests.outcome(), CheckOutcome::Failed);
    })
    .await;
}

/// A step cannot forget a column: the writer refuses a [`DigestedTable`] that
/// lacks one of the target table's, before it writes and also for a table
/// without rows, which is what the import of an empty source would catch.
#[tokio::test]
async fn a_column_that_v4_does_not_compare_stops_the_run() {
    static WITHOUT_COLOR: DigestedTable = DigestedTable {
        table: "labels",
        key: &["id"],
        columns: &[
            DigestColumn::source("id"),
            DigestColumn::source("name"),
            DigestColumn::transform("created_at"),
            DigestColumn::transform("updated_at"),
            DigestColumn::transform("created_by"),
            DigestColumn::transform("updated_by"),
            DigestColumn::transform("deleted_at"),
            DigestColumn::transform("deleted_by"),
        ],
        detail: RowDetail::Listed,
    };
    with_app(|_router, ctx| async move {
        for mode in [Mode::DryRun, Mode::Apply] {
            let empty = EntityTable::new(SourceRows::new(posts_labels(), []), &WITHOUT_COLOR);
            let (result, report) = write(&ctx.db, mode, Some(1), empty).await;
            let message = result.expect_err("a column is missing").to_string();
            assert!(
                message.contains("`labels`") && message.contains("`color`"),
                "{mode:?}: {message}"
            );
            assert_eq!(report.checks, NOT_RUN, "{mode:?}");
            assert_eq!(report.digests.outcome(), CheckOutcome::NotRun, "{mode:?}");
        }
    })
    .await;
}

/// The assignment of the role `role_id` to the account `user_id`.
fn assignment(role_id: i64, user_id: i64) -> JoinRow<user_roles::ActiveModel> {
    JoinRow {
        key: RowKey::new(vec![("role_id", role_id), ("model_id", user_id)]),
        row: user_roles::ActiveModel {
            user_id: Set(user_id),
            role_id: Set(role_id),
        },
        expected: vec![
            DigestValue::Integer(user_id).into(),
            DigestValue::Integer(role_id).into(),
        ]
        .into(),
    }
}

/// Writes `rows` into `user_roles`, from a legacy table of `source_rows` rows
/// of which a rule of §6 leaves one out, beside the accounts 1 to 600, in an
/// import transaction of `mode`.
async fn write_assignments(
    db: &DatabaseConnection,
    mode: Mode,
    source_rows: usize,
    rows: impl IntoIterator<Item = JoinRow<user_roles::ActiveModel>>,
) -> (Result<()>, TableReport) {
    write_assignments_dropping(db, mode, source_rows, |table| table.leave_out(1), rows).await
}

/// Writes `rows` into `user_roles` as [`write_assignments`] does, with the
/// drops that `drop` records in place of the one row left out.
async fn write_assignments_dropping(
    db: &DatabaseConnection,
    mode: Mode,
    source_rows: usize,
    drop: impl FnOnce(&mut JoinTable<user_roles::ActiveModel>),
    rows: impl IntoIterator<Item = JoinRow<user_roles::ActiveModel>>,
) -> (Result<()>, TableReport) {
    let source = SourceFacts::checked(Vec::new(), None, snapshot_at()).expect("no timestamp");
    let legacy = SourceTable::from_name("model_has_roles").expect("allow-listed");
    let mut table = JoinTable::new(legacy, source_rows, &USER_ROLE_DIGESTS);
    drop(&mut table);
    for row in rows {
        table.add(row);
    }
    let mut reports = Vec::new();
    let result = in_import_transaction(db, mode, async |txn| {
        txn.execute_unprepared(
            "INSERT INTO users (id, pid, name, email) OVERRIDING SYSTEM VALUE \
             SELECT n, gen_random_uuid(), 'Próba', n || '@example.test' \
             FROM generate_series(1, 600) n",
        )
        .await?;
        TableWriter {
            txn,
            mode,
            snapshot_at: snapshot_at(),
            resolutions: FileDigest::of(b"version = 1\n"),
            source: &source,
            storage_root: Path::new("no-such-storage-root"),
        }
        .write_links(table, &mut reports)
        .await
    })
    .await;
    assert_eq!(reports.len(), 1, "one report, also for a failed table");
    (result, reports.remove(0))
}

/// A join table over more than one batch: its rows, one activity entry, V1,
/// V4, and no revision, sequence, V2 or V3 (data-migration.md §5.1, §5.4).
#[tokio::test]
async fn a_join_table_is_written_with_one_entry_and_no_revision() {
    with_app(|_router, ctx| async move {
        let rows = (1..=600).map(|user_id| assignment(1, user_id));
        let (result, report) = write_assignments(&ctx.db, Mode::Apply, 601, rows).await;
        result.expect("every row is written");
        let legacy = SourceTable::from_name("model_has_roles").expect("allow-listed");
        let left_out = JoinDrops {
            left_out: 1,
            ..JoinDrops::default()
        };
        let mut expected = TableReport::join("user_roles", legacy, 601, left_out);
        expected.rows = 600;
        expected.checks.v1 = CheckOutcome::Passed;
        assert_eq!(report.digests.outcome(), CheckOutcome::Passed);
        assert_eq!(report.digests.listed_rows(), None, "a sealed table");
        expected.digests.clone_from(&report.digests);
        assert_eq!(report, expected);
        assert_eq!(
            scalar::<i64>(&ctx.db, "SELECT count(*) FROM user_roles").await,
            600
        );
        assert_eq!(
            scalar::<i64>(&ctx.db, "SELECT count(*) FROM revisions").await,
            0
        );
        let entries = activity_log::Entity::find()
            .all(&ctx.db)
            .await
            .expect("entries");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].entity_type.as_deref(), Some("user_roles"));
        let details = entries[0].details.as_ref().expect("details");
        assert_eq!(
            (&details["source_rows"], &details["rows"]),
            (&json!(601), &json!(600))
        );
    })
    .await;
}

/// V4 of a join table: a link that points elsewhere after the write leaves
/// V1's count right and fails V4 in both modes, naming the links by the ids of
/// their key and never the permission or the role by its name.
#[tokio::test]
async fn v4_names_the_link_that_changed_after_the_write() {
    with_app(|_router, ctx| async move {
        ctx.db
            .execute_unprepared(
                "CREATE FUNCTION promote() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF \
                 NEW.user_id = 7 THEN UPDATE user_roles SET role_id = 4 WHERE user_id = 7; END \
                 IF; RETURN NULL; END $$; CREATE TRIGGER promote AFTER INSERT ON user_roles FOR \
                 EACH ROW EXECUTE FUNCTION promote()",
            )
            .await
            .expect("a trigger");
        for mode in [Mode::DryRun, Mode::Apply] {
            let rows = [assignment(1, 5), assignment(1, 7)];
            let (result, report) = write_assignments(&ctx.db, mode, 3, rows).await;
            let message = result.expect_err("V4").to_string();
            assert!(
                message.starts_with("refusing to import: V4 failed for `user_roles`: ")
                    && message.contains("user_id 7, role_id 1")
                    && message.contains("user_id 7, role_id 4")
                    && !message.contains("user_id 5"),
                "{mode:?}: {message}"
            );
            assert_eq!(report.checks.v1, CheckOutcome::Passed, "{mode:?}");
            assert_eq!(report.digests.outcome(), CheckOutcome::Failed, "{mode:?}");
        }
    })
    .await;
}

/// A link drop is a delta only where §10 documents it for the table (D8 in
/// `post_labels`, D6 in `canteen_day_dishes`): a role assignment that a step
/// drops by D6 is still expected, so V1 fails in either mode and names the
/// defect, while the report still counts the drop, as the maintainer
/// answered on 2026-12-19 ("Name the defect and check it against a list",
/// research: DECISIONS R68 (D319)).
#[tokio::test]
async fn a_link_drop_that_section_10_does_not_document_for_the_table_fails_v1() {
    with_app(|_router, ctx| async move {
        for mode in [Mode::DryRun, Mode::Apply] {
            let rows = [assignment(1, 5), assignment(1, 6)];
            let drop = |table: &mut JoinTable<_>| {
                table.leave_out(1);
                table.drop_rows(2, DefectId::D6);
                // Dropping nothing records nothing.
                table.drop_rows(0, DefectId::D8);
            };
            let (result, report) = write_assignments_dropping(&ctx.db, mode, 5, drop, rows).await;
            assert_eq!(
                result.expect_err("D6 drops no role assignment").to_string(),
                "refusing to import: V1 failed for `user_roles`: it has 2 rows, but its legacy \
                 table has 5, of which 1 are dropped and 0 refused; still expected, because \
                 data-migration.md §10 documents no such delta for the table: 2 rows dropped by \
                 D6 (data-migration.md §10)",
                "{mode:?}"
            );
            assert_eq!(report.dropped_rows(), 3, "{mode:?}");
            assert_eq!(report.checks.v1, CheckOutcome::Failed, "{mode:?}");
            assert_eq!(
                report.kind,
                TableKind::Join(JoinDrops {
                    left_out: 1,
                    by_defect: [(DefectId::D6, 2)].into(),
                }),
                "{mode:?}"
            );
        }
        assert_eq!(
            scalar::<i64>(&ctx.db, "SELECT count(*) FROM user_roles").await,
            0,
            "nothing is left"
        );
    })
    .await;
}

/// A dry run goes on without the rows that a foreign key or the primary key
/// refuses; `apply` stops at the first. A missing row and an unset column
/// stop both.
#[tokio::test]
async fn a_join_table_collects_refused_rows_and_fails_on_a_wrong_count() {
    with_app(|_router, ctx| async move {
        let rows = || {
            [
                assignment(1, 5),
                assignment(1, 601),
                assignment(1, 5),
                assignment(9, 6),
                assignment(2, 5),
            ]
        };
        let (result, report) = write_assignments(&ctx.db, Mode::DryRun, 6, rows()).await;
        result.expect("a dry run goes on");
        assert_eq!((report.rows, report.checks.v1), (2, CheckOutcome::Passed));
        let expected = [
            "`user_roles` role_id 1, model_id 601 is refused by FOREIGN KEY",
            "`user_roles` role_id 1, model_id 5 is refused by UNIQUE",
            "`user_roles` role_id 9, model_id 6 is refused by FOREIGN KEY",
        ];
        let found = refused(&report);
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for (found, expected) in found.iter().zip(expected) {
            assert!(found.starts_with(expected), "{found}");
        }

        let (result, report) = write_assignments(&ctx.db, Mode::Apply, 6, rows()).await;
        let message = result.expect_err("apply stops").to_string();
        assert!(
            message.starts_with(&format!("refusing to import: {}", expected[0])),
            "{message}"
        );
        assert_eq!(report.refused.len(), 1);

        for mode in [Mode::DryRun, Mode::Apply] {
            let one = [assignment(1, 5)];
            let (result, report) = write_assignments(&ctx.db, mode, 3, one).await;
            let message = result.expect_err("a legacy row is missing").to_string();
            assert!(
                message
                    .starts_with("refusing to import: V1 failed for `user_roles`: it has 1 rows"),
                "{message}"
            );
            assert_eq!(report.checks.v1, CheckOutcome::Failed);

            let mut unset = assignment(1, 5);
            unset.row.role_id = NotSet;
            let (result, _) = write_assignments(&ctx.db, mode, 2, [unset]).await;
            let message = result.expect_err("an unset column").to_string();
            assert!(
                message.contains("leaves the column `role_id` of role_id 1, model_id 5 unset"),
                "{message}"
            );
        }
        assert_eq!(
            scalar::<i64>(&ctx.db, "SELECT count(*) FROM users").await,
            0,
            "nothing is left"
        );
    })
    .await;
}
