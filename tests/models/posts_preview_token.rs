//! A post's link columns and a draft's new preview token in the `posts` model
//! (parity POS-H06, POS-H07; ADR 0011 §4, §5, ADR 0018 §1.5, ADR 0068):
//! `Model::find_live_link_row` reads the id, the state, the author and the
//! token of a live post only, into a row whose `Debug` form hides the token;
//! `ActiveModel::regenerate_preview_token`, given only the id, gives a
//! draft a new 32-character token, different from the old one, writes one
//! `preview_link_regenerated` entry labelled with the title, with the actor
//! and the request id, and no revision, leaves every other column alone,
//! `updated_at` and `updated_by` included, and refuses a published post
//! (`NotDraft`), a missing or trashed one (`EntityNotFound`) and an active
//! model without an id before any write; a refused entry takes the new token
//! back; and a publishing save that holds the row first makes the replacement
//! wait and then refuse. Every post is invented.

use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::Role,
        post_links::PreviewTokenRefusal,
    },
    models::{
        activity_log,
        posts::{ActiveModel, EditPostError, Entity, LinkRow, Model, refused_regeneration},
        revisions,
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    TransactionTrait,
};

use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    safety_net::assert_refused_entry_fails,
    with_app,
};

/// The drafts 1 (with the author 7) and 2 (without one), the published post 3
/// and the trashed draft 4, each with a token of its own. Post 1 is updated
/// by account-less SQL at a fixed instant, so that a later write would show.
const POSTS: &str = "INSERT INTO authors (id, name) VALUES (7, 'Próba szakkör'); \
     INSERT INTO posts (id, title, date, color, published, author_id, index_image, \
     preview_token, updated_at, deleted_at) VALUES \
     (1, 'Vázlat', '2026-10-23 22:00+00', '#123456', false, 7, 'index/a.jpg', 'regi-1', \
      '2026-11-01 08:00+00', NULL), \
     (2, 'Szerző nélkül', NULL, '#123456', false, NULL, NULL, 'regi-2', \
      '2026-11-01 08:00+00', NULL), \
     (3, 'Megjelent', '2026-10-23 22:00+00', '#123456', true, 7, 'index/a.jpg', 'regi-3', \
      '2026-11-01 08:00+00', NULL), \
     (4, 'Lomtárban', NULL, '#123456', false, NULL, NULL, 'regi-4', \
      '2026-11-01 08:00+00', '2026-11-02 08:00+00')";

/// Replaces the token of post `id` as `actor` in a transaction of its own,
/// committed only when it succeeds. Only the id goes in, as the route passes
/// it: the method locks and reads the row itself.
async fn regenerate(db: &DatabaseConnection, id: i64, actor: Actor) -> ModelResult<Model> {
    let txn = db.begin().await.expect("begin");
    let outcome = ActiveModel {
        id: sea_orm::ActiveValue::Unchanged(id),
        ..Default::default()
    }
    .regenerate_preview_token(&txn, actor, Some("elonezet-1".to_owned()))
    .await;
    if outcome.is_ok() {
        txn.commit().await.expect("commit");
    } else {
        txn.rollback().await.expect("roll back");
    }
    outcome
}

/// The stored post `id`, trashed or not.
async fn stored(db: &DatabaseConnection, id: i64) -> Model {
    Entity::find_by_id(id)
        .one(db)
        .await
        .expect("read the post")
        .expect("the post exists")
}

/// The activity entries about post `id`, oldest first.
async fn entries(db: &DatabaseConnection, id: i64) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("posts"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("read the entries")
}

#[tokio::test]
async fn the_link_row_is_the_live_posts_id_state_author_and_token() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(POSTS).await.expect("the posts");
        let row = |id, published, author_id: Option<i64>, token: &str| LinkRow {
            id,
            published,
            author_id,
            preview_token: token.to_owned(),
        };
        for expected in [
            row(1, false, Some(7), "regi-1"),
            row(2, false, None, "regi-2"),
            row(3, true, Some(7), "regi-3"),
        ] {
            let found = Model::find_live_link_row(db, expected.id).await;
            assert_eq!(found.expect("live"), expected);
        }
        // From a stored row, as the replacement answers it.
        assert_eq!(
            LinkRow::from(stored(db, 2).await),
            row(2, false, None, "regi-2")
        );
        // Its `Debug` form, which a failed assertion prints, hides the token.
        let printed = format!("{:?}", row(1, false, Some(7), "regi-1"));
        assert_eq!(
            printed,
            "LinkRow { id: 1, published: false, author_id: Some(7), preview_token: <redacted> }"
        );
        for missing in [4, 5, 0, -1] {
            let found = Model::find_live_link_row(db, missing).await;
            assert!(
                matches!(found, Err(ModelError::EntityNotFound)),
                "{missing}: {found:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_new_token_ends_the_old_link_with_one_entry_and_nothing_else_changes() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(POSTS).await.expect("the posts");
        let writer = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        let before = stored(db, 1).await;

        let first = regenerate(db, 1, Actor::User(writer.id))
            .await
            .expect("replaced");
        assert_eq!(first, stored(db, 1).await, "it answers the stored row");
        assert_eq!(first.preview_token.len(), 32);
        assert!(
            first
                .preview_token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric()),
            "{}",
            first.preview_token
        );
        assert_ne!(first.preview_token, before.preview_token);
        // The old token no longer names the post (POS-H06).
        let old = Entity::find()
            .filter(backend3::models::posts::Column::PreviewToken.eq("regi-1"))
            .one(db)
            .await
            .expect("read by the old token");
        assert_eq!(old, None);
        // Nothing but the token changed: no `updated_at`, no `updated_by` (ADR 0068).
        let unchanged = Model {
            preview_token: before.preview_token.clone(),
            ..first.clone()
        };
        assert_eq!(unchanged, before);

        // A second replacement as the system: another token again.
        let second = regenerate(db, 1, Actor::System).await.expect("replaced");
        assert_ne!(second.preview_token, first.preview_token);

        let logged = entries(db, 1).await;
        let actions: Vec<_> = logged.iter().map(|entry| entry.action.as_str()).collect();
        assert_eq!(
            actions,
            [Action::PreviewLinkRegenerated.as_str(); 2],
            "{logged:?}"
        );
        let entry = &logged[0];
        assert_eq!(
            (entry.actor_kind.as_str(), entry.actor_id),
            ("user", Some(writer.id))
        );
        assert_eq!(
            (logged[1].actor_kind.as_str(), logged[1].actor_id),
            ("system", None)
        );
        assert_eq!(entry.label.as_deref(), Some("Vázlat"));
        assert_eq!(entry.request_id.as_deref(), Some("elonezet-1"));
        assert_eq!((entry.revision_id, entry.ip), (None, None));
        // No revision: the token is no content field (ADR 0068).
        let history = revisions::Model::for_record(db, "posts", 1)
            .await
            .expect("revisions");
        assert!(history.is_empty(), "{history:?}");
        // The entry never holds the token.
        for entry in &logged {
            let text = format!("{:?} {:?}", entry.label, entry.details);
            for token in [&before.preview_token, &first.preview_token] {
                assert!(!text.contains(token.as_str()), "{text}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_draft_without_an_author_gets_a_new_token_too() {
    // The link waits for an author (D14), the token does not: a draft that
    // had one may have lost it, and its old link must still be endable.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(POSTS).await.expect("the posts");
        let post = regenerate(db, 2, Actor::System).await.expect("replaced");
        assert_ne!(post.preview_token, "regi-2");
        assert_eq!(entries(db, 2).await.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn a_published_missing_or_trashed_post_and_a_model_without_an_id_write_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(POSTS).await.expect("the posts");

        let published = regenerate(db, 3, Actor::System)
            .await
            .expect_err("published");
        assert_eq!(
            refused_regeneration(&published),
            Some(PreviewTokenRefusal::NotDraft)
        );
        assert_eq!(stored(db, 3).await.preview_token, "regi-3");

        for gone in [4, 5] {
            let txn = db.begin().await.expect("begin");
            let outcome = ActiveModel {
                id: sea_orm::ActiveValue::Unchanged(gone),
                ..Default::default()
            }
            .regenerate_preview_token(&txn, Actor::System, None)
            .await;
            txn.rollback().await.expect("roll back");
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "{gone}: {outcome:?}"
            );
        }
        assert_eq!(stored(db, 4).await.preview_token, "regi-4");

        let txn = db.begin().await.expect("begin");
        let outcome = ActiveModel::default()
            .regenerate_preview_token(&txn, Actor::System, None)
            .await;
        txn.rollback().await.expect("roll back");
        let error = outcome.expect_err("no id");
        assert!(
            matches!(&error, ModelError::Any(source)
                if source.downcast_ref::<EditPostError>() == Some(&EditPostError::NoId)),
            "{error:?}"
        );
        assert_eq!(refused_regeneration(&error), None);
        assert_eq!(refused_regeneration(&ModelError::EntityNotFound), None);

        for id in 1..=4 {
            let logged = entries(db, id).await;
            assert!(logged.is_empty(), "{id}: {logged:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_refused_entry_takes_the_new_token_back() {
    // ADR 0011 §5: the entry is written in the replacement's own transaction.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(POSTS).await.expect("the posts");
        assert_refused_entry_fails(db, "posts", async |txn| {
            ActiveModel {
                id: sea_orm::ActiveValue::Unchanged(1),
                ..Default::default()
            }
            .regenerate_preview_token(txn, Actor::System, None)
            .await
            .map(|_| ())
        })
        .await;
        assert_eq!(stored(db, 1).await.preview_token, "regi-1");
        let logged = entries(db, 1).await;
        assert!(logged.is_empty(), "{logged:?}");
    })
    .await;
}

#[tokio::test]
async fn a_replacement_waits_for_a_save_that_publishes_the_draft_and_is_then_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(POSTS).await.expect("the posts");
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 2, |pool| async move {
            let first = pool.begin().await.expect("begin");
            Model::lock_live_by_id(&first, 1).await.expect("live");
            first
                .execute_unprepared("UPDATE posts SET published = true WHERE id = 1")
                .await
                .expect("publish");
            let second = pool.begin().await.expect("begin");
            let (outcome, ()) = tokio::join!(
                ActiveModel {
                    id: sea_orm::ActiveValue::Unchanged(1),
                    ..Default::default()
                }
                .regenerate_preview_token(&second, Actor::System, None),
                commit_once_one_waits(db, first)
            );
            second.rollback().await.expect("roll back");
            let error = outcome.expect_err("published while it waited");
            assert_eq!(
                refused_regeneration(&error),
                Some(PreviewTokenRefusal::NotDraft)
            );
        })
        .await;
        assert_eq!(stored(db, 1).await.preview_token, "regi-1");
    })
    .await;
}
