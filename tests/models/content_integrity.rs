//! The integrity tag of a stored body (ADR 0013 §6, editor.md §8.1) at the
//! model level, against the test database: every body that the content
//! write service stores carries a tag that verifies under the app's key ring
//! in its own row, an edit without a body keeps the body and its tag, and
//! `integrity::verify` reads a row the way that `serve_content` and
//! `content_normalize` will (editor.md §8.2, §8.3).
//!
//! These are P7 (a), (c) and (d) of editor.md §13.6, with (b), at the model
//! level: (a) a row that the service wrote, with the current policy,
//! verifies; (b) a body that direct SQL changed does not; (c) a tag copied
//! to another post, to a page with the same id or under another policy does
//! not; (d) a tag of a key that the ring does not hold does not, while the
//! previous key of a rotation still does. The read path itself, which
//! serves an unverified body sanitised again, comes with `serve_content`.
//!
//! The app's ring is the one that `App::after_context` builds from
//! `settings.content_integrity`, the previous key of a rotation included,
//! and a body that was checked for one row and saved into another gets the
//! tag of the row it is saved in. Every post and body is invented.

use std::sync::Arc;

use backend3::{
    app::App,
    controllers::admin::content_sanitising,
    domain::{
        activity::Actor,
        posts::PostFlags,
        rich_text::{
            POLICY_VERSION,
            integrity::{
                ContentEntity, ContentIntegrity, MacKey, PUBLISHED_LOCAL_KEY, Unverified, Verdict,
                verify,
            },
        },
    },
    models::{
        content::{AdminContent, ContentSanitising, StoredContent},
        pages,
        posts::{EditedImages, Model, PostEdit},
    },
    settings::Settings,
};
use loco_rs::app::{AppContext, Hooks as _, SharedStore};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, EntityTrait, IntoActiveModel, TransactionTrait,
};
use serde_json::json;

use super::posts_write::{create, flagged, stored};
use crate::support::{cli_content_mac_key, with_app};

/// What an edit sends to keep the index image of a post that
/// [`create`] made, and no gallery.
const KEPT: EditedImages<'static> = EditedImages {
    index_image: "/storage/posts_images/index/0f1e.jpg",
    gallery: &[],
};

/// Runs `sql`, panicking with it on an error.
async fn execute(db: &impl ConnectionTrait, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// `body` through the app's content write service, as an admin write of
/// post `id` sends it: the sanitiser's output, with the app's key ring and
/// the tag of that post.
async fn accepted(sanitising: &ContentSanitising, id: i64, body: &str) -> StoredContent {
    let checked = sanitising
        .check_admin_write(ContentEntity::Posts, id, body.to_owned())
        .await
        .expect("no defect")
        .expect("a permit");
    let AdminContent::Accepted(accepted) = checked else {
        panic!("{body}: {checked:?}");
    };
    accepted.stored
}

/// Creates a post, then saves `body` into it through the write service of
/// `ctx`, as the system, and returns the stored row.
async fn post_with_body(ctx: &AppContext, body: &str) -> Model {
    let input = flagged(None, PostFlags::default());
    let id = create(&ctx.db, &input).await.id;
    let sanitising = content_sanitising(ctx).expect("App::after_context stores it");
    let stored_content = accepted(&sanitising, id, body).await;
    save_body(ctx, id, &stored_content).await
}

/// Saves `content` into post `id` with an edit of the system that keeps the
/// post's other fields, and returns the stored row.
async fn save_body(ctx: &AppContext, id: i64, content: &StoredContent) -> Model {
    let input = flagged(None, PostFlags::default());
    let txn = ctx.db.begin().await.expect("begin");
    let post = Model::lock_live_by_id(&txn, id).await.expect("live");
    let edit = PostEdit::new(&input, KEPT).with_content(content);
    post.into_active_model()
        .edit(&txn, Actor::System, edit, None, None)
        .await
        .expect("saved");
    txn.commit().await.expect("commit");
    stored(&ctx.db, id).await
}

/// The verdict on the stored body of post `id` under `ring`.
async fn verdict(db: &DatabaseConnection, id: i64, ring: &ContentIntegrity) -> Verdict {
    verify(&stored(db, id).await.stored_body(), ring)
}

/// The app's key ring.
fn app_ring(ctx: &AppContext) -> ContentIntegrity {
    content_sanitising(ctx)
        .expect("App::after_context stores it")
        .integrity()
        .as_ref()
        .clone()
}

/// The SQL literal of `text`, quoted, with its quotes doubled.
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[tokio::test]
async fn every_body_that_the_service_stores_verifies_in_its_own_row() {
    with_app(|_router, ctx| async move {
        let ring = app_ring(&ctx);
        // P7 (a): the service's output, with the current policy, verifies
        // under the current key and may be served as it is.
        let post = post_with_body(&ctx, r#"<p class="x">Első <strong>hír</strong></p>"#).await;
        assert_eq!(
            post.content.as_deref(),
            Some("<p>Első <strong>hír</strong></p>")
        );
        assert_eq!(post.content_policy.as_deref(), Some(POLICY_VERSION));
        let verdict_now = verify(&post.stored_body(), &ring);
        assert_eq!(verdict_now, Verdict::Current);
        assert!(verdict_now.serves_verbatim());
        assert!(!verdict_now.needs_retag());

        // A second body for the same post gets a tag of its own, which
        // verifies too.
        let sanitising = content_sanitising(&ctx).expect("the app's");
        let next = accepted(&sanitising, post.id, "<p>Második</p>").await;
        let second = save_body(&ctx, post.id, &next).await;
        assert_ne!(second.content_mac, post.content_mac);
        assert_eq!(verify(&second.stored_body(), &ring), Verdict::Current);

        // An edit without a body keeps the body and its tag.
        let input = flagged(None, PostFlags::default());
        let txn = ctx.db.begin().await.expect("begin");
        let locked = Model::lock_live_by_id(&txn, post.id).await.expect("live");
        locked
            .into_active_model()
            .edit(&txn, Actor::System, PostEdit::new(&input, KEPT), None, None)
            .await
            .expect("saved");
        txn.commit().await.expect("commit");
        let kept = stored(&ctx.db, post.id).await;
        assert_eq!(
            (&kept.content, &kept.content_mac),
            (&second.content, &second.content_mac)
        );
        assert_eq!(verdict(&ctx.db, post.id, &ring).await, Verdict::Current);

        // A post that never had a body has nothing to verify.
        let empty = create(&ctx.db, &flagged(None, PostFlags::default())).await;
        assert_eq!(verdict(&ctx.db, empty.id, &ring).await, Verdict::NoBody);
    })
    .await;
}

#[tokio::test]
async fn a_body_changed_outside_the_service_does_not_verify() {
    with_app(|_router, ctx| async move {
        let ring = app_ring(&ctx);
        let post = post_with_body(&ctx, "<p>Eredeti</p>").await;
        // P7 (b): the stored bytes changed by direct SQL, the tag kept.
        execute(
            &ctx.db,
            &format!(
                "UPDATE posts SET content = {} WHERE id = {}",
                literal(r#"<p>Eredeti<img src="x" onerror="alert(1)"></p>"#),
                post.id
            ),
        )
        .await;
        let changed = verdict(&ctx.db, post.id, &ring).await;
        assert_eq!(changed, Verdict::Unverified(Unverified::Mismatch));
        assert!(!changed.serves_verbatim());
        assert!(changed.needs_retag());
        // The tag removed, or the policy.
        execute(
            &ctx.db,
            &format!("UPDATE posts SET content_mac = NULL WHERE id = {}", post.id),
        )
        .await;
        assert_eq!(
            verdict(&ctx.db, post.id, &ring).await,
            Verdict::Unverified(Unverified::MissingTag)
        );
        let other = post_with_body(&ctx, "<p>Másik</p>").await;
        execute(
            &ctx.db,
            &format!(
                "UPDATE posts SET content_policy = NULL WHERE id = {}",
                other.id
            ),
        )
        .await;
        assert_eq!(
            verdict(&ctx.db, other.id, &ring).await,
            Verdict::Unverified(Unverified::MissingPolicy)
        );
    })
    .await;
}

#[tokio::test]
async fn a_tag_copied_to_another_row_entity_or_policy_does_not_verify() {
    with_app(|_router, ctx| async move {
        let ring = app_ring(&ctx);
        let source = post_with_body(&ctx, "<p>Forrás</p>").await;
        let target = post_with_body(&ctx, "<p>Cél</p>").await;
        let mac = source.content_mac.clone().expect("a tag");
        let content = source.content.clone().expect("a body");

        // P7 (c), another row: the source's body and tag copied to another
        // post, its policy the same.
        execute(
            &ctx.db,
            &format!(
                "UPDATE posts SET content = {}, content_mac = {} WHERE id = {}",
                literal(&content),
                literal(&mac),
                target.id
            ),
        )
        .await;
        assert_eq!(
            verdict(&ctx.db, target.id, &ring).await,
            Verdict::Unverified(Unverified::Mismatch)
        );

        // Another entity: a page with the post's own id, body, policy and
        // tag.
        execute(
            &ctx.db,
            &format!(
                "INSERT INTO pages (id, title, slug, content, content_policy, content_mac) \
                 VALUES ({}, 'Oldal', 'masolt-oldal', {}, {}, {})",
                source.id,
                literal(&content),
                literal(POLICY_VERSION),
                literal(&mac)
            ),
        )
        .await;
        let page = pages::Entity::find_by_id(source.id)
            .one(&ctx.db)
            .await
            .expect("read the page")
            .expect("the page");
        assert_eq!(
            verify(&page.stored_body(), &ring),
            Verdict::Unverified(Unverified::Mismatch)
        );

        // Another policy: the source row itself, with the policy that its
        // tag was not made under.
        execute(
            &ctx.db,
            &format!(
                "UPDATE posts SET content_policy = 'content-v1' WHERE id = {}",
                source.id
            ),
        )
        .await;
        assert_eq!(
            verdict(&ctx.db, source.id, &ring).await,
            Verdict::Unverified(Unverified::Mismatch)
        );
    })
    .await;
}

#[tokio::test]
async fn an_unknown_key_does_not_verify_and_the_previous_key_does() {
    with_app(|_router, ctx| async move {
        let app_ring = app_ring(&ctx);
        let post = post_with_body(&ctx, "<p>Kulcs</p>").await;
        let row = post.stored_body();

        // P7 (d): a ring that does not hold the key that made the tag.
        let other = MacKey::new(vec![0x6e; 32]).expect("32 bytes");
        let without = ContentIntegrity::new(vec![other.clone()]).expect("one key");
        assert_eq!(
            verify(&row, &without),
            Verdict::Unverified(Unverified::UnknownKey)
        );

        // A rotation (editor.md §8.3): the new key current, the app's key
        // previous. The tag still verifies, as one that content_normalize
        // re-tags; once the previous key has left the ring, it is the
        // unknown key above.
        let mut keys = vec![other];
        keys.push(app_ring.current().clone());
        let rotating = ContentIntegrity::new(keys).expect("two keys");
        let during = verify(&row, &rotating);
        assert_eq!(during, Verdict::OlderKey);
        assert!(during.serves_verbatim());
        assert!(during.needs_retag());
    })
    .await;
}

#[tokio::test]
async fn a_body_checked_for_another_row_gets_the_tag_of_the_row_it_is_saved_in() {
    // The write service makes the tag of the row that the write names on
    // the sanitiser's thread (`StoredContent::for_row`). A save into another
    // row still stores that row's own tag, never the one made ahead.
    with_app(|_router, ctx| async move {
        let ring = app_ring(&ctx);
        let post = create(&ctx.db, &flagged(None, PostFlags::default())).await;
        let sanitising = content_sanitising(&ctx).expect("the app's");
        let elsewhere = accepted(&sanitising, post.id + 1000, "<p>Máshová</p>").await;
        let saved = save_body(&ctx, post.id, &elsewhere).await;
        assert_eq!(
            saved.content_mac,
            Some(ring.tag(ContentEntity::Posts, post.id, "<p>Máshová</p>"))
        );
        assert_eq!(verify(&saved.stored_body(), &ring), Verdict::Current);
    })
    .await;
}

#[tokio::test]
async fn the_app_s_ring_is_built_from_the_settings() {
    // Boxed: the test holds two app contexts across its awaits, more than
    // clippy's `large_futures` allows on the stack.
    with_app(|_router, ctx| Box::pin(ring_from_the_settings(ctx))).await;
}

/// The body of [`the_app_s_ring_is_built_from_the_settings`]: the ring that
/// `App::after_context` stored in `ctx` is the one of
/// `settings.content_integrity`, and in a copy of the configuration with a
/// rotation's keys it is the new key and then the old one.
///
/// - `ctx`: the context of a test app on its own database.
async fn ring_from_the_settings(ctx: AppContext) {
    // config/test.yaml: the published local key, and no previous key.
    let published = MacKey::from_base64(PUBLISHED_LOCAL_KEY).expect("valid");
    let configured = Settings::from_section(ctx.config.settings.as_ref())
        .expect("settings")
        .content_integrity;
    assert_eq!(configured.key, published);
    assert_eq!(configured.previous_key, None);
    let ring = app_ring(&ctx);
    assert_eq!(ring, configured.ring().expect("a ring"));
    assert_eq!(ring.key_ids().collect::<Vec<_>>(), [published.id()]);
    let old = post_with_body(&ctx, "<p>Régi kulcs</p>").await;

    // A rotation (editor.md §8.3): a new key made at run time, the old one
    // as the previous key, in a copy of the configuration from which
    // `App::after_context` fills a store of its own.
    let encoded = cli_content_mac_key();
    let new = MacKey::from_base64(&encoded).expect("valid");
    let mut rotating = ctx.clone();
    rotating.shared_store = Arc::new(SharedStore::default());
    let section = rotating
        .config
        .settings
        .as_mut()
        .expect("a settings section");
    section["content_integrity"]["key"] = json!(encoded);
    section["content_integrity"]["previous_key"] = json!(PUBLISHED_LOCAL_KEY);
    let rotating = App::after_context(rotating).await.expect("the app's hook");
    let ring = app_ring(&rotating);
    assert_eq!(ring.current(), &new);
    assert_eq!(
        ring.key_ids().collect::<Vec<_>>(),
        [new.id(), published.id()]
    );
    // That context's write service signs with the new key, and the old
    // key's tags still verify, as ones that content_normalize re-tags.
    let renewed = post_with_body(&rotating, "<p>Új kulcs</p>").await;
    assert_eq!(verify(&renewed.stored_body(), &ring), Verdict::Current);
    let tag = renewed.content_mac.expect("a tag");
    assert!(tag.starts_with(&format!("k{}:", new.id())), "{tag}");
    assert_eq!(verify(&old.stored_body(), &ring), Verdict::OlderKey);
}
