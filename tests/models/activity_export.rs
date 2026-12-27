//! Tests of the reads of the `export_activity` task
//! (`models::activity_export`), on a per-test database: where a batch goes on
//! when entries share their instant or their record, which step about an item
//! of the media trash is the next one, and that the listed and the counted
//! entries together are the whole log.
//!
//! What the task makes of them is tested in `tests/tasks/export_activity.rs`.

use backend3::{
    domain::{activity::Action, activity_export::Change, authz::Role},
    models::activity_export::{
        by_record, by_time, count_listed, counted, first_instant, media_backwards, resources,
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::app::AppContext;
use sea_orm::ConnectionTrait as _;

use crate::support::{admin_probe::account_with, with_app};

/// The instant of an RFC 3339 text.
fn at(text: &str) -> DateTime<Utc> {
    text.parse().expect("an instant")
}

/// The instant from which on the tests list.
fn since() -> DateTime<Utc> {
    at("2027-01-15T20:30:00Z")
}

/// Fills the log from `rows`, each the entry's id, its seconds after
/// [`since`], who wrote it (`user`, `system` or `import`), its action, and
/// its table and id as SQL.
async fn fill(ctx: &AppContext, rows: &[(i64, i64, &str, &str, &str)]) {
    let user = account_with(ctx, "ismert@example.test", &[Role::Admin], &[], |_| {}).await;
    for (id, seconds, kind, action, entity) in rows {
        let instant = (since() + TimeDelta::seconds(*seconds)).to_rfc3339();
        let actor = if *kind == "user" {
            user.id.to_string()
        } else {
            "NULL".to_owned()
        };
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO activity_log \
                 (id, occurred_at, actor_id, actor_kind, action, entity_type, entity_id) \
                 OVERRIDING SYSTEM VALUE \
                 VALUES ({id}, '{instant}', {actor}, '{kind}', '{action}', {entity})"
            ))
            .await
            .expect("write the entry");
    }
}

/// The ids of the entries of `changes`.
fn ids(changes: &[Change]) -> Vec<i64> {
    changes.iter().map(|change| change.entry).collect()
}

#[tokio::test]
async fn an_empty_log_has_no_first_instant() {
    with_app(|_router, ctx| async move {
        assert_eq!(first_instant(&ctx.db).await.expect("query"), None);
        fill(
            &ctx,
            &[
                (1, 5, "user", "create", "'labels', 1"),
                (2, 0, "import", "import", "'posts', NULL"),
            ],
        )
        .await;
        assert_eq!(first_instant(&ctx.db).await.expect("query"), Some(since()));
    })
    .await;
}

/// Entries of one transaction share their instant, and an id says nothing
/// about the time: the sequence may give a later one to an earlier commit.
#[tokio::test]
async fn a_batch_goes_on_behind_the_last_entry_of_the_one_before() {
    with_app(|_router, ctx| async move {
        fill(
            &ctx,
            &[
                (1, 9, "user", "update", "'labels', 7"),
                (2, 0, "user", "update", "'labels', 7"),
                (3, 0, "user", "update", "'labels', 5"),
                (4, 0, "user", "update", "'labels', 7"),
                (5, 0, "user", "update", "'labels', NULL"),
                (6, -1, "user", "update", "'labels', 5"),
                (7, 3, "user", "media_rename", "NULL, NULL"),
                (8, 3, "user", "media_move", "NULL, NULL"),
                (9, 3, "user", "update", "'authors', 5"),
            ],
        )
        .await;
        let db = &ctx.db;
        for limit in [1, 2, 100] {
            let (mut timed, mut media, mut labels) = (Vec::new(), Vec::new(), Vec::new());
            loop {
                let read = by_time(db, since(), timed.last(), limit).await;
                let read = read.expect("a batch");
                assert!(read.len() <= limit as usize);
                if read.is_empty() {
                    break;
                }
                timed.extend(read);
            }
            loop {
                let read = media_backwards(db, since(), media.last(), limit).await;
                let read = read.expect("a batch");
                if read.is_empty() {
                    break;
                }
                media.extend(read);
            }
            loop {
                let read = by_record(db, since(), "labels", labels.last(), limit).await;
                let read = read.expect("a batch");
                if read.is_empty() {
                    break;
                }
                labels.extend(read);
            }
            assert_eq!(ids(&timed), [2, 3, 4, 5, 7, 8, 9, 1], "by {limit}");
            assert_eq!(ids(&media), [8, 7], "by {limit}");
            // The entry about the whole table comes first.
            assert_eq!(ids(&labels), [5, 3, 2, 4, 1], "by {limit}");
        }
        let found = resources(db, since()).await.expect("query");
        assert_eq!(Vec::from_iter(found), ["authors", "labels"]);
        assert_eq!(count_listed(db, since()).await.expect("query"), 8);
    })
    .await;
}

#[tokio::test]
async fn a_delete_knows_the_next_step_about_its_own_item() {
    with_app(|_router, ctx| async move {
        fill(
            &ctx,
            &[
                // Restored, deleted once more, and purged by the clean-up.
                (1, 1, "user", "media_delete", "'media', 1"),
                (2, 2, "user", "media_restore", "'media', 1"),
                (3, 3, "user", "media_delete", "'media', 1"),
                (4, 4, "system", "media_purge", "'media', 1"),
                // Still in the trash, whatever happened to others with its id.
                (5, 5, "user", "media_delete", "'media', 2"),
                (6, 6, "user", "purge", "'labels', 2"),
                (7, 7, "user", "media_restore", "'media', 3"),
            ],
        )
        .await;
        let read = by_time(&ctx.db, since(), None, 100).await.expect("a batch");
        let steps: Vec<_> = read
            .iter()
            .map(|change| (change.entry, change.next_step))
            .collect();
        assert_eq!(
            steps,
            [
                (1, Some(Action::MediaRestore)),
                (2, None),
                (3, Some(Action::MediaPurge)),
                (5, None),
                (6, None),
                (7, None),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_listed_and_the_counted_entries_are_the_whole_log() {
    with_app(|_router, ctx| async move {
        fill(
            &ctx,
            &[
                (1, -1, "system", "update", "'posts', 1"),
                (2, 0, "import", "import", "'posts', NULL"),
                (3, 0, "import", "import", "'pages', NULL"),
                (4, 1, "system", "update", "'posts', NULL"),
                (5, 1, "system", "update", "'posts', NULL"),
                (6, 1, "user", "login", "NULL, NULL"),
                (7, 1, "user", "create", "'users', 9"),
                (8, 1, "user", "roles_changed", "'users', 9"),
            ],
        )
        .await;
        let counted = counted(&ctx.db, since()).await.expect("query");
        let kinds: Vec<_> = counted
            .iter()
            .map(|kind| {
                (
                    kind.actor_kind.as_str(),
                    kind.entity_type.as_deref(),
                    kind.action.as_str(),
                    kind.entries,
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("import", Some("pages"), "import", 1),
                ("import", Some("posts"), "import", 1),
                ("system", Some("posts"), "update", 2),
                ("user", Some("users"), "roles_changed", 1),
                ("user", None, "login", 1),
            ]
        );
        assert_eq!(count_listed(&ctx.db, since()).await.expect("query"), 1);
        let read = by_time(&ctx.db, since(), None, 100).await.expect("a batch");
        assert_eq!(ids(&read), [7]);
    })
    .await;
}
