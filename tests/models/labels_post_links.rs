//! A label's links to its posts across the label's trash (parity LBL-04,
//! LBL-05; ADR 0011 §3, §6): moving a label to the trash and back leaves its
//! links, its posts and their history as they are; the purge removes its links
//! and nothing else of the posts; `find_live_of_posts`, the read of a post's
//! labels that public answers use, leaves a label in the trash out while its
//! link stays, by post and by label id, descending (POS-H17), for any number
//! of posts; `live_post_count`, the number that the delete's question warns
//! with, counts the live posts, drafts included, of a live label only; and
//! `live_post_count_of_any`, that of the question about several selected
//! labels, counts each live post that carries at least one of the live labels
//! once. Every label and post is invented.

use std::collections::BTreeMap;

use backend3::{
    domain::activity::Actor,
    models::{
        labels::{ActiveModel, Model},
        posts, revisions,
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{ActiveValue, ConnectionTrait, DatabaseConnection, TransactionTrait};

use super::posts_write::{create, insert_links, label_ids, links, scalar, stored};
use crate::support::with_app;

/// Runs one step of the trash on label `id` as the system in a transaction of
/// its own, and commits it.
///
/// - `db`: the pool.
/// - `id`: the label.
/// - `step`: `delete`, `restore` or `purge`.
async fn label_step(db: &DatabaseConnection, id: i64, step: &str) {
    let label = ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    };
    let txn = db.begin().await.expect("begin");
    let done = match step {
        "delete" => label.move_to_trash(&txn, Actor::System, None).await,
        "restore" => label.restore(&txn, Actor::System, None).await,
        "purge" => label.purge(&txn, Actor::System, None).await,
        other => panic!("no step {other}"),
    };
    done.unwrap_or_else(|error| panic!("{step} label {id}: {error}"));
    txn.commit().await.expect("commit");
}

/// Moves post `id` to the trash as the system, or brings it back.
///
/// - `db`: the pool.
/// - `id`: the post.
/// - `trashed`: `true` to move it into the trash, `false` to restore it.
async fn post_step(db: &DatabaseConnection, id: i64, trashed: bool) {
    let post = posts::ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    };
    let txn = db.begin().await.expect("begin");
    let done = if trashed {
        post.move_to_trash(&txn, Actor::System, None).await
    } else {
        post.restore(&txn, Actor::System, None).await
    };
    done.unwrap_or_else(|error| panic!("post {id}, trashed {trashed}: {error}"));
    txn.commit().await.expect("commit");
}

/// What a post's history and audit columns hold: its `updated_at`, the number
/// of its revisions and the label ids of the newest one.
async fn post_history(db: &DatabaseConnection, id: i64) -> (String, usize, serde_json::Value) {
    let revisions = revisions::Model::for_record(db, "posts", id)
        .await
        .expect("the revisions");
    let newest = revisions
        .iter()
        .max_by_key(|revision| revision.revision_no)
        .expect("a revision");
    (
        stored(db, id).await.updated_at.to_rfc3339(),
        revisions.len(),
        newest.snapshot["label_ids"].clone(),
    )
}

/// The ids of the live labels of each of `posts`, as public answers read
/// them.
async fn public_labels(db: &DatabaseConnection, posts: &[i64]) -> BTreeMap<i64, Vec<i64>> {
    Model::find_live_of_posts(db, posts)
        .await
        .expect("the labels")
        .into_iter()
        .map(|(post, labels)| (post, labels.iter().map(|label| label.id).collect()))
        .collect()
}

/// The number of live posts of label `id`.
async fn count(db: &DatabaseConnection, id: i64) -> ModelResult<i64> {
    Model::live_post_count(db, id).await
}

#[tokio::test]
async fn a_label_in_the_trash_keeps_its_links_and_a_restore_brings_every_one_back() {
    // ADR 0011 §3: "Restoring the label brings the links back, because soft
    // delete never touched `post_labels`."
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let both = create(db, &links(&[2, 3], None)).await.id;
        let only = create(db, &links(&[2], None)).await.id;
        let other = create(db, &links(&[3], None)).await.id;
        let posts = [both, only, other];
        let before = [
            post_history(db, both).await,
            post_history(db, only).await,
            post_history(db, other).await,
        ];
        let expected = BTreeMap::from([(both, vec![3, 2]), (only, vec![2]), (other, vec![3])]);
        assert_eq!(public_labels(db, &posts).await, expected);

        label_step(db, 2, "delete").await;
        assert_eq!(label_ids(db, both).await, [2, 3]);
        assert_eq!(label_ids(db, only).await, [2]);
        // Public answers leave the label out; a post with no other label has
        // no entry.
        assert_eq!(
            public_labels(db, &posts).await,
            BTreeMap::from([(both, vec![3]), (other, vec![3])])
        );

        label_step(db, 2, "restore").await;
        assert_eq!(label_ids(db, both).await, [2, 3]);
        assert_eq!(label_ids(db, only).await, [2]);
        assert_eq!(public_labels(db, &posts).await, expected);
        // Neither step is a save of the posts (ADR 0011 §4).
        let after = [
            post_history(db, both).await,
            post_history(db, only).await,
            post_history(db, other).await,
        ];
        assert_eq!(after, before);
    })
    .await;
}

#[tokio::test]
async fn a_purge_removes_the_label_s_links_and_leaves_the_posts_and_their_history() {
    // ADR 0011 §6: "deletes the row, its `post_labels` rows and its
    // revisions"; the posts' revisions keep the id, which the history shows
    // as purged.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let both = create(db, &links(&[2, 3], None)).await.id;
        let only = create(db, &links(&[2], None)).await.id;
        let before = (post_history(db, both).await, post_history(db, only).await);

        label_step(db, 2, "delete").await;
        label_step(db, 2, "purge").await;
        assert_eq!(label_ids(db, both).await, [3]);
        assert_eq!(label_ids(db, only).await, Vec::<i64>::new());
        let links_left = "SELECT count(*) FROM post_labels WHERE label_id = 2";
        assert_eq!(scalar(db, links_left).await, 0);
        assert_eq!(
            scalar(db, "SELECT count(*) FROM labels WHERE id = 2").await,
            0
        );
        // The posts and the other label's links stay as they were.
        assert_eq!(
            (post_history(db, both).await, post_history(db, only).await),
            before
        );
        assert_eq!(before.0.2, serde_json::json!([2, 3]));
        assert_eq!(
            scalar(db, "SELECT count(*) FROM post_labels WHERE label_id = 3").await,
            1
        );
        assert_eq!(
            public_labels(db, &[both, only]).await,
            BTreeMap::from([(both, vec![3])])
        );
    })
    .await;
}

#[tokio::test]
async fn the_count_is_of_the_live_posts_that_carry_a_live_label() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let draft = create(db, &links(&[2], None)).await.id;
        let published = create(db, &links(&[2, 3], Some(7))).await.id;
        db.execute_unprepared(&format!(
            "UPDATE posts SET published = true WHERE id = {published}"
        ))
        .await
        .expect("published");
        let trashed = create(db, &links(&[2], None)).await.id;
        post_step(db, trashed, true).await;
        create(db, &links(&[3], None)).await;
        // A label in the trash that a live post still has (research:
        // DECISIONS R48 (D208)).
        db.execute_unprepared(&format!(
            "INSERT INTO post_labels (post_id, label_id) VALUES ({draft}, 4)"
        ))
        .await
        .expect("a link to the trashed label");

        // Drafts and published posts count; the post in the trash does not.
        assert_eq!(count(db, 2).await.expect("a count"), 2);
        assert_eq!(count(db, 3).await.expect("a count"), 2);
        assert_eq!(count(db, 5).await.expect("a count"), 0);
        for absent in [4, 404] {
            let outcome = count(db, absent).await;
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "{absent}: {outcome:?}"
            );
        }

        // The restored post counts again.
        post_step(db, trashed, false).await;
        assert_eq!(count(db, 2).await.expect("a count"), 3);
        // A label in the trash has no count; restored, the same one.
        label_step(db, 2, "delete").await;
        assert!(matches!(
            count(db, 2).await,
            Err(ModelError::EntityNotFound)
        ));
        label_step(db, 2, "restore").await;
        assert_eq!(count(db, 2).await.expect("a count"), 3);
    })
    .await;
}

#[tokio::test]
async fn the_public_read_takes_each_post_once_and_reads_nothing_for_no_post() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let first = create(db, &links(&[5, 2, 3], None)).await.id;
        let second = create(db, &links(&[], None)).await.id;
        // A repeated id, a post without labels and an id of no post.
        let read = public_labels(db, &[first, second, first, 404]).await;
        assert_eq!(read, BTreeMap::from([(first, vec![5, 3, 2])]));
        let labels = Model::find_live_of_posts(db, &[first])
            .await
            .expect("the labels");
        let names: Vec<&str> = labels[&first]
            .iter()
            .map(|label| label.name.as_str())
            .collect();
        assert_eq!(names, ["Zene", "Sport", "Hírek"]);
        assert!(public_labels(db, &[]).await.is_empty());
    })
    .await;
}

/// The number of live posts that carry at least one of the labels `ids`.
async fn count_of_any(db: &DatabaseConnection, ids: &[i64]) -> i64 {
    Model::live_post_count_of_any(db, &ids.iter().copied().collect())
        .await
        .expect("a count")
}

#[tokio::test]
async fn the_count_of_several_labels_takes_each_live_post_once() {
    // ADR 0011 §3 and ADR 0056 §3: the question of several selected labels
    // warns with the live posts that lose one of them, each once.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        // A draft that carries both labels.
        create(db, &links(&[2, 3], None)).await;
        let published = create(db, &links(&[3], Some(7))).await.id;
        db.execute_unprepared(&format!(
            "UPDATE posts SET published = true WHERE id = {published}"
        ))
        .await
        .expect("published");
        let trashed = create(db, &links(&[2, 3], None)).await.id;
        post_step(db, trashed, true).await;
        let on_the_trashed_label = create(db, &links(&[5], None)).await.id;
        db.execute_unprepared(&format!(
            "INSERT INTO post_labels (post_id, label_id) VALUES ({on_the_trashed_label}, 4)"
        ))
        .await
        .expect("a link to the trashed label");

        // The draft that carries both counts once, not twice; the post in the
        // trash not at all.
        assert_eq!(count_of_any(db, &[2, 3]).await, 2);
        assert_eq!(count_of_any(db, &[2]).await, 1);
        assert_eq!(count_of_any(db, &[3]).await, 2);
        // A label in the trash adds nothing, though a live post carries it,
        // and neither does an id of no label.
        assert_eq!(count_of_any(db, &[4]).await, 0);
        assert_eq!(count_of_any(db, &[2, 3, 4, 404]).await, 2);
        assert_eq!(count_of_any(db, &[5]).await, 1);
        assert_eq!(count_of_any(db, &[2, 3, 4, 5]).await, 3);
        // No label, no query and no post.
        assert_eq!(count_of_any(db, &[]).await, 0);

        // The restored post counts again, once; a label moved to the trash
        // stops counting, and counts again once restored.
        post_step(db, trashed, false).await;
        assert_eq!(count_of_any(db, &[2, 3]).await, 3);
        label_step(db, 3, "delete").await;
        assert_eq!(count_of_any(db, &[2, 3]).await, 2);
        label_step(db, 3, "restore").await;
        assert_eq!(count_of_any(db, &[2, 3]).await, 3);
    })
    .await;
}

#[tokio::test]
async fn the_public_read_takes_more_posts_than_postgresql_takes_parameters() {
    // The ids are one array parameter: a list longer than PostgreSQL's
    // 65,535 bind parameters is read like a short one.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let post = create(db, &links(&[2, 5], None)).await.id;
        let many: Vec<i64> = (1..=70_000).chain([post]).collect();
        assert_eq!(
            public_labels(db, &many).await,
            BTreeMap::from([(post, vec![5, 2])])
        );
    })
    .await;
}
