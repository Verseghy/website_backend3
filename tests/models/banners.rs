//! The writes, the trash and the reads of the `banners` model (parity
//! NEW-02, SHR-10, SHR-12; ADR 0011 §2 to §7, ADR 0082): `Model::create`
//! and `ActiveModel::edit` pass every check of the safety-net helper
//! (`tests/support/safety_net.rs`), and `move_to_trash`, `restore` and
//! `purge` every check of the trash helper (`tests/support/trash.rs`), for a
//! user and for the system; a create stores the checked input last in the
//! list, with its revision and its entry labelled with the alternative text;
//! an edit keeps the banner's place and lists exactly the fields it changed;
//! an edit of a missing or trashed banner is `EntityNotFound`, and one
//! without an id `NoId`; each finder reads only its own side of the trash;
//! the public read takes exactly the live banners with the visible flag;
//! the list comes in the editors' order and searches the texts; and a page
//! of the trash says when and by whom each banner was deleted. The order of
//! the list is `tests/models/banners_order.rs`'s. Banners are written through
//! the model, so the identity hands out the ids; every value is invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Permission,
        banners::{BannerInput, BannerRevision, LIST},
        history::ShownActor,
        list_query,
        public_banners::StoredBanner,
        revision::Reason,
    },
    models::{
        activity_log,
        banners::{ActiveModel, BannerWriteError, Entity, Model},
        revisions,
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
    safety_net::{SafetyNetEntity, assert_safety_net},
    trash::{PurgeEntity, TrashEntity, assert_trash},
    with_app,
};

/// The checked input of a banner of `alt` that links `link`, with the
/// image `uploads/partnerek/logo.png`, the natural height and shown; panics
/// on a refusal.
///
/// - `alt`: the alternative text as a request would send it.
/// - `link`: the link as a request would send it.
pub fn input(alt: &str, link: &str) -> BannerInput {
    BannerInput::check("uploads/partnerek/logo.png", alt, link, None, true)
        .unwrap_or_else(|error| panic!("{alt}: {error}"))
}

/// The number of rows of `table`.
pub async fn count(db: &DatabaseConnection, table: &str) -> i64 {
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

/// The number of banners, revisions and activity entries, to show that a
/// refused save wrote none.
async fn totals(db: &DatabaseConnection) -> (i64, i64, i64) {
    (
        count(db, "banners").await,
        count(db, "revisions").await,
        count(db, "activity_log").await,
    )
}

/// Creates and commits a banner of `alt` as `actor`, and returns the stored
/// row.
///
/// - `db`: the test's database.
/// - `actor`: who creates it.
/// - `alt`: its alternative text; it links `/pages/<alt>`, in lower case
///   with a hyphen for each space.
pub async fn create(db: &DatabaseConnection, actor: Actor, alt: &str) -> Model {
    let txn = db.begin().await.expect("begin");
    let banner = Model::create(
        &txn,
        actor,
        &input(
            alt,
            &format!("/pages/{}", alt.to_lowercase().replace(' ', "-")),
        ),
        None,
    )
    .await
    .unwrap_or_else(|error| panic!("create {alt}: {error}"));
    txn.commit().await.expect("commit");
    banner
}

/// Banner `id` as an active model that holds nothing but the id, so that the
/// step's own condition decides, not a finder's.
pub fn banner(id: i64) -> ActiveModel {
    ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    }
}

/// Runs `write` in a transaction of its own on `db`, commits it when it
/// succeeds and rolls it back otherwise, and returns its outcome.
pub async fn run<F>(db: &DatabaseConnection, write: F) -> ModelResult<Model>
where
    F: AsyncFnOnce(&DatabaseTransaction) -> ModelResult<Model>,
{
    let txn = db.begin().await.expect("begin");
    let outcome = write(&txn).await;
    let ended = match outcome {
        Ok(_) => txn.commit().await,
        Err(_) => txn.rollback().await,
    };
    ended.expect("end the transaction");
    outcome
}

/// The `changed_fields` of the newest entry of banner `id`.
async fn latest_changed_fields(db: &DatabaseConnection, id: i64) -> Option<serde_json::Value> {
    activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq("banners"))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_desc(activity_log::Column::Id)
        .one(db)
        .await
        .expect("read")
        .expect("the latest entry")
        .details
        .and_then(|details| details.get(CHANGED_FIELDS_KEY).cloned())
}

/// The banners under the safety-net and trash helpers: each update a longer
/// alternative text and another link, the two fields that it changes.
pub struct BannerSaves;

impl SafetyNetEntity for BannerSaves {
    type Snapshot = BannerRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        Model::create(
            txn,
            actor,
            &input("Partner iskola", "/pages/partner"),
            Some("banners-safety-net".to_owned()),
        )
        .await
        .map(|banner| banner.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::find_live_by_id(txn, id).await?;
        let next = input(
            &format!("{} +", current.alt),
            &format!("{}/x", current.link),
        );
        current
            .into_active_model()
            .edit(txn, actor, &next, revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["alt".to_owned(), "link".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> BannerRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the banner")
            .expect("the banner exists")
            .revision_snapshot()
    }

    fn label(&self, snapshot: &BannerRevision) -> Option<String> {
        // A banner is content, so its entries carry its alternative text
        // (ADR 0011 §5).
        Some(snapshot.alt.clone())
    }
}

impl TrashEntity for BannerSaves {
    async fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> ModelResult<()> {
        banner(id).move_to_trash(txn, actor, None).await.map(|_| ())
    }

    async fn restore(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        banner(id).restore(txn, actor, None).await.map(|_| ())
    }

    /// A restored banner goes last (ADR 0082), so its stored position may
    /// change; the helper's banner is the last one already, and keeps it.
    fn other_changed_columns(&self) -> &'static [&'static str] {
        &["position"]
    }
}

impl PurgeEntity for BannerSaves {
    async fn purge(&self, txn: &DatabaseTransaction, actor: Actor, id: i64) -> ModelResult<()> {
        banner(id).purge(txn, actor, None).await.map(|_| ())
    }
}

#[tokio::test]
async fn the_banner_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(
            &ctx,
            "bannerek@example.test",
            &[],
            &[Permission::EditBanners],
            |_| {},
        )
        .await;
        for actor in [Actor::User(editor.id), Actor::System] {
            let id = assert_safety_net(&ctx.db, &BannerSaves, actor).await;
            // Create and two updates: revisions 1 to 3, each of version 1.
            let stored = revisions::Model::for_record(&ctx.db, "banners", id)
                .await
                .expect("revisions");
            assert_eq!(
                stored
                    .iter()
                    .map(|revision| (revision.revision_no, revision.schema_version))
                    .collect::<Vec<_>>(),
                [(1, 1), (2, 1), (3, 1)],
                "{actor:?}"
            );
            assert_eq!(stored[0].reason(), Ok(Reason::Create), "revision 1 of {id}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_banner_trash_meets_every_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(
            &ctx,
            "bannerek@example.test",
            &[],
            &[Permission::EditBanners],
            |_| {},
        )
        .await;
        let editor = Actor::User(editor.id);
        assert_trash(&ctx.db, &BannerSaves, Actor::System, editor).await;
        assert_trash(&ctx.db, &BannerSaves, editor, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn a_create_stores_the_checked_input_last_with_its_snapshot() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let editor = account_with(
            &ctx,
            "bannerek@example.test",
            &[],
            &[Permission::EditBanners],
            |_| {},
        )
        .await;
        let first = create(db, Actor::System, "Első").await;
        assert_eq!(first.position, 0);
        let checked = BannerInput::check(
            "uploads/partnerek/Logó (új).PNG",
            "  Partner iskola ",
            " https://example.org/partner ",
            Some(120),
            false,
        )
        .expect("valid");
        let txn = db.begin().await.expect("begin");
        let stored = Model::create(
            &txn,
            Actor::User(editor.id),
            &checked,
            Some("banner-create".to_owned()),
        )
        .await
        .expect("created");
        txn.commit().await.expect("commit");
        assert_eq!(
            (
                stored.image.as_str(),
                stored.alt.as_str(),
                stored.link.as_str(),
                stored.height,
                stored.visible,
                stored.position,
            ),
            (
                "uploads/partnerek/Logó (új).PNG",
                "Partner iskola",
                "https://example.org/partner",
                Some(120),
                false,
                1,
            )
        );
        assert_eq!(
            (stored.created_by, stored.updated_by),
            (Some(editor.id), Some(editor.id))
        );
        assert_eq!(stored.deleted_at, None);
        let revisions = revisions::Model::for_record(db, "banners", stored.id)
            .await
            .expect("revisions");
        assert_eq!(revisions.len(), 1);
        // No position in the snapshot: a place is no field (ADR 0082).
        assert_eq!(
            revisions[0].snapshot,
            json!({
                "image": "uploads/partnerek/Logó (új).PNG",
                "alt": "Partner iskola",
                "link": "https://example.org/partner",
                "height": 120,
                "visible": false,
            })
        );
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::EntityId.eq(stored.id))
            .filter(activity_log::Column::EntityType.eq("banners"))
            .one(db)
            .await
            .expect("read")
            .expect("the entry");
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.label.as_deref(), Some("Partner iskola"));
        assert_eq!(entry.request_id.as_deref(), Some("banner-create"));
    })
    .await;
}

#[tokio::test]
async fn an_edit_keeps_the_place_and_lists_exactly_the_changed_fields() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        create(db, Actor::System, "Első").await;
        let id = create(db, Actor::System, "Második").await.id;
        create(db, Actor::System, "Harmadik").await;
        let edit = async |image: &str, height: Option<i64>, visible: bool| {
            run(db, async |txn| {
                let checked =
                    BannerInput::check(image, "Második", "/pages/második", height, visible)
                        .expect("valid");
                banner(id)
                    .edit(txn, Actor::System, &checked, None, None)
                    .await
            })
            .await
            .expect("edited")
        };
        let edited = edit("uploads/b.webp", Some(60), false).await;
        assert_eq!(edited.position, 1, "an edit never moves the banner");
        assert_eq!(
            latest_changed_fields(db, id).await,
            Some(json!(["height", "image", "visible"]))
        );
        // A save that changes nothing still writes its revision (ADR 0011 §4).
        edit("uploads/b.webp", Some(60), false).await;
        assert_eq!(latest_changed_fields(db, id).await, Some(json!([])));
        assert_eq!(
            revisions::Model::for_record(db, "banners", id)
                .await
                .expect("revisions")
                .len(),
            3
        );
    })
    .await;
}

#[tokio::test]
async fn an_edit_of_a_missing_or_trashed_banner_or_without_an_id_is_refused() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let trashed = create(db, Actor::System, "Lomtár").await.id;
        run(db, async |txn| {
            banner(trashed)
                .move_to_trash(txn, Actor::System, None)
                .await
        })
        .await
        .expect("trashed");
        let before = totals(db).await;
        let checked = input("Más", "/");
        for id in [trashed, 999_999] {
            let outcome = run(db, async |txn| {
                banner(id)
                    .edit(txn, Actor::System, &checked, None, None)
                    .await
            })
            .await;
            assert!(
                matches!(outcome, Err(ModelError::EntityNotFound)),
                "{id}: {outcome:?}"
            );
        }
        let outcome = run(db, async |txn| {
            ActiveModel::default()
                .edit(txn, Actor::System, &checked, None, None)
                .await
        })
        .await;
        assert_eq!(
            outcome.expect_err("no id").to_string(),
            BannerWriteError::NoId.to_string()
        );
        assert_eq!(totals(db).await, before);
    })
    .await;
}

#[tokio::test]
async fn each_finder_reads_only_its_own_side_of_the_trash() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let id = create(db, Actor::System, "Partner").await.id;
        assert_eq!(Model::find_live_by_id(db, id).await.expect("live").id, id);
        assert!(matches!(
            Model::find_trashed_by_id(db, id).await,
            Err(ModelError::EntityNotFound)
        ));
        run(db, async |txn| {
            banner(id).move_to_trash(txn, Actor::System, None).await
        })
        .await
        .expect("trashed");
        assert_eq!(
            Model::find_trashed_by_id(db, id).await.expect("trashed").id,
            id
        );
        assert!(matches!(
            Model::find_live_by_id(db, id).await,
            Err(ModelError::EntityNotFound)
        ));
        assert!(matches!(
            Model::find_live_by_id(db, 999_999).await,
            Err(ModelError::EntityNotFound)
        ));
    })
    .await;
}

#[tokio::test]
async fn the_public_read_takes_exactly_the_live_banners_that_the_admin_shows_as_visible() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // The four states of a banner: shown or hidden, live or in the trash.
        let mut ids = Vec::new();
        for (alt, visible, trashed) in [
            ("Látható próba", true, false),
            ("Rejtett próba", false, false),
            ("Törölt próba", true, true),
            ("Rejtett és törölt próba", false, true),
        ] {
            let checked = BannerInput::check("uploads/a.png", alt, "/a", Some(80), visible)
                .expect("a banner that a save accepts");
            let id = run(db, async |txn| {
                Model::create(txn, Actor::System, &checked, None).await
            })
            .await
            .expect("created")
            .id;
            if trashed {
                run(db, async |txn| {
                    banner(id).move_to_trash(txn, Actor::System, None).await
                })
                .await
                .expect("trashed");
            }
            ids.push(id);
        }

        let public = Model::live_public_banners(db)
            .await
            .expect("the visible banners");
        // Every value of the row, without the flag and the audit columns.
        assert_eq!(
            public,
            [StoredBanner {
                id: ids[0],
                image: "uploads/a.png".to_owned(),
                alt: "Látható próba".to_owned(),
                link: "/a".to_owned(),
                height: Some(80),
                position: 0,
            }]
        );
        // It is the flag that the admin's list shows beside each live banner.
        let query = list_query::parse(&LIST, None).expect("valid");
        let shown: Vec<i64> = Model::list_live_page(db, &query)
            .await
            .expect("a page")
            .rows
            .into_iter()
            .filter(|row| row.visible)
            .map(|row| row.id)
            .collect();
        assert_eq!(shown, [ids[0]]);
    })
    .await;
}

#[tokio::test]
async fn the_list_comes_in_the_editors_order_and_searches_the_texts() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let elso = create(db, Actor::System, "Zöld iskola").await.id;
        let masodik = create(db, Actor::System, "Alma alapítvány").await.id;
        let harmadik = create(db, Actor::System, "Csillag egyesület").await.id;
        let ids = async |raw: &str| {
            let query = list_query::parse(&LIST, Some(raw)).expect("valid");
            let page = Model::list_live_page(db, &query).await.expect("a page");
            (
                page.total,
                page.rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            )
        };
        // By position, whatever the texts say.
        assert_eq!(ids("").await, (3, vec![elso, masodik, harmadik]));
        assert_eq!(
            ids("sort=position&order=DESC").await,
            (3, vec![harmadik, masodik, elso])
        );
        // The alternative text in the Hungarian alphabet: c before cs.
        assert_eq!(
            ids("sort=alt&order=ASC").await,
            (3, vec![masodik, harmadik, elso])
        );
        // The search box, accent- and case-insensitive, over the texts.
        assert_eq!(ids("q=ZOLD").await, (1, vec![elso]));
        assert_eq!(ids("q=pages/alma-").await, (1, vec![masodik]));
        assert_eq!(ids("q=partnerek/logo").await.0, 3);
        assert_eq!(ids("perPage=10&page=2").await, (3, vec![]));
    })
    .await;
}

#[tokio::test]
async fn a_page_of_the_trash_says_when_and_by_whom_each_banner_was_deleted() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let editor = account_with(
            &ctx,
            "bannerek@example.test",
            &[],
            &[Permission::EditBanners],
            |_| {},
        )
        .await;
        let live = create(db, Actor::System, "Alma").await.id;
        let by_editor = create(db, Actor::System, "Barack").await.id;
        let by_system = create(db, Actor::System, "Citrom").await.id;
        for (id, actor) in [
            (by_editor, Actor::User(editor.id)),
            (by_system, Actor::System),
        ] {
            run(db, async |txn| {
                banner(id).move_to_trash(txn, actor, None).await
            })
            .await
            .expect("trashed");
        }
        let query = list_query::parse(&LIST, Some("trashed=true")).expect("valid");
        let page = Model::list_trashed_page(db, &query).await.expect("a page");
        assert_eq!(page.total, 2);
        let mut rows: Vec<_> = page
            .rows
            .iter()
            .map(|(row, deletion)| (row.id, deletion.by.clone()))
            .collect();
        rows.sort_by_key(|(id, _)| *id);
        assert_eq!(
            rows,
            [
                (
                    by_editor,
                    ShownActor::User {
                        name: editor.name.clone(),
                        active: true,
                    }
                ),
                (by_system, ShownActor::System),
            ]
        );
        for (row, deletion) in &page.rows {
            assert_eq!(row.deleted_at, Some(deletion.at), "{}", row.alt);
        }
        assert!(page.rows.iter().all(|(row, _)| row.id != live));
        let live_page = Model::list_live_page(db, &query).await.expect("a page");
        assert_eq!(live_page.total, 0, "the live finder never shows the trash");
    })
    .await;
}
