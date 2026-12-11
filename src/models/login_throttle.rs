//! The sign-in throttle (ADR 0023 §3), as a model module without an entity:
//! every step that checks a secret goes through it.
//!
//! - [`throttle_check`] lets an attempt go on only while neither its key nor
//!   its client address is locked, so a locked attempt costs one query and no
//!   password hashing.
//! - [`record_failure`] counts a failed check on both, on the failure's
//!   transaction.
//! - [`reset`] forgets the failures of the key, on the transaction of the
//!   success.
//! - [`end_lock`] forgets the failures of another key, for an event that
//!   gives the key's account a new password without trying its secret: the
//!   use of a reset link and the issue of a temporary password end the lock
//!   of their account's e-mail address (ADR 0066 §3, ADR 0070 §3).
//! - [`account_lock`] reads the lock of a key that runs now, and
//!   [`clear_account_lock`] forgets the key's failures and so ends it, for
//!   „Zárolás feloldása” on an account's page (ADR 0006 §5, ADR 0023 §3).
//! - [`purge_expired`] removes the rows that no longer count, for the daily
//!   `purge_login_throttle` task. Otherwise only a success removes a row: the
//!   counter of its own key, or of the address whose account a reset link
//!   gave a new password or an `edit users` holder a temporary one, or one
//!   that an account manager unlocked, never the
//!   row of a client network.
//!
//! The rules are `crate::domain::throttle`'s. The counters of the keys are
//! rows of `login_throttle_accounts`, and the failures of the client
//! addresses rows of `login_throttle_addresses`.
//!
//! **The client address** is the one that Loco's `remote_ip` middleware
//! resolved, as `controllers::admin::client_context::ClientContext` hands it
//! over (ADR 0023 §2). Callers pass the full address. This module counts an
//! IPv4 client by it and an IPv6 client by its /64 network
//! ([`client_network`], ADR 0050 §3), and stores only that. An attempt
//! without an address counts on its key alone: one counter shared by every
//! such attempt would let anyone lock everyone out.
//!
//! **Attempts that run at the same time.** Between [`throttle_check`] and
//! the end of a password verification other attempts may fail and lock the
//! key or the address, so a burst of requests could all pass the check.
//! [`record_failure`] and [`reset`] therefore look again: when either is
//! locked by now they answer [`Locked`], and the caller answers as if the
//! attempt had come after the lock, whether its secret was right or wrong.
//! However many attempts run at once, only as many as the rules allow learn
//! whether their secret was right.
//!
//! **When nothing can be counted.** [`reset`] writes to both tables, as
//! [`record_failure`] does, so a table that takes no writes fails a right
//! secret like a wrong one. If only the failures failed, every guess would be
//! answered and none counted.
//!
//! **Lock order.** A transaction of an attempt waits for at most one row of
//! each table, the key's first, so two of them never wait for each other.
//! The use of a reset link takes a second counter later, that of its
//! account's address ([`end_lock`]), and so does the issue of a temporary
//! password, which locks the account's row first and no counter before, but
//! only when no other transaction holds it: neither waits for that row, so
//! neither closes a circle. The purge locks many rows, but of one table per
//! transaction, so it can wait for an attempt and never in a circle with one.
//! The unlock waits for one counter and holds no other row of these tables,
//! and no account's row, while it waits ([`clear_account_lock`]), so it never
//! closes one either.
//!
//! **Connections.** Attempts of one key or one client address wait for each
//! other's row locks, each with a connection of the pool. The handlers
//! therefore call all of this inside `super::sign_in_connections`, which
//! bounds how many do so at once.
//!
//! **The key is hashed by PostgreSQL.** A counter's key is the SHA-256 of
//! the [`ThrottleKey`], folded with the same `lower()` as the account lookup
//! (`users::Model::find_live_by_email`). Folding it in Rust would differ for
//! some letters (`İ` is one), and each such spelling of one account's
//! address would get a counter, and five more attempts, of its own.

use std::net::IpAddr;

use chrono::{DateTime, Utc};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, QueryResult, Statement,
    Value, entity::prelude::IpNetwork,
};

use crate::{
    domain::throttle::{
        CountedFailure, CountingSpan, Failures, Locked, ThrottleKey, client_network,
    },
    settings::LoginThrottleSettings,
};

// The stored key of the `ThrottleKey` `$1`. Written once: a statement that
// folded the key differently would miss the counter that the others use, and
// another spelling of a locked address would get past its lock.
macro_rules! key_sha256 {
    () => {
        "sha256(convert_to(lower($1::text), 'UTF8'))"
    };
}

/// The counter of the key `$1` and the failures of the client network `$2`,
/// in one row whose parts are NULL where nothing is stored. One statement, so
/// that a refused attempt costs one round trip.
const FIND: &str = concat!(
    "SELECT account.failures, account.last_failed_at, client.failed_at \
     FROM (VALUES (1)) AS attempt \
     LEFT JOIN login_throttle_accounts AS account ON account.key_sha256 = ",
    key_sha256!(),
    " LEFT JOIN login_throttle_addresses AS client ON client.address = $2::inet"
);

/// Locks the counter of the key `$1` and returns it, after inserting one
/// with no failures when there is none. The `UPDATE` changes nothing: it is
/// there for its row lock and its `RETURNING`.
const FIND_OR_INSERT_LOCKED: &str = concat!(
    "INSERT INTO login_throttle_accounts AS counter (key_sha256, failures, last_failed_at) \
     VALUES (",
    key_sha256!(),
    ", 0, $2) ON CONFLICT (key_sha256) DO UPDATE SET failures = counter.failures \
     RETURNING failures, last_failed_at"
);

/// Stores `$2` failures, the last at `$3`, for the key `$1`.
const STORE: &str = concat!(
    "UPDATE login_throttle_accounts SET failures = $2, last_failed_at = $3 WHERE key_sha256 = ",
    key_sha256!()
);

/// Removes the counter of the key `$1` and returns what it held.
const REMOVE: &str = concat!(
    "DELETE FROM login_throttle_accounts WHERE key_sha256 = ",
    key_sha256!(),
    " RETURNING failures, last_failed_at"
);

/// Removes the counter of the key `$1`, unless another transaction holds its
/// row: `SKIP LOCKED` leaves that row to it instead of waiting.
const REMOVE_UNLESS_HELD: &str = concat!(
    "DELETE FROM login_throttle_accounts WHERE key_sha256 IN \
     (SELECT key_sha256 FROM login_throttle_accounts WHERE key_sha256 = ",
    key_sha256!(),
    " FOR UPDATE SKIP LOCKED)"
);

/// The counter of the key `$1`, if it has one.
const FIND_COUNTER: &str = concat!(
    "SELECT failures, last_failed_at FROM login_throttle_accounts WHERE key_sha256 = ",
    key_sha256!()
);

/// Locks the failures of the client network `$1`, if it has any, and returns
/// them. The `UPDATE` changes nothing, as in [`FIND_OR_INSERT_LOCKED`], and a
/// client that never failed gets no row.
const FIND_ADDRESS_LOCKED: &str = "UPDATE login_throttle_addresses SET failed_at = failed_at \
     WHERE address = $1::inet RETURNING failed_at";

/// [`FIND_OR_INSERT_LOCKED`] for the failures of the client network `$1`.
const FIND_OR_INSERT_ADDRESS_LOCKED: &str = "INSERT INTO login_throttle_addresses AS client \
     (address, failed_at) VALUES ($1::inet, '{}') \
     ON CONFLICT (address) DO UPDATE SET failed_at = client.failed_at RETURNING failed_at";

/// Stores the failures `$2` of the client network `$1`.
const STORE_ADDRESS: &str =
    "UPDATE login_throttle_addresses SET failed_at = $2 WHERE address = $1::inet";

/// Removes the counters whose last failure is outside the span from `$1`,
/// exclusive, to `$2`, inclusive.
const PURGE_ACCOUNTS: &str = "DELETE FROM login_throttle_accounts \
     WHERE NOT (last_failed_at > $1 AND last_failed_at <= $2)";

/// Removes the client networks without a failure inside the same kind of
/// span.
const PURGE_ADDRESSES: &str = "DELETE FROM login_throttle_addresses \
     WHERE NOT EXISTS (SELECT FROM unnest(failed_at) AS failure (at) \
     WHERE failure.at > $1 AND failure.at <= $2)";

/// The statement `sql` for `key`, followed by the other parameters.
fn statement(sql: &str, key: &ThrottleKey, rest: impl IntoIterator<Item = Value>) -> Statement {
    let values = std::iter::once(Value::from(key.as_str())).chain(rest);
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

/// The [`client_network`] of the client `address`, if there is one, as the
/// `inet` that `login_throttle_addresses` stores.
///
/// # Errors
///
/// [`ModelError`] for a prefix longer than the address, which
/// [`client_network`] never gives.
fn network_of(address: Option<IpAddr>) -> ModelResult<Option<IpNetwork>> {
    let network = address.map(client_network);
    network
        .map(|network| IpNetwork::new(network.address, network.prefix))
        .transpose()
        .map_err(ModelError::wrap)
}

/// The statement `sql` for the client `network`, followed by the other
/// parameters.
fn address_statement(
    sql: &str,
    network: IpNetwork,
    rest: impl IntoIterator<Item = Value>,
) -> Statement {
    let values = std::iter::once(Value::from(network)).chain(rest);
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

/// The counter in a row of `failures` and `last_failed_at`.
///
/// # Errors
///
/// [`ModelError`] when a column does not decode, or for a negative count,
/// which the table's CHECK rules out.
fn failures(row: &QueryResult) -> ModelResult<Failures> {
    Ok(Failures {
        count: u32::try_from(row.try_get_by_index::<i32>(0)?).map_err(ModelError::wrap)?,
        last_failed_at: row.try_get_by_index(1)?,
    })
}

/// The lock to wait for, if the attempt's key or its client address is
/// locked: the later one when both are, so that a client that waits for it
/// is not refused again for the other.
///
/// - `rules`: `settings.login_throttle`.
/// - `now`: the instant of the attempt.
/// - `counter`: the key's counter, or `None` when there is none.
/// - `failed_at`: the failures of the client address, empty when there are
///   none or no address.
fn locked(
    rules: LoginThrottleSettings,
    now: DateTime<Utc>,
    counter: Option<Failures>,
    failed_at: &[DateTime<Utc>],
) -> Option<Locked> {
    let account = rules.account.locked(counter, now);
    account.max(rules.address.locked(failed_at, now))
}

/// Runs `next`, the attempt's next step, unless `key` or `address` is locked.
///
/// - `db`: the connection to query.
/// - `rules`: `settings.login_throttle`.
/// - `now`: the app clock's instant of the attempt; pass the same one to
///   [`record_failure`] or [`reset`].
/// - `key`: whose counter the attempt counts on.
/// - `address`: the client address of the attempt, if one was resolved (the
///   module documentation says what happens without one).
/// - `next`: looks up what the check of the secret needs, such as the
///   account. It is called only when neither is locked. It verifies no
///   password itself: that is slow, and this runs under one of the few places
///   of `super::sign_in_connections`.
///
/// Returns what `next` returned, with which the caller verifies the secret,
/// or the running lock. The caller answers a lock with
/// `429 too_many_attempts` and verifies no hash (ADR 0023 §3, "Order of
/// checks"). After the check it records the outcome: [`record_failure`] or
/// [`reset`].
///
/// # Errors
///
/// [`ModelError`] when the query fails, before `next` is called, and the
/// error of `next`.
pub async fn throttle_check<C, F, Fut, T>(
    db: &C,
    rules: LoginThrottleSettings,
    now: DateTime<Utc>,
    key: &ThrottleKey,
    address: Option<IpAddr>,
    next: F,
) -> ModelResult<Result<T, Locked>>
where
    C: ConnectionTrait,
    F: FnOnce() -> Fut,
    Fut: Future<Output = ModelResult<T>>,
{
    let network = network_of(address)?;
    let row = db
        .query_one_raw(statement(FIND, key, [network.into()]))
        .await?
        .ok_or(ModelError::EntityNotFound)?;
    // `failures` is NULL exactly when the key has no counter.
    let counter = match row.try_get_by_index::<Option<i32>>(0)? {
        Some(_) => Some(failures(&row)?),
        None => None,
    };
    let failed_at: Option<Vec<DateTime<Utc>>> = row.try_get_by_index(2)?;
    match locked(rules, now, counter, &failed_at.unwrap_or_default()) {
        Some(locked) => Ok(Err(locked)),
        None => Ok(Ok(next().await?)),
    }
}

/// Counts one failed check of a secret on `txn`, for its key and its client
/// address.
///
/// - `txn`: the failure's transaction. It holds the row locks of both until
///   it ends, so keep it short. The caller commits it before it answers.
/// - `rules`: `settings.login_throttle`.
/// - `now`: the instant that the attempt passed to [`throttle_check`].
/// - `key`: the key that the attempt passed to [`throttle_check`].
/// - `address`: the client address that the attempt passed to
///   [`throttle_check`].
///
/// Returns the key's counter as stored now, and what the failure locked.
/// Returns [`Locked`], and counts nothing, when other attempts have locked
/// the key or the address since [`throttle_check`]: the caller rolls `txn`
/// back and answers `429 too_many_attempts` (the module documentation says
/// why).
///
/// # Errors
///
/// [`ModelError`] when a statement fails.
pub async fn record_failure(
    txn: &DatabaseTransaction,
    rules: LoginThrottleSettings,
    now: DateTime<Utc>,
    key: &ThrottleKey,
    address: Option<IpAddr>,
) -> ModelResult<Result<CountedFailure, Locked>> {
    let network = network_of(address)?;
    let row = txn
        .query_one_raw(statement(FIND_OR_INSERT_LOCKED, key, [now.into()]))
        .await?
        .ok_or(ModelError::EntityNotFound)?;
    let counter = failures(&row)?;
    let failed_at: Vec<DateTime<Utc>> = match network {
        Some(network) => txn
            .query_one_raw(address_statement(
                FIND_OR_INSERT_ADDRESS_LOCKED,
                network,
                [],
            ))
            .await?
            .ok_or(ModelError::EntityNotFound)?
            .try_get_by_index(0)?,
        None => Vec::new(),
    };
    if let Some(locked) = locked(rules, now, Some(counter), &failed_at) {
        return Ok(Err(locked));
    }
    let after = rules.account.after_failure(Some(counter), now);
    let count = i32::try_from(after.count).map_err(ModelError::wrap)?;
    txn.execute_raw(statement(
        STORE,
        key,
        [count.into(), after.last_failed_at.into()],
    ))
    .await?;
    let mut locks_address = false;
    if let Some(network) = network {
        let failed_at = rules.address.after_failure(&failed_at, now);
        locks_address = rules.address.locked(&failed_at, now).is_some();
        txn.execute_raw(address_statement(
            STORE_ADDRESS,
            network,
            [failed_at.into()],
        ))
        .await?;
    }
    Ok(Ok(CountedFailure {
        failures: after,
        locks_account: rules.account.lock_duration(after.count).is_some(),
        locks_address,
    }))
}

/// Forgets the failures of `key` on `txn`, because its secret was right. The
/// failures of the client address stay (`crate::domain::throttle` says why).
///
/// - `txn`: the transaction of the success, so that the counter is removed
///   only when the success is recorded. It holds the row locks of both until
///   it ends, so keep it short. The caller commits it.
/// - `rules`: `settings.login_throttle`.
/// - `now`: the instant that the attempt passed to [`throttle_check`].
/// - `key`: the key that the attempt passed to [`throttle_check`].
/// - `address`: the client address that the attempt passed to
///   [`throttle_check`].
///
/// Call it only when the sign-in is complete. A right password that still
/// needs a two-factor code must not reset the counter, or every password
/// step would allow five more guesses of the code.
///
/// Returns [`Locked`] when other attempts have locked the key or the address
/// since [`throttle_check`]: the caller rolls `txn` back, which keeps the
/// counter, and answers `429 too_many_attempts` (the module documentation
/// says why).
///
/// # Errors
///
/// [`ModelError`] when a statement fails.
pub async fn reset(
    txn: &DatabaseTransaction,
    rules: LoginThrottleSettings,
    now: DateTime<Utc>,
    key: &ThrottleKey,
    address: Option<IpAddr>,
) -> ModelResult<Result<(), Locked>> {
    let network = network_of(address)?;
    let row = txn.query_one_raw(statement(REMOVE, key, [])).await?;
    let counter = row.as_ref().map(failures).transpose()?;
    // Not a plain read, although a success changes nothing here: it waits for
    // the failures of the client that are being recorded, and it fails when
    // they cannot be (the module documentation says why).
    let window = match network {
        Some(network) => {
            txn.query_one_raw(address_statement(FIND_ADDRESS_LOCKED, network, []))
                .await?
        }
        None => None,
    };
    let failed_at: Vec<DateTime<Utc>> = match window {
        Some(row) => row.try_get_by_index(0)?,
        None => Vec::new(),
    };
    Ok(locked(rules, now, counter, &failed_at).map_or(Ok(()), Err))
}

/// Ends a lock that failed attempts put on `key`, by forgetting its failures
/// on `txn`, for an event that gives the key's account a new password without
/// trying its secret: the use of a reset link (ADR 0066 §3; research:
/// DECISIONS R50 (D221)) and the issue of a temporary password (ADR 0070 §3;
/// research: DECISIONS R53 (D232)) end the lock of their account's e-mail
/// address. The failures of every client address stay, as after [`reset`].
///
/// - `txn`: the transaction of that event, so that the counter goes only
///   when the event is recorded. The caller commits it.
/// - `key`: the counter to forget, such as `ThrottleKey::email` of the
///   account's stored address. PostgreSQL folds it as every attempt's, so
///   every spelling that finds the account shares it.
///
/// It never waits: a counter whose row another transaction holds is left to
/// that transaction. The caller has locked rows that a sign-in locks after
/// this counter's (its account, and for a reset link its client address), so
/// waiting could close a circle (the module documentation says why). Only an
/// attempt that records its outcome on the same address at that very moment,
/// or the purge, holds the row, and the counter then stays as that
/// transaction leaves it.
///
/// Returns whether a counter was removed: `false` when there was none, or
/// when another transaction held it.
///
/// # Errors
///
/// [`ModelError`] when the statement fails.
pub async fn end_lock(txn: &DatabaseTransaction, key: &ThrottleKey) -> ModelResult<bool> {
    let removed = txn
        .execute_raw(statement(REMOVE_UNLESS_HELD, key, []))
        .await?;
    Ok(removed.rows_affected() > 0)
}

/// The lock that failed attempts put on `key` and that runs at `now`, if any.
/// The failures of client addresses are not asked: they lock a client, not
/// the key.
///
/// - `db`: the connection to read on. It reads one row and locks nothing.
/// - `rules`: `settings.login_throttle`; its `account` part decides.
/// - `now`: the app clock's instant to judge the counter at.
/// - `key`: the counter to read, such as `ThrottleKey::email` of an account's
///   stored address, which every spelling that finds the account shares.
///
/// The end of a lock is not stored: it follows from the counter and the rules
/// (`crate::domain::throttle`), so it is the end that a sign-in at `now`
/// would be refused until.
///
/// # Errors
///
/// [`ModelError`] when the query fails or a column does not decode.
pub async fn account_lock<C>(
    db: &C,
    rules: LoginThrottleSettings,
    now: DateTime<Utc>,
    key: &ThrottleKey,
) -> ModelResult<Option<Locked>>
where
    C: ConnectionTrait,
{
    let row = db.query_one_raw(statement(FIND_COUNTER, key, [])).await?;
    let counter = row.as_ref().map(failures).transpose()?;
    Ok(rules.account.locked(counter, now))
}

/// Forgets the failures of `key` on `txn`, and with them the lock that they
/// put on it, and returns the lock that ran at `now`, if any („Zárolás
/// feloldása”, ADR 0006 §5, ADR 0023 §3).
///
/// - `txn`: the transaction of the unlock, which also writes its entry. The
///   caller commits it. It holds the counter's row until it ends, so keep it
///   short.
/// - `rules`: `settings.login_throttle`; its `account` part judges the
///   forgotten counter.
/// - `now`: the app clock's instant of the unlock.
/// - `key`: the counter, such as `ThrottleKey::email` of the account's stored
///   address.
///
/// The counter goes whether a lock runs at `now` or not, as when a reset link
/// gives the account a new password ([`end_lock`], ADR 0066 §3): failures
/// whose lock has run out would otherwise lock the key again at the next
/// failure, and for longer, after an account manager has cleared it. After
/// the unlock the next failure therefore counts from none. The failures of
/// every client address stay, so a client whose window is full is still
/// refused.
///
/// The `DELETE` waits for an attempt that records its outcome on the same
/// counter at that moment, and then removes what the attempt stored: a
/// failure that locked the key is forgotten with the rest, and its lock is
/// the one returned. The caller holds no row of these tables and no account's
/// row while it waits, which keeps the lock order of the module
/// documentation.
///
/// # Errors
///
/// [`ModelError`] when the statement fails or a column does not decode.
pub async fn clear_account_lock(
    txn: &DatabaseTransaction,
    rules: LoginThrottleSettings,
    now: DateTime<Utc>,
    key: &ThrottleKey,
) -> ModelResult<Option<Locked>> {
    let row = txn.query_one_raw(statement(REMOVE, key, [])).await?;
    let counter = row.as_ref().map(failures).transpose()?;
    Ok(rules.account.locked(counter, now))
}

/// How many rows [`purge_expired`] removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Purged {
    /// Counters of `login_throttle_accounts`.
    pub accounts: u64,
    /// Client networks of `login_throttle_addresses`.
    pub addresses: u64,
}

/// Removes every row of both tables that does not count at `now`
/// (`crate::domain::throttle::CountingSpan`), so no answer changes at that
/// instant. A row that a wrong clock stored too far ahead never counts again.
///
/// - `db`: the application's pool. Not a transaction, so that each table's
///   rows are unlocked before the other table is read (the module
///   documentation says why).
/// - `rules`: `settings.login_throttle`.
/// - `now`: the app clock's instant of the purge.
///
/// A row that an attempt is counting on at that moment is judged by what the
/// attempt stores: PostgreSQL waits for its transaction and then checks the
/// condition again.
///
/// # Errors
///
/// [`ModelError`] when a statement fails. What the first one removed stays
/// removed, and the next run removes the rest.
pub async fn purge_expired(
    db: &DatabaseConnection,
    rules: LoginThrottleSettings,
    now: DateTime<Utc>,
) -> ModelResult<Purged> {
    let purge = async |sql, span: CountingSpan| {
        let values = [span.after.into(), span.until.into()];
        let statement = Statement::from_sql_and_values(DbBackend::Postgres, sql, values);
        db.execute_raw(statement).await
    };
    let accounts = purge(PURGE_ACCOUNTS, rules.account.counting(now)).await?;
    let addresses = purge(PURGE_ADDRESSES, rules.address.counting(now)).await?;
    Ok(Purged {
        accounts: accounts.rows_affected(),
        addresses: addresses.rows_affected(),
    })
}
