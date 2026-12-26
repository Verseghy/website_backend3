//! The database side of `content_normalize` (editor.md §8.3), against the
//! test database: the batched reads cover every row with a body once, and
//! each write is a compare-and-set that loses to a save that came in
//! between: one committed before the write, one that holds the row's lock
//! while the write waits, and a write outside the write service that
//! changed only the bytes (P7 (e) of editor.md §13.6). Each of the two
//! comparisons is shown on its own for both tables and both writes: a save
//! that changed `updated_at` and not the bytes (a title save), and a change
//! of the bytes that left `updated_at`. Every row is invented.

use std::num::NonZeroU64;

use backend3::{
    controllers::admin::content_sanitising,
    domain::{
        content_normalize::rewrite_details,
        normalise::NormaliseReport,
        rich_text::integrity::{ContentEntity, Unverified, Verdict, verify},
    },
    models::{
        _entities::{activity_log, posts, revisions},
        content::{ContentSanitising, Renormalised, StoredContent},
        content_normalize::{
            NotTheReadBody, ReadBatches, StoredRow, read_batch, read_batch_of_every_row,
            record_retags, retag, rewrite,
        },
    },
};
use loco_rs::{app::AppContext, model::ModelError};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, PaginatorTrait, Statement,
    TransactionTrait,
};
use serde_json::Map;

use crate::support::{
    concurrent::{commit_once_one_waits, with_second_pool},
    with_app,
};

/// A body at the fixed point.
const FIXED: &str = "<p>Kész szöveg</p>";

/// A body off the fixed point, and what it becomes.
const LEGACY: &str = "<p><b>vastag</b></p>";

/// Runs `sql`, panicking with it on an error.
async fn execute(db: &impl ConnectionTrait, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Inserts post `id` with `body` (none for `None`) and no tag.
async fn insert_post(db: &impl ConnectionTrait, id: i64, body: Option<&str>) {
    let content = body.map_or_else(|| "NULL".to_owned(), |body| format!("'{body}'"));
    execute(
        db,
        &format!(
            "INSERT INTO posts (id, title, color, preview_token, content) VALUES \
             ({id}, 'Bejegyzés {id}', '#123456', 'token-{id}', {content})"
        ),
    )
    .await;
}

/// The one post with a body as `read_batch` reads it.
async fn read_post(db: &DatabaseConnection) -> StoredRow {
    let mut rows = read_batch(db, ContentEntity::Posts, i64::MIN, ReadBatches::TASK)
        .await
        .expect("a read");
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows.remove(0)
}

/// `S(normalise(body))` of `row` through the app's write service, with
/// its tag for post `row.id`.
async fn settled(sanitising: &ContentSanitising, row: &StoredRow) -> StoredContent {
    settled_with_report(sanitising, row).await.0
}

/// [`settled`], with the normaliser's report.
async fn settled_with_report(
    sanitising: &ContentSanitising,
    row: &StoredRow,
) -> (StoredContent, NormaliseReport) {
    let body = row.content.clone().expect("a body");
    match sanitising
        .renormalise(ContentEntity::Posts, row.id, body)
        .await
        .expect("no panic")
        .expect("a permit")
    {
        Renormalised::Settled(settled) => (settled.stored, settled.report),
        Renormalised::Refused(refusal) => panic!("{refusal:?}"),
    }
}

/// Post `id` as stored.
async fn post(db: &DatabaseConnection, id: i64) -> posts::Model {
    posts::Entity::find_by_id(id)
        .one(db)
        .await
        .expect("a read")
        .expect("the post")
}

/// How many revisions and activity entries the database holds.
async fn history(db: &DatabaseConnection) -> (u64, u64) {
    (
        revisions::Entity::find().count(db).await.expect("a count"),
        activity_log::Entity::find()
            .count(db)
            .await
            .expect("a count"),
    )
}

#[tokio::test]
async fn the_batches_read_every_row_with_a_body_once() {
    with_app(|_router, ctx| async move {
        for id in 1..=7 {
            let body = (id % 3 != 0).then(|| format!("<p>Hír {id}</p>"));
            insert_post(&ctx.db, id, body.as_deref()).await;
        }
        // Two rows a batch, and a byte bound that a single body exceeds.
        for batches in [
            ReadBatches {
                rows: NonZeroU64::new(2).expect("positive"),
                bytes: 1 << 20,
            },
            ReadBatches {
                rows: NonZeroU64::new(100).expect("positive"),
                bytes: 1,
            },
        ] {
            let mut ids = Vec::new();
            let mut after = i64::MIN;
            loop {
                let batch = read_batch(&ctx.db, ContentEntity::Posts, after, batches)
                    .await
                    .expect("a read");
                let Some(last) = batch.last() else {
                    break;
                };
                assert!(batch.len() <= 2, "{batches:?}: {batch:?}");
                after = last.id;
                ids.extend(batch.iter().map(|row| row.id));
                assert!(batch.iter().all(|row| row.content.is_some()));
            }
            assert_eq!(ids, [1, 2, 4, 5, 7], "{batches:?}");
        }
        let pages = read_batch(&ctx.db, ContentEntity::Pages, i64::MIN, ReadBatches::TASK)
            .await
            .expect("a read");
        assert_eq!(pages.len(), 0);
        // The export's read has the rows without a body too, in their place.
        let every =
            read_batch_of_every_row(&ctx.db, ContentEntity::Posts, i64::MIN, ReadBatches::TASK)
                .await
                .expect("a read");
        let found: Vec<(i64, bool)> = every
            .iter()
            .map(|row| (row.id, row.content.is_some()))
            .collect();
        let expected: Vec<(i64, bool)> = (1..=7).map(|id| (id, id % 3 != 0)).collect();
        assert_eq!(found, expected);
    })
    .await;
}

#[tokio::test]
async fn a_new_tag_loses_to_a_save_or_a_change_that_came_after_the_read() {
    with_app(|_router, ctx| async move {
        let sanitising = content_sanitising(&ctx).expect("the app's");
        insert_post(&ctx.db, 1, Some(FIXED)).await;

        // A save of the post that committed after the read: its
        // `updated_at` is new, so the new tag finds no row.
        let row = read_post(&ctx.db).await;
        let stored = settled(&sanitising, &row).await;
        execute(
            &ctx.db,
            "UPDATE posts SET title = 'Mentett cím', updated_at = clock_timestamp() WHERE id = 1",
        )
        .await;
        assert!(
            !retag(&ctx.db, ContentEntity::Posts, &row, &stored)
                .await
                .expect("a write")
        );
        let saved = post(&ctx.db, 1).await;
        assert_eq!(saved.title, "Mentett cím");
        assert_eq!(saved.content_mac, None);

        // A change of the bytes alone, outside the write service, that left
        // `updated_at` as it was.
        let row = read_post(&ctx.db).await;
        let stored = settled(&sanitising, &row).await;
        execute(
            &ctx.db,
            "UPDATE posts SET content = '<p>Kézzel írt</p>' WHERE id = 1",
        )
        .await;
        assert!(
            !retag(&ctx.db, ContentEntity::Posts, &row, &stored)
                .await
                .expect("a write")
        );
        assert_eq!(post(&ctx.db, 1).await.content_mac, None);

        // Read again, the row takes its tag, and its `updated_at` stays.
        let row = read_post(&ctx.db).await;
        let stored = settled(&sanitising, &row).await;
        assert!(
            retag(&ctx.db, ContentEntity::Posts, &row, &stored)
                .await
                .expect("a write")
        );
        let tagged = post(&ctx.db, 1).await;
        assert_eq!(tagged.updated_at, row.updated_at);
        assert_eq!(
            verify(&tagged.stored_body(), sanitising.integrity()),
            Verdict::Current
        );
        assert_eq!(history(&ctx.db).await, (0, 0));
    })
    .await;
}

#[tokio::test]
async fn a_new_body_loses_to_a_save_that_holds_the_row_while_it_waits() {
    with_app(|_router, ctx| Box::pin(new_body_loses(ctx))).await;
}

/// The body of [`a_new_body_loses_to_a_save_that_holds_the_row_while_it_waits`].
///
/// - `ctx`: the context of a test app on its own database.
async fn new_body_loses(ctx: AppContext) {
    let sanitising = content_sanitising(&ctx).expect("the app's");
    insert_post(&ctx.db, 1, Some(LEGACY)).await;
    let row = read_post(&ctx.db).await;
    let (stored, report) = settled_with_report(&sanitising, &row).await;
    assert_eq!(stored.html(), "<p><strong>vastag</strong></p>");
    let details = rewrite_details(LEGACY, Verdict::Unverified(Unverified::MissingTag), &report);

    // An admin save of the same post is under way: it holds the row's lock,
    // and the rewrite waits for it, then finds the row changed.
    let uri = ctx.config.database.uri.clone();
    let db = ctx.db.clone();
    with_second_pool(&uri, 2, |pool| async move {
        let save = pool.begin().await.expect("begin");
        execute(
            &save,
            "UPDATE posts SET content = '<p>Szerkesztő mentése</p>', title = 'Mentett cím', \
             updated_at = clock_timestamp() WHERE id = 1",
        )
        .await;
        let (written, ()) = tokio::join!(
            rewrite(&db, ContentEntity::Posts, &row, &stored, details.clone()),
            commit_once_one_waits(&pool, save),
        );
        assert!(written.expect("no error").is_none());
    })
    .await;
    let saved = post(&ctx.db, 1).await;
    assert_eq!(saved.content.as_deref(), Some("<p>Szerkesztő mentése</p>"));
    assert_eq!(saved.title, "Mentett cím");
    assert_eq!(history(&ctx.db).await, (0, 0));

    // Read again, the row takes the new body with its revision.
    let row = read_post(&ctx.db).await;
    let stored = settled(&sanitising, &row).await;
    let saved = rewrite(&ctx.db, ContentEntity::Posts, &row, &stored, Map::new())
        .await
        .expect("no error")
        .expect("written");
    assert_eq!(saved.revision.reason, "update");
    assert_eq!(saved.entry.actor_kind, "system");
    assert_eq!(history(&ctx.db).await, (1, 1));
}

/// The bytes that a write outside the write service leaves, at the fixed
/// point, so that a later retag of them is possible.
const HAND_WRITTEN: &str = "<p>Kézzel írt</p>";

/// Inserts row `id` of `entity` with `body` and no tag.
async fn insert_row(db: &impl ConnectionTrait, entity: ContentEntity, id: i64, body: &str) {
    match entity {
        ContentEntity::Posts => insert_post(db, id, Some(body)).await,
        ContentEntity::Pages => {
            execute(
                db,
                &format!(
                    "INSERT INTO pages (id, title, slug, content) VALUES \
                     ({id}, 'Oldal {id}', 'oldal-{id}', '{body}')"
                ),
            )
            .await;
        }
    }
}

/// Row `id` of `entity` as `read_batch` reads it.
async fn read_row(db: &DatabaseConnection, entity: ContentEntity, id: i64) -> StoredRow {
    let one = ReadBatches {
        rows: NonZeroU64::new(1).expect("positive"),
        bytes: 1 << 20,
    };
    let mut rows = read_batch(db, entity, id - 1, one).await.expect("a read");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = rows.remove(0);
    assert_eq!(row.id, id);
    row
}

/// `S(normalise(body))` of `row` of `entity` with its tag for that row.
async fn settled_for(
    sanitising: &ContentSanitising,
    entity: ContentEntity,
    row: &StoredRow,
) -> StoredContent {
    let body = row.content.clone().expect("a body");
    match sanitising
        .renormalise(entity, row.id, body)
        .await
        .expect("no panic")
        .expect("a permit")
    {
        Renormalised::Settled(settled) => settled.stored,
        Renormalised::Refused(refusal) => panic!("{refusal:?}"),
    }
}

/// The columns of row `id` of `entity` that a save or the task changes, as
/// text: the title, the body, its policy and tag, `updated_at` and
/// `updated_by`.
async fn columns(db: &DatabaseConnection, entity: ContentEntity, id: i64) -> Vec<Option<String>> {
    let names = [
        "title",
        "content",
        "content_policy",
        "content_mac",
        "updated_at",
        "updated_by",
    ];
    let sql = format!(
        "SELECT {} FROM {} WHERE id = {id}",
        names
            .map(|name| format!("{name}::text AS {name}"))
            .join(", "),
        entity.as_str()
    );
    let row = db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
        .await
        .expect(&sql)
        .expect("the row");
    names
        .iter()
        .map(|name| row.try_get::<Option<String>>("", name).expect(name))
        .collect()
}

/// A write of the task, for
/// [`every_write_loses_to_a_change_of_its_time_alone_or_of_its_bytes_alone`].
#[derive(Debug, Clone, Copy)]
enum TaskWrite {
    /// A new tag over bytes at the fixed point (`retag`).
    Retag,
    /// A new body with its revision (`rewrite`).
    Rewrite,
}

/// A change that comes between the task's read and its write.
#[derive(Debug, Clone, Copy)]
enum Change {
    /// An admin save that changed the title alone: `updated_at` is new, the
    /// bytes are the ones read.
    TimeAlone,
    /// A write outside the write service that changed the bytes and left
    /// `updated_at` as it was.
    BytesAlone,
}

impl Change {
    /// The statement that makes the change in row `id` of `entity`.
    fn sql(self, entity: ContentEntity, id: i64) -> String {
        let table = entity.as_str();
        match self {
            Self::TimeAlone => format!(
                "UPDATE {table} SET title = 'Mentett cím', updated_at = clock_timestamp() \
                 WHERE id = {id}"
            ),
            Self::BytesAlone => {
                format!("UPDATE {table} SET content = '{HAND_WRITTEN}' WHERE id = {id}")
            }
        }
    }
}

/// Makes `write` of the task over `row` of `entity` with `stored`, and says
/// whether it wrote.
async fn write_row(
    db: &DatabaseConnection,
    write: TaskWrite,
    entity: ContentEntity,
    row: &StoredRow,
    stored: &StoredContent,
) -> bool {
    match write {
        TaskWrite::Retag => retag(db, entity, row, stored).await.expect("no error"),
        TaskWrite::Rewrite => rewrite(db, entity, row, stored, Map::new())
            .await
            .expect("no error")
            .is_some(),
    }
}

#[tokio::test]
async fn every_write_loses_to_a_change_of_its_time_alone_or_of_its_bytes_alone() {
    with_app(|_router, ctx| async move {
        let sanitising = content_sanitising(&ctx).expect("the app's");
        let mut id = 0;
        for entity in ContentEntity::ALL {
            for write in [TaskWrite::Retag, TaskWrite::Rewrite] {
                for change in [Change::TimeAlone, Change::BytesAlone] {
                    id += 1;
                    let body = match write {
                        TaskWrite::Retag => FIXED,
                        TaskWrite::Rewrite => LEGACY,
                    };
                    insert_row(&ctx.db, entity, id, body).await;
                    let row = read_row(&ctx.db, entity, id).await;
                    let stored = settled_for(&sanitising, entity, &row).await;
                    execute(&ctx.db, &change.sql(entity, id)).await;
                    let changed = columns(&ctx.db, entity, id).await;
                    let case = format!("{entity:?} {write:?} {change:?}");
                    assert!(
                        !write_row(&ctx.db, write, entity, &row, &stored).await,
                        "{case}"
                    );
                    // The change stands as it was made: no tag, no new body.
                    assert_eq!(columns(&ctx.db, entity, id).await, changed, "{case}");
                    assert_eq!(changed[3], None, "{case}: no tag");
                }
            }
        }
        assert_eq!(history(&ctx.db).await, (0, 0));

        // Read again, every row of both tables takes its write.
        for entity in ContentEntity::ALL {
            for (write, id) in [(TaskWrite::Retag, 1), (TaskWrite::Rewrite, 3)] {
                let id = id + if entity == ContentEntity::Pages { 4 } else { 0 };
                let row = read_row(&ctx.db, entity, id).await;
                let stored = settled_for(&sanitising, entity, &row).await;
                assert!(
                    write_row(&ctx.db, write, entity, &row, &stored).await,
                    "{entity:?} {write:?}"
                );
                let written = columns(&ctx.db, entity, id).await;
                assert_eq!(written[1].as_deref(), Some(stored.html()));
                assert!(written[3].is_some(), "{entity:?} {write:?}: tagged");
            }
        }
        assert_eq!(history(&ctx.db).await, (2, 2), "one rewrite per table");
    })
    .await;
}

#[tokio::test]
async fn a_write_refuses_a_tag_made_for_other_bytes_before_any_query() {
    with_app(|_router, ctx| async move {
        let sanitising = content_sanitising(&ctx).expect("the app's");
        insert_post(&ctx.db, 1, Some(LEGACY)).await;
        let row = read_post(&ctx.db).await;
        // `S(normalise(LEGACY))` is other bytes than the row's: a retag
        // with it would tag bytes that the row does not hold.
        let stored = settled(&sanitising, &row).await;
        let error = retag(&ctx.db, ContentEntity::Posts, &row, &stored)
            .await
            .expect_err("refused");
        let ModelError::Any(error) = error else {
            panic!("{error:?}");
        };
        assert!(error.downcast_ref::<NotTheReadBody>().is_some(), "{error}");
        assert_eq!(post(&ctx.db, 1).await.content_mac, None);
        let mut without_body = row.clone();
        without_body.content = None;
        assert!(
            rewrite(
                &ctx.db,
                ContentEntity::Posts,
                &without_body,
                &stored,
                Map::new()
            )
            .await
            .is_err()
        );
        assert_eq!(history(&ctx.db).await, (0, 0));
    })
    .await;
}

#[tokio::test]
async fn each_table_s_entry_for_the_new_tags_is_the_system_s_about_that_table() {
    with_app(|_router, ctx| async move {
        // One entry per table, about the whole table as the import's are, so
        // that the activity log's type filter finds it (research: DECISIONS
        // R71 (D339)).
        for (entity, count) in [(ContentEntity::Posts, 2), (ContentEntity::Pages, 1)] {
            let mut details = Map::new();
            details.insert("task".to_owned(), "content_normalize".into());
            details.insert("retagged".to_owned(), count.into());
            let entry = record_retags(&ctx.db, entity, details.clone())
                .await
                .expect("written");
            assert_eq!(entry.actor_kind, "system");
            assert_eq!(entry.actor_id, None);
            assert_eq!(entry.action, "update");
            assert_eq!(entry.entity_type.as_deref(), Some(entity.as_str()));
            assert_eq!(entry.entity_id, None);
            assert_eq!(entry.revision_id, None);
            assert_eq!(entry.label, None);
            assert_eq!(entry.details, Some(serde_json::Value::Object(details)));
        }
        assert_eq!(history(&ctx.db).await, (0, 2));
    })
    .await;
}
