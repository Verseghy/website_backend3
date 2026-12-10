//! An account's sign-in lock on the `users` model (ADR 0006 §5, ADR 0023 §3):
//! `find_live_by_id` finds only a live account, deactivated or not;
//! `sign_in_lock` is the lock of the account's stored address, which every
//! spelling of it shares; `clear_sign_in_lock` forgets the address's failures,
//! running lock or not, and writes one `account_unlocked` entry with them, on
//! the caller's transaction, and changes nothing else: no column of the
//! account, no revision, no other counter, no client's failures. Only an
//! account without an address, which is never live, gets no entry.
//! The HTTP side is `tests/requests/admin_users_unlock.rs`.
//!
//! Addresses come from the documentation ranges of RFC 5737; every account is
//! invented.

use std::net::IpAddr;

use backend3::{
    domain::{
        activity::{Action, Actor},
        throttle::{AccountThrottle, AddressThrottle, Locked, ThrottleKey},
    },
    models::{
        activity_log::{self, RequestContext},
        login_throttle::{self, record_failure},
        login_throttle_accounts, login_throttle_addresses,
        users::{Entity, Model},
    },
    settings::LoginThrottleSettings,
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::model::ModelError;
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, PaginatorTrait, QueryOrder,
    Statement, TransactionTrait,
};

use crate::support::{admin_probe::account_with, with_app};

/// The request id of the unlocks below, in the form Loco makes.
const REQUEST_ID: &str = "4c3b2a19-0f8e-4d7c-9b6a-5f4e3d2c1b0a";

/// The address of the account manager who clears a lock.
const ACTOR_ADDRESS: &str = "198.51.100.4";

/// The address that the failed sign-ins came from.
const CLIENT_ADDRESS: &str = "192.0.2.7";

/// The values of ADR 0023 §3, as every committed configuration writes them.
fn rules() -> LoginThrottleSettings {
    let secs = |value| std::num::NonZeroU32::new(value).expect("positive");
    let failures = |value| std::num::NonZeroU16::new(value).expect("positive");
    LoginThrottleSettings {
        account: AccountThrottle::new(failures(5), secs(60), secs(900), secs(86_400))
            .expect("valid"),
        address: AddressThrottle::new(failures(20), secs(900)),
    }
}

/// The instant of every failure and of the unlock, as the app clock gives it.
fn now() -> DateTime<Utc> {
    "2026-12-10T08:00:00Z".parse().expect("RFC 3339")
}

/// The request of the unlock.
fn request() -> RequestContext {
    RequestContext {
        request_id: Some(REQUEST_ID.to_owned()),
        ip: Some(ACTOR_ADDRESS.parse().expect("an address")),
    }
}

/// Counts `count` failed sign-ins with `typed` as the address, from
/// [`CLIENT_ADDRESS`], each on a transaction of its own.
async fn fail(db: &DatabaseConnection, typed: &str, count: u32) {
    let client: IpAddr = CLIENT_ADDRESS.parse().expect("an address");
    for _ in 0..count {
        let txn = db.begin().await.expect("begin");
        let key = ThrottleKey::email(typed);
        let counted = record_failure(&txn, rules(), now(), &key, Some(client)).await;
        counted.expect("write").expect("counted");
        txn.commit().await.expect("commit");
    }
}

/// The stored account `id`.
async fn stored(db: &DatabaseConnection, id: i64) -> Model {
    let user = Entity::find_by_id(id).one(db).await;
    user.expect("read the account").expect("the account exists")
}

/// Every activity entry, oldest first.
async fn entries(db: &DatabaseConnection) -> Vec<activity_log::Model> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("read the activity log")
}

/// The number of rows of `table`.
async fn rows(db: &DatabaseConnection, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
        .await
        .expect("count")
        .expect("one row")
        .try_get_by_index(0)
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
}

#[tokio::test]
async fn only_a_live_account_is_found_deactivated_or_not() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let live = account_with(&ctx, "el@example.test", &[], &[], |_| {}).await;
        let inactive = account_with(&ctx, "inaktiv@example.test", &[], &[], |user| {
            user.active = sea_orm::ActiveValue::Set(false);
        })
        .await;
        let trashed = account_with(&ctx, "lomtar@example.test", &[], &[], |_| {}).await;
        let anonymised = account_with(&ctx, "anonim@example.test", &[], &[], |_| {}).await;
        db.execute_unprepared(&format!(
            "UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
            trashed.id
        ))
        .await
        .expect("trash");
        // The shape that the anonymisation leaves (ADR 0006 §7, ADR 0011 §6).
        db.execute_unprepared(&format!(
            "UPDATE users SET email = NULL, active = false, \
             deleted_at = CURRENT_TIMESTAMP, anonymised_at = CURRENT_TIMESTAMP, \
             name = 'Törölt felhasználó #{id}' WHERE id = {id}",
            id = anonymised.id
        ))
        .await
        .expect("anonymise");
        for user in [&live, &inactive] {
            let found = Model::find_live_by_id(db, user.id).await.expect("found");
            assert_eq!(found, stored(db, user.id).await);
        }
        for id in [trashed.id, anonymised.id, anonymised.id + 1_000] {
            let missing = Model::find_live_by_id(db, id).await;
            assert!(
                matches!(missing, Err(ModelError::EntityNotFound)),
                "{id}: {missing:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn an_account_s_lock_is_the_lock_of_its_stored_address() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = account_with(&ctx, "zarolt@example.test", &[], &[], |_| {}).await;
        assert_eq!(
            user.sign_in_lock(db, rules(), now()).await.expect("read"),
            None
        );
        // Typed in another spelling, the failures still lock the account.
        fail(db, "Zarolt@EXAMPLE.test", 4).await;
        assert_eq!(
            user.sign_in_lock(db, rules(), now()).await.expect("read"),
            None
        );
        fail(db, "zarolt@example.test", 1).await;
        let until = now() + TimeDelta::minutes(1);
        let locked = user.sign_in_lock(db, rules(), now()).await.expect("read");
        assert_eq!(locked, Some(Locked { until }));
        assert_eq!(
            user.sign_in_lock(db, rules(), until).await.expect("read"),
            None
        );
        // Another account's failures are not this account's lock.
        let other = account_with(&ctx, "masik@example.test", &[], &[], |_| {}).await;
        assert_eq!(
            other.sign_in_lock(db, rules(), now()).await.expect("read"),
            None
        );
        // An account without an address, as the anonymisation leaves it, has
        // no lock, nothing to clear and no entry: it is never live, so the
        // unlock never gets it.
        let without = Model {
            email: None,
            ..user
        };
        assert_eq!(
            without
                .sign_in_lock(db, rules(), now())
                .await
                .expect("read"),
            None
        );
        let txn = db.begin().await.expect("begin");
        let actor = Actor::User(other.id);
        let cleared = without.clear_sign_in_lock(&txn, actor, rules(), now(), request());
        assert_eq!(cleared.await.expect("write"), None);
        txn.commit().await.expect("commit");
        assert!(entries(db).await.is_empty(), "no entry without an address");
        assert_eq!(rows(db, "login_throttle_accounts").await, 1);
    })
    .await;
}

#[tokio::test]
async fn clearing_a_lock_writes_its_entry_with_its_transaction_and_nothing_else() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let manager = account_with(&ctx, "kezelo@example.test", &[], &[], |_| {}).await;
        let user = account_with(&ctx, "zarolt@example.test", &[], &[], |_| {}).await;
        fail(db, "zarolt@example.test", 5).await;
        fail(db, "masik@example.test", 5).await;
        let before = stored(db, user.id).await;
        let clients = login_throttle_addresses::Entity::find().all(db).await;
        let clients = clients.expect("read the clients");
        let revisions = rows(db, "revisions").await;
        let until = now() + TimeDelta::minutes(1);
        let actor = Actor::User(manager.id);

        // A rollback takes back both the unlock and its entry.
        let txn = db.begin().await.expect("begin");
        let ended = user.clear_sign_in_lock(&txn, actor, rules(), now(), request());
        assert_eq!(ended.await.expect("write"), Some(Locked { until }));
        txn.rollback().await.expect("roll back");
        let locked = user.sign_in_lock(db, rules(), now()).await.expect("read");
        assert_eq!(locked, Some(Locked { until }));
        assert!(entries(db).await.is_empty(), "the entry is rolled back");

        let txn = db.begin().await.expect("begin");
        let ended = user.clear_sign_in_lock(&txn, actor, rules(), now(), request());
        assert_eq!(ended.await.expect("write"), Some(Locked { until }));
        txn.commit().await.expect("commit");
        assert_eq!(
            user.sign_in_lock(db, rules(), now()).await.expect("read"),
            None
        );
        let [entry] = &entries(db).await[..] else {
            panic!("one entry");
        };
        assert_eq!(entry.action(), Ok(Action::AccountUnlocked));
        assert_eq!(entry.actor(), Ok(actor));
        assert_eq!(entry.entity_type.as_deref(), Some("users"));
        assert_eq!(entry.entity_id, Some(user.id));
        assert_eq!(entry.revision_id, None);
        // An account is a person: no label, ever (ADR 0011 §5).
        assert_eq!(entry.label, None);
        assert_eq!(entry.details, None);
        assert_eq!(entry.request_id.as_deref(), Some(REQUEST_ID));
        // The address is the actor's, as on every account entry.
        let actor_address = ACTOR_ADDRESS.parse::<IpAddr>().expect("an address");
        assert_eq!(entry.client_address(), Some(actor_address));

        // Nothing else changed: the account's row, its revisions, the other
        // address's counter and the client's failures.
        assert_eq!(stored(db, user.id).await, before);
        assert_eq!(rows(db, "revisions").await, revisions);
        let counters = login_throttle_accounts::Entity::find().count(db).await;
        assert_eq!(counters.expect("count"), 1, "the other address's");
        let other = ThrottleKey::email("masik@example.test");
        let other = login_throttle::account_lock(db, rules(), now(), &other).await;
        assert_eq!(other.expect("read"), Some(Locked { until }));
        let after = login_throttle_addresses::Entity::find().all(db).await;
        assert_eq!(after.expect("read the clients"), clients);

        // A second unlock finds no lock, and still writes its entry: every
        // unlock does (ADR 0050 §4), and nothing else changes.
        let txn = db.begin().await.expect("begin");
        let ended = user.clear_sign_in_lock(&txn, actor, rules(), now(), request());
        assert_eq!(ended.await.expect("write"), None);
        txn.commit().await.expect("commit");
        let [_, second] = &entries(db).await[..] else {
            panic!("two entries");
        };
        assert_eq!(second.action(), Ok(Action::AccountUnlocked));
        assert_eq!(second.actor(), Ok(actor));
        assert_eq!(second.entity_id, Some(user.id));
        assert_eq!(stored(db, user.id).await, before);
        let counters = login_throttle_accounts::Entity::find().count(db).await;
        assert_eq!(counters.expect("count"), 1, "the other address's");
    })
    .await;
}
