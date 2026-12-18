//! Two-factor sign-in turned on and off by the account itself, on its own
//! account page, „Kétlépcsős azonosítás” (ADR 0006 §6; parity AUTH-07,
//! NEW-09), and reset by an account manager.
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
//!   sign in, `crate::domain::totp`), the account's first set of recovery
//!   codes stored ([`user_recovery_codes`]), every session ended
//!   ([`ActiveModel::revoke_sessions`], ADR 0006 §2) and a `totp_enabled`
//!   entry.
//! - [`Model::disable_two_factor`] checks a current code against the stored
//!   secret and the last used step, and
//!   [`Model::disable_two_factor_with_recovery_code`] marks a recovery code
//!   as used in its place and writes `recovery_code_used` (ADR 0006 §6,
//!   "Turning it off"). Either then clears the secret, `totp_enabled_at` and
//!   `totp_last_step`, deletes the recovery codes, ends every session and
//!   writes `totp_disabled`.
//! - [`Model::regenerate_recovery_codes`] checks a current code as the
//!   turn-off does, stores its step, replaces the recovery codes with a new
//!   set and writes `recovery_codes_regenerated`. The sessions hold.
//!
//! For each of them, the caller has checked the password first, behind the
//! sign-in throttle (ADR 0023 §3, ADR 0065; for turning it on, ADR 0069).
//! The caller also hashes the new recovery codes, and compares a typed one
//! with the open ones, before it opens the transaction
//! ([`Model::confirm_password_for_new_codes`],
//! [`Model::confirm_password_and_recovery_code`]): no database connection
//! waits for the hashing. For turning it on, it hashes the first set only for
//! a code that [`Model::check_setup_code`] accepts on the row that the
//! request read, because a wrong set-up code is not counted.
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
//! [`Model::sign_in_with_recovery_code`] completes it the same way with a
//! recovery code in place of the code: it marks the code as used and writes
//! `recovery_code_used`, and leaves `totp_last_step` as it is.
//!
//! A recovery code that matched is spent only by the `UPDATE` that marks it,
//! on the transaction that holds the account's row lock, as every write of
//! the codes does ([`user_recovery_codes::Model::mark_used`]): of two
//! requests with one code, the second finds it used and changes nothing.
//!
//! An account manager resets another account's two-factor sign-in when its
//! person lost both the device and the recovery codes (ADR 0006 §6, "Lost
//! device and lost codes"), with [`Model::reset_two_factor`] on the row that
//! the caller locked for its guard ([`Model::lock_live_by_id`]): it clears
//! what the turn-off clears and ends every session, as the turn-off does,
//! with no password and no code, and writes `totp_reset` with the manager as
//! its actor. An account event too: no revision, and `updated_at` and
//! `updated_by` stay.
//!
//! A script sends the code with its password, to `/auth/token` (ADR 0006 §3),
//! so its sign-in takes both steps on one transaction
//! ([`ActiveModel::record_sign_in_with_code`]): the password step as the
//! browser's is recorded, then the code as the TOTP step checks it, on the
//! same locked row. The two sign-ins thus share one `totp_last_step`, and a
//! code that signed in at either never signs in again.

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{ActiveValue, DatabaseTransaction};

use super::{ActiveModel, Column, Entity, Model, account_entry};
use crate::{
    domain::{
        activity::{Action, Actor},
        password_step::{PasswordState, PasswordStep, password_step},
        recovery_codes::RecoveryCode,
        totp::{self, CodeRejection, TotpSecret},
        totp_secret::{self, DecryptError, NONCE_LEN, TotpEncryptionKey},
    },
    models::{
        activity_log::{self, RequestContext},
        password_hashing::{Busy, PasswordHashing},
        user_recovery_codes,
    },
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
    /// The recovery code is none of the account's open codes: it matched
    /// none when it was compared, or the one that it matched is no longer
    /// open (a sign-in used it, or a new set replaced it, since it was
    /// read). Nothing was written; the caller counts it as a failed attempt.
    WrongRecoveryCode,
    /// As [`StartOutcome::SessionEnded`]. Nothing was written.
    SessionEnded,
}

/// What [`Model::regenerate_recovery_codes`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegenerateOutcome {
    /// The new set replaced the old one.
    Regenerated,
    /// Two-factor is off: there are no codes to replace. Nothing was
    /// written.
    NotOn,
    /// The code is not one of the stored secret's codes now, or its step was
    /// used already. Nothing was written; the caller counts it as a failed
    /// attempt.
    WrongCode(CodeRejection),
    /// As [`StartOutcome::SessionEnded`]. Nothing was written.
    SessionEnded,
}

/// What [`Model::reset_two_factor`] did.
#[derive(Debug)]
pub enum ResetOutcome {
    /// Two-factor is off: the account as stored afterwards, with its new
    /// `token_version`, boxed as in [`EnableOutcome::Enabled`].
    Reset(Box<Model>),
    /// Two-factor is off already, so there is nothing to reset. Nothing was
    /// written.
    NotOn,
}

/// What [`Model::confirm_password_for_set_up`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetUpCheck {
    /// The current password is wrong.
    WrongPassword,
    /// The current password is right. The Argon2id hashes of the first
    /// recovery codes, in order, for a code that confirms the set-up as the
    /// account was read; or that code's rejection, for which no set was
    /// hashed. Either goes to [`Model::enable_two_factor`].
    Right(Result<Vec<String>, CodeRejection>),
}

/// What [`Model::sign_in_with_code`] and [`Model::sign_in_with_recovery_code`]
/// did.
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
    /// The recovery code is none of the account's open codes, as
    /// [`DisableOutcome::WrongRecoveryCode`] says. Nothing was written; the
    /// caller counts it as a failed attempt.
    WrongRecoveryCode,
    /// The account is no longer in the state that the `mfa` token, or a
    /// script's password, was checked against (its sessions ended, it was
    /// deactivated or trashed), or two-factor is off. Nothing was written,
    /// and no code was checked. The browser's code step counts nothing for
    /// it; a script's sign-in counts it as a failed attempt, as a password
    /// sign-in whose account changed before its record is counted.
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
    /// (D207)). A script sends its password and its code at once, so for its
    /// sign-in this is [`CodeInstants::now`].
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
    /// - `recovery_code_hashes`: the Argon2id hashes of the account's first
    ///   set of recovery codes ([`Model::confirm_password_for_new_codes`]),
    ///   stored in place of any rows the account has
    ///   ([`user_recovery_codes::Model::replace_set`]); or, as `Err`, the
    ///   rejection that [`Model::check_setup_code`] gave `code` against the
    ///   row that the request read, for which the caller hashed no set.
    /// - `request`: the request id and the client address, for the entry.
    ///
    /// The code is checked as the first code of a secret: no step is used yet
    /// (`crate::domain::totp`). Its step becomes `totp_last_step` in the
    /// `UPDATE` that sets `totp_enabled_at` and the new `token_version`. The
    /// password is the caller's: it checks it before this, through the
    /// sign-in throttle (ADR 0069). A wrong code is the caller's to answer,
    /// and it is not counted (research: DECISIONS R51 (D227)).
    ///
    /// Without a set the change is refused as [`EnableOutcome::WrongCode`]
    /// with the caller's rejection, once the checks before the code's have
    /// passed, whatever the locked row's secret says of the code: two-factor
    /// never goes on without its recovery codes. The two checks disagree only
    /// when the set-up changed between the request's read and its step.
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
        recovery_code_hashes: Result<&[String], CodeRejection>,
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
        let recovery_code_hashes = match recovery_code_hashes {
            Ok(hashes) => hashes,
            Err(rejection) => return Ok(EnableOutcome::WrongCode(rejection)),
        };
        let step = match setup_code_step(&secret, code, now_unix_secs) {
            Ok(step) => step,
            Err(rejection) => return Ok(EnableOutcome::WrongCode(rejection)),
        };
        // The codes are shown once with this answer only (ADR 0006 §6), so the
        // set is the account's first, whatever an earlier one left.
        user_recovery_codes::Model::replace_set(txn, stored.id, recovery_code_hashes).await?;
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

    /// Whether `code` would confirm the set-up of this row as it was read,
    /// by the check that [`Model::enable_two_factor`] makes, without writing
    /// anything: `Ok(())`, or the code's rejection.
    ///
    /// - `key`: the derived key of `settings.admin_auth.totp_encryption_key`.
    /// - `code`: the typed code, read by
    ///   [`crate::domain::totp_enrolment::typed_code`].
    /// - `now_unix_secs`: the instant of the request's attempt, the one that
    ///   its step checks the code at.
    ///
    /// For a caller that hashes the first recovery codes only for a code that
    /// can confirm the set-up: a wrong set-up code is not counted (research:
    /// DECISIONS R51 (D227)), so a set hashed for one would let a session
    /// with the password spend ten hashes per request without limit. A row
    /// without a secret gives `Ok(())`: no set-up was started, which
    /// [`Model::enable_two_factor`] answers itself. The check on the locked
    /// row stays the one that decides.
    ///
    /// # Errors
    ///
    /// [`StoredSecretError::Unreadable`] (as [`ModelError::Any`]) when the
    /// stored secret does not decrypt.
    pub fn check_setup_code(
        &self,
        key: &TotpEncryptionKey,
        code: &str,
        now_unix_secs: i64,
    ) -> ModelResult<Result<(), CodeRejection>> {
        Ok(match self.readable_secret(key)? {
            Some(secret) => setup_code_step(&secret, code, now_unix_secs).map(|_| ()),
            None => Ok(()),
        })
    }

    /// The hashing of turning two-factor sign-in on (ADR 0006 §6, as
    /// ADR 0069 amends it): checks whether `current` is this account's
    /// password and, for a code that confirms the set-up as this row was read
    /// ([`Model::check_setup_code`]), hashes the first recovery codes in the
    /// same hashing permit ([`Model::confirm_password_for_new_codes`]).
    ///
    /// - `hashing`: the process's hashing permits.
    /// - `key`: the derived key of `settings.admin_auth.totp_encryption_key`.
    /// - `current`: the current password as typed.
    /// - `code`: the typed code, read by
    ///   [`crate::domain::totp_enrolment::typed_code`].
    /// - `now_unix_secs`: the instant of the request's attempt, at which its
    ///   step checks the code again.
    /// - `codes`: the first set, which the caller shows once the change is
    ///   committed.
    ///
    /// Returns [`SetUpCheck`], or [`Busy`] when no permit became free in
    /// time. What is hashed depends on the code only, never on the password:
    /// a right code costs the password's check and the set's hashes, a wrong
    /// one the password's check alone. A wrong set-up code is not counted
    /// (research: DECISIONS R51 (D227)), so a set hashed for it would let a
    /// session with the password spend that many hashes per request without
    /// limit; and a refusal after the hashing (`429` when others locked the
    /// address meanwhile, `503`) must not tell by its time that the password
    /// was right (ADR 0023 §3; research: DECISIONS R39 (D171)). The code's own
    /// check is an HMAC, which takes no permit. It writes nothing, and belongs
    /// behind [`crate::models::login_throttle::throttle_check`].
    ///
    /// # Errors
    ///
    /// [`StoredSecretError::Unreadable`] (as [`ModelError::Any`]) when the
    /// stored secret does not decrypt, and [`ModelError::Any`] when the
    /// hashing panics or fails.
    pub async fn confirm_password_for_set_up(
        &self,
        hashing: &PasswordHashing,
        key: &TotpEncryptionKey,
        current: String,
        code: &str,
        now_unix_secs: i64,
        codes: Vec<RecoveryCode>,
    ) -> ModelResult<Result<SetUpCheck, Busy>> {
        let setup_code = self.check_setup_code(key, code, now_unix_secs)?;
        let codes = if setup_code.is_ok() {
            codes
        } else {
            Vec::new()
        };
        let hashed = self
            .confirm_password_for_new_codes(hashing, current, codes)
            .await?;
        Ok(hashed.map(|hashes| {
            hashes.map_or(SetUpCheck::WrongPassword, |hashes| {
                SetUpCheck::Right(setup_code.map(|()| hashes))
            })
        }))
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
        turn_off(txn, stored, request).await
    }

    /// Turns two-factor sign-in off for this account on `txn` with one of its
    /// recovery codes in place of a current code (ADR 0006 §6, "Turning it
    /// off"): marks the code as used and writes `recovery_code_used`, then
    /// turns two-factor off as [`Model::disable_two_factor`] does.
    ///
    /// - `txn`: the transaction of the change, on which the caller has
    ///   already reset the sign-in throttle for the right password. The
    ///   caller commits it after [`DisableOutcome::Disabled`] and rolls it
    ///   back otherwise.
    /// - `code_id`: the row of the open recovery code that the typed one
    ///   matched ([`Model::confirm_password_and_recovery_code`]), or `None`
    ///   when it matched none.
    /// - `request`: the request id and the client address, for the entries.
    ///
    /// The locked row is checked first, as for a code: a turn-off that can no
    /// longer happen ([`DisableOutcome::SessionEnded`],
    /// [`DisableOutcome::NotOn`]) spends and counts no recovery code, whether
    /// it matched or not. A recovery code that matched none, and one that a
    /// sign-in used meanwhile or a new set replaced, which the `UPDATE` that
    /// marks it finds no longer open, change nothing:
    /// [`DisableOutcome::WrongRecoveryCode`]. Both entries are written,
    /// `recovery_code_used` first, so the log tells what turned two-factor
    /// off; the turn-off then deletes every code of the account, the used one
    /// too.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a statement fails, and the error of
    /// [`activity_log::record`] when an entry is refused; the caller then
    /// drops `txn`, which rolls everything back.
    pub async fn disable_two_factor_with_recovery_code(
        &self,
        txn: &DatabaseTransaction,
        code_id: Option<i64>,
        request: RequestContext,
    ) -> ModelResult<DisableOutcome> {
        let Some(stored) = self.lock_unless_session_ended(txn).await? else {
            return Ok(DisableOutcome::SessionEnded);
        };
        if stored.totp_enabled_at.is_none() {
            return Ok(DisableOutcome::NotOn);
        }
        let Some(code_id) = code_id else {
            return Ok(DisableOutcome::WrongRecoveryCode);
        };
        if !user_recovery_codes::Model::mark_used(txn, stored.id, code_id).await? {
            return Ok(DisableOutcome::WrongRecoveryCode);
        }
        record_recovery_code_use(txn, stored.id, request.clone()).await?;
        turn_off(txn, stored, request).await
    }

    /// Completes a sign-in at its TOTP step on `txn` when `code` is a current
    /// code of the stored secret that was not used yet (ADR 0006 §4, §6).
    ///
    /// - `self`: the account as the sign-in's password step left it: for the
    ///   browser, as the `mfa` token's check saw it, whose `token_version` is
    ///   the token's; for a script, as
    ///   [`ActiveModel::record_sign_in_with_code`] stored its password step
    ///   on `txn` a moment ago.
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
        let (stored, step) = match self
            .lock_pending_sign_in(txn, instants.password_checked)
            .await?
        {
            Ok(pending) => pending,
            Err(refused) => return Ok(refused),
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

    /// Completes a sign-in at its TOTP step on `txn` with one of the account's
    /// recovery codes in place of the app's code (ADR 0006 §4, §6): marks the
    /// code as used, writes `recovery_code_used`, and opens the session that
    /// the password rules decide, as [`Model::sign_in_with_code`] does.
    ///
    /// - `self`: the account as the `mfa` token's check saw it.
    /// - `txn`: the transaction of the step, on which the caller has reset
    ///   the sign-in throttle. The caller commits it after
    ///   [`CodeSignInOutcome::SignedIn`] and rolls it back otherwise.
    /// - `code_id`: the row of the open recovery code that the typed one
    ///   matched ([`Model::find_recovery_code`]), or `None` when it matched
    ///   none.
    /// - `password_checked`: the password step's instant, at which a
    ///   temporary password's expiry is judged ([`CodeInstants`]).
    /// - `request`: the request id and the client address, for the entries.
    ///
    /// The locked row is checked first, as for the app's code
    /// (`lock_pending_sign_in`): a sign-in that cannot complete
    /// ([`CodeSignInOutcome::SessionEnded`],
    /// [`CodeSignInOutcome::PasswordExpired`]) spends and counts no recovery
    /// code, whether it matched or not. The code is then marked on the locked
    /// row's account in the `UPDATE` that spends it
    /// ([`user_recovery_codes::Model::mark_used`]), so two requests with one
    /// code cannot both sign in: the second waits for the account's row and
    /// then finds the code used. That one and a code that matched none are
    /// [`CodeSignInOutcome::WrongRecoveryCode`]. `totp_last_step` stays: no
    /// step of the app was used.
    ///
    /// The `recovery_code_used` entry's actor is the account, as the `login`
    /// entry's is: the code proves the account's second factor, as the
    /// password proved its first (recipe 8 of the project skill). It is
    /// written for the forced password change too, which writes no `login`:
    /// the code is spent either way.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a statement fails,
    /// [`ModelError::EntityNotFound`] when the locked row does not match its
    /// own `UPDATE` (which the lock rules out), and the error of
    /// [`activity_log::record`] when an entry is refused; the caller then
    /// drops `txn`, which rolls everything back.
    pub async fn sign_in_with_recovery_code(
        &self,
        txn: &DatabaseTransaction,
        code_id: Option<i64>,
        password_checked: DateTime<Utc>,
        request: RequestContext,
    ) -> ModelResult<CodeSignInOutcome> {
        let (stored, step) = match self.lock_pending_sign_in(txn, password_checked).await? {
            Ok(pending) => pending,
            Err(refused) => return Ok(refused),
        };
        let Some(code_id) = code_id else {
            return Ok(CodeSignInOutcome::WrongRecoveryCode);
        };
        if !user_recovery_codes::Model::mark_used(txn, stored.id, code_id).await? {
            return Ok(CodeSignInOutcome::WrongRecoveryCode);
        }
        record_recovery_code_use(txn, stored.id, request.clone()).await?;
        let mut account = stored.into_active_model();
        let stored = match step {
            PasswordStep::Done => account.record_sign_in(txn, request).await?,
            // `must_change_password` is set already (the password step
            // stored it); setting it again gives the `UPDATE` its column.
            // The plain write, as for the app's code, and not
            // `require_password_change`, which asks a temporary password's
            // issuer again: the password step asked that, and the code step
            // asks it no more (ADR 0070 §2).
            PasswordStep::ChangePassword => {
                account.must_change_password = ActiveValue::Set(true);
                account.store_sign_in(txn, None).await?
            }
        };
        // The row is locked and its state was checked: the update matches.
        let signed_in = stored.ok_or(ModelError::EntityNotFound)?;
        Ok(CodeSignInOutcome::SignedIn {
            user: Box::new(signed_in),
            step,
        })
    }

    /// Replaces this account's recovery codes on `txn` with a new set when
    /// `code` is a current code of the stored secret that was not used yet,
    /// and writes the `recovery_codes_regenerated` entry (ADR 0006 §6: "The
    /// user can generate a new set with the password and a current code; the
    /// old set stops working").
    ///
    /// - `txn`: the transaction of the change, on which the caller has
    ///   already reset the sign-in throttle for the right password. The
    ///   caller commits it after [`RegenerateOutcome::Regenerated`] and rolls
    ///   it back otherwise.
    /// - `key`: the derived key of `settings.admin_auth.totp_encryption_key`.
    /// - `code`: the typed code, read by
    ///   [`crate::domain::totp_enrolment::typed_code`].
    /// - `now_unix_secs`: the request's instant from the app clock, in Unix
    ///   seconds.
    /// - `recovery_code_hashes`: the Argon2id hashes of the new set
    ///   ([`Model::confirm_password_for_new_codes`]).
    /// - `request`: the request id and the client address, for the entry.
    ///
    /// The code is checked against the locked row's `totp_last_step`, and its
    /// step is stored there, as at the sign-in: a code that has proved the
    /// account once does not prove it again (ADR 0006 §6, "Replay"). Every
    /// code of the old set is deleted, used or not. The sessions hold: ADR
    /// 0006 §2 ends them when two-factor is turned on or off, which this is
    /// not. An account event: no revision, and `updated_at` and
    /// `updated_by` stay (ADR 0011 §4).
    ///
    /// # Errors
    ///
    /// [`StoredSecretError`] (as [`ModelError::Any`]) when the stored secret
    /// is missing or does not decrypt, [`ModelError::DbErr`] when a statement
    /// fails, and the error of [`activity_log::record`] when the entry is
    /// refused; the caller then drops `txn`, which rolls everything back.
    pub async fn regenerate_recovery_codes(
        &self,
        txn: &DatabaseTransaction,
        key: &TotpEncryptionKey,
        code: &str,
        now_unix_secs: i64,
        recovery_code_hashes: &[String],
        request: RequestContext,
    ) -> ModelResult<RegenerateOutcome> {
        let Some(stored) = self.lock_unless_session_ended(txn).await? else {
            return Ok(RegenerateOutcome::SessionEnded);
        };
        if stored.totp_enabled_at.is_none() {
            return Ok(RegenerateOutcome::NotOn);
        }
        let Some(secret) = stored.readable_secret(key)? else {
            return Err(ModelError::wrap(StoredSecretError::Missing {
                account_id: stored.id,
            }));
        };
        let step = match totp::verify(&secret, code, stored.totp_last_step, now_unix_secs) {
            Ok(step) => step,
            Err(rejection) => return Ok(RegenerateOutcome::WrongCode(rejection)),
        };
        let columns = ActiveModel {
            totp_last_step: ActiveValue::Set(Some(step)),
            ..Default::default()
        };
        Entity::update_many()
            .set(columns)
            .filter(Column::Id.eq(stored.id))
            .exec(txn)
            .await?;
        user_recovery_codes::Model::replace_set(txn, stored.id, recovery_code_hashes).await?;
        activity_log::record(
            txn,
            Actor::User(stored.id),
            account_entry(Action::RecoveryCodesRegenerated, stored.id, request),
        )
        .await?;
        Ok(RegenerateOutcome::Regenerated)
    }

    /// Locks this account's row for the sign-in's TOTP step and decides the
    /// session that the step opens, before any second factor is checked:
    /// the stored row and the password rules' step, or the outcome that
    /// refuses the sign-in.
    ///
    /// - `txn`: the transaction of the step.
    /// - `password_checked`: the password step's instant, at which a
    ///   temporary password's expiry is judged ([`CodeInstants`]).
    ///
    /// [`CodeSignInOutcome::SessionEnded`] when the account is no longer in
    /// the state that the `mfa` token, or a script's password, was checked
    /// against, or two-factor is off, and
    /// [`CodeSignInOutcome::PasswordExpired`] when the temporary password had
    /// expired at `password_checked`: a sign-in that cannot complete tests no
    /// code.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when the query fails.
    async fn lock_pending_sign_in(
        &self,
        txn: &DatabaseTransaction,
        password_checked: DateTime<Utc>,
    ) -> ModelResult<Result<(Self, PasswordStep), CodeSignInOutcome>> {
        let Some(stored) = self.lock_unless_session_ended(txn).await? else {
            return Ok(Err(CodeSignInOutcome::SessionEnded));
        };
        // Turning two-factor off ends every session, so only a change
        // outside backend3 gets here; the password alone never signs in.
        if stored.totp_enabled_at.is_none() {
            return Ok(Err(CodeSignInOutcome::SessionEnded));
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
        Ok(match password_step(rules, password_checked) {
            Some(step) => Ok((stored, step)),
            None => Err(CodeSignInOutcome::PasswordExpired),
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

    /// Resets this account's two-factor sign-in on `txn` for an account
    /// manager, when its person lost both the device and the recovery codes
    /// (ADR 0006 §6, "Lost device and lost codes"): clears the secret,
    /// `totp_enabled_at` and `totp_last_step`, deletes every recovery code,
    /// ends every session ([`ActiveModel::revoke_sessions`], ADR 0006 §2) and
    /// writes `totp_reset` (ADR 0011 §5). The person signs in with the
    /// password alone afterwards, and can turn two-factor on again on the own
    /// account page.
    ///
    /// - `self`: the account, from [`Model::lock_live_by_id`] on `txn`, so
    ///   that the check of two-factor here and the guard that the caller
    ///   asked judged the row that is written.
    /// - `txn`: the transaction of the reset, which the caller commits after
    ///   [`ResetOutcome::Reset`] and rolls back otherwise.
    /// - `actor`: the account manager who resets it, the entry's actor. The
    ///   caller has asked `crate::domain::authz::check_two_factor_reset`
    ///   whether they may.
    /// - `request`: the request id and the manager's client address, for the
    ///   entry.
    ///
    /// Two-factor that is off is not reset, [`ResetOutcome::NotOn`]: a set-up
    /// that no code has confirmed yet signs nobody in, and the person's next
    /// set-up replaces its secret. No code is asked and no secret is
    /// decrypted, so the reset also clears a stored secret that does not
    /// decrypt any more (a changed key), which would otherwise lock the
    /// person out. An account event: no revision, and `updated_at` and
    /// `updated_by` stay (ADR 0011 §4).
    ///
    /// # Errors
    ///
    /// The errors of [`ActiveModel::revoke_sessions`], [`ModelError::DbErr`]
    /// when the codes cannot be deleted, and the error of
    /// [`activity_log::record`] when the entry is refused; the caller then
    /// drops `txn`, which rolls everything back.
    pub async fn reset_two_factor(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request: RequestContext,
    ) -> ModelResult<ResetOutcome> {
        if self.totp_enabled_at.is_none() {
            return Ok(ResetOutcome::NotOn);
        }
        let user = clear_two_factor(txn, self).await?;
        activity_log::record(
            txn,
            actor,
            account_entry(Action::TotpReset, user.id, request),
        )
        .await?;
        Ok(ResetOutcome::Reset(Box::new(user)))
    }
}

/// The step of `code` when it confirms a set-up of `secret` at
/// `now_unix_secs`, or its rejection: the one check of a set-up's code, for
/// [`Model::enable_two_factor`] and [`Model::check_setup_code`] alike.
///
/// - `secret`: the started set-up's secret.
/// - `code`: the typed code.
/// - `now_unix_secs`: the instant of the check.
///
/// A set-up's code is the first code of its secret: no step is used yet, so
/// the row's `totp_last_step` does not take part (`crate::domain::totp`).
fn setup_code_step(
    secret: &TotpSecret,
    code: &str,
    now_unix_secs: i64,
) -> Result<i64, CodeRejection> {
    totp::verify(secret, code, None, now_unix_secs)
}

/// Turns two-factor sign-in off for the locked account `stored` on `txn`:
/// clears the secret, `totp_enabled_at` and `totp_last_step`, deletes every
/// recovery code, ends every session and writes `totp_disabled` (ADR 0006 §2,
/// §6, §7; ADR 0011 §5). The common end of [`Model::disable_two_factor`] and
/// [`Model::disable_two_factor_with_recovery_code`], once the second factor
/// was proved.
///
/// - `txn`: the transaction of the change.
/// - `stored`: the account's row, locked on `txn`, with two-factor on.
/// - `request`: the request id and the client address, for the entry.
///
/// # Errors
///
/// The errors of [`clear_two_factor`], and the error of
/// [`activity_log::record`] when the entry is refused.
async fn turn_off(
    txn: &DatabaseTransaction,
    stored: Model,
    request: RequestContext,
) -> ModelResult<DisableOutcome> {
    let user = clear_two_factor(txn, stored).await?;
    activity_log::record(
        txn,
        Actor::User(user.id),
        account_entry(Action::TotpDisabled, user.id, request),
    )
    .await?;
    Ok(DisableOutcome::Disabled(Box::new(user)))
}

/// Clears the two-factor sign-in of the locked account `stored` on `txn`:
/// deletes every recovery code, clears the secret, `totp_enabled_at` and
/// `totp_last_step`, and ends every session in the same `UPDATE`
/// ([`ActiveModel::revoke_sessions`], ADR 0006 §2), then returns the account
/// as stored afterwards. What the own turn-off ([`turn_off`]) and the account
/// manager's reset ([`Model::reset_two_factor`]) share; each writes its own
/// entry.
///
/// - `txn`: the transaction of the change.
/// - `stored`: the account's row, locked on `txn`, with two-factor on.
///
/// The codes go with the secret: a code of a set-up that is over would
/// otherwise still be open if two-factor were turned on again, and the
/// set-up shows a new set (ADR 0006 §6).
///
/// # Errors
///
/// The errors of [`ActiveModel::revoke_sessions`], and
/// [`ModelError::DbErr`] when the codes cannot be deleted.
async fn clear_two_factor(txn: &DatabaseTransaction, stored: Model) -> ModelResult<Model> {
    user_recovery_codes::Model::delete_all(txn, stored.id).await?;
    let mut account = stored.into_active_model();
    account.totp_secret_encrypted = ActiveValue::Set(None);
    account.totp_enabled_at = ActiveValue::Set(None);
    account.totp_last_step = ActiveValue::Set(None);
    account.revoke_sessions(txn).await
}

/// Writes the `recovery_code_used` entry of the account `account_id` on
/// `txn`, once its code is marked as used (ADR 0006 §6: "Each use is marked
/// and logged"; ADR 0011 §5).
///
/// - `txn`: the transaction that marked the code.
/// - `account_id`: the account, the entry's record and its actor.
/// - `request`: the request id and the client address.
///
/// # Errors
///
/// The error of [`activity_log::record`] when the entry is refused.
async fn record_recovery_code_use(
    txn: &DatabaseTransaction,
    account_id: i64,
    request: RequestContext,
) -> ModelResult<()> {
    activity_log::record(
        txn,
        Actor::User(account_id),
        account_entry(Action::RecoveryCodeUsed, account_id, request),
    )
    .await?;
    Ok(())
}

impl ActiveModel {
    /// Records on `txn` a script's sign-in that sends the TOTP code with the
    /// password (ADR 0006 §3): the password step, as
    /// [`ActiveModel::record_password_step`] records the browser's, then the
    /// code, as [`Model::sign_in_with_code`] checks it at the browser's TOTP
    /// step, on the same row and transaction.
    ///
    /// - `self`: the active model of the sign-in whose password was right
    ///   (an [`super::AcceptedSignIn`]'s, which holds the rehash of a legacy
    ///   password), so that every write matches only the account as the
    ///   password check saw it.
    /// - `txn`: the transaction of the sign-in, on which the caller has reset
    ///   the sign-in throttle: a right code completes the sign-in. The caller
    ///   commits it after [`CodeSignInOutcome::SignedIn`] and rolls it back
    ///   otherwise, which drops the password step's writes too, the rehash
    ///   included.
    /// - `step`: what the password rules decided for the right password
    ///   ([`password_step`]), with the password at hand. The password step
    ///   stores it, and the code's check reads it back from the locked row,
    ///   as at the browser's TOTP step.
    /// - `key`: the derived key of `settings.admin_auth.totp_encryption_key`
    ///   (ADR 0008 rule 2).
    /// - `code`: the typed code, read by
    ///   [`crate::domain::totp_enrolment::optional_typed_code`].
    /// - `now`: the attempt's instant from the app clock. The password and
    ///   the code came together, so both are judged at it.
    /// - `request`: the request id and the client address, for the `login`
    ///   entry.
    ///
    /// The code is checked against the locked row's `totp_last_step` and its
    /// step stored there, so a code that has signed in at either sign-in, or
    /// an earlier one, never signs in again (ADR 0006 §6, "Replay"). A right
    /// code opens the session that the password rules of the locked row
    /// name: the full one, with `last_login_at` and the `login` entry, or the
    /// forced password change, with neither (the caller answers a script
    /// `403` for that one). Either way the code's step is stored, as at the
    /// browser's TOTP step. That session is `step` unless the rules changed
    /// outside backend3 after the password check (the `UPDATE` compares the
    /// session state, not a temporary password's expiry), so the `step` of
    /// the returned [`CodeSignInOutcome::SignedIn`] is the one to trust: a
    /// caller that built its answer from `step` refuses the sign-in when the
    /// two differ.
    ///
    /// Returns [`CodeSignInOutcome::SessionEnded`], with nothing written,
    /// when the account changed since its password was checked: its
    /// sessions ended, it was deactivated or trashed, or two-factor sign-in
    /// was turned off. So it does, with no code checked, when the password
    /// is the account's temporary one and its issuer could not issue it now:
    /// the password step asks that on the locked row
    /// ([`ActiveModel::record_password_step`], ADR 0070 §2), and the password
    /// comes before the code (ADR 0072 §1), so a right code stays unused.
    ///
    /// It checks the app's code only. A recovery code is taken in its place
    /// only at the browser's TOTP step
    /// ([`Model::sign_in_with_recovery_code`]), never with a script's
    /// password (ADR 0006 §3), so this never returns
    /// [`CodeSignInOutcome::WrongRecoveryCode`].
    ///
    /// # Errors
    ///
    /// Those of [`ActiveModel::record_password_step`] and of
    /// [`Model::sign_in_with_code`]; the caller then drops `txn`, which rolls
    /// everything back.
    pub async fn record_sign_in_with_code(
        self,
        txn: &DatabaseTransaction,
        step: PasswordStep,
        key: &TotpEncryptionKey,
        code: &str,
        now: DateTime<Utc>,
        request: RequestContext,
    ) -> ModelResult<CodeSignInOutcome> {
        // Its `UPDATE` matches only the account as the password check saw
        // it, and locks the row for the code's check below. On that row it
        // also asks a temporary password's issuer again (ADR 0070 §2),
        // before any code is checked.
        let Some(checked) = self.record_password_step(txn, step).await? else {
            return Ok(CodeSignInOutcome::SessionEnded);
        };
        let instants = CodeInstants {
            now,
            password_checked: now,
        };
        checked
            .sign_in_with_code(txn, key, code, instants, request)
            .await
    }
}
