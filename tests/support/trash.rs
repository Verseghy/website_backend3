//! The trash checks that every entity with a trash runs on its own delete,
//! restore and purge (parity NEW-05; ADR 0011 §2 to §6 and its "What must be
//! true"; recipe 13 of the project skill).
//!
//! **On the model** ([`assert_trash`]): an entity slice implements
//! [`TrashEntity`] and [`PurgeEntity`] beside [`SafetyNetEntity`] in its
//! model tests. `tests/models/trash.rs` proves the helper on the test-only
//! [`super::probe_notes`] entity, and that it fails for each mistake it is
//! there to catch. The checks:
//!
//! - **Delete** sets `deleted_at` and `deleted_by` and changes nothing else.
//! - **Restore** clears both, sets `updated_at` and `updated_by`, and changes
//!   nothing else.
//! - **Purge** removes the row and all of its revisions, and no other
//!   record's; the record's earlier activity entries stay.
//! - Each writes **exactly one activity entry**, about the record, with the
//!   actor, the record's label and no revision, and delete and restore
//!   **write no revision**.
//! - **One instant**: the audit column a step sets is the entry's
//!   `occurred_at`, the start of the step's transaction on PostgreSQL's
//!   clock (research: DECISIONS R15, D90).
//! - **A step in the wrong state** (a restore or purge of a live record, a
//!   delete of a trashed one, anything after a purge) is
//!   `ModelError::EntityNotFound` and writes nothing.
//! - **A failed activity entry rolls the step back**, as it does a save.
//!
//! **Over HTTP** ([`assert_trash_routes`]): who may call the three routes,
//! what they answer, that a trashed record is gone from the list and the
//! record route and, for a resource with a purge, is in the list of the
//! trash, and that the entries carry the request's id. While the record is in
//! the trash, the global trash lists it under its entry's label, so the
//! resource has joined its registry (`controllers::admin::trash::REGISTRY`),
//! and refuses its restore to an account that holds every permission but the
//! resource's own; for the users, that is the account of ADR 0007 §5's test.
//! The accounts' record route is the one exception: it still answers a trashed
//! account (ADR 0006 §7; recipe 11 step 4), so
//! [`assert_delete_and_restore_routes`] takes the status that the record route
//! answers for a trashed record, `404` for every other resource and `200` for
//! the users. The record then goes into the trash and back once more through
//! the bulk routes of the resource's list (ADR 0056), which ask for the same
//! permission.
//!
//! **A purge that keeps the row**: the users' permanent delete anonymises
//! them, and their row stays (ADR 0011 §6). They implement only
//! [`TrashEntity`] and run the first part of each helper,
//! [`assert_delete_and_restore`] and [`assert_delete_and_restore_routes`];
//! their anonymisation has checks of its own (`tests/models/users_anonymise.rs`,
//! `tests/requests/admin_users_anonymise.rs`).

use std::future::Future;

use axum::http::{
    Method, StatusCode,
    header::{COOKIE, ORIGIN},
};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        activity::{Action, Actor},
        authz::{AccessAction, Permission, RESOURCE_ACCESS, Requirement, Role},
        revision::RevisionSnapshot,
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::{activity_log, revisions, users::Model as User},
};
use chrono::DateTime;
use loco_rs::{
    app::AppContext,
    model::{ModelError, ModelResult},
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::{Map, Value, json};

use super::{
    ADMIN_ORIGIN,
    admin_probe::{account_with, session_token},
    safety_net::{SafetyNetEntity, assert_create, assert_refused_entry_fails, assert_update},
};

/// The list of the global trash; its bulk steps are below it.
pub const GLOBAL_TRASH: &str = "/api/admin/trash";

/// An entity with a trash under test: how to take each step with one of its
/// records through the entity's own methods, addressed by the id alone, so
/// that the methods' own conditions are tested and not a finder's.
pub trait TrashEntity: SafetyNetEntity {
    /// Moves record `id` to the trash on `txn` as `actor`.
    fn move_to_trash(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> impl Future<Output = ModelResult<()>>;

    /// Restores record `id` on `txn` as `actor`.
    fn restore(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> impl Future<Output = ModelResult<()>>;

    /// The columns, besides the audit columns, that the entity's delete or
    /// restore changes on purpose; none unless its ADR says so (a trashed
    /// account is also deactivated, a restored menu item goes last).
    fn other_changed_columns(&self) -> &'static [&'static str] {
        &[]
    }
}

/// An entity whose permanent delete removes the row: every entity with a
/// trash but the users, who are anonymised (ADR 0011 §6).
pub trait PurgeEntity: TrashEntity {
    /// Purges record `id` on `txn` as `actor`.
    fn purge(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
    ) -> impl Future<Output = ModelResult<()>>;
}

/// Runs every model check of the module documentation for `entity`:
/// [`assert_delete_and_restore`], and then the purge of the same record.
///
/// - `db`: the test's pool (`ctx.db`); every check commits on it.
/// - `entity`: the entity under test.
/// - `author`: who creates the records.
/// - `actor`: who takes the steps; another one than `author`, so that a step
///   that forgets an audit column is seen.
pub async fn assert_trash<E: PurgeEntity>(
    db: &DatabaseConnection,
    entity: &E,
    author: Actor,
    actor: Actor,
) {
    let id = assert_delete_and_restore(db, entity, author, actor).await;
    let delete = async |txn: &DatabaseTransaction| entity.move_to_trash(txn, actor, id).await;
    let restore = async |txn: &DatabaseTransaction| entity.restore(txn, actor, id).await;
    let purge = async |txn: &DatabaseTransaction| entity.purge(txn, actor, id).await;

    assert_refused::<E>(db, id, Action::Purge, &purge).await;
    assert_delete(db, entity, actor, id).await;
    assert_failed_entry::<E>(db, id, Action::Purge, &purge).await;
    assert_purge(db, entity, actor, id).await;
    assert_refused::<E>(db, id, Action::Delete, &delete).await;
    assert_refused::<E>(db, id, Action::Restore, &restore).await;
    assert_refused::<E>(db, id, Action::Purge, &purge).await;
}

/// Runs the delete and restore checks of the module documentation for
/// `entity`, which needs no purge: two records are created, one of which
/// goes into the trash and back. Returns that record's id; it is live.
///
/// - `db`, `entity`, `author`, `actor`: as [`assert_trash`].
pub async fn assert_delete_and_restore<E: TrashEntity>(
    db: &DatabaseConnection,
    entity: &E,
    author: Actor,
    actor: Actor,
) -> i64 {
    assert_ne!(author, actor, "two actors, to tell their columns apart");
    // Another record, whose row and revisions no step may touch.
    assert_create(db, entity, author).await;
    let id = assert_create(db, entity, author).await;
    assert_update(db, entity, author, id, None).await;
    let delete = async |txn: &DatabaseTransaction| entity.move_to_trash(txn, actor, id).await;
    let restore = async |txn: &DatabaseTransaction| entity.restore(txn, actor, id).await;

    assert_refused::<E>(db, id, Action::Restore, &restore).await;
    assert_failed_entry::<E>(db, id, Action::Delete, &delete).await;
    assert_delete(db, entity, actor, id).await;
    assert_refused::<E>(db, id, Action::Delete, &delete).await;
    assert_failed_entry::<E>(db, id, Action::Restore, &restore).await;
    assert_restore(db, entity, actor, id).await;
    id
}

/// Moves live record `id` to the trash and checks the row and the entry.
///
/// - `db`, `entity`, `actor`: as [`assert_trash`].
/// - `id`: a live record.
pub async fn assert_delete<E: TrashEntity>(
    db: &DatabaseConnection,
    entity: &E,
    actor: Actor,
    id: i64,
) {
    let table = E::Snapshot::ENTITY_TYPE;
    let delete = async |txn: &DatabaseTransaction| entity.move_to_trash(txn, actor, id).await;
    let (before, after, entry) =
        take_and_compare(db, entity, actor, id, Action::Delete, delete).await;
    let (before, after) = (before.row_of(id), after.row_of(id));
    assert_eq!(
        instant(after, "deleted_at"),
        Some(entry.occurred_at),
        "deleted_at of {table} {id} is the delete's instant (ADR 0011 §2, D90)"
    );
    assert_eq!(
        after["deleted_by"],
        json!(actor.user_id()),
        "deleted_by of {table} {id} is the actor's (ADR 0011 §2)"
    );
    assert_same_but(
        entity,
        before,
        after,
        &["deleted_at", "deleted_by"],
        "delete",
    );
}

/// Restores trashed record `id` and checks the row and the entry.
///
/// - `db`, `entity`, `actor`: as [`assert_trash`].
/// - `id`: a trashed record.
pub async fn assert_restore<E: TrashEntity>(
    db: &DatabaseConnection,
    entity: &E,
    actor: Actor,
    id: i64,
) {
    let table = E::Snapshot::ENTITY_TYPE;
    let restore = async |txn: &DatabaseTransaction| entity.restore(txn, actor, id).await;
    let (before, after, entry) =
        take_and_compare(db, entity, actor, id, Action::Restore, restore).await;
    let (before, after) = (before.row_of(id), after.row_of(id));
    assert_eq!(
        (&after["deleted_at"], &after["deleted_by"]),
        (&Value::Null, &Value::Null),
        "a restore of {table} {id} clears deleted_at and deleted_by (ADR 0011 §3)"
    );
    assert_eq!(
        (instant(after, "updated_at"), &after["updated_by"]),
        (Some(entry.occurred_at), &json!(actor.user_id())),
        "a restore of {table} {id} sets updated_at, to its instant, and updated_by (ADR 0011 §2)"
    );
    let changed = ["deleted_at", "deleted_by", "updated_at", "updated_by"];
    assert_same_but(entity, before, after, &changed, "restore");
}

/// Purges trashed record `id` and checks that the row and its revisions are
/// gone, and nothing else.
///
/// - `db`, `entity`, `actor`: as [`assert_trash`].
/// - `id`: a trashed record.
pub async fn assert_purge<E: PurgeEntity>(
    db: &DatabaseConnection,
    entity: &E,
    actor: Actor,
    id: i64,
) {
    let table = E::Snapshot::ENTITY_TYPE;
    let purge = async |txn: &DatabaseTransaction| entity.purge(txn, actor, id).await;
    let (mut before, after, _) =
        take_and_compare(db, entity, actor, id, Action::Purge, purge).await;
    assert!(
        before
            .revisions
            .iter()
            .any(|revision| revision.entity_id == id),
        "{table} {id} had revisions to remove"
    );
    before.rows.retain(|row| row["id"] != json!(id));
    assert_eq!(
        after.rows, before.rows,
        "a purge of {table} {id} deletes its row and no other (ADR 0011 §6)"
    );
    before
        .revisions
        .retain(|revision| (revision.entity_type.as_str(), revision.entity_id) != (table, id));
    assert_eq!(
        after.revisions, before.revisions,
        "a purge of {table} {id} deletes all of its revisions and no other (ADR 0011 §6)"
    );
}

/// Takes `step`, the `action` of record `id`, commits it, and checks what
/// every step shares: one new entry, and for a delete or a restore no
/// revision and no other record touched.
///
/// Returns what was stored before and after, and the new entry.
async fn take_and_compare<E: TrashEntity>(
    db: &DatabaseConnection,
    entity: &E,
    actor: Actor,
    id: i64,
    action: Action,
    step: impl AsyncFnOnce(&DatabaseTransaction) -> ModelResult<()>,
) -> (Stored, Stored, activity_log::Model) {
    let table = E::Snapshot::ENTITY_TYPE;
    let label = entity.label(&entity.snapshot(db, id).await);
    let before = Stored::read::<E>(db).await;
    let txn = db.begin().await.expect("begin the step");
    step(&txn)
        .await
        .unwrap_or_else(|error| panic!("{action} of {table} {id}: {error}"));
    txn.commit().await.expect("commit the step");
    let after = Stored::read::<E>(db).await;

    assert_eq!(
        after.entries.len(),
        before.entries.len() + 1,
        "a {action} of {table} {id} writes exactly one activity entry (ADR 0011 §5)"
    );
    let (entry, earlier) = after.entries.split_last().expect("the new entry");
    assert_eq!(earlier, before.entries, "the earlier entries stay");
    assert_eq!(
        (entry.entity_type.as_deref(), entry.entity_id),
        (Some(table), Some(id)),
        "the entry of a {action} names the record"
    );
    assert_eq!(entry.action(), Ok(action), "{table} {id}");
    assert_eq!(entry.actor(), Ok(actor), "{action} of {table} {id}");
    assert_eq!(
        entry.label, label,
        "the {action} entry of {table} {id} carries the record's label, or none for people \
         (ADR 0011 §5)"
    );
    assert_eq!(
        (entry.revision_id, entry.client_address()),
        (None, None),
        "a {action} entry names no revision and no address (ADR 0011 §4, §5)"
    );
    if action != Action::Purge {
        assert_eq!(
            after.revisions, before.revisions,
            "a {action} of {table} {id} writes no revision and removes none (ADR 0011 §4)"
        );
        assert_eq!(
            after.others(id),
            before.others(id),
            "a {action} of {table} {id} touches no other row (ADR 0011 §3)"
        );
    }
    let entry = entry.clone();
    (before, after, entry)
}

/// Checks that `step`, the `action` of record `id`, is `EntityNotFound` in
/// the record's present state, and writes nothing.
async fn assert_refused<E: TrashEntity>(
    db: &DatabaseConnection,
    id: i64,
    action: Action,
    step: impl AsyncFnOnce(&DatabaseTransaction) -> ModelResult<()>,
) {
    let table = E::Snapshot::ENTITY_TYPE;
    let before = Stored::read::<E>(db).await;
    let txn = db.begin().await.expect("begin the refused step");
    let outcome = step(&txn).await;
    // Committed, not rolled back: a refused step must not have written
    // anything in the first place.
    txn.commit().await.expect("end the refused step");
    assert!(
        matches!(outcome, Err(ModelError::EntityNotFound)),
        "a {action} of {table} {id} in the wrong state is EntityNotFound: {outcome:?}"
    );
    assert_eq!(
        Stored::read::<E>(db).await,
        before,
        "a refused {action} of {table} {id} writes nothing"
    );
}

/// Takes `step`, the `action` of record `id`, with every activity insert
/// refused, and checks that it fails and that its rollback leaves everything
/// as it was.
async fn assert_failed_entry<E: TrashEntity>(
    db: &DatabaseConnection,
    id: i64,
    action: Action,
    step: impl AsyncFnOnce(&DatabaseTransaction) -> ModelResult<()>,
) {
    let table = E::Snapshot::ENTITY_TYPE;
    let before = Stored::read::<E>(db).await;
    assert_refused_entry_fails(db, table, step).await;
    assert_eq!(
        Stored::read::<E>(db).await,
        before,
        "a {action} of {table} {id} whose entry failed is rolled back whole (ADR 0011 §7)"
    );
}

/// Checks that a delete or a restore changed only the columns of `changed`
/// and the entity's own [`TrashEntity::other_changed_columns`].
fn assert_same_but<E: TrashEntity>(
    entity: &E,
    before: &Map<String, Value>,
    after: &Map<String, Value>,
    changed: &[&str],
    step: &str,
) {
    let rest = |row: &Map<String, Value>| -> Map<String, Value> {
        row.iter()
            .filter(|(column, _)| {
                !changed.contains(&column.as_str())
                    && !entity.other_changed_columns().contains(&column.as_str())
            })
            .map(|(column, value)| (column.clone(), value.clone()))
            .collect()
    };
    assert_eq!(
        rest(after),
        rest(before),
        "a {step} of {} changes only {changed:?} (ADR 0011 §2, §3)",
        E::Snapshot::ENTITY_TYPE
    );
}

/// The instant in `column` of a row that PostgreSQL wrote as JSON.
fn instant(row: &Map<String, Value>, column: &str) -> Option<DateTime<chrono::FixedOffset>> {
    row[column]
        .as_str()
        .map(|text| DateTime::parse_from_rfc3339(text).expect("an ISO 8601 instant"))
}

/// Everything a step may write: the entity's rows, every revision and every
/// activity entry, each in id order.
#[derive(Debug, Clone, PartialEq)]
struct Stored {
    rows: Vec<Map<String, Value>>,
    revisions: Vec<revisions::Model>,
    entries: Vec<activity_log::Model>,
}

impl Stored {
    async fn read<E: TrashEntity>(db: &DatabaseConnection) -> Self {
        let table = E::Snapshot::ENTITY_TYPE;
        let sql = format!("SELECT to_jsonb(t) FROM {table} t ORDER BY t.id");
        let rows = db
            .query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .expect("read the rows")
            .iter()
            .map(|row| match row.try_get_by_index(0).expect("a row") {
                Value::Object(columns) => columns,
                other => panic!("to_jsonb of a row is an object, not {other}"),
            })
            .collect();
        Self {
            rows,
            revisions: revisions::Entity::find()
                .order_by_asc(revisions::Column::Id)
                .all(db)
                .await
                .expect("read the revisions"),
            entries: activity_log::Entity::find()
                .order_by_asc(activity_log::Column::Id)
                .all(db)
                .await
                .expect("read the entries"),
        }
    }

    /// The row of record `id`.
    fn row_of(&self, id: i64) -> &Map<String, Value> {
        self.rows
            .iter()
            .find(|row| row["id"] == json!(id))
            .unwrap_or_else(|| panic!("the row of record {id}"))
    }

    /// Every row but that of record `id`.
    fn others(&self, id: i64) -> Vec<&Map<String, Value>> {
        self.rows
            .iter()
            .filter(|row| row["id"] != json!(id))
            .collect()
    }
}

/// `method path` without a body, with a full session of `user` or without a
/// session, from the admin origin.
///
/// - `server`, `ctx`: the test server and its context.
/// - `method`, `path`: the request.
/// - `user`: the signed-in account, if any.
pub async fn call(
    server: &TestServer,
    ctx: &AppContext,
    method: Method,
    path: &str,
    user: Option<&User>,
) -> TestResponse {
    let mut request = server.method(method, path).add_header(ORIGIN, ADMIN_ORIGIN);
    if let Some(user) = user {
        let token = session_token(ctx, user, SessionScope::Admin);
        request = request.add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"));
    }
    request.await
}

/// `POST` of `body` as JSON to one of the global trash's bulk routes, with a
/// full session of `user`, from the admin origin.
///
/// - `server`, `ctx`: the test server and its context.
/// - `step`: `restore` or `purge`.
/// - `user`: the signed-in account.
/// - `body`: the body.
pub async fn bulk_step(
    server: &TestServer,
    ctx: &AppContext,
    step: &str,
    user: &User,
    body: &Value,
) -> TestResponse {
    post_json(server, ctx, &format!("{GLOBAL_TRASH}/{step}"), user, body).await
}

/// `POST path` of `body` as JSON, with a full session of `user`, from the
/// admin origin: a bulk step of the global trash, or of one resource
/// (ADR 0056).
///
/// - `server`, `ctx`: the test server and its context.
/// - `path`: the route, such as `/api/admin/labels/delete`.
/// - `user`: the signed-in account.
/// - `body`: the body.
pub async fn post_json(
    server: &TestServer,
    ctx: &AppContext,
    path: &str,
    user: &User,
    body: &Value,
) -> TestResponse {
    let token = session_token(ctx, user, SessionScope::Admin);
    server
        .post(path)
        .add_header(ORIGIN, ADMIN_ORIGIN)
        .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
        .json(body)
        .await
}

/// Runs a live record through the three trash routes of its resource and
/// checks the HTTP part of the module documentation:
/// [`assert_delete_and_restore_routes`], and then the purge. The record is
/// purged at the end.
///
/// - `server`, `ctx`: the test server and its context.
/// - `resource`: the resource's path, such as `/api/admin/labels`.
/// - `editor`: an account with the resource's own permission and without
///   the `admin` role.
/// - `id`: the live record, which has revisions of `S`, the entity's
///   revision snapshot type.
pub async fn assert_trash_routes<S: RevisionSnapshot>(
    server: &TestServer,
    ctx: &AppContext,
    resource: &str,
    editor: &User,
    id: i64,
) {
    // A record with a purge is always gone from its record route (recipe 11
    // step 4).
    let trashed_record = StatusCode::NOT_FOUND;
    assert_delete_and_restore_routes::<S>(server, ctx, resource, editor, id, trashed_record).await;

    let calls = Calls { server, ctx };
    let record = format!("{resource}/{id}");
    let (restore, purge) = (format!("{record}/restore"), format!("{record}/purge"));
    let everything_but_admin = account_with(
        ctx,
        "lomtar-minden@example.test",
        &[],
        &Permission::ALL,
        |_| {},
    )
    .await;
    let admin = account_with(
        ctx,
        "lomtar-admin@example.test",
        &[Role::Admin],
        &[],
        |_| {},
    )
    .await;
    let revision_count = async || {
        revisions::Model::for_record(&ctx.db, S::ENTITY_TYPE, id)
            .await
            .expect("read the revisions")
            .len()
    };
    let (forbidden, not_found) = (StatusCode::FORBIDDEN, StatusCode::NOT_FOUND);

    // Only a record in the trash can be purged.
    calls
        .refused(&[(Method::POST, &purge, Some(&admin), not_found)])
        .await;
    calls
        .no_such_record(resource, &[(Method::POST, "/purge")], &admin)
        .await;

    // The admin role only, which no permission stands in for (ADR 0007 §2).
    // Asked with the record in the trash, where a purge would go through.
    calls
        .expect(Method::DELETE, &record, Some(editor), StatusCode::OK)
        .await;
    // „Lomtár”, the list's trash filter, shows it with who deleted it
    // (ADR 0011 §8).
    let trash = format!("{resource}?trashed=true&id={id}");
    let listed = calls
        .expect(Method::GET, &trash, Some(editor), StatusCode::OK)
        .await
        .json::<Value>();
    assert_eq!(listed["total"], json!(1), "{trash}: {listed}");
    assert_eq!(
        listed["data"][0]["deleted"]["by"],
        json!({"kind": "user", "name": editor.name, "active": true}),
        "{trash}: {listed}"
    );
    calls
        .refused(&[
            (Method::POST, &purge, None, StatusCode::UNAUTHORIZED),
            (Method::POST, &purge, Some(editor), forbidden),
            (Method::POST, &purge, Some(&everything_but_admin), forbidden),
        ])
        .await;
    assert_ne!(revision_count().await, 0, "{record} has revisions");
    let purged = calls
        .expect(Method::POST, &purge, Some(&admin), StatusCode::NO_CONTENT)
        .await;
    assert!(purged.as_bytes().is_empty(), "a 204 has no body");
    assert_last_entry::<S>(ctx, id, Action::Purge, &admin, &purged).await;
    assert_eq!(
        revision_count().await,
        0,
        "the purge removed the revisions of {record}"
    );
    calls
        .refused(&[
            (Method::POST, &restore, Some(&admin), not_found),
            (Method::POST, &purge, Some(&admin), not_found),
        ])
        .await;
    let emptied = calls
        .expect(Method::GET, &trash, Some(editor), StatusCode::OK)
        .await
        .json::<Value>();
    assert_eq!(emptied["total"], json!(0), "{trash} after the purge");
}

/// Runs a live record through the delete and restore routes of its resource,
/// which needs no purge route, and checks their part of the HTTP checks. The
/// record is live again at the end.
///
/// - `server`, `ctx`, `resource`, `editor`, `id`: as [`assert_trash_routes`].
/// - `trashed_record`: what `GET` of the record answers `editor` while it is
///   in the trash: `404` for every resource but the users, whose record
///   route still answers a trashed account with `200` (ADR 0006 §7).
pub async fn assert_delete_and_restore_routes<S: RevisionSnapshot>(
    server: &TestServer,
    ctx: &AppContext,
    resource: &str,
    editor: &User,
    id: i64,
    trashed_record: StatusCode,
) {
    let calls = Calls { server, ctx };
    let record = format!("{resource}/{id}");
    let restore = format!("{record}/restore");
    let nobody = account_with(ctx, "lomtar-senki@example.test", &[], &[], |_| {}).await;
    let listed = async || {
        let path = format!("{resource}?id={id}");
        let list = calls
            .expect(Method::GET, &path, Some(editor), StatusCode::OK)
            .await;
        list.json::<Value>()["total"] == json!(1)
    };
    let (forbidden, not_found) = (StatusCode::FORBIDDEN, StatusCode::NOT_FOUND);

    // Who may not, and a live record is not restored.
    for (user, status) in [(None, StatusCode::UNAUTHORIZED), (Some(&nobody), forbidden)] {
        calls
            .refused(&[
                (Method::DELETE, &record, user, status),
                (Method::POST, &restore, user, status),
            ])
            .await;
    }
    calls
        .refused(&[(Method::POST, &restore, Some(editor), not_found)])
        .await;
    let steps = [(Method::DELETE, ""), (Method::POST, "/restore")];
    calls.no_such_record(resource, &steps, editor).await;

    // Into the trash: gone from the list, and from the record route unless
    // the resource still shows a trashed record.
    assert!(listed().await, "{record} is listed while it is live");
    let deleted = calls
        .expect(Method::DELETE, &record, Some(editor), StatusCode::OK)
        .await;
    assert_eq!(deleted.json::<Value>()["id"], json!(id));
    let entry = assert_last_entry::<S>(ctx, id, Action::Delete, editor, &deleted).await;
    assert!(!listed().await, "{record} is not listed from the trash");
    calls
        .in_global_trash(S::ENTITY_TYPE, editor, id, entry.label)
        .await;
    calls
        .refused(&[
            (Method::GET, &record, Some(editor), trashed_record),
            (Method::DELETE, &record, Some(editor), not_found),
        ])
        .await;

    // Back from it.
    let restored = calls
        .expect(Method::POST, &restore, Some(editor), StatusCode::OK)
        .await;
    assert_eq!(restored.json::<Value>()["id"], json!(id));
    assert_last_entry::<S>(ctx, id, Action::Restore, editor, &restored).await;
    assert!(listed().await, "{record} is listed again");
    calls
        .expect(Method::GET, &record, Some(editor), StatusCode::OK)
        .await;

    // The same two steps for the selected rows of the list (ADR 0056). A
    // result names the record's type, the table, which the path may spell
    // otherwise (`/diaktoll-issues`).
    let name = S::ENTITY_TYPE;
    for (step, action) in [("delete", Action::Delete), ("restore", Action::Restore)] {
        let path = format!("{resource}/{step}");
        calls
            .refused(&[
                (Method::POST, &path, None, StatusCode::UNAUTHORIZED),
                (Method::POST, &path, Some(&nobody), forbidden),
            ])
            .await;
        let before = entry_count(ctx).await;
        // Named twice: the record is on the other side by the second time.
        let body = json!({"ids": [id, id]});
        let answer = post_json(server, ctx, &path, editor, &body).await;
        assert_eq!(answer.status_code(), StatusCode::OK, "{path}");
        let results = answer.json::<Value>()["results"].clone();
        assert_eq!(
            results[0],
            json!({"resource": name, "id": id, "refusal": null}),
            "{path}"
        );
        assert_eq!(
            (&results[1]["id"], &results[1]["refusal"]["error"]),
            (&json!(id), &json!("not_found")),
            "{path}"
        );
        assert_eq!(entry_count(ctx).await, before + 1, "{path}");
        assert_last_entry::<S>(ctx, id, action, editor, &answer).await;
        assert_eq!(listed().await, action == Action::Restore, "{path}");
    }
}

/// Sends the requests of the two route helpers.
struct Calls<'a> {
    server: &'a TestServer,
    ctx: &'a AppContext,
}

impl Calls<'_> {
    /// `method path` as `user`, which must answer `status`.
    async fn expect(
        &self,
        method: Method,
        path: &str,
        user: Option<&User>,
        status: StatusCode,
    ) -> TestResponse {
        let response = call(self.server, self.ctx, method.clone(), path, user).await;
        let who = user.and_then(|user| user.email.as_deref());
        assert_eq!(response.status_code(), status, "{method} {path} as {who:?}");
        assert_eq!(response.header("cache-control"), "no-store", "{path}");
        response
    }

    /// Requests that must each answer their status and write no activity
    /// entry: refusals, and the read of a trashed record.
    async fn refused(&self, cases: &[(Method, &str, Option<&User>, StatusCode)]) {
        let before = entry_count(self.ctx).await;
        for (method, path, user, status) in cases {
            self.expect(method.clone(), path, *user, *status).await;
        }
        assert_eq!(
            entry_count(self.ctx).await,
            before,
            "a refusal or a read writes no entry"
        );
    }

    /// Checks that the global trash (ADR 0011 §6, §8) lists record `id` of the
    /// resource `name`, which `editor` just deleted, under `label`, the label
    /// of its `delete` entry, and refuses its restore to an account that holds
    /// every permission but the resource's own.
    ///
    /// `name` is the type's `ENTITY_TYPE`, which the access row and the
    /// registry must both use: the activity log links to the record and to its
    /// trash entry by it. It is not the last part of the routes' path, which
    /// may be spelled otherwise (`/menu-items`).
    ///
    /// Which permission that is comes from the resource's access row, not from
    /// the type's `restore_requires`, which is what this tests.
    async fn in_global_trash(&self, name: &str, editor: &User, id: i64, label: Option<String>) {
        let (server, ctx) = (self.server, self.ctx);
        let own = RESOURCE_ACCESS
            .iter()
            .filter(|row| row.resource == name)
            .flat_map(|row| row.rules)
            .find(|rule| rule.action == AccessAction::Restore)
            .expect(
                "the access row named by the type's ENTITY_TYPE has `restore` (recipe 10 step 6, \
                 recipe 13 step 4)",
            )
            .requires;
        let (own, others): (Vec<_>, Vec<_>) = Permission::ALL
            .into_iter()
            .partition(|permission| own.contains(&Requirement::Permission(*permission)));
        assert!(!own.is_empty(), "{name}: `restore` asks for a permission");
        let viewer = account_with(ctx, "lomtar-naplo@example.test", &[], &others, |_| {}).await;
        // The latest deletion comes first.
        let listed = self
            .expect(Method::GET, GLOBAL_TRASH, Some(&viewer), StatusCode::OK)
            .await
            .json::<Value>();
        let row = &listed["data"][0];
        assert_eq!(
            (&row["resource"], &row["id"], &row["label"]),
            (&json!(name), &json!(id), &json!(label)),
            "the first row of the global trash is the deleted record: add its type to \
             controllers::admin::trash::REGISTRY, with a label_expr that gives its entry_label"
        );
        assert_eq!(
            row["deleted"]["by"],
            json!({"kind": "user", "name": editor.name, "active": true})
        );

        let before = entry_count(ctx).await;
        let body = json!({"records": [{"resource": name, "id": id}]});
        let answer = bulk_step(server, ctx, "restore", &viewer, &body).await;
        assert_eq!(answer.status_code(), StatusCode::OK);
        assert_eq!(
            answer.json::<Value>()["results"][0]["refusal"]["error"],
            json!("forbidden"),
            "a restore of {name} needs {own:?} too (ADR 0007 §5, ADR 0011 §6)"
        );
        assert_eq!(entry_count(ctx).await, before, "a refusal writes no entry");
    }

    /// Checks that each of `routes`, a method and what follows the id in its
    /// path, answers `404` to `user`, who may call it, for an id that names
    /// no record of `resource` or that cannot name one.
    async fn no_such_record(&self, resource: &str, routes: &[(Method, &str)], user: &User) {
        for id in ["999999", "0", "-1", "abc", "9007199254740992"] {
            for (method, route) in routes {
                let path = format!("{resource}/{id}{route}");
                self.refused(&[(method.clone(), &path, Some(user), StatusCode::NOT_FOUND)])
                    .await;
            }
        }
    }
}

/// The number of activity entries.
async fn entry_count(ctx: &AppContext) -> u64 {
    activity_log::Entity::find()
        .count(&ctx.db)
        .await
        .expect("count the entries")
}

/// Checks that the latest entry about record `id` is `action` by `user`, in
/// the request that `response` answered, and returns it.
async fn assert_last_entry<S: RevisionSnapshot>(
    ctx: &AppContext,
    id: i64,
    action: Action,
    user: &User,
    response: &TestResponse,
) -> activity_log::Model {
    let entry = activity_log::Entity::find()
        .filter(activity_log::Column::EntityType.eq(S::ENTITY_TYPE))
        .filter(activity_log::Column::EntityId.eq(id))
        .order_by_desc(activity_log::Column::Id)
        .one(&ctx.db)
        .await
        .expect("read the entry")
        .expect("an entry about the record");
    assert_eq!(entry.action(), Ok(action));
    assert_eq!(entry.actor(), Ok(Actor::User(user.id)), "{action}");
    let request_id = response.header("x-request-id");
    assert_eq!(
        entry.request_id.as_deref(),
        request_id.to_str().ok(),
        "the {action} entry carries the request's id (ADR 0011 §5)"
    );
    entry
}
