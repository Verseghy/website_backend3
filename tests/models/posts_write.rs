//! The post writes of the `posts` model (parity POS-F01, POS-H09, POS-H11,
//! POS-H04, POS-H14, POS-H16, SHR-10, SHR-11; ADR 0011 §2-§7, ADR 0018 §1):
//! `Model::create` and `ActiveModel::edit` pass every check of the safety-net
//! helper (`tests/support/safety_net.rs`) for a user and for the system, with
//! activity entries labelled with the title; a new post is a draft with a
//! preview token, which an edit keeps, and has the index image that the create
//! was given; an edit without a body leaves the content alone, one with a body
//! stores it with its search text, its policy and its integrity tag for the
//! post, which verifies under the ring that made it and in no other post,
//! writes the two flags, and its snapshot holds them all, the body included;
//! `ActiveModel::set_index_image` replaces the image and nothing else, and an
//! edit brings an earlier one back; `ActiveModel::add_gallery_image` puts an
//! image at the end of the gallery, also when two are added at once, and an
//! edit keeps the gallery, a PDF of the legacy data included, takes images out
//! and brings them back; a published post without a live author is refused
//! before any write; an undated draft gets its date; a save that changes only
//! the labels counts as one of the post; a label that a save adds and its
//! author are live ones, also when one goes to the trash while the save waits,
//! and a label in the trash stays on a post that has it; the row that an edit
//! reads is locked, and two edits that add one label both succeed; and an edit
//! of a missing or trashed post is `EntityNotFound`. Every post is invented.

use std::sync::Arc;

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Role,
        input::{FieldError, FieldRule},
        posts::{PostFlags, PostInput, PostRevision, PublishError},
        rich_text::{
            POLICY_VERSION, SanitizePolicy, Sanitizer,
            integrity::{
                ContentEntity, ContentIntegrity, MacKey, StoredBody, Unverified, Verdict, verify,
            },
        },
    },
    models::{
        activity_log,
        content::StoredContent,
        post_labels,
        posts::{
            ActiveModel, EditPostError, EditedImages, Entity, Model, PostEdit, refused_publish,
        },
        revisions::{self, refused_field},
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait, IntoActiveModel, QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::json;

use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, with_second_pool},
    safety_net::{SafetyNetEntity, assert_safety_net},
    with_app,
};

/// The index image of every post here, as the column stores it. No file has
/// the name: the model never opens one.
pub(super) const IMAGE: &str = "index/0f1e.jpg";

/// The address of [`IMAGE`], as an edit sends it to keep the image.
const ADDRESS: &str = "/storage/posts_images/index/0f1e.jpg";

/// What an edit sends to keep the images of a post without a gallery.
const KEPT: EditedImages<'static> = EditedImages {
    index_image: ADDRESS,
    gallery: &[],
};

/// A valid colour.
const COLOR: &str = "#1E88E5";

/// The checked input of a post without labels and author; panics on a
/// refusal.
fn input(title: &str, description: Option<&str>, date: &str, color: &str) -> PostInput {
    linked(title, description, date, &[], None, color)
}

/// [`input`] with the labels `label_ids` and the author `author_id`.
fn linked(
    title: &str,
    description: Option<&str>,
    date: &str,
    label_ids: &[i64],
    author_id: Option<i64>,
    color: &str,
) -> PostInput {
    let day = date
        .parse()
        .unwrap_or_else(|error| panic!("{date}: {error}"));
    let labels = label_ids.iter().copied();
    let flags = PostFlags::default();
    PostInput::check(
        title,
        description,
        Some(day),
        labels,
        author_id,
        color,
        flags,
    )
    .unwrap_or_else(|error| panic!("{title} {date} {color}: {error}"))
}

/// The input of a post of which only the author and the flags matter.
pub(super) fn flagged(author_id: Option<i64>, flags: PostFlags) -> PostInput {
    let day = "2026-10-24".parse().expect("a day");
    PostInput::check("Hír", None, Some(day), [], author_id, COLOR, flags).expect("valid")
}

/// The input of a post of which only the labels and the author matter.
pub(super) fn links(label_ids: &[i64], author_id: Option<i64>) -> PostInput {
    linked("Hír", None, "2026-10-24", label_ids, author_id, COLOR)
}

/// Writes the live labels 2, 3 and 5 and the live authors 7 and 8, and the
/// label 4 and the author 9 in the trash.
pub(super) async fn insert_links(db: &DatabaseConnection) {
    db.execute_unprepared(
        "INSERT INTO labels (id, name, color, deleted_at) VALUES (2, 'Hírek', '#123456', NULL), \
         (3, 'Sport', '#123456', NULL), (4, 'Törölt', '#123456', '2026-12-07 08:00+00'), \
         (5, 'Zene', '#123456', NULL); \
         INSERT INTO authors (id, name, deleted_at) VALUES (7, 'Próba szakkör', NULL), \
         (8, 'Őz szakkör', NULL), (9, 'Törölt szakkör', '2026-12-07 08:00+00')",
    )
    .await
    .expect("the labels and the authors");
}

/// The ids of the labels on post `id`.
pub(super) async fn label_ids(db: &DatabaseConnection, id: i64) -> Vec<i64> {
    post_labels::Model::label_ids(db, id)
        .await
        .expect("the labels")
}

/// Creates and commits a post as the system, and returns the stored row.
pub(super) async fn create(db: &DatabaseConnection, input: &PostInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let post = Model::create(&txn, Actor::System, input, IMAGE.to_owned(), None)
        .await
        .unwrap_or_else(|error| panic!("create {input:?}: {error}"));
    txn.commit().await.expect("commit");
    post
}

/// Saves and commits `next` over the live post `id`, which has no gallery, as
/// the system.
async fn edit(db: &DatabaseConnection, id: i64, next: &PostInput) -> Model {
    edit_gallery(db, id, next, &[])
        .await
        .unwrap_or_else(|error| panic!("edit {id}: {error}"))
}

/// Saves `next` over the live post `id` as the system, with the gallery files
/// `names`, as their addresses spell them, and commits what was written.
pub(super) async fn edit_gallery(
    db: &DatabaseConnection,
    id: i64,
    next: &PostInput,
    names: &[&str],
) -> ModelResult<Model> {
    let gallery: Vec<_> = names
        .iter()
        .map(|name| format!("/storage/posts_images/{name}"))
        .collect();
    let images = EditedImages {
        gallery: &gallery,
        ..KEPT
    };
    let txn = db.begin().await.expect("begin");
    let post = Model::lock_live_by_id(&txn, id).await.expect("live");
    let saved = post
        .into_active_model()
        .edit(&txn, Actor::System, PostEdit::new(next, images), None, None)
        .await;
    txn.commit().await.expect("commit");
    saved
}

/// The stored post `id`.
pub(super) async fn stored(db: &DatabaseConnection, id: i64) -> Model {
    Entity::find_by_id(id)
        .one(db)
        .await
        .expect("read the post")
        .expect("the post exists")
}

/// The latest activity entry about post `id`.
pub(super) async fn latest_entry(db: &DatabaseConnection, id: i64) -> activity_log::Model {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("posts"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_desc(activity_log::Column::Id)
        .one(db)
        .await
        .expect("read the entry")
        .expect("an entry")
}

/// What the scalar query `sql` answers.
pub(super) async fn scalar(db: &DatabaseConnection, sql: &str) -> i64 {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("one row")
        .try_get_by_index(0)
        .expect("a number")
}

/// The posts under the safety-net helper: each update changes all six
/// properties. The labels and the author are those of [`insert_links`].
pub(super) struct PostSaves;

impl SafetyNetEntity for PostSaves {
    type Snapshot = PostRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        let request_id = Some("posts-safety-net".to_owned());
        let first = links(&[2, 3], Some(7));
        Model::create(txn, actor, &first, IMAGE.to_owned(), request_id)
            .await
            .map(|post| post.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::lock_live_by_id(txn, id).await?;
        let title = format!("{} +", current.title);
        let next = if current.description.is_none() {
            let description = Some("Rövid leírás");
            linked(&title, description, "2026-12-01", &[3, 5], None, "#FDD835")
        } else {
            linked(&title, None, "2026-10-24", &[], Some(8), COLOR)
        };
        current
            .into_active_model()
            .edit(txn, actor, PostEdit::new(&next, KEPT), revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        [
            "author_id",
            "color",
            "date",
            "description",
            "label_ids",
            "title",
        ]
        .map(str::to_owned)
        .into()
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> PostRevision {
        let post = stored(db, id).await;
        post.revision_snapshot(db).await.expect("the snapshot")
    }

    fn label(&self, snapshot: &PostRevision) -> Option<String> {
        Some(snapshot.title.clone())
    }
}

#[tokio::test]
async fn the_post_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        insert_links(&ctx.db).await;
        let editor = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        for actor in [Actor::User(editor.id), Actor::System] {
            let id = assert_safety_net(&ctx.db, &PostSaves, actor).await;
            // Create and two updates: revisions 1 to 3, each of version 2.
            let stored: Vec<_> = revisions::Model::for_record(&ctx.db, "posts", id)
                .await
                .expect("revisions")
                .iter()
                .map(|revision| (revision.revision_no, revision.schema_version))
                .collect();
            assert_eq!(stored, [(1, 2), (2, 2), (3, 2)], "{actor:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_new_post_is_a_draft_with_a_token_that_edits_keep_and_the_history_never_holds() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let longest = "Ő".repeat(255);
        let post = create(db, &input(&longest, None, "2026-10-24", COLOR)).await;
        assert!(!post.published && !post.featured);
        assert_eq!(
            (post.author_id, post.index_image.as_deref()),
            (None, Some(IMAGE))
        );
        assert_eq!(post.preview_token.len(), 32);
        // The whole title is the entry's label.
        let entry = latest_entry(db, post.id).await;
        assert_eq!(entry.label.as_deref(), Some(longest.as_str()));

        // A token set on the active model is never written (SHR-10).
        let txn = db.begin().await.expect("begin");
        let saved = ActiveModel {
            id: ActiveValue::Unchanged(post.id),
            preview_token: ActiveValue::Set("mas".to_owned()),
            published: ActiveValue::Set(true),
            ..Default::default()
        }
        .edit(
            &txn,
            Actor::System,
            PostEdit::new(&input("Új cím", None, "2026-10-25", COLOR), KEPT),
            None,
            None,
        )
        .await
        .expect("saved");
        txn.commit().await.expect("commit");
        assert_eq!(saved.preview_token, post.preview_token);
        assert!(!saved.published);
        for revision in revisions::Model::for_record(db, "posts", post.id)
            .await
            .expect("revisions")
        {
            let text = revision.snapshot.to_string();
            assert!(!text.contains(&post.preview_token), "{text}");
        }
    })
    .await;
}

#[tokio::test]
async fn an_edit_leaves_every_other_column_and_the_label_in_the_trash_and_records_them() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // An undated draft with everything that no save writes yet, as the
        // legacy import brings it (POS-H14); the label 2 is in the trash.
        db.execute_unprepared(
            "INSERT INTO authors (id, name) VALUES (7, 'Próba szakkör'); \
             INSERT INTO labels (id, name, color, deleted_at) VALUES \
             (2, 'Törölt', '#123456', '2026-12-07 08:00+00'), (5, 'Hírek', '#123456', NULL); \
             INSERT INTO posts (id, title, color, content, content_text, preview_token, featured, \
             author_id, index_image, images) VALUES (900, 'Régi terv', '#123456', '<p>Törzs</p>', \
             'Törzs', 'regi', true, 7, 'index/0f1e.jpg', '[\"2a3b.jpg\"]'); \
             INSERT INTO post_labels (post_id, label_id) VALUES (900, 5), (900, 2)",
        )
        .await
        .expect("a draft");
        let before = stored(db, 900).await;
        let next = PostInput::check(
            "Új terv",
            Some("Leírás"),
            Some("2026-12-08".parse().expect("a day")),
            [5, 2],
            Some(7),
            COLOR,
            PostFlags {
                featured: true,
                published: false,
            },
        )
        .expect("valid");
        let saved = edit_gallery(db, 900, &next, &["2a3b.jpg"]).await;
        let saved = saved.expect("saved");
        assert_eq!(
            saved,
            Model {
                title: "Új terv".to_owned(),
                description: Some("Leírás".to_owned()),
                date: Some("2026-12-07T23:00:00+00:00".parse().expect("an instant")),
                color: COLOR.to_owned(),
                updated_at: saved.updated_at,
                ..before
            }
        );
        let revision = revisions::Model::for_record(db, "posts", 900)
            .await
            .expect("revisions")
            .pop()
            .expect("a revision");
        assert_eq!(
            revision.snapshot,
            json!({
                "title": "Új terv",
                "description": "Leírás",
                "date": "2026-12-08",
                "label_ids": [2, 5],
                "author_id": 7,
                "color": COLOR,
                "index_image": "index/0f1e.jpg",
                "images": ["2a3b.jpg"],
                "featured": true,
                "published": false,
                "content": "<p>Törzs</p>",
            })
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_with_a_body_stores_it_with_its_search_text_policy_and_tag_in_its_revision() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, &input("Hír", None, "2026-10-24", COLOR))
            .await
            .id;
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("content-v1");
        let html = sanitizer
            .sanitize("<h2>Cím</h2><p>Első&nbsp;sor</p>")
            .expect("a small body")
            .html;
        // A ring of this test's own: the tag is the ring's, whatever the app's
        // key is.
        let ring = Arc::new(
            ContentIntegrity::new(vec![MacKey::new(vec![0x3c; 32]).expect("32 bytes")])
                .expect("one key"),
        );
        let body = StoredContent::new(html, Arc::clone(&ring));
        let next = input("Hír", None, "2026-10-24", COLOR);
        let txn = db.begin().await.expect("begin");
        let post = Model::lock_live_by_id(&txn, id).await.expect("live");
        let with_body = PostEdit::new(&next, KEPT).with_content(&body);
        let saved = post
            .into_active_model()
            .edit(&txn, Actor::System, with_body, None, None)
            .await
            .expect("saved");
        txn.commit().await.expect("commit");

        assert_eq!(saved, stored(db, id).await);
        assert_eq!(
            saved.content.as_deref(),
            Some("<h2>Cím</h2><p>Első&nbsp;sor</p>")
        );
        assert_eq!(saved.content_text, "Cím Első sor");
        assert_eq!(saved.content_policy.as_deref(), Some(POLICY_VERSION));
        // The tag of the body in this post, under the ring's current key and
        // the stored policy, in the same row (ADR 0013 §6); it would not
        // verify in another post.
        assert_eq!(saved.content_mac, Some(body.tag(ContentEntity::Posts, id)));
        assert_eq!(verify(&saved.stored_body(), &ring), Verdict::Current);
        let elsewhere = StoredBody {
            id: id + 1,
            ..saved.stored_body()
        };
        assert_eq!(
            verify(&elsewhere, &ring),
            Verdict::Unverified(Unverified::Mismatch)
        );
        let revisions = revisions::Model::for_record(db, "posts", id)
            .await
            .expect("revisions");
        let [first, second] = &revisions[..] else {
            panic!("{revisions:?}");
        };
        assert_eq!(first.snapshot["content"], json!(null));
        assert_eq!(second.snapshot["content"], json!(saved.content));
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::RevisionId.eq(second.id))
            .one(db)
            .await
            .expect("read the entry")
            .expect("an entry");
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["content"] }))
        );

        // A save without a body leaves the stored one and its columns.
        let next = input("Más hír", None, "2026-10-24", COLOR);
        let kept = edit(db, id, &next).await;
        assert_eq!(
            (kept.content, kept.content_text, kept.content_policy),
            (saved.content, saved.content_text, saved.content_policy)
        );
    })
    .await;
}

#[tokio::test]
async fn a_post_is_published_only_with_a_live_author() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let published = PostFlags {
            featured: true,
            published: true,
        };
        let id = create(db, &links(&[], Some(7))).await.id;
        for author_id in [None, Some(9), Some(999)] {
            let next = flagged(author_id, published);
            let txn = db.begin().await.expect("begin");
            let created = Model::create(&txn, Actor::System, &next, IMAGE.to_owned(), None)
                .await
                .expect_err("no post to publish");
            let post = Model::lock_live_by_id(&txn, id).await.expect("live");
            let edited = post
                .into_active_model()
                .edit(&txn, Actor::System, PostEdit::new(&next, KEPT), None, None)
                .await
                .expect_err("not published");
            let checked = Model::check_new(&txn, &next)
                .await
                .expect_err("no post to publish");
            for refused in [created, edited, checked] {
                let error = Some(PublishError::AuthorRequired);
                assert_eq!(refused_publish(&refused), error, "{author_id:?}");
                assert_eq!(refused_field(&refused), None, "{author_id:?}");
            }
            // The transaction still works: nothing reached a CHECK.
            txn.commit().await.expect("commit");
        }
        assert_eq!(scalar(db, "SELECT count(*) FROM posts").await, 1);
        assert_eq!(scalar(db, "SELECT count(*) FROM revisions").await, 1);

        let saved = edit(db, id, &flagged(Some(7), published)).await;
        assert!(saved.published && saved.featured);
        assert_eq!(latest_entry(db, id).await.action(), Ok(Action::Publish));
        let saved = edit(db, id, &flagged(None, PostFlags::default())).await;
        assert!(!saved.published && !saved.featured);
        assert_eq!(latest_entry(db, id).await.action(), Ok(Action::Unpublish));
        // Another refusal is not one about publishing.
        assert_eq!(refused_publish(&ModelError::EntityNotFound), None);
        assert_eq!(
            refused_publish(&ModelError::wrap(EditPostError::NoId)),
            None
        );
    })
    .await;
}

#[tokio::test]
async fn a_new_image_replaces_the_old_one_alone_and_an_edit_brings_the_old_one_back() {
    // POS-H13: replaceable, never cleared; ADR 0011 §6 for the old value.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let editor = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        let created = create(db, &links(&[2, 3], Some(7))).await;
        let id = created.id;
        // A second post, whose image is none of the first one's.
        let txn = db.begin().await.expect("begin");
        let foreign = "index/ffff.jpg".to_owned();
        let input = links(&[], None);
        Model::create(&txn, Actor::System, &input, foreign, None)
            .await
            .expect("created");
        let new = "index/2a3b.png".to_owned();
        let saved = created
            .clone()
            .into_active_model()
            .set_index_image(&txn, Actor::User(editor.id), new.clone(), None)
            .await
            .expect("saved");
        txn.commit().await.expect("commit");
        assert_eq!(
            saved,
            Model {
                index_image: Some(new),
                updated_at: saved.updated_at,
                updated_by: Some(editor.id),
                ..created
            }
        );
        assert!(saved.updated_at > saved.created_at);
        assert_eq!(label_ids(db, id).await, [2, 3]);
        let entry = latest_entry(db, id).await;
        assert_eq!(entry.action(), Ok(Action::Update));
        assert_eq!(
            entry.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["index_image"] }))
        );

        // An image that the post never had is refused before any write.
        let next = links(&[2, 3], Some(7));
        let unknown = FieldError::new("index_image", FieldRule::UnknownImage);
        for address in [
            "/storage/posts_images/index/ffff.jpg",
            IMAGE,
            "https://example.test/kep.jpg",
            "",
        ] {
            let txn = db.begin().await.expect("begin");
            let post = Model::lock_live_by_id(&txn, id).await.expect("live");
            let images = EditedImages {
                index_image: address,
                ..KEPT
            };
            let error = post
                .into_active_model()
                .edit(
                    &txn,
                    Actor::System,
                    PostEdit::new(&next, images),
                    None,
                    None,
                )
                .await
                .expect_err(address);
            txn.commit().await.expect("commit");
            assert_eq!(refused_field(&error), Some(unknown), "{address}");
        }
        assert_eq!(stored(db, id).await, saved);

        // The first image, which revision 1 shows.
        let saved = edit(db, id, &next).await;
        assert_eq!(saved.index_image.as_deref(), Some(IMAGE));
    })
    .await;
}

#[tokio::test]
async fn new_gallery_images_come_last_and_an_edit_keeps_drops_and_brings_back_files() {
    // POS-F02; ADR 0015 §6: a legacy file that is no image stays.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let editor = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        let next = links(&[2, 3], Some(7));
        let id = create(db, &next).await.id;
        db.execute_unprepared("UPDATE posts SET images = '[\"régi.pdf\", \"b.JPG\"]'")
            .await
            .expect("a legacy gallery");
        let before = stored(db, id).await;
        let txn = db.begin().await.expect("begin");
        let saved = before
            .clone()
            .into_active_model()
            // A quote, which SQL or JSON text would need escaped.
            .add_gallery_image(&txn, Actor::User(editor.id), "a'\".png".to_owned(), None)
            .await
            .expect("saved");
        txn.commit().await.expect("commit");
        assert_eq!(
            saved,
            Model {
                images: json!(["régi.pdf", "b.JPG", "a'\".png"]),
                updated_at: saved.updated_at,
                updated_by: Some(editor.id),
                ..before
            }
        );
        assert!(saved.updated_at > saved.created_at);
        assert_eq!(label_ids(db, id).await, [2, 3]);

        // A repeated address counts once.
        let (pdf, jpg, png) = ("r%C3%A9gi.pdf", "b.JPG", "a%27%22.png");
        for (sent, images, changed) in [
            (
                &[pdf, jpg, png, pdf][..],
                json!(["régi.pdf", "b.JPG", "a'\".png"]),
                json!([]),
            ),
            (
                &[pdf, png],
                json!(["régi.pdf", "a'\".png"]),
                json!(["images"]),
            ),
            (&[], json!([]), json!(["images"])),
            (&[jpg, pdf], json!(["b.JPG", "régi.pdf"]), json!(["images"])),
        ] {
            let saved = edit_gallery(db, id, &next, sent).await.expect("saved");
            assert_eq!(saved.images, images, "{sent:?}");
            assert_eq!(
                latest_entry(db, id).await.details,
                Some(json!({ CHANGED_FIELDS_KEY: changed })),
                "{sent:?}"
            );
        }

        // One file that the gallery never had refuses them all: another
        // post's, the post's own index image, and an address of another form.
        let other = create(db, &links(&[], None)).await;
        let txn = db.begin().await.expect("begin");
        other
            .into_active_model()
            .add_gallery_image(&txn, Actor::System, "masik.png".to_owned(), None)
            .await
            .expect("saved");
        txn.commit().await.expect("commit");
        let before = stored(db, id).await;
        let unknown = FieldError::new("images", FieldRule::UnknownImage);
        for refused in ["masik.png", "index/0f1e.jpg", "régi.pdf", "../b.JPG", ""] {
            let error = edit_gallery(db, id, &next, &[jpg, refused])
                .await
                .expect_err(refused);
            assert_eq!(refused_field(&error), Some(unknown), "{refused}");
        }
        assert_eq!(stored(db, id).await, before);
    })
    .await;
}

#[tokio::test]
async fn two_gallery_images_added_at_once_both_stay() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, &input("Hír", None, "2026-10-24", COLOR))
            .await
            .id;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let post = ActiveModel {
                id: ActiveValue::Unchanged(id),
                ..Default::default()
            };
            let first = pool.begin().await.expect("begin the first");
            post.clone()
                .add_gallery_image(&first, Actor::System, "a.png".to_owned(), None)
                .await
                .expect("the first");
            let second = pool.begin().await.expect("begin the second");
            let (outcome, ()) = tokio::join!(
                post.add_gallery_image(&second, Actor::System, "b.png".to_owned(), None),
                commit_once_one_waits(db, first),
            );
            assert_eq!(
                outcome.expect("the second").images,
                json!(["a.png", "b.png"])
            );
            second.commit().await.expect("commit");
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn an_edit_lists_exactly_the_fields_it_changed() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, &input("Hír", None, "2026-10-24", COLOR))
            .await
            .id;
        for (next, changed) in [
            (input("Hír", None, "2026-10-25", COLOR), json!(["date"])),
            (
                input("Hír", Some("Leírás"), "2026-10-25", "#FDD835"),
                json!(["color", "description"]),
            ),
            (
                input("Más", Some("Leírás"), "2026-10-25", "#FDD835"),
                json!(["title"]),
            ),
            // ADR 0011 §4: a save that changes nothing is recorded too.
            (
                input(" Más ", Some("Leírás "), "2026-10-25", "#FDD835"),
                json!([]),
            ),
        ] {
            edit(db, id, &next).await;
            let entry = latest_entry(db, id).await;
            assert_eq!(entry.action(), Ok(Action::Update), "{next:?}");
            assert_eq!(
                entry.details,
                Some(json!({ CHANGED_FIELDS_KEY: changed })),
                "{next:?}"
            );
            assert_eq!(entry.label.as_deref(), Some(next.title()));
        }
    })
    .await;
}

#[tokio::test]
async fn a_save_that_changes_only_the_labels_is_a_save_of_the_post() {
    // POS-H16: backend1 left `updated_at` alone, and the sitemap with it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let editor = account_with(&ctx, "iro@example.test", &[Role::Writer], &[], |_| {}).await;
        let created = create(db, &links(&[2, 3], Some(7))).await;
        assert_eq!(created.updated_by, None);
        let id = created.id;
        assert_eq!(label_ids(db, id).await, [2, 3]);

        let txn = db.begin().await.expect("begin");
        let saved = created
            .clone()
            .into_active_model()
            .edit(
                &txn,
                Actor::User(editor.id),
                PostEdit::new(&links(&[5, 3], Some(7)), KEPT),
                None,
                None,
            )
            .await
            .expect("saved");
        txn.commit().await.expect("commit");
        assert_eq!(label_ids(db, id).await, [3, 5]);
        assert!(saved.updated_at > created.updated_at);
        assert_eq!(
            saved,
            Model {
                updated_at: saved.updated_at,
                updated_by: Some(editor.id),
                ..created
            }
        );
        let held: Vec<_> = revisions::Model::for_record(db, "posts", id)
            .await
            .expect("revisions")
            .iter()
            .map(|revision| revision.snapshot["label_ids"].clone())
            .collect();
        assert_eq!(held, [json!([2, 3]), json!([3, 5])]);
        assert_eq!(
            latest_entry(db, id).await.details,
            Some(json!({ CHANGED_FIELDS_KEY: ["label_ids"] }))
        );

        // The links of other posts stay.
        let other = create(db, &links(&[3, 5], None)).await.id;
        edit(db, id, &links(&[], Some(7))).await;
        assert_eq!(label_ids(db, id).await, [0_i64; 0]);
        assert_eq!(label_ids(db, other).await, [3, 5]);
    })
    .await;
}

#[tokio::test]
async fn a_save_takes_live_labels_and_a_live_author_only_and_names_the_refused_field() {
    // POS-H11. Every id is a number that PostgreSQL can compare, so one that
    // no record can have is a missing record.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let id = create(db, &links(&[2], Some(7))).await.id;
        for (label_ids, author_id, field) in [
            (&[4][..], None, "label_ids"),
            (&[2, 3, 99], None, "label_ids"),
            (&[0], None, "label_ids"),
            (&[-1], None, "label_ids"),
            (&[i64::MIN, i64::MAX], None, "label_ids"),
            (&[], Some(9), "author_id"),
            (&[3], Some(99), "author_id"),
            (&[3], Some(0), "author_id"),
            // In the order of the form.
            (&[4], Some(9), "label_ids"),
        ] {
            let next = links(label_ids, author_id);
            let expected = FieldError::new(field, FieldRule::UnavailableRecord);
            for post in [None, Some(id)] {
                let txn = db.begin().await.expect("begin");
                let outcome = match post {
                    None => Model::create(&txn, Actor::System, &next, IMAGE.to_owned(), None).await,
                    Some(id) => {
                        let post = Model::lock_live_by_id(&txn, id).await.expect("live");
                        post.into_active_model()
                            .edit(&txn, Actor::System, PostEdit::new(&next, KEPT), None, None)
                            .await
                    }
                };
                let error = outcome.expect_err(field);
                assert_eq!(refused_field(&error), Some(expected), "{post:?} {next:?}");
                // Refused before any write: even a commit leaves nothing.
                txn.commit().await.expect("commit");
            }
        }
        assert_eq!(label_ids(db, id).await, [2]);
        for table in ["posts", "revisions", "activity_log"] {
            let count = format!("SELECT count(*) FROM {table}");
            assert_eq!(scalar(db, &count).await, 1, "{table}");
        }
        assert_eq!(refused_field(&ModelError::EntityNotFound), None);
        let other = ModelError::wrap(EditPostError::NoId);
        assert_eq!(refused_field(&other), None);
    })
    .await;
}

#[tokio::test]
async fn a_post_keeps_a_label_in_the_trash_until_an_editor_takes_it_off() {
    // ADR 0011 §3: the link stays, and a restored label is back on its posts.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let id = create(db, &links(&[2, 3], None)).await.id;
        db.execute_unprepared("UPDATE labels SET deleted_at = CURRENT_TIMESTAMP WHERE id = 3")
            .await
            .expect("trash");
        edit(db, id, &links(&[2, 3, 5], None)).await;
        assert_eq!(label_ids(db, id).await, [2, 3, 5]);
        edit(db, id, &links(&[2, 5], None)).await;
        assert_eq!(label_ids(db, id).await, [2, 5]);

        // Once off, it is a label in the trash like any other.
        let txn = db.begin().await.expect("begin");
        let post = Model::lock_live_by_id(&txn, id).await.expect("live");
        let error = post
            .into_active_model()
            .edit(
                &txn,
                Actor::System,
                PostEdit::new(&links(&[2, 3, 5], None), KEPT),
                None,
                None,
            )
            .await
            .expect_err("a label in the trash");
        txn.rollback().await.expect("roll back");
        assert_eq!(
            refused_field(&error),
            Some(FieldError::new("label_ids", FieldRule::UnavailableRecord))
        );
    })
    .await;
}

#[tokio::test]
async fn a_label_or_an_author_that_is_gone_once_the_save_had_waited_is_refused() {
    // A check without a lock would let the first two through, and answer the
    // purges with a foreign key error.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 2, |pool| async move {
            for (gone, next, field) in [
                (
                    "UPDATE labels SET deleted_at = CURRENT_TIMESTAMP WHERE id = 2",
                    links(&[2, 3], None),
                    "label_ids",
                ),
                (
                    "UPDATE authors SET deleted_at = CURRENT_TIMESTAMP WHERE id = 7",
                    links(&[3], Some(7)),
                    "author_id",
                ),
                (
                    "DELETE FROM labels WHERE id = 5",
                    links(&[3, 5], None),
                    "label_ids",
                ),
                (
                    "DELETE FROM authors WHERE id = 8",
                    links(&[], Some(8)),
                    "author_id",
                ),
            ] {
                let first = pool.begin().await.expect("begin");
                first.execute_unprepared(gone).await.expect(gone);
                let second = pool.begin().await.expect("begin");
                let (outcome, ()) = tokio::join!(
                    Model::create(&second, Actor::System, &next, IMAGE.to_owned(), None),
                    commit_once_one_waits(db, first)
                );
                second.rollback().await.expect("roll back");
                assert_eq!(
                    refused_field(&outcome.expect_err(gone)),
                    Some(FieldError::new(field, FieldRule::UnavailableRecord)),
                    "{gone}"
                );
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_label_and_the_author_of_a_save_stay_locked_until_it_ends_but_not_for_other_saves() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let txn = db.begin().await.expect("begin");
        Model::create(
            &txn,
            Actor::System,
            &links(&[2], Some(7)),
            IMAGE.to_owned(),
            None,
        )
        .await
        .expect("created");
        for (table, id) in [("labels", 2), ("authors", 7)] {
            // `FOR NO KEY UPDATE` is the lock of a move to the trash.
            for (lock, rows) in [("FOR NO KEY UPDATE", 0), ("FOR SHARE", 1)] {
                let sql = format!(
                    "SELECT count(*) FROM (SELECT id FROM {table} WHERE id = {id} {lock} SKIP \
                     LOCKED) row"
                );
                assert_eq!(scalar(db, &sql).await, rows, "{sql}");
            }
        }
        txn.rollback().await.expect("roll back");
    })
    .await;
}

#[tokio::test]
async fn the_post_that_an_edit_reads_is_locked_until_the_edit_ends() {
    // ADR 0018 §1.2: nobody publishes a draft between the check that it is
    // one and the save.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, &input("Hír", None, "2026-10-24", COLOR))
            .await
            .id;
        let unlocked = format!(
            "SELECT count(*) FROM (SELECT id FROM posts WHERE id = {id} FOR UPDATE SKIP LOCKED) row"
        );
        let txn = db.begin().await.expect("begin");
        Model::lock_live_by_id(&txn, id).await.expect("live");
        assert_eq!(scalar(db, &unlocked).await, 0);
        txn.rollback().await.expect("roll back");
        assert_eq!(scalar(db, &unlocked).await, 1);
    })
    .await;
}

#[tokio::test]
async fn two_edits_that_add_the_same_label_at_the_same_time_both_succeed() {
    // The second one's post was read without a lock, so only the lock that
    // `edit` takes itself makes it compare with the links that the first one
    // stored. Otherwise it would add the label again: a duplicate key.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_links(db).await;
        let post = create(db, &links(&[2], None)).await;
        let id = post.id;
        let uri = ctx.config.database.uri.clone();
        with_second_pool(&uri, 2, |pool| async move {
            let (next, last) = (links(&[2, 3], None), links(&[3, 5], None));
            let first = pool.begin().await.expect("begin");
            post.clone()
                .into_active_model()
                .edit(
                    &first,
                    Actor::System,
                    PostEdit::new(&next, KEPT),
                    None,
                    None,
                )
                .await
                .expect("the first edit");
            let second = pool.begin().await.expect("begin");
            let (outcome, ()) = tokio::join!(
                post.into_active_model().edit(
                    &second,
                    Actor::System,
                    PostEdit::new(&last, KEPT),
                    None,
                    None
                ),
                commit_once_one_waits(db, first)
            );
            outcome.expect("the second edit");
            second.commit().await.expect("commit");
        })
        .await;
        assert_eq!(label_ids(db, id).await, [3, 5]);
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_post_or_without_an_id_is_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let trashed = create(db, &input("Lomtár", None, "2026-10-24", COLOR))
            .await
            .id;
        db.execute_unprepared("UPDATE posts SET deleted_at = CURRENT_TIMESTAMP")
            .await
            .expect("trash");
        let not_found = ModelError::EntityNotFound.to_string();
        for (id, refusal) in [
            (ActiveValue::Unchanged(trashed), not_found.clone()),
            (ActiveValue::Unchanged(trashed + 1000), not_found.clone()),
            (ActiveValue::NotSet, EditPostError::NoId.to_string()),
        ] {
            let txn = db.begin().await.expect("begin");
            if let ActiveValue::Unchanged(id) = id {
                let read = Model::lock_live_by_id(&txn, id).await;
                assert!(matches!(read, Err(ModelError::EntityNotFound)), "{read:?}");
            }
            let post = ActiveModel {
                id: id.clone(),
                ..Default::default()
            };
            let next = input("Új cím", None, "2026-10-25", COLOR);
            let new = "index/2a3b.png".to_owned();
            let image = post
                .clone()
                .set_index_image(&txn, Actor::System, new.clone(), None)
                .await;
            let gallery = post
                .clone()
                .add_gallery_image(&txn, Actor::System, new, None)
                .await;
            let edit = post
                .edit(&txn, Actor::System, PostEdit::new(&next, KEPT), None, None)
                .await;
            txn.rollback().await.expect("roll back");
            for outcome in [image, gallery, edit] {
                let error = outcome.err().unwrap_or_else(|| panic!("{id:?} was saved"));
                assert_eq!(error.to_string(), refusal, "{id:?}");
            }
        }
        // Only the create's revision and entry, and the trashed row's title.
        for table in ["revisions", "activity_log"] {
            let count = format!("SELECT count(*) FROM {table}");
            assert_eq!(scalar(db, &count).await, 1, "{table}");
        }
        assert_eq!(stored(db, trashed).await.title, "Lomtár");
    })
    .await;
}
