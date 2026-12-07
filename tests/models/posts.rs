//! The `posts` and `post_labels` models (ADR 0009, ADR 0011 §3; parity
//! POS-H11): the live finders leave trashed posts out and keep drafts, an
//! insert through the entities leaves the rest to the database's defaults,
//! the file-owner registry finds a post's files in the column that stores them
//! (ADR 0011 §6), and `App::truncate` empties both tables before the authors
//! and labels they refer to. Every name is invented.

use backend3::{
    app::App,
    domain::{media_rules::EntityImageFolder, owned_files::FILE_OWNERS},
    models::{
        authors, labels,
        owned_files::is_referenced,
        post_labels,
        posts::{self, Model},
    },
};
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, DatabaseConnection, EntityTrait,
    PaginatorTrait,
};

use crate::support::{
    owned_file_probes::{new_name, path, stored},
    with_app,
};

/// The author 1, the label 1 and three posts with that label: the published
/// post 1, the draft 2 and the trashed, published post 3.
async fn insert_posts(db: &DatabaseConnection) {
    db.execute_unprepared(
        "INSERT INTO authors (id, name) VALUES (1, 'Próba szakkör'); \
         INSERT INTO labels (id, name, color) VALUES (1, 'Hírek', '#123456'); \
         INSERT INTO posts (id, title, color, preview_token, published, author_id, date, \
         index_image, deleted_at) VALUES \
         (1, 'Közzétett', '#123456', 'egy', true, 1, '2026-12-06 23:00+00', 'index/a.jpg', NULL), \
         (2, 'Piszkozat', '#123456', 'ketto', false, NULL, NULL, NULL, NULL), \
         (3, 'Törölt', '#123456', 'harom', true, 1, '2026-12-06 23:00+00', 'index/b.jpg', \
         '2026-12-07 08:00+00'); \
         INSERT INTO post_labels (post_id, label_id) VALUES (1, 1), (2, 1), (3, 1)",
    )
    .await
    .expect("the posts");
}

#[tokio::test]
async fn the_live_finders_keep_drafts_and_leave_trashed_posts_out() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_posts(db).await;
        let mut live: Vec<i64> = Model::find_live()
            .all(db)
            .await
            .expect("live posts")
            .iter()
            .map(|post| post.id)
            .collect();
        live.sort_unstable();
        assert_eq!(live, [1, 2]);
        for (id, title) in [(1, "Közzétett"), (2, "Piszkozat")] {
            let found = Model::find_live_by_id(db, id).await.expect(title);
            assert_eq!((found.id, found.title.as_str()), (id, title));
        }
        for missing in [3, 4, 0, -1] {
            assert!(
                matches!(
                    Model::find_live_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn an_insert_leaves_the_unset_columns_to_the_database() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let label = labels::ActiveModel {
            name: Set("Hírek".to_owned()),
            color: Set("#123456".to_owned()),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("a label");
        let post = posts::ActiveModel {
            title: Set("Próba".to_owned()),
            color: Set("#123456".to_owned()),
            preview_token: Set("egy".to_owned()),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("a draft");
        assert_eq!(post.images, serde_json::json!([]));
        assert_eq!(post.content_text, "");
        assert!(!post.published && !post.featured);
        assert_eq!(
            (post.content, post.date, post.author_id),
            (None, None, None)
        );
        // One statement, one instant, from PostgreSQL's clock.
        assert_eq!(post.created_at, post.updated_at);

        let link = post_labels::ActiveModel {
            post_id: Set(post.id),
            label_id: Set(label.id),
        }
        .insert(db)
        .await
        .expect("a link");
        assert_eq!((link.post_id, link.label_id), (post.id, label.id));
    })
    .await;
}

#[tokio::test]
async fn the_file_owner_registry_finds_a_posts_files_in_their_own_folders() {
    // With the two folders of the production registry swapped, the worker
    // would look for a gallery file in `index_image` and remove it while a
    // post still shows it.
    const INDEX: EntityImageFolder = EntityImageFolder::PostIndexImages;
    const GALLERY: EntityImageFolder = EntityImageFolder::PostImages;
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let trashed_at = "2026-12-07T08:00:00+00:00".parse().expect("an instant");
        for (token, deleted_at) in [("live", None), ("trashed", Some(trashed_at))] {
            let (index, gallery) = (new_name(), new_name());
            posts::ActiveModel {
                title: Set("Próba".to_owned()),
                color: Set("#123456".to_owned()),
                preview_token: Set(token.to_owned()),
                index_image: Set(Some(stored(INDEX, &index))),
                images: Set(serde_json::json!([stored(GALLERY, &gallery)])),
                deleted_at: Set(deleted_at),
                ..Default::default()
            }
            .insert(db)
            .await
            .expect(token);
            for (file, expected) in [
                (path(INDEX, &index), true),
                (path(GALLERY, &gallery), true),
                // The same names in the other folder are other files.
                (path(GALLERY, &index), false),
                (path(INDEX, &gallery), false),
            ] {
                assert_eq!(
                    is_referenced(db, FILE_OWNERS, &file).await.expect("query"),
                    expected,
                    "{token}: {file}"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_posts_and_what_they_refer_to() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_posts(db).await;
        App::truncate(&ctx).await.expect("truncate");
        for left in [
            post_labels::Entity::find().count(db).await,
            posts::Entity::find().count(db).await,
            labels::Entity::find().count(db).await,
            authors::Entity::find().count(db).await,
        ] {
            assert_eq!(left.expect("count"), 0);
        }
    })
    .await;
}
