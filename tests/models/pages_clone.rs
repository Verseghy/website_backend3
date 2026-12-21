//! The copy of a page, `Model::prepare_copy` and `Model::create_copy`
//! (Clone; parity PAGE-01, PAGE-02; ADR 0011 §2-§7, ADR 0013 §5, §6, ADR
//! 0018 §2.4): the copy has its source's title, internal note, content and
//! SEO description, starts hidden, and gets the source's slug with the first
//! number that no page, live or trashed, has; its body is the sanitiser's
//! output of the source's, tagged for the copy's own id, never the source's
//! tag; a source whose body the sanitiser refuses gives no copy and writes
//! nothing; the source stays as it was; the copy has its own revision 1,
//! which holds its body, and a `create` entry that names the source page; a
//! copy of a page that is missing or in the trash is `EntityNotFound` and
//! writes nothing; a made slug that another save took meanwhile is made once
//! more, with the same reserved id, also where the sessions start under
//! `REPEATABLE READ`, because the copy's transaction is `READ COMMITTED`
//! (`begin_new_page`), and only a third save at the same moment makes the
//! copy `SlugTaken`; and a refused entry rolls the copy back. Every title
//! and body is invented.

use backend3::{
    controllers::admin::content_sanitising,
    domain::{
        activity::{Action, Actor},
        pages::{CLONE_SOURCE_KEY, PageInput, PageSave},
        revision::Reason,
        rich_text::{
            POLICY_VERSION,
            integrity::{Verdict, verify},
        },
    },
    models::{
        activity_log,
        pages::{CopySource, Entity, Model, PreparedCopy, begin_new_page},
        revisions,
    },
};
use loco_rs::{
    app::AppContext,
    model::{ModelError, ModelResult},
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, TransactionTrait,
};
use serde_json::json;

use super::pages_write::{create, editor, input, sanitising, slugs, taken_slug, totals, trash};
use crate::support::{
    concurrent::{
        backend_pid, default_isolation_level, isolation_level, until_blocked_by, until_one_waits,
        with_second_pool,
    },
    safety_net::assert_refused_entry_fails,
    with_app,
};

/// What `Model::prepare_copy` makes of page `source` with the app's content
/// write service; panics on a busy sanitiser, which no test here makes.
async fn prepare(ctx: &AppContext, source: i64) -> ModelResult<PreparedCopy> {
    let sanitising = content_sanitising(ctx).expect("App::after_context stores it");
    Model::prepare_copy(&ctx.db, &sanitising, source)
        .await
        .map(|prepared| prepared.unwrap_or_else(|busy| panic!("{source}: busy {busy:?}")))
}

/// The copy of page `source` made ready; panics on a refusal.
async fn prepared(ctx: &AppContext, source: i64) -> CopySource {
    match prepare(ctx, source).await {
        Ok(PreparedCopy::Ready(copy)) => *copy,
        other => panic!("prepare {source}: {other:?}"),
    }
}

/// Copies page `source` as `actor` and commits, and returns the stored copy.
async fn copy(ctx: &AppContext, actor: Actor, source: i64) -> Model {
    let ready = prepared(ctx, source).await;
    let txn = begin_new_page(&ctx.db).await.expect("begin");
    let copied = Model::create_copy(&txn, actor, &ready, Some("req-copy".to_owned()))
        .await
        .unwrap_or_else(|error| panic!("copy {source}: {error}"));
    txn.commit().await.expect("commit");
    assert_eq!(copied.id, ready.id(), "the copy has the reserved id");
    copied
}

/// The stored page `id`.
async fn stored(db: &DatabaseConnection, id: i64) -> Model {
    Entity::find_by_id(id)
        .one(db)
        .await
        .expect("read the page")
        .expect("the page exists")
}

/// The activity entries of page `id`, oldest first.
async fn entries(db: &DatabaseConnection, id: i64) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("pages"))
        .filter(activity_log::Column::EntityId.eq(id))
        .all(db)
        .await
        .expect("read the entries")
}

/// Sets the body of page `id` and its integrity columns straight in the
/// table, as an import or another release would have left them: a tag that
/// verifies for no row.
async fn set_body(db: &DatabaseConnection, id: i64, content: &str) {
    db.execute_unprepared(&format!(
        "UPDATE pages SET content = '{content}', content_policy = 'content-v2', \
         content_mac = 'k1:00' WHERE id = {id}"
    ))
    .await
    .expect("set the body");
}

/// Asserts the history of `copied`, a copy of page `source` by account
/// `user` with the request id `req-copy`: revision 1 of reason `create`,
/// which holds the copy's body, and one `create` entry that names the source
/// (ADR 0011 §5, ADR 0018 §2.4), written with the row.
async fn assert_history_of_copy(db: &DatabaseConnection, copied: &Model, source: i64, user: i64) {
    let revisions = revisions::Model::for_record(db, "pages", copied.id)
        .await
        .expect("revisions");
    let [revision] = revisions.as_slice() else {
        panic!("one revision: {revisions:?}");
    };
    assert_eq!(
        (revision.revision_no, revision.reason(), revision.created_by),
        (1, Ok(Reason::Create), Some(user))
    );
    assert_eq!(revision.request_id.as_deref(), Some("req-copy"));
    assert_eq!(revision.schema_version, 2);
    assert_eq!(
        revision.snapshot,
        json!({
            "title": copied.title,
            "slug": copied.slug,
            "internal_note": copied.internal_note,
            "seo_description": copied.seo_description,
            "published": false,
            "content": copied.content,
        })
    );
    let entries = entries(db, copied.id).await;
    let [entry] = entries.as_slice() else {
        panic!("one entry: {entries:?}");
    };
    assert_eq!(entry.action(), Ok(Action::Create));
    assert_eq!(entry.actor_id, Some(user));
    assert_eq!(entry.revision_id, Some(revision.id));
    assert_eq!(entry.label.as_deref(), Some(copied.title.as_str()));
    assert_eq!(entry.request_id.as_deref(), Some("req-copy"));
    assert_eq!(entry.client_address(), None);
    // "The activity log records the source page" (ADR 0018 §2.4).
    assert_eq!(entry.details, Some(json!({ CLONE_SOURCE_KEY: source })));
    assert_eq!(entry.occurred_at, revision.created_at);
    assert_eq!(entry.occurred_at, copied.created_at);
}

#[tokio::test]
async fn a_copy_has_its_source_s_values_hidden_with_the_next_free_slug_and_a_history_of_its_own() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = editor(&ctx).await;
        let checked = PageInput::check(
            PageSave::Create,
            "Felvételi tájékoztató",
            Some("felveteli"),
            Some("Régi név"),
            Some("Minden a felvételiről."),
            true,
        )
        .expect("valid");
        let source = create(&ctx, Actor::System, &checked).await;
        set_body(
            db,
            source.id,
            "<p>Jelentkezés <strong>októberben</strong></p>",
        )
        .await;
        let source = stored(db, source.id).await;
        let before = totals(db).await;

        let copied = copy(&ctx, Actor::User(user), source.id).await;
        assert_ne!(copied.id, source.id);
        assert_eq!(
            (
                copied.title.as_str(),
                copied.slug.as_str(),
                copied.internal_note.as_deref(),
                copied.seo_description.as_deref(),
                copied.content.as_str(),
                copied.published,
            ),
            (
                "Felvételi tájékoztató",
                "felveteli-1",
                Some("Régi név"),
                Some("Minden a felvételiről."),
                "<p>Jelentkezés <strong>októberben</strong></p>",
                false,
            )
        );
        // The tag binds the row's id (ADR 0013 §6), so the source's is never
        // copied: the copy's body went through the content write service,
        // under the current policy, tagged for the copy.
        let sanitising = content_sanitising(&ctx).expect("the app's");
        assert_eq!(copied.content_policy.as_deref(), Some(POLICY_VERSION));
        assert_ne!(copied.content_mac, source.content_mac);
        assert_eq!(
            verify(&copied.stored_body(), sanitising.integrity()),
            Verdict::Current
        );
        // The copy's audit columns are its own (ADR 0011 §2).
        assert_eq!(
            (
                copied.created_by,
                copied.updated_by,
                copied.deleted_at,
                copied.deleted_by
            ),
            (Some(user), Some(user), None, None)
        );
        assert_eq!(copied.created_at, copied.updated_at);
        assert_eq!(stored(db, copied.id).await, copied);
        // The source is as it was.
        assert_eq!(stored(db, source.id).await, source);

        assert_eq!(totals(db).await, (before.0 + 1, before.1 + 1, before.2 + 1));
        assert_history_of_copy(db, &copied, source.id, user).await;
        // The source's own history has nothing new.
        assert_eq!(entries(db, source.id).await.len(), 1);

        // The system copies too, with NULL audit columns.
        let by_system = copy(&ctx, Actor::System, source.id).await;
        assert_eq!(by_system.slug, "felveteli-2");
        assert_eq!((by_system.created_by, by_system.updated_by), (None, None));
    })
    .await;
}

#[tokio::test]
async fn a_copy_s_body_is_what_every_read_of_its_source_serves_tagged_for_the_copy() {
    // editor.md §8.2: a body that came in another way than the content
    // write service is served as the sanitiser's copy, and the copy holds
    // that, not the stored bytes; one that the service stored, tagged for
    // the source, is copied byte for byte with a tag of the copy's own.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let source = create(&ctx, actor, &input("Menza", None, true)).await;
        set_body(db, source.id, "<p>Heti menü<script>alert(1)</script></p>").await;
        let copied = copy(&ctx, actor, source.id).await;
        assert_eq!(copied.content, "<p>Heti menü</p>");
        // The copy's own copy is its body byte for byte, with a new tag.
        let again = copy(&ctx, actor, copied.id).await;
        assert_eq!(again.content, copied.content);
        assert_ne!(again.content_mac, copied.content_mac);
        let sanitising = content_sanitising(&ctx).expect("the app's");
        for page in [&copied, &again] {
            assert_eq!(
                verify(&page.stored_body(), sanitising.integrity()),
                Verdict::Current,
                "{}",
                page.slug
            );
        }
        // The empty body of a new page is copied as the empty body.
        let empty = create(&ctx, actor, &input("Ebéd", None, true)).await;
        assert_eq!(copy(&ctx, actor, empty.id).await.content, "");
    })
    .await;
}

#[tokio::test]
async fn a_source_whose_body_the_sanitiser_refuses_gives_no_copy_and_writes_nothing() {
    // Every read of such a source serves the empty body with the refusal
    // (research: DECISIONS R69 (D325)); a copy would hold the empty body as
    // if the source had none, so it is refused with the finding instead.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let source = create(&ctx, Actor::System, &input("Menza", None, true)).await;
        set_body(db, source.id, &"<div>".repeat(300)).await;
        let before = totals(db).await;
        match prepare(&ctx, source.id).await {
            Ok(PreparedCopy::Refused(finding)) => {
                assert_eq!(finding.code(), "content_too_deep");
            }
            other => panic!("a refused body was copied: {other:?}"),
        }
        assert_eq!(totals(db).await, before);
        assert_eq!(slugs(db).await, ["menza"]);
    })
    .await;
}

#[tokio::test]
async fn copies_skip_the_live_and_trashed_slugs_and_a_copy_of_a_copy_numbers_its_own() {
    // ADR 0018 §2.1, §2.4: a restore never finds its slug given away.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let source = create(&ctx, actor, &input("Menza", None, true)).await;
        let trashed = create(&ctx, actor, &input("Menza egy", Some("menza-1"), true)).await;
        trash(db, trashed.id).await;
        create(&ctx, actor, &input("Menza kettő", Some("menza-2"), true)).await;
        let first = copy(&ctx, actor, source.id).await;
        assert_eq!(first.slug, "menza-3");
        let second = copy(&ctx, actor, source.id).await;
        assert_eq!(second.slug, "menza-4");
        // A copy's number is part of its slug: its own copy numbers that.
        let of_copy = copy(&ctx, actor, first.id).await;
        assert_eq!(of_copy.slug, "menza-3-1");
        assert_eq!(
            slugs(db).await,
            [
                "menza",
                "menza-1",
                "menza-2",
                "menza-3",
                "menza-4",
                "menza-3-1"
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_hidden_or_imported_source_is_copied_as_stored() {
    // A stored value is never checked again: an imported page may hold one
    // that the form would refuse now, and the typed slug `a--b-` is kept
    // but for the hyphen at its end.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO pages (id, title, slug, internal_note, published) \
             VALUES (8, 'X', 'a--b-', '  régi  ', false)",
        )
        .await
        .expect("an imported page");
        let copied = copy(&ctx, Actor::System, 8).await;
        assert_eq!(
            (
                copied.title.as_str(),
                copied.slug.as_str(),
                copied.internal_note.as_deref(),
                copied.content.as_str(),
                copied.published,
            ),
            ("X", "a--b-1", Some("  régi  "), "", false)
        );
    })
    .await;
}

#[tokio::test]
async fn a_copy_of_a_missing_or_trashed_page_is_not_found_and_writes_nothing() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let page = create(&ctx, Actor::System, &input("Menza", None, true)).await;
        trash(db, page.id).await;
        let before = totals(db).await;
        for id in [page.id, page.id + 1, 0, -1] {
            assert!(
                matches!(prepare(&ctx, id).await, Err(ModelError::EntityNotFound)),
                "{id}"
            );
        }
        assert_eq!(totals(db).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_refused_entry_rolls_the_copy_back() {
    // ADR 0011, "A failure while inserting the activity entry rolls back the
    // record change".
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let source = create(&ctx, Actor::System, &input("Menza", None, true)).await;
        let ready = prepared(&ctx, source.id).await;
        let before = totals(db).await;
        assert_refused_entry_fails(db, "pages", async |txn| {
            Model::create_copy(txn, Actor::System, &ready, None)
                .await
                .map(|_| ())
        })
        .await;
        assert_eq!(totals(db).await, before);
        assert_eq!(slugs(db).await, ["menza"]);
    })
    .await;
}

/// How the save that met the copy's slug first ends.
#[derive(Debug, Clone, Copy)]
enum FirstSave {
    /// The first save commits: the slug is taken.
    Commits,
    /// The first save rolls back: the slug is free again.
    RollsBack,
}

#[tokio::test]
async fn a_made_slug_that_another_save_took_meanwhile_is_made_again() {
    // ADR 0018 §2.4: "the unique constraint is the backstop, and the endpoint
    // retries once on a conflict". A copy that makes its slug while another
    // save holds the same slug in an uncommitted row waits for it; once that
    // save commits, the copy makes its slug again and takes the next number,
    // and once it rolls back, the copy keeps the slug it made. The sessions
    // start under `REPEATABLE READ`, under which a transaction would never
    // see that slug: the copy's own `READ COMMITTED` makes the retry work.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let saving = &sanitising(&ctx);
        let actor = Actor::System;
        let menza = create(&ctx, actor, &input("Menza", None, true)).await.id;
        let ebed = create(&ctx, actor, &input("Ebéd", None, true)).await.id;
        // Each copy is made ready before its transaction, as the route does.
        let cases = [
            (
                FirstSave::Commits,
                prepared(&ctx, menza).await,
                "menza-1",
                "menza-2",
            ),
            (
                FirstSave::RollsBack,
                prepared(&ctx, ebed).await,
                "ebed-1",
                "ebed-1",
            ),
        ];
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            for (first_save, source, typed, expected) in cases {
                let case = format!("{first_save:?}");
                let first = pool.begin().await.expect("begin the first save");
                Model::create(
                    &first,
                    saving,
                    actor,
                    &input("Más", Some(typed), true),
                    None,
                )
                .await
                .unwrap_or_else(|error| panic!("{case}: the first save: {error}"));
                let second = async {
                    let txn = begin_new_page(&pool).await.expect("begin the copy");
                    let copied = Model::create_copy(&txn, actor, &source, None)
                        .await
                        .unwrap_or_else(|error| panic!("{case}: {error}"));
                    txn.commit().await.expect("commit the copy");
                    copied
                };
                // The first save ends only once the database shows the copy
                // waiting for it, so the copy really met its row.
                let end_first = async {
                    until_one_waits(db).await;
                    let ended = match first_save {
                        FirstSave::Commits => first.commit().await,
                        FirstSave::RollsBack => first.rollback().await,
                    };
                    ended.expect("end the first save");
                };
                let (copied, ()) = tokio::join!(second, end_first);
                assert_eq!(copied.slug, expected, "{case}");
                // The retry inserts with the id that was reserved, for which
                // the body's tag was made.
                assert_eq!(copied.id, source.id(), "{case}");
                // The copy wrote its revision and its entry: its refused
                // statement was rolled back to its savepoint, and it went on.
                let revisions = revisions::Model::for_record(db, "pages", copied.id)
                    .await
                    .expect("revisions");
                assert_eq!(revisions.len(), 1, "{case}");
                assert_eq!(entries(db, copied.id).await.len(), 1, "{case}");
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_made_slug_is_made_twice_at_most_and_a_third_save_at_the_same_moment_makes_it_taken() {
    // The one retry of ADR 0018 §2.4: two other saves that take the first
    // and the second slug the copy makes, at the same moment, leave it a
    // `SlugTaken` with the slug it made last, and nothing of it is written.
    // Under `REPEATABLE READ`, which the sessions start under, the copy would
    // make `menza-1` twice; its own `READ COMMITTED` lets it see that slug.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let saving = &sanitising(&ctx);
        let actor = Actor::System;
        let source = create(&ctx, actor, &input("Menza", None, true)).await.id;
        let ready = prepared(&ctx, source).await;
        let before = totals(db).await;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 3, |pool| async move {
            // `menza-1` and `menza-2`, typed and uncommitted.
            let first = pool.begin().await.expect("begin the first save");
            Model::create(
                &first,
                saving,
                actor,
                &input("Egy", Some("menza-1"), true),
                None,
            )
            .await
            .expect("the first save");
            let third = pool.begin().await.expect("begin the third save");
            Model::create(
                &third,
                saving,
                actor,
                &input("Kettő", Some("menza-2"), true),
                None,
            )
            .await
            .expect("the third save");
            let (first_pid, third_pid) = (backend_pid(&first).await, backend_pid(&third).await);
            let second = async {
                let txn = begin_new_page(&pool).await.expect("begin the copy");
                let outcome = Model::create_copy(&txn, actor, &ready, None).await;
                txn.rollback().await.expect("roll the copy back");
                outcome
            };
            let end_others = async {
                // The copy makes `menza-1` and waits for the first save.
                until_blocked_by(db, first_pid).await;
                first.commit().await.expect("commit the first save");
                // Then it makes `menza-2` and waits for the third.
                until_blocked_by(db, third_pid).await;
                third.commit().await.expect("commit the third save");
            };
            let (outcome, ()) = tokio::join!(second, end_others);
            assert_eq!(taken_slug(&outcome), "menza-2");
        })
        .await;
        // The first and the third save wrote their page, revision and entry;
        // the copy wrote nothing.
        let after = totals(db).await;
        assert_eq!(after, (before.0 + 2, before.1 + 2, before.2 + 2));
        assert_eq!(slugs(db).await, ["menza", "menza-1", "menza-2"]);
    })
    .await;
}

#[tokio::test]
async fn a_new_page_s_transaction_is_read_committed_whatever_the_database_default() {
    // A made slug's retry must see the slug of the save that took the first
    // one, so a create's and a copy's transaction set `READ COMMITTED`
    // themselves; a database, role or server default may be stricter.
    with_app(|_router, ctx| async move {
        for level in ["repeatable read", "serializable"] {
            default_isolation_level(&ctx.db, level).await;
            with_second_pool(ctx.config.database.uri.as_str(), 1, |pool| async move {
                // The control: an ordinary transaction gets the default.
                let ordinary = pool.begin().await.expect("begin");
                assert_eq!(isolation_level(&ordinary).await, level);
                ordinary.rollback().await.expect("roll back");
                let new_page = begin_new_page(&pool).await.expect("begin a new page");
                assert_eq!(
                    isolation_level(&new_page).await,
                    "read committed",
                    "{level}"
                );
                new_page.rollback().await.expect("roll back");
            })
            .await;
        }
    })
    .await;
}
