//! Two-factor sign-in turned on and off by the account itself, on its own
//! account page, „Kétlépcsős azonosítás” (ADR 0006 §6; parity AUTH-07,
//! NEW-09).
//!
//! Three writes, each on the caller's transaction and each on the row locked
//! as the request's session saw it ([`Model::lock_unless_session_ended`]), so
//! that a session that ended meanwhile changes nothing:
//!
//! - [`Model::start_two_factor`] stores a new secret, encrypted with the
//!   account's `id` as associated data ([`crate::domain::totp_secret`]),
//!   while `totp_enabled_at` stays `NULL`: two-factor is not on until a code
//!   confirms it (ADR 0006 §6, "Enrolment"). A second start replaces the
//!   secret, so only the last QR code that the account was shown can confirm.
//!   Nothing else changes, and no entry is written: nothing that protects
//!   the account has changed yet.
//! - [`Model::enable_two_factor`] checks one code against the stored secret
//!   and turns two-factor on: `totp_enabled_at` from PostgreSQL's clock,
//!   `totp_last_step` the code's step (so the confirming code cannot also
//!   sign in, `crate::domain::totp`), every session ended
//!   ([`ActiveModel::revoke_sessions`], ADR 0006 §2) and a `totp_enabled`
//!   entry.
//! - [`Model::disable_two_factor`] checks a current code against the stored
//!   secret and the last used step, clears the secret, `totp_enabled_at` and
//!   `totp_last_step`, ends every session and writes `totp_disabled`.
//!
//! For both, the caller has checked the password first, behind the sign-in
//! throttle (ADR 0023 §3, ADR 0065; for turning it on, ADR 0069).
//!
//! Each is an account event (ADR 0011 §4): no revision, and `updated_at` and
//! `updated_by` stay as they are. The entries name the account as their
//! record and as their actor, and hold the client address, as every account
//! entry does (ADR 0011 §5). The caller issues the new session cookie from
//! the returned row, whose `token_version` is the new one.
//!
//! The sign-in's TOTP step (ADR 0006 §4, parity AUTH-01, AUTH-03) is the
//! fourth write, [`Model::sign_in_with_code`], on the row locked as the `mfa`
//! token of the password step saw it: it checks a current code against the
//! stored secret and the last used step, stores the code's step, and applies
//! the password rules that the password step recorded
//! ([`super::ActiveModel::record_password_step`]). A full sign-in sets
//! `last_login_at` and writes `login`; one that goes on to the forced
//! password change writes neither, as at the password step
//! ([`super::ActiveModel::require_password_change`]). It ends no session:
//! the session that the caller opens carries the same `token_version`.

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{ActiveValue, DatabaseTransaction};

use super::{ActiveModel, Column, Entity, Model, account_entry};
use crate::{
    domain::{
        activity::{Action, Actor},
        password_step::{PasswordState, PasswordStep, password_step},
        totp::{self, CodeRejection, TotpSecret},
        totp_secret::{self, DecryptError, NONCE_LEN, TotpEncryptionKey},
    },
    models::activity_log::{self, RequestContext},
};

/// What [`Model::start_two_factor`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartOutcome {
    /// The new secret is stored; two-factor is still off.
    Started,
    /// Two-factor is on already: turning it off comes first. Nothing was
    /// written.
    AlreadyOn,
    /// The account is no longer in the state that the request's session was
    /// checked against (ended, deactivated or trashed meanwhile). Nothing was
    /// written.
    SessionEnded,
}

/// What [`Model::enable_two_factor`] did.
#[derive(Debug)]
pub enum EnableOutcome {
    /// Two-factor is on: the account as stored afterwards, with its new
    /// `token_version`. Boxed: a whole account row is some 300 bytes, and
    /// the other outcomes are a byte or nothing (clippy's
    /// `large_enum_variant`).
    Enabled(Box<Model>),
    /// Two-factor is on already. Nothing was written.
    AlreadyOn,
    /// No secret is stored: no set-up was started. Nothing was written.
    NotStarted,
    /// The code is not one of the stored secret's codes now. Nothing was
    /// written.
    WrongCode(CodeRejection),
    /// As [`StartOutcome::SessionEnded`]. Nothing was written.
    SessionEnded,
}

/// What [`Model::disable_two_factor`] did.
#[derive(Debug)]
pub enum DisableOutcome {
    /// Two-factor is off: the account as stored afterwards, with its new
    /// `token_version`, boxed as in [`EnableOutcome::Enabled`].
    Disabled(Box<Model>),
    /// Two-factor is off already. Nothing was written.
    NotOn,
    /// The code is not one of the stored secret's codes now, or its step was
    /// used already. Nothing was written; the caller counts it as a failed
    /// attempt.
    WrongCode(CodeRejection),
    /// As [`StartOutcome::SessionEnded`]. Nothing was written.
    SessionEnded,
}

/// What [`Model::sign_in_with_code`] did.
#[derive(Debug)]
pub enum CodeSignInOutcome {
    /// The code is right, and the sign-in goes on as `step` says: complete,
    /// with `last_login_at` and the `login` entry written, or on to the
    /// forced password change, with neither.
    SignedIn {
        /// The account as stored afterwards, with the code's step as
        /// `totp_last_step` and the `token_version` that the `mfa` token
        /// carried. Boxed, as in [`EnableOutcome::Enabled`].
        user: Box<Model>,
        /// The session that the code opens: the full `admin` session, or a
        /// `password_change` one.
        step: PasswordStep,
    },
    /// The code is not one of the stored secret's codes now, or its step was
    /// used already. Nothing was written; the caller counts it as a failed
    /// attempt.
    WrongCode(CodeRejection),
    /// The account is no longer in the state that the `mfa` token was checked
    /// against (its sessions ended, it was deactivated or trashed), or
    /// two-factor is off. Nothing was written, and no code was checked.
    SessionEnded,
    /// The account's temporary password had expired when its password step
    /// checked it, and an expired temporary password opens no session
    /// (ADR 0006 §5). The password step refuses such a password itself, so
    /// only an expiry changed outside backend3 between the two steps gets
    /// here. Nothing was written, and no code was checked.
    PasswordExpired,
}

/// The two instants that [`Model::sign_in_with_code`] judges by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeInstants {
    /// The code step's instant from the app clock, which decides the
    /// accepted steps of the code.
    pub now: DateTime<Utc>,
    /// The instant of the password step, the `mfa` token's `auth_time`, at
    /// which the password rules judge whether a temporary password had
    /// expired: the expiry is a rule of the sign-in's password, so whoever
    /// typed it in time may finish (ADR 0061 §2; research: DECISIONS R48
    /// (D207)).
    pub password_checked: DateTime<Utc>,
}

/// A stored two-factor secret that cannot be used: a defect, never a client
/// error, so the caller answers `500` and writes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StoredSecretError {
    /// The stored value does not decrypt with the configured key for this
    /// account (ADR 0006 §6, "Secret at rest").
    #[error(
        "the stored TOTP secret of account {account_id} does not decrypt with \
         settings.admin_auth.totp_encryption_key ({source}): the row was changed outside \
         backend3, or the key is not the one the secret was stored with (ADR 0006 §6)"
    )]
    Unreadable {
        /// The account's id.
        account_id: i64,
        /// Why it does not decrypt.
        source: DecryptError,
    },
    /// Two-factor is on, but no secret is stored. Every write here sets or
    /// clears the two together, so only a change outside backend3 leaves
    /// this.
    #[error(
        "two-factor sign-in is on for account {account_id}, but no TOTP secret is stored: the \
         row was changed outside backend3 (ADR 0006 §6)"
    )]
    Missing {
        /// The account's id.
        account_id: i64,
    },
}

impl Model {
    /// Stores `secret` as this account's new, not yet confirmed, two-factor
    /// secret on `txn`, encrypted under `key` with `nonce`
    /// ([`totp_secret::encrypt`]).
    ///
    /// - `txn`: the transaction of the start. The caller commits it after
    ///   [`StartOutcome::Started`] and rolls it back otherwise.
    /// - `key`: the derived key of `settings.admin_auth.totp_encryption_key`
    ///   (ADR 0008 rule 2).
    /// - `secret`: 20 random bytes that the caller read from the operating
    ///   system.
    /// - `nonce`: 12 more random bytes, fresh for this encryption
    ///   (ADR 0006 §6: a fresh nonce for every encryption).
    ///
    /// `totp_last_step` is cleared too: a secret that no code has confirmed
    /// has no used step.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a statement fails.
    pub async fn start_two_factor(
        &self,
        txn: &DatabaseTransaction,
        key: &TotpEncryptionKey,
        secret: &TotpSecret,
        nonce: [u8; NONCE_LEN],
    ) -> ModelResult<StartOutcome> {
        let Some(stored) = self.lock_unless_session_ended(txn).await? else {
            return Ok(StartOutcome::SessionEnded);
        };
        if stored.totp_enabled_at.is_some() {
            return Ok(StartOutcome::AlreadyOn);
        }
        let encrypted = totp_secret::encrypt(key, stored.id, nonce, secret);
        let columns = ActiveModel {
            totp_secret_encrypted: ActiveValue::Set(Some(encrypted.to_vec())),
            totp_last_step: ActiveValue::Set(None),
            ..Default::default()
        };
        Entity::update_many()
            .set(columns)
            .filter(Column::Id.eq(stored.id))
            .exec(txn)
            .await?;
        Ok(StartOutcome::Started)
    }

    /// Turns two-factor sign-in on for this account on `txn` when `code` is
    /// one of the stored secret's codes at `now_unix_secs`, ends every session
    /// of the account and writes the `totp_enabled` entry (ADR 0006 §2, §6;
    /// ADR 0011 §5).
    ///
    /// - `txn`: the transaction of the confirmation, on which the caller has
    ///   already reset the sign-in throttle for the right password. The
    ///   caller commits it after [`EnableOutcome::Enabled`] and rolls it back
    ///   otherwise.
    /// - `key`: the derived key of `settings.admin_auth.totp_encryption_key`.
    /// - `code`: the typed code, read by
    ///   [`crate::domain::totp_enrolment::typed_code`].
    /// - `now_unix_secs`: the request's instant from the app clock, in Unix
    ///   seconds, which decides the accepted steps.
    /// - `request`: the request id and the client address, for the entry.
    ///
    /// The code is checked as the first code of a secret: no step is used yet
    /// (`crate::domain::totp`). Its step becomes `totp_last_step` in the
    /// `UPDATE` that sets `totp_enabled_at` and the new `token_version`. The
    /// password is the caller's: it checks it before this, through the
    /// sign-in throttle (ADR 0069). A wrong code is the caller's to answer,
    /// and it is not counted (research: DECISIONS R51 (D227)).
    ///
    /// # Errors
    ///
    /// [`StoredSecretError::Unreadable`] (as [`ModelError::Any`]) when the
    /// stored secret does not decrypt, [`ModelError::DbErr`] when a statement
    /// fails, and the error of [`activity_log::record`] when the entry is
    /// refused; the caller then drops `txn`, which rolls everything back.
    pub async fn enable_two_factor(
        &self,
        txn: &DatabaseTransaction,
        key: &TotpEncryptionKey,
        code: &str,
        now_unix_secs: i64,
        request: RequestContext,
    ) -> ModelResult<EnableOutcome> {
        let Some(stored) = self.lock_unless_session_ended(txn).await? else {
            return Ok(EnableOutcome::SessionEnded);
        };
        if stored.totp_enabled_at.is_some() {
            return Ok(EnableOutcome::AlreadyOn);
        }
        let Some(secret) = stored.readable_secret(key)? else {
            return Ok(EnableOutcome::NotStarted);
        };
        let step = match totp::verify(&secret, code, None, now_unix_secs) {
            Ok(step) => step,
            Err(rejection) => return Ok(EnableOutcome::WrongCode(rejection)),
        };
        let mut account = stored.into_active_model();
        account.totp_last_step = ActiveValue::Set(Some(step));
        let user = account
            .revoke_sessions_stamping(txn, Some(Column::TotpEnabledAt))
            .await?;
        activity_log::record(
            txn,
            Actor::User(user.id),
            account_entry(Action::TotpEnabled, user.id, request),
        )
        .await?;
        Ok(EnableOutcome::Enabled(Box::new(user)))
    }

    /// Turns two-factor sign-in off for this account on `txn` when `code` is
    /// a current code of the stored secret that was not used yet, ends every
    /// session of the account and writes the `totp_disabled` entry
    /// (ADR 0006 §2, §6; ADR 0011 §5).
    ///
    /// - `txn`: the transaction of the change, on which the caller has
    ///   already reset the sign-in throttle for the right password. The
    ///   caller commits it after [`DisableOutcome::Disabled`] and rolls it
    ///   back otherwise.
    /// - `key`: the derived key of `settings.admin_auth.totp_encryption_key`.
    /// - `code`: the typed code, read by
    ///   [`crate::domain::totp_enrolment::typed_code`].
    /// - `now_unix_secs`: the request's instant from the app clock, in Unix
    ///   seconds.
    /// - `request`: the request id and the client address, for the entry.
    ///
    /// The code is checked against the locked row's `totp_last_step`, so a
    /// code that has signed in or confirmed the set-up cannot also turn
    /// two-factor off. The password is the caller's: it checks it before
    /// this, through the sign-in throttle (ADR 0023 §3, ADR 0065).
    ///
    /// # Errors
    ///
    /// [`StoredSecretError`] (as [`ModelError::Any`]) when the stored secret
    /// is missing or does not decrypt, [`ModelError::DbErr`] when a statement
    /// fails, and the error of [`activity_log::record`] when the entry is
    /// refused; the caller then drops `txn`, which rolls everything back.
    pub async fn disable_two_factor(
        &self,
        txn: &DatabaseTransaction,
        key: &TotpEncryptionKey,
        code: &str,
        now_unix_secs: i64,
        request: RequestContext,
    ) -> ModelResult<DisableOutcome> {
        let Some(stored) = self.lock_unless_session_ended(txn).await? else {
            return Ok(DisableOutcome::SessionEnded);
        };
        if stored.totp_enabled_at.is_none() {
            return Ok(DisableOutcome::NotOn);
        }
        let Some(secret) = stored.readable_secret(key)? else {
            return Err(ModelError::wrap(StoredSecretError::Missing {
                account_id: stored.id,
            }));
        };
        if let Err(rejection) = totp::verify(&secret, code, stored.totp_last_step, now_unix_secs) {
            return Ok(DisableOutcome::WrongCode(rejection));
        }
        let mut account = stored.into_active_model();
        account.totp_secret_encrypted = ActiveValue::Set(None);
        account.totp_enabled_at = ActiveValue::Set(None);
        account.totp_last_step = ActiveValue::Set(None);
        let user = account.revoke_sessions(txn).await?;
        activity_log::record(
            txn,
            Actor::User(user.id),
            account_entry(Action::TotpDisabled, user.id, request),
        )
        .await?;
        Ok(DisableOutcome::Disabled(Box::new(user)))
    }

    /// Completes a sign-in at its TOTP step on `txn` when `code` is a current
    /// code of the stored secret that was not used yet (ADR 0006 §4, §6).
    ///
    /// - `self`: the account as the `mfa` token's check saw it: its
    ///   `token_version` is the token's.
    /// - `txn`: the transaction of the step, on which the caller has reset
    ///   the sign-in throttle: a right code completes the sign-in. The caller
    ///   commits it after [`CodeSignInOutcome::SignedIn`] and rolls it back
    ///   otherwise.
    /// - `key`: the derived key of `settings.admin_auth.totp_encryption_key`
    ///   (ADR 0008 rule 2).
    /// - `code`: the typed code, read by
    ///   [`crate::domain::totp_enrolment::typed_code`].
    /// - `instants`: the code step's instant, which decides the accepted
    ///   steps, and the password step's, at which a temporary password's
    ///   expiry is judged.
    /// - `request`: the request id and the client address, for the `login`
    ///   entry.
    ///
    /// The code is checked against the locked row's `totp_last_step`, and its
    /// step is stored there in the same `UPDATE`, so two requests with one
    /// code cannot both sign in: the second waits for the row and then finds
    /// the step used (ADR 0006 §6, "Replay").
    ///
    /// The session it opens follows the password rules
    /// ([`password_step`]) over the locked row: `must_change_password`, which
    /// the password step recorded ([`super::ActiveModel::record_password_step`]),
    /// and the temporary password's expiry, judged at the password step's
    /// instant ([`CodeInstants::password_checked`]), so a temporary password
    /// that expires between the two steps still opens the forced change. The
    /// full
    /// session sets `last_login_at` and writes `login`
    /// ([`super::ActiveModel::record_sign_in`]); the forced password change
    /// writes neither, because the change completes the sign-in (ADR 0006 §4,
    /// "`last_login_at`").
    ///
    /// # Errors
    ///
    /// [`StoredSecretError`] (as [`ModelError::Any`]) when the stored secret
    /// is missing or does not decrypt, [`ModelError::DbErr`] when a statement
    /// fails, [`ModelError::EntityNotFound`] when the locked row does not
    /// match its own `UPDATE` (which the lock rules out), and the error of
    /// [`activity_log::record`] when the entry is refused; the caller then
    /// drops `txn`, which rolls everything back.
    pub async fn sign_in_with_code(
        &self,
        txn: &DatabaseTransaction,
        key: &TotpEncryptionKey,
        code: &str,
        instants: CodeInstants,
        request: RequestContext,
    ) -> ModelResult<CodeSignInOutcome> {
        let Some(stored) = self.lock_unless_session_ended(txn).await? else {
            return Ok(CodeSignInOutcome::SessionEnded);
        };
        // Turning two-factor off ends every session, so only a change
        // outside backend3 gets here; the password alone never signs in.
        if stored.totp_enabled_at.is_none() {
            return Ok(CodeSignInOutcome::SessionEnded);
        }
        let rules = PasswordState {
            must_change: stored.must_change_password,
            temporary_until: stored.temp_password_expires_at.map(|until| until.to_utc()),
            // The password step stored a short legacy password's verdict
            // as `must_change_password`; the password is not at hand here.
            short_legacy: false,
        };
        // Before the code: a sign-in that cannot complete tests no code and
        // counts nothing.
        let Some(step) = password_step(rules, instants.password_checked) else {
            return Ok(CodeSignInOutcome::PasswordExpired);
        };
        let Some(secret) = stored.readable_secret(key)? else {
            return Err(ModelError::wrap(StoredSecretError::Missing {
                account_id: stored.id,
            }));
        };
        let now = instants.now.timestamp();
        let code_step = match totp::verify(&secret, code, stored.totp_last_step, now) {
            Ok(code_step) => code_step,
            Err(rejection) => return Ok(CodeSignInOutcome::WrongCode(rejection)),
        };
        let mut account = stored.into_active_model();
        account.totp_last_step = ActiveValue::Set(Some(code_step));
        let stored = match step {
            PasswordStep::Done => account.record_sign_in(txn, request).await?,
            PasswordStep::ChangePassword => account.store_sign_in(txn, None).await?,
        };
        // The row is locked and its state was checked: the update matches.
        let signed_in = stored.ok_or(ModelError::EntityNotFound)?;
        Ok(CodeSignInOutcome::SignedIn {
            user: Box::new(signed_in),
            step,
        })
    }

    /// This row's stored secret ([`Model::totp_secret`]), or `None` when it
    /// has none.
    ///
    /// - `key`: the derived key of `settings.admin_auth.totp_encryption_key`.
    ///
    /// # Errors
    ///
    /// [`StoredSecretError::Unreadable`] when the stored value does not
    /// decrypt.
    fn readable_secret(&self, key: &TotpEncryptionKey) -> ModelResult<Option<TotpSecret>> {
        self.totp_secret(key).map_err(|source| {
            ModelError::wrap(StoredSecretError::Unreadable {
                account_id: self.id,
                source,
            })
        })
    }
}
