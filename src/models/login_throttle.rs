//! The sign-in throttle (ADR 0023 §3), as a model module without an entity:
//! every step that checks a secret goes through it.
//!
//! - [`throttle_check`] runs the check of a secret only while its key is not
//!   locked, so a locked attempt costs one query and no password hashing.
//! - [`record_failure`] counts a failed check, on the failure's transaction.
//! - [`reset`] forgets the failures, on the transaction of the success.
//!
//! The rules are `crate::domain::throttle`'s; the counters are rows of
//! `login_throttle_accounts`.
//!
//! **Attempts that run at the same time.** Between [`throttle_check`] and
//! the end of a password verification other attempts may fail and lock the
//! key, so a burst of requests could all pass the check. [`record_failure`]
//! and [`reset`] therefore take the counter's row lock and look again: when
//! the key is locked by now they answer [`Locked`], and the caller answers
//! as if the attempt had come after the lock, whether its secret was right
//! or wrong. However many attempts run at once, only as many as the rules
//! allow learn whether their secret was right.
//!
//! **The key is hashed by PostgreSQL.** A counter's key is the SHA-256 of
//! the [`ThrottleKey`], folded with the same `lower()` as the account lookup
//! (`users::Model::find_live_by_email`). Folding it in Rust would differ for
//! some letters (`İ` is one), and each such spelling of one account's
//! address would get a counter, and five more attempts, of its own.

use chrono::{DateTime, Utc};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, QueryResult, Statement, Value};

use crate::domain::throttle::{AccountThrottle, Failures, Locked, ThrottleKey};

// The stored key of the `ThrottleKey` `$1`. Written once: a statement that
// folded the key differently would miss the counter that the others use, and
// another spelling of a locked address would get past its lock.
macro_rules! key_sha256 {
    () => {
        "sha256(convert_to(lower($1::text), 'UTF8'))"
    };
}

/// The counter of the key `$1`.
const FIND: &str = concat!(
    "SELECT failures, last_failed_at FROM login_throttle_accounts WHERE key_sha256 = ",
    key_sha256!()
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

/// The statement `sql` for `key`, followed by the other parameters.
fn statement(sql: &str, key: &ThrottleKey, rest: impl IntoIterator<Item = Value>) -> Statement {
    let values = std::iter::once(Value::from(key.as_str())).chain(rest);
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

/// Runs `verify`, the check of a secret, unless `key` is locked.
///
/// - `db`: the connection to query.
/// - `rules`: `settings.login_throttle.account`.
/// - `now`: the app clock's instant of the attempt; pass the same one to
///   [`record_failure`] or [`reset`].
/// - `key`: whose counter the attempt counts on.
/// - `verify`: looks up and verifies the secret. It is called only when the
///   key is not locked, so no hash is verified for a locked one
///   (ADR 0023 §3, "Order of checks").
///
/// Returns what `verify` returned, or the running lock, which the caller
/// answers with `429 too_many_attempts`. The caller then records the
/// outcome: [`record_failure`] or [`reset`].
///
/// # Errors
///
/// [`ModelError`] when the query fails, before `verify` is called, and the
/// error of `verify`.
pub async fn throttle_check<C, F, Fut, T>(
    db: &C,
    rules: AccountThrottle,
    now: DateTime<Utc>,
    key: &ThrottleKey,
    verify: F,
) -> ModelResult<Result<T, Locked>>
where
    C: ConnectionTrait,
    F: FnOnce() -> Fut,
    Fut: Future<Output = ModelResult<T>>,
{
    let row = db.query_one_raw(statement(FIND, key, [])).await?;
    let counter = row.as_ref().map(failures).transpose()?;
    match rules.locked(counter, now) {
        Some(locked) => Ok(Err(locked)),
        None => Ok(Ok(verify().await?)),
    }
}

/// Counts one failed check of a secret on `txn`.
///
/// - `txn`: the failure's transaction. It holds the counter's row lock until
///   it ends, so keep it short. The caller commits it before it answers.
/// - `rules`: `settings.login_throttle.account`.
/// - `now`: the instant that the attempt passed to [`throttle_check`].
/// - `key`: the key that the attempt passed to [`throttle_check`].
///
/// Returns the counter as stored now. Returns [`Locked`], and counts
/// nothing, when another attempt has locked the key since
/// [`throttle_check`]: the caller rolls `txn` back and answers
/// `429 too_many_attempts` (the module documentation says why).
///
/// # Errors
///
/// [`ModelError`] when a statement fails.
pub async fn record_failure(
    txn: &DatabaseTransaction,
    rules: AccountThrottle,
    now: DateTime<Utc>,
    key: &ThrottleKey,
) -> ModelResult<Result<Failures, Locked>> {
    let row = txn
        .query_one_raw(statement(FIND_OR_INSERT_LOCKED, key, [now.into()]))
        .await?
        .ok_or(ModelError::EntityNotFound)?;
    let counter = failures(&row)?;
    if let Some(locked) = rules.locked(Some(counter), now) {
        return Ok(Err(locked));
    }
    let after = rules.after_failure(Some(counter), now);
    let count = i32::try_from(after.count).map_err(ModelError::wrap)?;
    txn.execute_raw(statement(
        STORE,
        key,
        [count.into(), after.last_failed_at.into()],
    ))
    .await?;
    Ok(Ok(after))
}

/// Forgets the failures of `key` on `txn`, because its secret was right.
///
/// - `txn`: the transaction of the success, so that the counter is removed
///   only when the success is recorded. The caller commits it.
/// - `rules`: `settings.login_throttle.account`.
/// - `now`: the instant that the attempt passed to [`throttle_check`].
/// - `key`: the key that the attempt passed to [`throttle_check`].
///
/// Call it only when the sign-in is complete. A right password that still
/// needs a two-factor code must not reset the counter, or every password
/// step would allow five more guesses of the code.
///
/// Returns [`Locked`] when another attempt has locked the key since
/// [`throttle_check`]: the caller rolls `txn` back, which keeps the counter,
/// and answers `429 too_many_attempts` (the module documentation says why).
///
/// # Errors
///
/// [`ModelError`] when the statement fails.
pub async fn reset(
    txn: &DatabaseTransaction,
    rules: AccountThrottle,
    now: DateTime<Utc>,
    key: &ThrottleKey,
) -> ModelResult<Result<(), Locked>> {
    let row = txn.query_one_raw(statement(REMOVE, key, [])).await?;
    let counter = row.as_ref().map(failures).transpose()?;
    Ok(rules.locked(counter, now).map_or(Ok(()), Err))
}
