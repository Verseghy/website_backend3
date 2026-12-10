//! An account's sign-in lock, as its page shows it, and „Zárolás feloldása”,
//! with which an `edit users` holder ends it (ADR 0006 §5, ADR 0023 §3; parity
//! AUTH-03).
//!
//! Failed sign-ins lock what was typed, the e-mail address, not a stored
//! account (`crate::domain::throttle::ThrottleKey`). An account's lock is
//! therefore the lock of its stored address: PostgreSQL folds the key as every
//! attempt's, so every spelling that finds the account shares it. The end of a
//! lock is not stored; it follows from the counter and the rules
//! (`super::login_throttle::account_lock`).
//!
//! The unlock forgets the failures of that address and writes an
//! `account_unlocked` entry, and changes nothing else (ADR 0006 §5): no column
//! of the account, no revision, no session. It leaves the failures of every
//! client address too, so a client whose window is full is still refused
//! (ADR 0023 §3): the throttle of an address stands for every account that is
//! tried from it. Every unlock writes its entry (ADR 0023 §3's Audit row, as
//! ADR 0050 §4 gives it), also when no lock ran at that instant, as when one
//! ran out between the page's read and the click: the failures are forgotten
//! all the same, so the next failure counts from none.
//!
//! The account's row is read, never locked. The unlock writes no column of
//! it, and nothing that a save of the account reads, so an edit of its roles,
//! extra grants or address that commits at the same moment comes after it or
//! before it, and the guards of `crate::domain::authz::check_unlock` have
//! judged the account as it was then, in the transaction that clears the
//! lock (ADR 0071 §2). A credential's issue locks the row instead
//! (ADR 0062 §2), because the credential outlives its transaction; the
//! unlock is over when it commits. Taking the row's lock before the
//! counter's would close a circle with a sign-in, whose transaction holds
//! the counter and then updates the account.

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::DatabaseTransaction;

use super::{Column, Model, account_entry};
use crate::{
    domain::{
        activity::{Action, Actor},
        throttle::{Locked, ThrottleKey},
    },
    models::{
        activity_log::{self, RequestContext},
        login_throttle,
    },
    settings::LoginThrottleSettings,
};

impl Model {
    /// The live account with `id`, as stored, without locking its row: the
    /// account whose sign-in lock its page shows or clears.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the account's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no account has the id, or it is in
    /// the trash or anonymised; [`ModelError::DbErr`] when the query fails.
    pub async fn find_live_by_id<C>(db: &C, id: i64) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        Self::find_live()
            .filter(Column::Id.eq(id))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The counter key of this account's sign-in lock, the one of its stored
    /// e-mail address, or `None` for an account without one: only an
    /// anonymised account has none, and it can never sign in.
    fn sign_in_key(&self) -> Option<ThrottleKey> {
        self.email.as_deref().map(ThrottleKey::email)
    }

    /// The sign-in lock that runs on this account at `now`, if any: the one
    /// that failed sign-ins put on its stored e-mail address.
    ///
    /// - `db`: the connection to read on; nothing is locked.
    /// - `throttle`: `settings.login_throttle`.
    /// - `now`: the app clock's instant of the request.
    ///
    /// # Errors
    ///
    /// The errors of [`login_throttle::account_lock`].
    pub async fn sign_in_lock<C>(
        &self,
        db: &C,
        throttle: LoginThrottleSettings,
        now: DateTime<Utc>,
    ) -> ModelResult<Option<Locked>>
    where
        C: ConnectionTrait,
    {
        match self.sign_in_key() {
            Some(key) => login_throttle::account_lock(db, throttle, now, &key).await,
            None => Ok(None),
        }
    }

    /// Clears the sign-in lock of this account on `txn`: forgets the failures
    /// of its stored address and writes the `account_unlocked` entry. Returns
    /// the lock that ran at `now`, or `None` when none ran (the module
    /// documentation says what stays, and why the entry is written either
    /// way).
    ///
    /// - `txn`: the transaction of the unlock, which the caller commits, or
    ///   drops on any error. It holds no row when this starts (the module
    ///   documentation says why).
    /// - `actor`: who clears the lock, the entry's actor. The caller has asked
    ///   `crate::domain::authz::check_unlock` whether they may.
    /// - `throttle`: `settings.login_throttle`.
    /// - `now`: the app clock's instant of the request.
    /// - `request`: the request id and the actor's client address, for the
    ///   entry.
    ///
    /// An account event (ADR 0011 §4, §5): no revision, and `updated_at` and
    /// `updated_by` stay, so the account's version stays too (ADR 0064 §1)
    /// and the unlock compares none. The entry is about the account and has
    /// no label, as every account entry; its address is the actor's. An
    /// account without an address, which only the anonymisation leaves, has
    /// no lock and gets no entry: it is not live, so
    /// [`Model::find_live_by_id`] never gives it to the unlock.
    ///
    /// # Errors
    ///
    /// The errors of [`login_throttle::clear_account_lock`] and
    /// [`activity_log::record`]; the caller then drops `txn`, which keeps the
    /// failures.
    pub async fn clear_sign_in_lock(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        throttle: LoginThrottleSettings,
        now: DateTime<Utc>,
        request: RequestContext,
    ) -> ModelResult<Option<Locked>> {
        let Some(key) = self.sign_in_key() else {
            return Ok(None);
        };
        let ended = login_throttle::clear_account_lock(txn, throttle, now, &key).await?;
        let entry = account_entry(Action::AccountUnlocked, self.id, request);
        activity_log::record(txn, actor, entry).await?;
        Ok(ended)
    }
}
