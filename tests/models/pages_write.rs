//! The page writes of the `pages` model (parity PAGE-01, PAGE-02, SHR-10,
//! SHR-13; ADR 0011 §2-§7, ADR 0018 §2): `Model::create` and
//! `ActiveModel::edit` pass every check of the safety-net helper
//! (`tests/support/safety_net.rs`) for a user and for the system; a save
//! stores the typed slug, or, for a create, the one the title gives, which
//! skips the slugs of live and trashed pages; a title edit never changes a
//! slug, and an edit without one is refused before it writes (ADR 0018
//! §2.3); a typed slug that a live page has is `SlugTaken` and writes
//! nothing, while a trashed page's slug is free; a made slug that another
//! create took meanwhile is made once more, also where the sessions start
//! under `REPEATABLE READ` (a new page's transaction is `READ COMMITTED`,
//! `begin_new_page`), and only a third save at the same moment makes it
//! `SlugTaken`; an edit of a missing or trashed page is `EntityNotFound`; a
//! save that changes nothing still writes its revision; and only the
//! live-slug index counts as a conflict. A create stores the empty body,
//! tagged for the new page, as an edit stores it. An edit with a body stores it,
//! tagged for the page, with its revision, and one without keeps it; a
//! revision of version 1 reads with the empty body. Every title is invented.

use std::sync::atomic::{AtomicU32, Ordering};

use backend3::{
    controllers::admin::content_sanitising,
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Permission,
        pages::{CONTENT_FIELD, PageInput, PageRevision, PageSave},
        revision::Reason,
        rich_text::{
            POLICY_VERSION,
            integrity::{ContentEntity, Verdict, verify},
        },
    },
    models::{
        activity_log,
        content::{AdminContent, ContentSanitising, StoredContent},
        pages::{
            ActiveModel, Column, EditPageError, Entity, LIVE_SLUG_INDEX, Model, PageEdit,
            SlugTaken, begin_new_page, slug_taken,
        },
        revisions, unique_index,
    },
};
use loco_rs::{
    app::AppContext,
    model::{ModelError, ModelResult},
};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend,
    EntityTrait, IntoActiveModel, QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::json;

use crate::support::{
    admin_probe::account_with,
    concurrent::{
        backend_pid, default_isolation_level, until_blocked_by, until_one_waits, with_second_pool,
    },
    safety_net::{SafetyNetEntity, assert_safety_net},
    with_app,
};

/// The checked input of a new page; panics on a refusal.
///
/// - `title`: the title.
/// - `slug`: the typed slug, or `None` to make it from the title.
/// - `published`: the „Közzétéve” switch.
pub fn input(title: &str, slug: Option<&str>, published: bool) -> PageInput {
    PageInput::check(PageSave::Create, title, slug, None, None, published)
        .unwrap_or_else(|error| panic!("{title} {slug:?}: {error}"))
}

/// The checked input of an edit, which states its slug; panics on a refusal.
///
/// - `title`: the title.
/// - `slug`: the typed slug.
/// - `published`: the „Közzétéve” switch.
pub fn edit_input(title: &str, slug: &str, published: bool) -> PageInput {
    PageInput::check(PageSave::Edit, title, Some(slug), None, None, published)
        .unwrap_or_else(|error| panic!("{title} {slug:?}: {error}"))
}

/// The number of rows of `table`.
pub(super) async fn count(db: &DatabaseConnection, table: &str) -> i64 {
    db.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        format!("SELECT count(*) FROM {table}"),
    ))
    .await
    .expect("count")
    .expect("one row")
    .try_get_by_index(0)
    .expect("a count")
}

/// The number of pages, revisions and activity entries, to show that a
/// refused save wrote none.
pub(super) async fn totals(db: &DatabaseConnection) -> (i64, i64, i64) {
    (
        count(db, "pages").await,
        count(db, "revisions").await,
        count(db, "activity_log").await,
    )
}

/// The app's content write service, which stores a new page's empty body,
/// tagged for its row (`Model::create`).
pub(super) fn sanitising(ctx: &AppContext) -> ContentSanitising {
    content_sanitising(ctx).expect("App::after_context stores it")
}

/// Creates and commits a page as `actor` with the app's content write
/// service, and returns the stored row.
pub(super) async fn create(ctx: &AppContext, actor: Actor, page: &PageInput) -> Model {
    let txn = begin_new_page(&ctx.db).await.expect("begin");
    let saved = Model::create(&txn, &sanitising(ctx), actor, page, None)
        .await
        .unwrap_or_else(|error| panic!("create {page:?}: {error}"));
    txn.commit().await.expect("commit");
    saved
}

/// Saves `page` over page `id` as `actor` and commits, and returns the stored
/// row.
async fn edit(db: &DatabaseConnection, actor: Actor, id: i64, page: &PageInput) -> Model {
    let txn = db.begin().await.expect("begin");
    let saved = Model::find_live_by_id(&txn, id)
        .await
        .expect("live")
        .into_active_model()
        .edit(&txn, actor, PageEdit::new(page), None, None)
        .await
        .unwrap_or_else(|error| panic!("edit {id} {page:?}: {error}"));
    txn.commit().await.expect("commit");
    saved
}

/// Runs `save` in a transaction of its own, rolls it back, and returns its
/// outcome: for the refusals, which leave the transaction aborted.
async fn refused_save<F>(db: &DatabaseConnection, save: F) -> ModelResult<Model>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<Model>,
{
    let txn = db.begin().await.expect("begin");
    let outcome = save(&txn).await;
    txn.rollback().await.expect("roll back");
    outcome
}

/// The slug of a [`SlugTaken`] refusal, or a panic for any other outcome.
pub(super) fn taken_slug(outcome: &ModelResult<Model>) -> String {
    match outcome {
        Err(error) => match slug_taken(error) {
            Some(SlugTaken { slug }) => slug.clone(),
            None => panic!("not a taken slug: {error:?}"),
        },
        Ok(page) => panic!("saved: {page:?}"),
    }
}

/// Moves page `id` to the trash, straight in the table.
pub(super) async fn trash(db: &DatabaseConnection, id: i64) {
    db.execute_unprepared(&format!(
        "UPDATE pages SET deleted_at = CURRENT_TIMESTAMP WHERE id = {id}"
    ))
    .await
    .expect("trash");
}

/// The slugs of the pages, live and trashed, by id.
pub(super) async fn slugs(db: &DatabaseConnection) -> Vec<String> {
    Entity::find()
        .order_by_asc(Column::Id)
        .all(db)
        .await
        .expect("read the pages")
        .into_iter()
        .map(|page| page.slug)
        .collect()
}

/// The pages under the safety-net helper: each create a new title with the
/// slug it gives, each update a longer title and the other state, with the
/// stored slug sent back, as the form sends it.
pub struct PageSaves {
    /// The app's content write service, which stores each new page's empty
    /// body.
    sanitising: ContentSanitising,
    /// How many pages this value has created, for the next title.
    created: AtomicU32,
}

impl PageSaves {
    /// The saves of the app of `ctx`, none made yet.
    pub(super) fn new(ctx: &AppContext) -> Self {
        Self {
            sanitising: sanitising(ctx),
            created: AtomicU32::new(0),
        }
    }
}

impl SafetyNetEntity for PageSaves {
    type Snapshot = PageRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        let number = self.created.fetch_add(1, Ordering::Relaxed) + 1;
        let title = format!("Próba oldal {number}");
        Model::create(
            txn,
            &self.sanitising,
            actor,
            &input(&title, None, false),
            Some("pages-safety-net".to_owned()),
        )
        .await
        .map(|page| page.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        let next = edit_input(
            &format!("{} +", current.title),
            &current.slug,
            !current.published,
        );
        current
            .into_active_model()
            .edit(txn, actor, PageEdit::new(&next), revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["published".to_owned(), "title".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> PageRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the page")
            .expect("the page exists")
            .revision_snapshot()
    }

    fn label(&self, snapshot: &PageRevision) -> Option<String> {
        // A page is content, so its entries carry its title (ADR 0011 §5).
        Some(snapshot.title.clone())
    }
}

/// An account with `edit pages` as its only grant.
pub(super) async fn editor(ctx: &loco_rs::app::AppContext) -> i64 {
    account_with(
        ctx,
        "oldalak@example.test",
        &[],
        &[Permission::EditPages],
        |_| {},
    )
    .await
    .id
}

#[tokio::test]
async fn the_page_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let saves = PageSaves::new(&ctx);
        for actor in [Actor::User(editor(&ctx).await), Actor::System] {
            let id = assert_safety_net(&ctx.db, &saves, actor).await;
            // Create and two updates: revisions 1 to 3, each of version 2.
            let stored = revisions::Model::for_record(&ctx.db, "pages", id)
                .await
                .expect("revisions");
            assert_eq!(
                stored
                    .iter()
                    .map(|revision| (revision.revision_no, revision.schema_version))
                    .collect::<Vec<_>>(),
                [(1, 2), (2, 2), (3, 2)],
                "{actor:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_create_stores_the_checked_input_and_its_snapshot() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = editor(&ctx).await;
        let checked = PageInput::check(
            PageSave::Create,
            " Felvételi tájékoztató ",
            Some(" felveteli "),
            Some(" Régi név "),
            Some("\tMinden a felvételiről.\n"),
            true,
        )
        .expect("valid");
        let page = create(&ctx, Actor::User(user), &checked).await;
        assert_eq!(
            (
                page.title.as_str(),
                page.slug.as_str(),
                page.internal_note.as_deref(),
                page.seo_description.as_deref(),
                page.published,
                page.content.as_str(),
            ),
            (
                "Felvételi tájékoztató",
                "felveteli",
                Some("Régi név"),
                Some("Minden a felvételiről."),
                true,
                ""
            )
        );
        assert_eq!(
            (
                page.created_by,
                page.updated_by,
                page.deleted_at,
                page.deleted_by
            ),
            (Some(user), Some(user), None, None)
        );
        let revision = revisions::Model::for_record(db, "pages", page.id)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 1");
        assert_eq!(
            revision.snapshot,
            json!({
                "title": "Felvételi tájékoztató",
                "slug": "felveteli",
                "internal_note": "Régi név",
                "seo_description": "Minden a felvételiről.",
                "published": true,
                "content": "",
            })
        );
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("pages"))
            .filter(activity_log::Column::EntityId.eq(page.id))
            .one(db)
            .await
            .expect("read the entry")
            .expect("the create entry");
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.label.as_deref(), Some("Felvételi tájékoztató"));
        assert_eq!(entry.revision_id, Some(revision.id));
        assert_eq!(entry.client_address(), None);

        // A page that is not published starts hidden (ADR 0018 §2.2).
        let hidden = create(&ctx, Actor::System, &input("Terv", None, false)).await;
        assert!(!hidden.published);
        assert_eq!((hidden.created_by, hidden.updated_by), (None, None));
    })
    .await;
}

#[tokio::test]
async fn a_made_slug_skips_the_live_and_trashed_slugs_and_a_typed_one_may_take_a_trashed_one() {
    // ADR 0018 §2.1, §2.3.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let menza = create(&ctx, actor, &input("Menza", None, true)).await;
        let second = create(&ctx, actor, &input("Menza", None, true)).await;
        trash(db, second.id).await;
        // The trashed `menza-1` is skipped too.
        let third = create(&ctx, actor, &input("Menza!", None, false)).await;
        let fallback = create(&ctx, actor, &input("??", None, false)).await;
        assert_eq!(
            [&menza, &second, &third, &fallback].map(|page| page.slug.as_str()),
            ["menza", "menza-1", "menza-2", "oldal"]
        );
        // The index counts live pages only, so an editor may type the slug
        // of a trashed page; the restore is then refused (the trash slice).
        let typed = create(&ctx, actor, &input("Új menza", Some("menza-1"), true)).await;
        assert_eq!(typed.slug, "menza-1");
    })
    .await;
}

#[tokio::test]
async fn a_typed_slug_that_a_live_page_has_is_taken_and_nothing_is_written() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let saving = &sanitising(&ctx);
        let actor = Actor::User(editor(&ctx).await);
        let menza = create(&ctx, actor, &input("Menza", None, true)).await;
        let other = create(&ctx, actor, &input("Csengetés", None, true)).await;
        let before = totals(db).await;
        let created = refused_save(db, async |txn| {
            Model::create(
                txn,
                saving,
                actor,
                &input("Ebéd", Some(" menza "), false),
                None,
            )
            .await
        })
        .await;
        assert_eq!(taken_slug(&created), "menza");
        let edited = refused_save(db, async |txn| {
            other
                .clone()
                .into_active_model()
                .edit(
                    txn,
                    actor,
                    PageEdit::new(&edit_input("Csengetés", "menza", true)),
                    None,
                    None,
                )
                .await
        })
        .await;
        assert_eq!(taken_slug(&edited), "menza");
        assert_eq!(totals(db).await, before, "a refused save writes nothing");
        assert_eq!(slugs(db).await, ["menza", "csengetes"]);
        // A page keeps its own slug.
        let kept = edit(db, actor, menza.id, &edit_input("Menza", "menza", false)).await;
        assert_eq!(kept.slug, "menza");
    })
    .await;
}

#[tokio::test]
async fn a_title_edit_keeps_the_slug_and_an_edit_without_one_is_refused() {
    // Parity PAGE-01: changing the title never changes the slug; ADR 0018
    // §2.3 makes a slug from the title only on create.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let menza = create(&ctx, actor, &input("Menza", None, true)).await;
        let renamed = edit(db, actor, menza.id, &edit_input("Ebédlő", "menza", true)).await;
        assert_eq!(
            (renamed.title.as_str(), renamed.slug.as_str()),
            ("Ebédlő", "menza")
        );
        let typed = edit(db, actor, menza.id, &edit_input("Ebédlő", "a--b", true)).await;
        assert_eq!(typed.slug, "a--b");
        // An input checked for a create may have no slug; the edit refuses
        // it before it writes anything, and the page keeps its slug.
        let before = totals(db).await;
        let outcome = refused_save(db, async |txn| {
            Model::find_live_by_id(txn, menza.id)
                .await?
                .into_active_model()
                .edit(
                    txn,
                    actor,
                    PageEdit::new(&input("Ebédlő", None, true)),
                    None,
                    None,
                )
                .await
        })
        .await;
        let Err(error) = outcome else {
            panic!("an edit without a slug was accepted");
        };
        assert_eq!(error.to_string(), EditPageError::NoSlug.to_string());
        assert_eq!(totals(db).await, before);
        assert_eq!(slugs(db).await, ["a--b"]);
    })
    .await;
}

/// How the first of two concurrent saves of one made slug ends, in
/// [`a_made_slug_that_another_save_took_meanwhile_is_made_again`].
#[derive(Debug, Clone, Copy)]
enum FirstSave {
    /// The first save commits: the slug is taken.
    Commits,
    /// The first save rolls back: the slug is free again.
    RollsBack,
}

#[tokio::test]
async fn a_made_slug_that_another_save_took_meanwhile_is_made_again() {
    // The index decides, not the lookup that made the slug: two creates that
    // make the same slug at the same moment both look before either has
    // written it. The second waits for the first's uncommitted row; once
    // the first commits, the second makes its slug again and takes the next
    // number, and once it rolls back, the second keeps the slug it made. The
    // sessions start under `REPEATABLE READ`, under which a transaction would
    // never see the first's slug: the second's own `READ COMMITTED` does.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let saving = &sanitising(&ctx);
        let actor = Actor::System;
        let cases = [
            (FirstSave::Commits, "Közös", "kozos-1"),
            (FirstSave::RollsBack, "Közös 3", "kozos-3"),
        ];
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            for (first_save, title, expected) in cases {
                let case = format!("{first_save:?}");
                let first = pool.begin().await.expect("begin the first save");
                Model::create(&first, saving, actor, &input(title, None, true), None)
                    .await
                    .unwrap_or_else(|error| panic!("{case}: the first save: {error}"));
                let second = async {
                    let txn = begin_new_page(&pool).await.expect("begin the second save");
                    let saved = Model::create(&txn, saving, actor, &input(title, None, true), None)
                        .await
                        .unwrap_or_else(|error| panic!("{case}: {error}"));
                    txn.commit().await.expect("commit the second save");
                    saved
                };
                // The first save ends only once the database shows the second
                // waiting for it, so the second really met its row.
                let end_first = async {
                    until_one_waits(db).await;
                    let ended = match first_save {
                        FirstSave::Commits => first.commit().await,
                        FirstSave::RollsBack => first.rollback().await,
                    };
                    ended.expect("end the first save");
                };
                let (saved, ()) = tokio::join!(second, end_first);
                assert_eq!(saved.slug, expected, "{case}");
            }
        })
        .await;
        // Each second save wrote its revision: its refused statement was
        // rolled back to its savepoint, and the save went on.
        for (_, _, slug) in cases {
            let page = Entity::find()
                .filter(Column::Slug.eq(slug))
                .one(db)
                .await
                .expect("read the page")
                .expect("the second save's page");
            let revisions = revisions::Model::for_record(db, "pages", page.id)
                .await
                .expect("revisions");
            assert_eq!(revisions.len(), 1, "{slug}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_made_slug_is_made_twice_at_most_and_a_third_save_at_the_same_moment_is_taken() {
    // The backstop that ADR 0018 §2.4 sets for Clone, which "retries once on
    // a conflict", applied to a create's made slug: a create makes its slug
    // again once, so a third save that takes the second slug too, at the
    // same moment, leaves it a `SlugTaken` with the slug it made last, which
    // the editor sees at the slug input. Under `REPEATABLE READ`, which the
    // sessions start under, the second would make `menza` twice; its own
    // `READ COMMITTED` lets it see that slug.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let saving = &sanitising(&ctx);
        let actor = Actor::System;
        let before = totals(db).await;
        default_isolation_level(db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 3, |pool| async move {
            // `menza`, uncommitted, and `menza-1`, typed and uncommitted.
            let first = pool.begin().await.expect("begin the first save");
            Model::create(&first, saving, actor, &input("Menza", None, true), None)
                .await
                .expect("the first save");
            let third = pool.begin().await.expect("begin the third save");
            Model::create(
                &third,
                saving,
                actor,
                &input("Menza", Some("menza-1"), true),
                None,
            )
            .await
            .expect("the third save");
            let (first_pid, third_pid) = (backend_pid(&first).await, backend_pid(&third).await);
            let second = async {
                let txn = begin_new_page(&pool).await.expect("begin the second save");
                let outcome =
                    Model::create(&txn, saving, actor, &input("Menza", None, true), None).await;
                txn.rollback().await.expect("roll the second save back");
                outcome
            };
            let end_others = async {
                // The second save makes `menza` and waits for the first.
                until_blocked_by(db, first_pid).await;
                first.commit().await.expect("commit the first save");
                // Then it makes `menza-1` and waits for the third.
                until_blocked_by(db, third_pid).await;
                third.commit().await.expect("commit the third save");
            };
            let (outcome, ()) = tokio::join!(second, end_others);
            assert_eq!(taken_slug(&outcome), "menza-1");
        })
        .await;
        // The first and the third save wrote their page, revision and entry.
        let after = totals(db).await;
        assert_eq!(after, (before.0 + 2, before.1 + 2, before.2 + 2));
        assert_eq!(slugs(db).await, ["menza", "menza-1"]);
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_page_is_not_found() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let page = create(&ctx, actor, &input("Lomtár", None, true)).await;
        trash(db, page.id).await;
        let before = totals(db).await;
        for id in [page.id, page.id + 1000] {
            let outcome = refused_save(db, async |txn| {
                ActiveModel {
                    id: ActiveValue::Unchanged(id),
                    ..Default::default()
                }
                .edit(
                    txn,
                    actor,
                    PageEdit::new(&edit_input("Új cím", "uj-cim", true)),
                    None,
                    None,
                )
                .await
            })
            .await;
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "{id}: {outcome:?}"
            );
        }
        assert_eq!(totals(db).await, before);
        let outcome = refused_save(db, async |txn| {
            ActiveModel::default()
                .edit(
                    txn,
                    actor,
                    PageEdit::new(&edit_input("Új cím", "uj-cim", true)),
                    None,
                    None,
                )
                .await
        })
        .await;
        let Err(error) = outcome else {
            panic!("an edit without an id was accepted");
        };
        assert_eq!(error.to_string(), EditPageError::NoId.to_string());
    })
    .await;
}

#[tokio::test]
async fn an_edit_lists_exactly_the_fields_it_changed_and_one_that_changes_nothing_none() {
    // ADR 0011 §4: every update writes one revision.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let page = create(&ctx, actor, &input("Menza", None, false)).await;
        for (checked, changed) in [
            (edit_input(" Menza ", "menza", false), json!([])),
            (edit_input("Menza", "menza", true), json!(["published"])),
            (
                PageInput::check(
                    PageSave::Edit,
                    "Menza",
                    Some("ebed"),
                    Some("Jegyzet"),
                    Some("Leírás"),
                    true,
                )
                .expect("valid"),
                json!(["internal_note", "seo_description", "slug"]),
            ),
            (
                edit_input("Ebéd", "ebed", true),
                json!(["internal_note", "seo_description", "title"]),
            ),
        ] {
            edit(db, actor, page.id, &checked).await;
            let entry = activity_log::Entity::find()
                .filter(activity_log::Column::EntityType.eq("pages"))
                .filter(activity_log::Column::EntityId.eq(page.id))
                .order_by_desc(activity_log::Column::Id)
                .one(db)
                .await
                .expect("read")
                .expect("the latest entry");
            assert_eq!(entry.action(), Ok(Action::Update));
            assert_eq!(
                entry
                    .details
                    .as_ref()
                    .and_then(|details| details.get(CHANGED_FIELDS_KEY)),
                Some(&changed),
                "{checked:?}"
            );
        }
        let stored = revisions::Model::for_record(db, "pages", page.id)
            .await
            .expect("revisions");
        assert_eq!(stored.len(), 5);
        assert_eq!(stored[1].reason(), Ok(Reason::Update));
    })
    .await;
}

#[tokio::test]
async fn only_the_live_slug_index_is_a_conflict() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let page = create(&ctx, Actor::System, &input("Menza", None, true)).await;
        let duplicate = db
            .execute_unprepared("INSERT INTO pages (title, slug) VALUES ('Másik', 'menza')")
            .await
            .expect_err("the live slug is taken");
        assert!(unique_index::refused_by(&duplicate, LIVE_SLUG_INDEX));
        assert!(!unique_index::refused_by(&duplicate, "pages_pkey"));
        let primary = db
            .execute_unprepared(&format!(
                "INSERT INTO pages (id, title, slug) VALUES ({}, 'Másik', 'masik')",
                page.id
            ))
            .await
            .expect_err("the id is taken");
        assert!(!unique_index::refused_by(&primary, LIVE_SLUG_INDEX));
        let format = db
            .execute_unprepared("INSERT INTO pages (title, slug) VALUES ('Másik', 'Másik')")
            .await
            .expect_err("the slug CHECK");
        assert!(!unique_index::refused_by(&format, LIVE_SLUG_INDEX));
        // Another model error is no taken slug.
        assert_eq!(slug_taken(&ModelError::EntityAlreadyExists), None);
        assert_eq!(slug_taken(&ModelError::EntityNotFound), None);
    })
    .await;
}

/// The body that the app's content write service accepts for page `id`;
/// panics on a refusal or a busy sanitiser.
async fn accepted_body(ctx: &AppContext, id: i64, body: &str) -> StoredContent {
    let sanitising = content_sanitising(ctx).expect("the app's");
    match sanitising
        .check_admin_write(ContentEntity::Pages, id, body.to_owned())
        .await
        .expect("no defect")
    {
        Ok(AdminContent::Accepted(accepted)) => accepted.stored,
        other => panic!("{body}: {other:?}"),
    }
}

/// The `changed_fields` of the latest entry of page `id`.
async fn latest_changed_fields(db: &DatabaseConnection, id: i64) -> serde_json::Value {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("pages"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_desc(activity_log::Column::Id)
        .one(db)
        .await
        .expect("read")
        .expect("the latest entry")
        .details
        .and_then(|details| details.get(CHANGED_FIELDS_KEY).cloned())
        .unwrap_or_default()
}

#[tokio::test]
async fn an_edit_with_a_body_stores_it_tagged_with_its_revision_and_one_without_keeps_it() {
    // ADR 0013 §5, §6, ADR 0011 §4: the body, its policy and its tag in the
    // edit's one `UPDATE`, and the revision holds the stored body.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let page = create(&ctx, actor, &input("Menza", None, false)).await;
        // A new page has the empty body, stored as the content write service
        // stores any body: with the current policy and its tag for the page,
        // so that its first read is verbatim (editor.md §8.2).
        let sanitising = content_sanitising(&ctx).expect("the app's");
        assert_eq!(
            (page.content.as_str(), page.content_policy.as_deref()),
            ("", Some(POLICY_VERSION))
        );
        assert_eq!(
            verify(&page.stored_body(), sanitising.integrity()),
            Verdict::Current
        );
        let stored = accepted_body(&ctx, page.id, "<p>Heti <strong>menü</strong></p>").await;
        let checked = edit_input("Menza", &page.slug, false);
        let txn = db.begin().await.expect("begin");
        let saved = page
            .clone()
            .into_active_model()
            .edit(
                &txn,
                actor,
                PageEdit::new(&checked).with_content(&stored),
                None,
                None,
            )
            .await
            .expect("saved");
        txn.commit().await.expect("commit");
        assert_eq!(saved.content, "<p>Heti <strong>menü</strong></p>");
        assert_eq!(saved.content_policy.as_deref(), Some(POLICY_VERSION));
        assert_eq!(
            verify(&saved.stored_body(), sanitising.integrity()),
            Verdict::Current
        );
        assert_eq!(latest_changed_fields(db, page.id).await, json!(["content"]));
        let revisions = revisions::Model::for_record(db, "pages", page.id)
            .await
            .expect("revisions");
        let latest = revisions.last().expect("a revision");
        assert_eq!(latest.schema_version, 2);
        assert_eq!(latest.snapshot["content"], json!(saved.content));
        // Revision 1, the create's, holds the empty body.
        assert_eq!(revisions[0].snapshot["content"], json!(""));

        // An edit without a body keeps it, its policy and its tag.
        let kept = edit(db, actor, page.id, &edit_input("Ebéd", &page.slug, false)).await;
        assert_eq!(
            (&kept.content, &kept.content_policy, &kept.content_mac),
            (&saved.content, &saved.content_policy, &saved.content_mac)
        );
        assert_eq!(latest_changed_fields(db, page.id).await, json!(["title"]));

        // The empty body is a body: stored empty, tagged like any other.
        let empty = accepted_body(&ctx, page.id, "").await;
        let checked = edit_input("Ebéd", &page.slug, false);
        let txn = db.begin().await.expect("begin");
        let emptied = kept
            .into_active_model()
            .edit(
                &txn,
                actor,
                PageEdit::new(&checked).with_content(&empty),
                None,
                None,
            )
            .await
            .expect("saved");
        txn.commit().await.expect("commit");
        assert_eq!(emptied.content, "");
        assert_ne!(emptied.content_mac, saved.content_mac);
        // The same bytes, policy and row as the create stored: the same tag.
        assert_eq!(emptied.content_mac, page.content_mac);
        assert_eq!(
            verify(&emptied.stored_body(), sanitising.integrity()),
            Verdict::Current
        );
    })
    .await;
}

#[tokio::test]
async fn a_version_one_revision_reads_with_the_empty_body_and_a_save_over_it_changes_nothing() {
    // A page saved before its snapshot held the body: its latest revision, of
    // version 1, is read with `""`, so a save that keeps the empty body does
    // not name `content` among its changed fields. The revisions are
    // append-only (ADR 0011 §5), so the old revision is appended as the
    // latest one, the create's snapshot without the body.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        let page = create(&ctx, actor, &input("Menza", None, false)).await;
        db.execute_unprepared(&format!(
            "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, schema_version, \
             snapshot) SELECT entity_type, entity_id, revision_no + 1, 'update', 1, \
             snapshot - 'content' FROM revisions \
             WHERE entity_type = 'pages' AND entity_id = {}",
            page.id
        ))
        .await
        .expect("append a revision of version 1");
        let revisions = revisions::Model::for_record(db, "pages", page.id)
            .await
            .expect("revisions");
        let old = revisions
            .iter()
            .find(|revision| revision.revision_no == 2)
            .expect("revision 2");
        assert_eq!(old.schema_version, 1);
        assert_eq!(old.snapshot.get(CONTENT_FIELD), None);
        assert_eq!(
            old.read_snapshot::<PageRevision>(),
            Ok(page.revision_snapshot())
        );
        edit(db, actor, page.id, &edit_input("Menza", &page.slug, true)).await;
        assert_eq!(
            latest_changed_fields(db, page.id).await,
            json!(["published"])
        );
    })
    .await;
}
