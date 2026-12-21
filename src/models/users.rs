//! The admin accounts (ADR 0006): finders, password hashing and the stored
//! TOTP secret on top of the generated `users` entity.
//!
//! The TOTP secret is encrypted with the account's `id` as associated data
//! ([`crate::domain::totp_secret`]); [`Model::totp_secret`] decrypts it with
//! the key the caller passes in, and the code check itself is
//! [`crate::domain::totp`].
//!
//! Passwords are hashed and verified through `loco_rs::hash`, which uses
//! Argon2id with the argon2 crate's default parameters (ADR 0006 §4). The
//! one exception is the legacy bcrypt hash that the importer copies from
//! Laravel (`$2y$10$...`, ADR 0017): loco-rs has no bcrypt verifier, so
//! [`check_stored_password`] verifies it with the `bcrypt` crate, and a
//! sign-in that it lets in stores an Argon2id hash of the same password in
//! its place, on the sign-in's own `UPDATE` ([`AcceptedSignIn`],
//! [`ActiveModel::record_sign_in`],
//! [`ActiveModel::require_password_change`]). The pure decision of which
//! verifier a stored value needs is [`crate::domain::password_hash`]; this
//! module performs the verification.
//!
//! The functions that hash ([`hash_password`], [`check_stored_password`] and
//! the others) block their thread for tens of milliseconds. Async code calls
//! them only inside [`PasswordHashing::run`], which keeps them off the
//! request threads and limits how many run at once.
//!
//! Every failed check costs one bcrypt and one Argon2id verification,
//! whatever made it fail: a wrong password for either kind of hash, an
//! account without a password or with a value that cannot be verified, an
//! account that may not sign in, an e-mail address that matches no account.
//! The stored hash pays for its own kind, and the constants
//! [`DUMMY_BCRYPT_HASH`] and [`DUMMY_PASSWORD_HASH`] for the kinds that
//! nothing stored paid for, so the time of a failure does not tell which of
//! these it was (ADR 0006 §4, "Same answer for every failure"; ADR 0023 §3;
//! "Equalise: every failure pays one bcrypt and one Argon2id check",
//! research: DECISIONS R39 (D171)). A stored value is verified with its own
//! parameters: backend3 stores no Argon2id value other than `hash_password`
//! output, and every imported bcrypt hash has cost 10. A sign-in that is
//! accepted computes one hash of each kind too ([`Model::authenticate`] says
//! why).
//!
//! Account events (sign-in, rehash, `token_version` and the two-factor
//! columns) are not content updates: they write no revision and leave
//! `updated_at` and `updated_by` alone (ADR 0011 §4). That is why the
//! `before_save` hook below does not stamp `updated_at` the way Loco's
//! generated model does; the content write paths set it explicitly: the user
//! editor's create and edit ([`Model::create`], [`ActiveModel::edit`]) and the
//! own account's name and e-mail address ([`Model::edit_own_account`]). Each
//! writes the revision of the account ([`UserRevision`]) and its entry, which
//! has no label, in one transaction. Their history reads an account through
//! [`Trashable`].
//!
//! An account's roles and extra grants are content too (ADR 0011 §4): the
//! user editor's edit replaces them, and writes `roles_changed` and
//! `grants_changed` beside its `update` entry. Who may change them is
//! `crate::domain::authz::check_grant_change`; [`Model::is_last_admin`]
//! answers the one guard that the stored accounts decide.
//!
//! Whether an account is `active` is content as well: a snapshot has it, and
//! ADR 0011 §4 does not list it among the account events. So
//! [`Model::set_active`] saves it as the edit saves the other fields, with a
//! revision, the audit columns and the `update` entry, and writes
//! `user_deactivated` or `user_activated` beside that entry.
//!
//! The trash ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`]) is
//! the one of every entity (`super::trash`, ADR 0011 §3), with what the
//! accounts add to it (ADR 0006 §7): a delete also deactivates the account
//! and ends its sessions, in the same `UPDATE`, and a restore makes it as
//! active as its latest revision says it was before. Neither writes a
//! revision. An anonymised account keeps its `deleted_at` but is never in the
//! trash ([`Trashable::trash_condition`]), so it is neither listed there nor
//! restored.
//!
//! An account's permanent delete is its anonymisation
//! ([`ActiveModel::anonymise`] in `users/anonymise.rs`, ADR 0011 §6): the row
//! stays, with its id and the name „Törölt felhasználó #<id>”, and loses its
//! address, its credentials, its roles and grants and its own revisions, and
//! its own sign-in and account entries lose their client address. It never
//! goes through `super::trash::purge`, which deletes the row.
//!
//! An action's entry never takes the place of the save's own: ADR 0011 §5
//! names the actions without saying so, and the maintainer's answer keeps
//! both, about the same revision and with the same request id, so that the
//! log's filter by an action finds every one of them and its filter by
//! `update` every change ("Yes, two entries", research: DECISIONS R49
//! (D210)). The edit and the state change both write the save's revision and
//! entry first, then each action's entry about that revision.
//!
//! Revocation is [`ActiveModel::revoke_sessions`]: it increments
//! `token_version` in one `UPDATE`, which ends every session of the account
//! on its next request (ADR 0006 §2). Logout ([`ActiveModel::log_out`]) uses
//! it, the own password change ([`Model::change_password`]), the issue and
//! the use of a reset link ([`ActiveModel::issue_reset_link`],
//! [`Model::redeem_reset_link`]), the issue of a temporary password
//! ([`ActiveModel::issue_temporary_password`]), the deactivation, the delete
//! ([`ActiveModel::move_to_trash`], in its own statement) and turning
//! two-factor sign-in on or off ([`Model::enable_two_factor`],
//! [`Model::disable_two_factor`] in `users/two_factor.rs`) too, and so will the
//! other events of that section.
//!
//! Sign-in ([`Model::authenticate`]) and the session token
//! ([`Model::generate_session_token`]) live here too, with the activity
//! entries that the sign-in and the logout write (ADR 0011 §5): a completed
//! sign-in sets `last_login_at`, replaces a legacy bcrypt hash, and writes
//! `login` ([`ActiveModel::record_sign_in`]). One that goes on to the forced
//! password change ([`ActiveModel::require_password_change`]) is complete
//! only with the new password. One of an account with two-factor sign-in on
//! records its password step ([`ActiveModel::record_password_step`]) and is
//! complete only with the code ([`Model::sign_in_with_code`] in
//! `users/two_factor.rs`). The rehash writes no entry of its own, because
//! ADR 0011 §5 has no such action and the `login` entry already records the
//! sign-in that made it. Every failed sign-in counts on
//! the sign-in throttle, and one of a known account writes `login_failed`
//! with it, and `account_locked` when it locks the account
//! ([`record_failed_sign_in`]); a logout writes `logout`
//! ([`ActiveModel::log_out`]), and the own password change
//! `password_changed` ([`Model::change_password`]). A reset link issued for an
//! account writes `reset_link_issued` ([`ActiveModel::issue_reset_link`]), with
//! the issuer as its actor, and its use `password_changed`
//! ([`Model::redeem_reset_link`]), with the account. A temporary password
//! issued for an account writes `temporary_password_issued`
//! ([`ActiveModel::issue_temporary_password`]), with the issuer as its actor,
//! or the system. Each entry is about the account (`entity` `users/<id>`,
//! never a label: ADR 0011 §5 keeps names of people out of the log) and holds
//! the request id and the client address of the request ([`RequestContext`]),
//! but for the system's, which has no request. The entries of a completed
//! sign-in, a logout and a password change record a change of the account and
//! are written on its transaction; a
//! failed sign-in changes nothing but its throttle counters, and its entries
//! commit with them, on a transaction of their own (ADR 0011 §5). The
//! [`Authenticable`] impl lets Loco's `JWTWithUser` extractor load the
//! account a token names, and [`Model::session_state`] hands the admin session check
//! (`open_session` in `controllers::admin::session`, which the admin route
//! table's guard calls) the columns that decide whether the session still
//! holds (ADR 0006 §1). [`Model::grants`] reads the roles and extra grants
//! that the account holds, which that check loads on every request
//! (ADR 0007 §5, "Fresh data").
//! [`Model::seed_account`] creates the invented account of the development,
//! test and E2E seed (`crate::domain::seed`) with its roles.
//!
//! **A credential's issuer at its use.** Both credentials that an
//! `edit users` holder issues for another account name their issuer: a reset
//! link in `password_reset_tokens.issued_by`, a temporary password in the
//! account's own `temp_password_issued_by`, which the issue sets and every
//! write that ends the temporary password clears with its expiry (the own
//! password change and the use of a reset link; the CHECK
//! `users_temp_password_issuer_pending` holds the code to it). The use of
//! either asks the issue's rule again, on the account's locked row, with the
//! grants and the states that both accounts have then
//! (`Model::issued_credential_stands`, ADR 0062 §2, ADR 0070 §2): the
//! redemption of a link, and the password step of a sign-in with a
//! temporary password ([`ActiveModel::require_password_change`],
//! [`ActiveModel::record_password_step`]), which a refusal turns into a
//! failed sign-in, counted like a wrong password. Issuing a temporary
//! password, like using a link, also ends the lock that failed sign-ins put
//! on the account's e-mail address (ADR 0066 §3, ADR 0070 §3).
//!
//! The sign-in lock that failed sign-ins put on an account's address, and its
//! end by an account manager, „Zárolás feloldása”, are [`Model::sign_in_lock`]
//! and [`Model::clear_sign_in_lock`] (`users/sign_in_lock.rs`, ADR 0006 §5,
//! ADR 0023 §3): an account event, with its `account_unlocked` entry and
//! nothing else.
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`), so a [`Model`] can be neither a response nor a request
//! body: accounts go out only through allow-listed DTOs, without the password
//! hash or the TOTP secret (ADR 0005, ADR 0011 §4). It still derives `Debug`,
//! which Sea-ORM requires, so a `Model` is never logged with `?`, which would
//! print both.

use chrono::{DateTime, Utc};
use loco_rs::{auth::jwt::JWT, hash, prelude::*};
use sea_orm::{
    DatabaseTransaction, DbBackend, FromQueryResult, Statement,
    sea_query::{Func, LockType},
};

pub use super::_entities::users::{self, ActiveModel, Column, Entity, Model};
use super::{
    activity_log::{self, EntityRef, Entry, RequestContext},
    login_throttle,
    password_hashing::{Busy, PasswordHashing},
    password_reset_tokens,
    revisions::{self, Save},
    roles,
    stale_save::{self, BasedOn, Versioned},
    trash::{self, Deletion, Trashable},
    unique_index, user_permissions, user_recovery_codes, user_roles,
};
use crate::domain::{
    activity::{Action, Actor},
    authz::{AccountGrants, Role, credential_still_stands},
    email_address,
    password_hash::{
        self, DUMMY_BCRYPT_HASH, DUMMY_PASSWORD_HASH, PasswordHashKind, legacy_password_must_change,
    },
    password_rule::is_same_password,
    password_step::{PasswordState, PasswordStep, password_step},
    recovery_codes::{self, RecoveryCode},
    revision::Reason,
    seed::SeedAccount,
    session::{AUTH_TIME_CLAIM, AccountState, SCOPE_CLAIM, SessionScope, TOKEN_VERSION_CLAIM},
    throttle::{CountedFailure, Locked, ThrottleKey},
    totp::TotpSecret,
    totp_secret::{self, DecryptError, TotpEncryptionKey},
    users::{OwnAccountInput, UserInput, UserRevision},
};
use crate::settings::LoginThrottleSettings;

mod anonymise;
mod sign_in_lock;
mod two_factor;

pub use two_factor::{
    CodeInstants, CodeSignInOutcome, DisableOutcome, EnableOutcome, RegenerateOutcome,
    ResetOutcome, SetUpCheck, StartOutcome, StoredSecretError,
};

/// The roles and the extra grants of the account `$1`, in one statement:
/// each row carries either a `user_roles.role_id` or a
/// `user_permissions.permission`, never both.
///
/// One statement on purpose: PostgreSQL gives a statement one snapshot, so
/// the two lists always come from the same committed state. Two separate
/// queries could read the roles from before a concurrent role change and the
/// grants from after it, a mixture that neither state held, which a guard
/// such as "grant only what you hold" (ADR 0007 §6) must never see. The
/// primary keys' indexes, whose leading column is `user_id`, serve both
/// halves.
const GRANTS_QUERY: &str = "SELECT role_id, NULL::text AS permission FROM user_roles \
                            WHERE user_id = $1 \
                            UNION ALL \
                            SELECT NULL::bigint AS role_id, permission FROM user_permissions \
                            WHERE user_id = $1";

/// A row of [`GRANTS_QUERY`]: a role id or a permission identifier.
#[derive(Debug, FromQueryResult)]
struct StoredGrant {
    /// A `user_roles.role_id`, or `None` on a grant's row.
    role_id: Option<i64>,
    /// A `user_permissions.permission`, or `None` on a role's row.
    permission: Option<String>,
}

/// The resource name of an account, the `entity_type` of the activity
/// entries about one (ADR 0011 §4, §5).
pub const ENTITY_TYPE: &str = "users";

/// The unique index on `lower(email)` over every account, trashed ones
/// included (ADR 0011 §3).
pub const EMAIL_INDEX: &str = "users_lower_email_key";

/// `lower(email) = lower($1)`: the e-mail comparison of sign-in, written as
/// the expression of the unique index `users_lower_email_key`.
///
/// - `email`: the address to compare with, bound as a parameter.
///
/// sea-query's `ExprTrait` is imported only inside this function: it is
/// implemented for every value that converts into an expression, and in a
/// wider scope its `eq` would compete with `ColumnTrait::eq` and with
/// `PartialEq::eq` (the warning in loco-rs 1.4.0's `prelude.rs`).
fn lower_email_equals(email: &str) -> Expr {
    use sea_orm::sea_query::ExprTrait as _;
    Func::lower(Expr::col(Column::Email)).eq(Func::lower(email))
}

/// `token_version + 1`: the new value of a revocation, computed by
/// PostgreSQL from the stored value ([`ActiveModel::revoke_sessions`]).
///
/// `ExprTrait` is imported here only, for the reason
/// [`lower_email_equals`] gives.
fn token_version_plus_one() -> Expr {
    use sea_orm::sea_query::ExprTrait as _;
    Expr::col(Column::TokenVersion).add(1)
}

/// `GREATEST(last_login_at, CURRENT_TIMESTAMP)`: the new value of
/// `last_login_at` on a sign-in ([`ActiveModel::record_sign_in`] says why it
/// never moves back). PostgreSQL's `GREATEST` ignores a NULL, so an account
/// that never signed in gets the transaction's start.
fn latest_login_at() -> Expr {
    Func::greatest([Expr::col(Column::LastLoginAt), Expr::current_timestamp()]).into()
}

/// Every update of an account states the version that it is based on (ADR 0064).
impl Versioned for Entity {
    fn live_rows() -> sea_orm::Select<Self> {
        Model::find_live()
    }

    fn id_column() -> Column {
        Column::Id
    }

    fn updated_at_column() -> Column {
        Column::UpdatedAt
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    /// Gives a new account its public id.
    ///
    /// - `_db`: unused; the hook needs no query.
    /// - `insert`: whether this save inserts the row.
    ///
    /// On insert, a `pid` that the caller left unset becomes a random UUID
    /// v4, as in Loco's starter, so every account has the JWT claim key of
    /// ADR 0006 §1. A `pid` the caller set is kept.
    ///
    /// Unlike Loco's generated hook, this one never touches `updated_at`: an
    /// account event must leave it unchanged (ADR 0011 §4), and only the
    /// caller knows whether a save is one.
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert && this.pid.is_not_set() {
            // `Uuid` is the uuid crate's type, which loco-rs builds with its
            // `v4` feature.
            this.pid = ActiveValue::Set(Uuid::new_v4());
        }
        Ok(this)
    }
}

/// Hashes a new password for `users.password_hash`: an Argon2id PHC string
/// with the argon2 crate's default parameters and a fresh random salt
/// (ADR 0006 §4).
///
/// - `password`: the plain-text password. The caller applies the password
///   rule of ADR 0006 §6 (12 to 128 characters) before hashing; this function
///   hashes whatever it is given.
///
/// It blocks: async code calls it inside [`PasswordHashing::run`].
///
/// # Errors
///
/// Returns [`ModelError::Any`] when the hasher fails, which with the default
/// parameters only happens if the system random number generator fails.
pub fn hash_password(password: &str) -> ModelResult<String> {
    hash::hash_password(password).map_err(ModelError::wrap)
}

/// What [`check_stored_password`] found for a password and a stored hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PasswordCheck {
    /// The password matches the stored Argon2id hash.
    Matches,
    /// The password matches the stored legacy bcrypt hash (`$2y$`, `$2a$`
    /// or `$2b$`). A sign-in that this lets in replaces the hash with an
    /// Argon2id hash of the same password (ADR 0006 §4).
    MatchesLegacy,
    /// The password matches nothing that is stored: it is wrong, the
    /// account has no password, or the stored value is not a hash that
    /// backend3 verifies.
    Fails,
}

impl PasswordCheck {
    /// Whether the password matched, whatever kind of hash it matched.
    #[must_use]
    pub fn matched(self) -> bool {
        self != Self::Fails
    }
}

/// Checks `password` against the stored hash `stored`, with the verifier
/// that the hash's kind needs ([`password_hash::classify`]).
///
/// - `stored`: the account's `users.password_hash`, or `None` for an account
///   that has no password (pending, or anonymised).
/// - `password`: the plain-text password to check.
///
/// - An Argon2id hash is verified with `loco_rs::hash` and the parameters
///   it carries: [`PasswordCheck::Matches`] or [`PasswordCheck::Fails`].
/// - A legacy bcrypt hash is verified with the `bcrypt` crate and the cost
///   it carries: [`PasswordCheck::MatchesLegacy`] or
///   [`PasswordCheck::Fails`]. bcrypt reads at most the first 72 bytes of a
///   password, and the crate's `verify` truncates a longer one there, as
///   Laravel's `password_verify` did when the hash was made, so a legacy
///   password longer than 72 bytes still verifies (ADR 0006 §4: the people
///   who sign in today keep their password).
///
/// [`PasswordCheck::Fails`] always costs one bcrypt and one Argon2id
/// verification (research: DECISIONS R39 (D171)): after a wrong password the
/// dummy hash of the other kind is verified too, and where nothing stored
/// can be verified, both dummies are:
///
/// - `None`;
/// - a value of an unknown kind, including the other Argon2 variants, which
///   the Argon2 verifier would otherwise accept;
/// - a value with a bcrypt prefix that the bcrypt crate cannot read (a cost
///   outside 4 to 31, a salt or hash of the wrong length or alphabet).
///
/// A malformed `$argon2id$` value never matches either, but it fails with the
/// bcrypt work only, because only the verifier parses the PHC string. Nothing
/// stores one: the only Argon2id values backend3 writes are
/// [`hash_password`] output.
///
/// It writes nothing: the sign-in stores the rehash of a legacy password
/// ([`Model::authenticate`], [`ActiveModel::record_sign_in`]).
///
/// It blocks: async code calls it inside [`PasswordHashing::run`].
#[must_use]
pub fn check_stored_password(stored: Option<&str>, password: &str) -> PasswordCheck {
    let Some(stored) = stored else {
        verify_both_dummies(password);
        return PasswordCheck::Fails;
    };
    match password_hash::classify(stored) {
        PasswordHashKind::Argon2id => {
            if hash::verify_password(password, stored) {
                return PasswordCheck::Matches;
            }
            verify_dummy_legacy_password(password);
        }
        PasswordHashKind::Bcrypt => match bcrypt::verify(password, stored) {
            Ok(true) => return PasswordCheck::MatchesLegacy,
            Ok(false) => verify_dummy_password(password),
            // The crate refuses the value before any bcrypt work.
            Err(_) => verify_both_dummies(password),
        },
        PasswordHashKind::Unknown => verify_both_dummies(password),
    }
    PasswordCheck::Fails
}

/// Whether `password` matches the stored hash `stored`, an Argon2id hash or
/// a legacy bcrypt one: [`check_stored_password`] without the kind, with the
/// same cost on every failure.
///
/// - `stored`: the account's `users.password_hash`, or `None` for an account
///   that has no password (pending, or anonymised).
/// - `password`: the plain-text password to check.
///
/// It blocks: async code calls it inside [`PasswordHashing::run`].
#[must_use]
pub fn verify_stored_password(stored: Option<&str>, password: &str) -> bool {
    check_stored_password(stored, password).matched()
}

/// Why [`ActiveModel::revoke_sessions`] refused an account before it wrote
/// anything. Both are programming errors of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RevokeSessionsError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "revoke_sessions needs the account's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
    /// The caller set `token_version` itself.
    #[error(
        "revoke_sessions increments token_version itself; leave it unset on the active model \
         (ADR 0006 §2)"
    )]
    TokenVersionSet,
}

/// Why [`ActiveModel::record_sign_in`] or
/// [`ActiveModel::require_password_change`] refused an account before it wrote
/// anything. Both are programming errors of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RecordSignInError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "record_sign_in needs the account's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
    /// The caller set `last_login_at` itself.
    #[error(
        "record_sign_in sets last_login_at itself, from PostgreSQL's clock; leave it unset on \
         the active model (ADR 0006 §4; recipe 7 step 6 of the project skill)"
    )]
    LastLoginAtSet,
    /// The active model does not hold the stored `token_version` unchanged,
    /// so the write cannot check that the session it records still holds.
    #[error(
        "record_sign_in matches the token_version that the new session token carries: build the \
         active model from the row the sign-in checked (`into_active_model`) and leave \
         token_version unchanged (ADR 0006 §2)"
    )]
    TokenVersionNotStored,
}

/// What [`Model::authenticate`] found for a password sign-in, the browser's
/// (`/auth/login`) or a script's (`/auth/token`) (ADR 0006 §3, §4).
///
/// Both sign-ins answer [`SignInOutcome::Refused`] and
/// [`SignInOutcome::UnknownAccount`] with the same `401`; the two differ only
/// in what the activity log records (ADR 0011 §5, ADR 0050): a failed sign-in
/// of a known account writes `login_failed`, with `account_locked` when it
/// locks the account, and one that names no known account writes nothing
/// (research: DECISIONS R9 (D09), "Known accounts only"; R32 (D149)).
// `Debug` prints the account's password hash in `Accepted`, as `Model`'s
// own does: for test assertions only, never for logging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInOutcome {
    /// The password is right and the account may start a full `admin`
    /// session. Boxed: a whole account row is some 300 bytes, and the other
    /// outcomes are an id or nothing (clippy's `large_enum_variant`).
    Accepted(Box<AcceptedSignIn>),
    /// The password is right, but the account must set a new one before it
    /// may start a full session ([`password_step`]): the browser gets a
    /// `password_change` session, a script none (ADR 0006 §3, §4).
    MustChangePassword(Box<AcceptedSignIn>),
    /// The password is right and the account has two-factor sign-in on: the
    /// TOTP step comes next, and only it opens a session (ADR 0006 §4,
    /// "Order of steps"). The browser gets an `mfa` token, and the password
    /// step is recorded without completing the sign-in
    /// ([`ActiveModel::record_password_step`]). A script's sign-in checks the
    /// code that came with the password when it records the sign-in
    /// ([`ActiveModel::record_sign_in_with_code`]), and refuses one without
    /// a code like a wrong password (ADR 0006 §3).
    TwoFactorDue {
        /// The sign-in whose password was right. Boxed, as in
        /// [`SignInOutcome::Accepted`].
        sign_in: Box<AcceptedSignIn>,
        /// What the password rules decided, which the TOTP step applies
        /// once the code is right: the full session or the forced password
        /// change first.
        step: PasswordStep,
    },
    /// A live account has the address, but the sign-in failed: the password
    /// is wrong, the account has none yet, it is inactive, or its temporary
    /// password has expired.
    Refused {
        /// The account's id, for its activity entries
        /// ([`record_failed_sign_in`]).
        account_id: i64,
    },
    /// No account that the sign-in can find has the address: no account at
    /// all, one that is in the trash or anonymised, or an address that no
    /// account can hold ([`Model::find_live_by_email`]). The address is
    /// never recorded: a mistyped address is personal data that the
    /// append-only log could never drop again.
    UnknownAccount,
    /// The password was not checked, because the server was hashing as many
    /// as it may. No sign-in failed, so nothing is counted or recorded, and
    /// the answer is the same `503` with and without an account.
    Busy(Busy),
}

impl SignInOutcome {
    /// The account that may start a full session, if the sign-in is
    /// complete.
    #[must_use]
    pub fn accepted(self) -> Option<Model> {
        match self {
            Self::Accepted(sign_in) => Some(sign_in.user),
            Self::MustChangePassword(_)
            | Self::TwoFactorDue { .. }
            | Self::Refused { .. }
            | Self::UnknownAccount
            | Self::Busy(_) => None,
        }
    }
}

/// A sign-in whose password [`Model::authenticate`] found right: the account
/// as the sign-in checked it, and the new hash that replaces a legacy one.
// `Debug` prints both hashes, as `Model`'s own does: for test assertions
// only, never for logging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedSignIn {
    /// The account, as read and checked by the sign-in. Its
    /// `token_version` is the `tv` of the token that the sign-in issues.
    pub user: Model,
    /// For an account that still had its legacy bcrypt hash, the Argon2id
    /// hash of the password that matched it ([`hash_password`], a fresh
    /// salt), which the sign-in stores in its place (ADR 0006 §4); `None`
    /// for an account that already has an Argon2id hash.
    pub rehashed_password: Option<String>,
}

impl IntoActiveModel<ActiveModel> for AcceptedSignIn {
    /// The active model that [`ActiveModel::record_sign_in`],
    /// [`ActiveModel::require_password_change`],
    /// [`ActiveModel::record_password_step`] and
    /// [`ActiveModel::record_sign_in_with_code`] take for this sign-in: the
    /// checked account, every column unchanged but `password_hash`, which
    /// holds the rehash of a legacy password.
    ///
    /// Each writes the rehash in its one `UPDATE`, which matches
    /// the row only while it still has the `token_version` that the sign-in
    /// checked. A password that an `edit users` holder replaced in the
    /// meantime ended every session, and so moved the version (ADR 0006 §2):
    /// such a sign-in writes nothing and fails, and the new password is never
    /// overwritten with the old one's rehash.
    fn into_active_model(self) -> ActiveModel {
        let mut active = self.user.into_active_model();
        if let Some(rehashed) = self.rehashed_password {
            active.password_hash = ActiveValue::Set(Some(rehashed));
        }
        active
    }
}

/// What [`Model::check_password_change`] found for an own password change
/// (ADR 0006 §6).
// `Debug` prints the new hash: for test assertions only, never for logging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordChangeCheck {
    /// The current password is right, and the new one may replace it.
    Accepted {
        /// The new password's Argon2id hash, for [`Model::change_password`].
        password_hash: String,
    },
    /// The current password is wrong, whatever the new one is.
    WrongCurrent,
    /// The current password is right, and the new one is the same again,
    /// which a forced change refuses (ADR 0061 §1).
    Unchanged,
}

/// The activity entry of the account event `action` about the account
/// `account_id`, written for `request` (ADR 0011 §5).
///
/// - `action`: the account action; [`activity_log::record`] refuses the
///   address on any other.
/// - `account_id`: the account the event is about, the entry's record.
/// - `request`: the request id and the client address.
///
/// The entry names the account as its record (`users/<id>`) and carries no
/// label: an account is a person, and the log keeps only the id
/// (ADR 0011 §5).
fn account_entry(action: Action, account_id: i64, request: RequestContext) -> Entry {
    Entry {
        entity: Some(EntityRef::record(ENTITY_TYPE, account_id)),
        request_id: request.request_id,
        ip: request.ip,
        ..Entry::new(action)
    }
}

/// The record of the entries that [`record_failed_sign_in`] rolls back when
/// no account has the address. Account ids start at 1.
const NO_ACCOUNT_ID: i64 = 0;

/// Records a failed sign-in: counts it on the sign-in throttle and, for a
/// known account, writes a `login_failed` entry about the account, and an
/// `account_locked` one when this failure locks it, on one transaction that
/// is committed before this returns (ADR 0023 §3, ADR 0011 §5, ADR 0050).
///
/// - `db`: the application's connection pool. Never the request's
///   transaction: a rollback of the request's other work must not take the
///   failure back. The type takes a pool only, so a transaction cannot be
///   passed by mistake.
/// - `throttle`: `settings.login_throttle`.
/// - `now`: the instant that the attempt passed to
///   [`login_throttle::throttle_check`].
/// - `key`: the key that the attempt passed to it.
/// - `account_id`: the account the sign-in named, from
///   [`SignInOutcome::Refused`], or `None` for
///   [`SignInOutcome::UnknownAccount`], which leaves no entry (research:
///   DECISIONS R9 (D09)).
/// - `request`: the request id and the client address of the attempt, the
///   address that it passed to [`login_throttle::throttle_check`]. The
///   failure counts on that address too.
///
/// Returns what the failure did, once it is committed, for the metrics
/// (`LoginMetrics::failure` in `controllers::metrics::logins`). Returns
/// [`Locked`], with nothing written, when other attempts locked the key or
/// the client address while this one was being verified; the caller answers
/// `429 too_many_attempts` then ([`login_throttle`] says why).
///
/// **The lock's entry.** The failure that reaches the limit locks the
/// account, and so does every failure after a lock has ended, so each of
/// them writes `account_locked` after its `login_failed`. A client address
/// whose window is full locks no account and writes no entry (ADR 0050).
///
/// **A known and an unknown address do the same work**, so that the time of
/// the answer does not tell them apart (ADR 0023 §3; research: DECISIONS R32
/// (D150)). Both count the failure, insert each entry inside a savepoint and
/// commit once. The savepoint is released for a known account and rolled
/// back for an unknown address, which leaves no row. Its entries name account
/// 0, never the typed address.
///
/// ADR 0011 §5 writes the entry of a failed sign-in "on its own" because the
/// sign-in changes no data. The throttle counters are the failure's own
/// bookkeeping, not the request's other work, so the entries commit with
/// them.
///
/// The savepoints also keep a refused entry from undoing the count or the
/// other entry. The lost entry is logged as an error, with the account's id
/// and the request id, and the failure is answered as usual: a different
/// answer would tell which addresses belong to an account.
///
/// The actor is [`Actor::System`]: the caller has not signed in, so no
/// account is the one who acted, and the entry names the account it is
/// about as its record instead. The anonymisation of an account finds these
/// entries by their record (ADR 0011 §6, "`login_failed` entries for the
/// account", to which ADR 0050 adds the `account_locked` ones), beside the
/// entries whose actor the account is.
///
/// The own password change records a wrong current password with it too
/// (ADR 0023 §3), with the same entries and the system as their actor: whoever
/// guesses with a session is not known to be the account's owner. The
/// maintainer decided so, also for the own e-mail change and for turning
/// two-factor sign-in off (research: DECISIONS R43 (D192)), and turning it on
/// asks for the password the same way (ADR 0069).
///
/// The use of a reset link that cannot be used counts with it too, without an
/// account and so without an entry: it is no failed sign-in of the account.
///
/// A transaction does not compile:
///
/// ```compile_fail,E0308
/// # use backend3::domain::throttle::ThrottleKey;
/// # use backend3::models::{activity_log::RequestContext, users::record_failed_sign_in};
/// # use backend3::settings::LoginThrottleSettings;
/// # use chrono::{DateTime, Utc};
/// # use loco_rs::model::ModelResult;
/// # use sea_orm::DatabaseTransaction;
/// # async fn sign_in(
/// #     txn: &DatabaseTransaction,
/// #     throttle: LoginThrottleSettings,
/// #     now: DateTime<Utc>,
/// # ) -> ModelResult<()> {
/// let key = ThrottleKey::email("szerkeszto@example.test");
/// record_failed_sign_in(txn, throttle, now, &key, Some(7), RequestContext::default()).await?;
/// # Ok(())
/// # }
/// ```
///
/// # Errors
///
/// [`ModelError::DbErr`] when the failure cannot be counted, for a known and
/// an unknown address alike. The caller answers `500`, or `503 server_busy`
/// when the pool gave no connection in time, and never the `401`: an attempt
/// that is not counted must not learn that its password was wrong.
/// `entity_id` has no foreign key (one column serves every table), so
/// nothing checks that the id names an account: pass only the id that
/// [`Model::authenticate`] found.
pub async fn record_failed_sign_in(
    db: &DatabaseConnection,
    throttle: LoginThrottleSettings,
    now: DateTime<Utc>,
    key: &ThrottleKey,
    account_id: Option<i64>,
    request: RequestContext,
) -> ModelResult<Result<CountedFailure, Locked>> {
    let txn = db.begin().await?;
    let recorded = login_throttle::record_failure(&txn, throttle, now, key, request.ip).await?;
    let counted = match recorded {
        Ok(counted) => counted,
        Err(locked) => {
            txn.rollback().await?;
            return Ok(Err(locked));
        }
    };
    // The counter alone decides this, so it is the same for an address
    // without an account.
    let actions = [
        Some(Action::LoginFailed),
        counted.locks_account.then_some(Action::AccountLocked),
    ];
    let mut lost = Vec::new();
    for action in actions.into_iter().flatten() {
        let record_id = account_id.unwrap_or(NO_ACCOUNT_ID);
        let entry = account_entry(action, record_id, request.clone());
        let savepoint = txn.begin().await?;
        let written = activity_log::record(&savepoint, Actor::System, entry).await;
        if written.is_ok() && account_id.is_some() {
            savepoint.commit().await?;
        } else {
            savepoint.rollback().await?;
        }
        lost.extend(written.err().map(|error| (action, error)));
    }
    txn.commit().await?;
    if let Some(account_id) = account_id {
        for (action, error) in lost {
            tracing::error!(
                account_id,
                request_id = request.request_id.as_deref(),
                %action,
                %error,
                "an activity entry of a failed sign-in could not be written"
            );
        }
    }
    Ok(Ok(counted))
}

impl ActiveModel {
    /// Records a completed sign-in on `txn`: sets `last_login_at`, stores the
    /// rehash of a legacy password, and writes the `login` entry, and returns
    /// the account as stored afterwards, or
    /// `None` when the account no longer may start the session that the
    /// sign-in issues (ADR 0006 §1, §2, §4, §7; ADR 0011 §5).
    ///
    /// - `txn`: the transaction of the sign-in's writes, so that the new
    ///   `last_login_at` and its entry commit or roll back together
    ///   (ADR 0011 §5). The caller commits it.
    /// - `request`: the request id and the client address of the sign-in.
    ///
    /// Call it only when the full `admin`-scope session is issued
    /// (ADR 0006 §4, "`last_login_at`"), by the browser's sign-in, by a
    /// script's (`/auth/token`, ADR 0006 §3) or by the forced password change:
    /// a session of another scope is not a completed sign-in. Build the
    /// active model from the [`AcceptedSignIn`] (`into_active_model`), or
    /// from the account that [`Model::change_password`] returned, whose
    /// `token_version` is the `tv` of the token that is issued.
    ///
    /// **The account must still be the one that was checked.** The `UPDATE`
    /// matches the row only while it is live (neither in the trash nor
    /// anonymised), active, and still at that `token_version`, the checks
    /// that the admin session check (`open_session` in
    /// `controllers::admin::session`, which the admin route table's guard
    /// calls) makes on every request (ADR 0006 §1). Every event that ends
    /// sessions increments `token_version` (ADR 0006 §2), so an account that
    /// an `edit users` holder deactivated, trashed or gave a new password
    /// while its password was being verified matches nothing: the method
    /// then writes nothing and returns `None`, and the sign-in fails like any
    /// other. Without the check it would record a sign-in, for good, whose
    /// cookie the next request refuses.
    ///
    /// `last_login_at` comes from PostgreSQL's clock: `GREATEST(last_login_at,
    /// CURRENT_TIMESTAMP)`. `CURRENT_TIMESTAMP` is the start of `txn`, the
    /// instant that the `login` entry records as `occurred_at` (recipe 7
    /// step 6 of the project skill; this reading extends research: DECISIONS
    /// R15 (D90), which settles the audit columns and the log's instants,
    /// to `last_login_at`, so that the column and the entry agree).
    /// `GREATEST` keeps a later instant that is already stored (PostgreSQL's
    /// `GREATEST` ignores a NULL, so the first sign-in stores the instant):
    /// two sign-ins of one account may commit in the other order than they
    /// began, and the second `UPDATE`, which waits for the first one's row
    /// lock and then reads its committed value, must not move the column
    /// back. The column is therefore always the instant of the account's
    /// newest `login` entry, the one that the users list shows as "Utolsó
    /// belépés".
    ///
    /// The changes that this active model holds, if any, are written in the
    /// same `UPDATE`, as [`ActiveModel::revoke_sessions`] does: the Argon2id
    /// hash that replaces a legacy bcrypt hash (ADR 0006 §4), which the
    /// active model of an [`AcceptedSignIn`] holds, so the rehash is stored
    /// exactly when the sign-in is, and only for the account version that was
    /// checked. It writes nothing else: no revision, and neither `updated_at`
    /// nor `updated_by` unless the caller set them, because a sign-in and its
    /// rehash are account events, not a content update (ADR 0011 §4). The
    /// `UPDATE` goes past the model's save hooks.
    ///
    /// The entry's actor is the account itself, which has just signed in,
    /// and its record is the account (`users/<id>`).
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with [`RecordSignInError::NoId`] when the active
    /// model has no `id`, with [`RecordSignInError::LastLoginAtSet`] when
    /// the caller set `last_login_at`, and with
    /// [`RecordSignInError::TokenVersionNotStored`] when `token_version` is
    /// not the stored value, unchanged; all before any query.
    /// [`ModelError::DbErr`] when a statement fails, and the error of
    /// [`activity_log::record`] when the entry is refused; the caller then
    /// drops `txn`, which rolls `last_login_at` back.
    pub async fn record_sign_in(
        self,
        txn: &DatabaseTransaction,
        request: RequestContext,
    ) -> ModelResult<Option<Model>> {
        let Some(user) = self.store_sign_in(txn, Some(latest_login_at())).await? else {
            return Ok(None);
        };
        activity_log::record(
            txn,
            Actor::User(user.id),
            account_entry(Action::Login, user.id, request),
        )
        .await?;
        Ok(Some(user))
    }

    /// Records on `txn` that this sign-in goes on to the forced password
    /// change (ADR 0006 §4, §6): sets `must_change_password` and stores the
    /// rehash of a legacy password, and returns the account as stored
    /// afterwards, or `None` when the sign-in may not go on: the account
    /// changed since its password was checked, as
    /// [`ActiveModel::record_sign_in`] says, or its password is a temporary
    /// one whose issuer could not issue it now
    /// (`Model::temporary_password_stands`, ADR 0070 §2). The caller then
    /// rolls `txn` back, which takes back what the `UPDATE` wrote, and counts
    /// the sign-in as a failed one, like a wrong password.
    ///
    /// - `txn`: the transaction of the sign-in's writes. The caller commits
    ///   it.
    ///
    /// The flag goes with the rehash: once a short legacy password has an
    /// Argon2id hash, nothing else tells the next sign-in that it is short.
    /// [`Model::change_password`] clears it.
    ///
    /// The sign-in is not complete, so `last_login_at` stays and no entry is
    /// written. An account event too: no revision, and `updated_at` and
    /// `updated_by` stay (ADR 0011 §4).
    ///
    /// # Errors
    ///
    /// Those of [`ActiveModel::record_sign_in`], but for the entry's, and
    /// those of `Model::temporary_password_stands`.
    pub async fn require_password_change(
        mut self,
        txn: &DatabaseTransaction,
    ) -> ModelResult<Option<Model>> {
        self.must_change_password = ActiveValue::Set(true);
        self.store_password_step(txn).await
    }

    /// Records on `txn` the password step of a sign-in that the TOTP step
    /// completes (ADR 0006 §4, "Order of steps"): stores the rehash of a
    /// legacy password and what the password rules decided, and returns the
    /// account as stored afterwards, or `None` when the sign-in may not go
    /// on, as [`ActiveModel::require_password_change`] says: the account
    /// changed since its password was checked, or its temporary password's
    /// issuer could not issue it now (ADR 0070 §2). The caller rolls `txn`
    /// back then.
    ///
    /// - `txn`: the transaction of the password step's writes. The caller
    ///   commits it. It resets no throttle counter: the sign-in is not
    ///   complete, and a reset here would give every password step five more
    ///   guesses of the code (`login_throttle::reset`).
    /// - `step`: what [`password_step`] decided for the right password.
    ///
    /// `must_change_password` becomes `true` for
    /// [`PasswordStep::ChangePassword`], as
    /// [`ActiveModel::require_password_change`] sets it, and `false` for
    /// [`PasswordStep::Done`], which [`password_step`] decides only for an
    /// account whose flag is not set, so the value stays. Either way the
    /// `UPDATE` has a column to set, and the TOTP step reads the decision
    /// from the row: it has no password at hand to tell a short legacy one by
    /// (ADR 0006 §6), and the flag goes with the rehash for the reason that
    /// [`ActiveModel::require_password_change`] gives.
    ///
    /// The issue's rule is asked here, at the password step, and not again at
    /// the code step, which judges the temporary password's expiry at this
    /// step's instant too ([`CodeInstants::password_checked`], ADR 0061 §2;
    /// ADR 0070 §2).
    ///
    /// The sign-in is not complete, so `last_login_at` stays and no entry is
    /// written; `token_version` stays too, so the `mfa` token that the
    /// password step issues names this version. An account event: no
    /// revision, and `updated_at` and `updated_by` stay (ADR 0011 §4).
    ///
    /// # Errors
    ///
    /// Those of [`ActiveModel::require_password_change`].
    pub async fn record_password_step(
        mut self,
        txn: &DatabaseTransaction,
        step: PasswordStep,
    ) -> ModelResult<Option<Model>> {
        self.must_change_password = ActiveValue::Set(step == PasswordStep::ChangePassword);
        self.store_password_step(txn).await
    }

    /// The write of a sign-in's password step that opens no full session yet
    /// ([`ActiveModel::require_password_change`],
    /// [`ActiveModel::record_password_step`]): [`ActiveModel::store_sign_in`]
    /// without `last_login_at`, then, for a temporary password, the issue's
    /// rule again on the row that the `UPDATE` has locked (ADR 0070 §2).
    ///
    /// - `txn`: the transaction of the password step's writes.
    ///
    /// A stored `temp_password_expires_at` means that the right password is
    /// the account's pending temporary password: the issue replaced the
    /// account's one password with it, every write that ends it clears the
    /// expiry, and [`password_step`] has already refused one that expired.
    /// The `UPDATE` matched the `token_version` that the sign-in checked, so
    /// it is the temporary password whose hash the sign-in verified, and not
    /// one issued since.
    ///
    /// # Errors
    ///
    /// Those of [`ActiveModel::store_sign_in`] and
    /// [`Model::temporary_password_stands`].
    async fn store_password_step(self, txn: &DatabaseTransaction) -> ModelResult<Option<Model>> {
        let Some(user) = self.store_sign_in(txn, None).await? else {
            return Ok(None);
        };
        if user.temp_password_expires_at.is_some() && !user.temporary_password_stands(txn).await? {
            return Ok(None);
        }
        Ok(Some(user))
    }

    /// The one `UPDATE` of every write of a sign-in, which matches only the
    /// account as the sign-in checked it: that of
    /// [`ActiveModel::record_sign_in`], that of
    /// [`ActiveModel::require_password_change`] and
    /// [`ActiveModel::record_password_step`] (through
    /// [`ActiveModel::store_password_step`]), and the code step's write of
    /// the forced password change in [`Model::sign_in_with_code`] and
    /// [`Model::sign_in_with_recovery_code`], which asks a temporary
    /// password's issuer no more: the password step asked it (ADR 0070 §2).
    ///
    /// - `txn`: the transaction of the sign-in's writes.
    /// - `last_login_at`: the column's new value, for a completed sign-in.
    ///
    /// # Errors
    ///
    /// A [`RecordSignInError`] before any query, and [`ModelError::DbErr`]
    /// when the statement fails.
    async fn store_sign_in(
        mut self,
        txn: &DatabaseTransaction,
        last_login_at: Option<Expr>,
    ) -> ModelResult<Option<Model>> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(RecordSignInError::NoId)),
        };
        if self.last_login_at.is_set() {
            return Err(ModelError::wrap(RecordSignInError::LastLoginAtSet));
        }
        // `Unchanged` only: a value the caller set, or left out, is not the
        // stored version that the issued token carries.
        let ActiveValue::Unchanged(token_version) = self.token_version else {
            return Err(ModelError::wrap(RecordSignInError::TokenVersionNotStored));
        };
        // The id addresses the row; it is never part of the `SET` list. The
        // `token_version` is `Unchanged`, so it is not part of it either.
        self.id = ActiveValue::NotSet;
        let mut update = Entity::update_many().set(self);
        if let Some(last_login_at) = last_login_at {
            update = update.col_expr(Column::LastLoginAt, last_login_at);
        }
        let updated = update
            .filter(Column::Id.eq(id))
            .filter(Column::DeletedAt.is_null())
            .filter(Column::AnonymisedAt.is_null())
            .filter(Column::Active.eq(true))
            .filter(Column::TokenVersion.eq(token_version))
            .exec_with_returning(txn)
            .await?;
        Ok(updated.into_iter().next())
    }

    /// Logs the account out on `txn`: ends every session of the account
    /// ([`ActiveModel::revoke_sessions`]) and writes the `logout` entry, and
    /// returns the account as stored afterwards (ADR 0006 §2; ADR 0011 §5).
    ///
    /// - `txn`: the transaction of the logout's writes, so that the
    ///   revocation and its entry commit or roll back together (ADR 0011
    ///   §5). The caller commits it.
    /// - `request`: the request id and the client address of the logout.
    ///
    /// Like the revocation, it writes no revision and leaves `updated_at`
    /// and `updated_by` alone (ADR 0011 §4). The entry's actor is the
    /// account that logs out, and its record is the account (`users/<id>`).
    ///
    /// # Errors
    ///
    /// The errors of [`ActiveModel::revoke_sessions`], before or instead of
    /// any entry, and the error of [`activity_log::record`] when the entry
    /// is refused; the caller then drops `txn`, which rolls the revocation
    /// back, so the sessions hold.
    pub async fn log_out(
        self,
        txn: &DatabaseTransaction,
        request: RequestContext,
    ) -> ModelResult<Model> {
        let user = self.revoke_sessions(txn).await?;
        activity_log::record(
            txn,
            Actor::User(user.id),
            account_entry(Action::Logout, user.id, request),
        )
        .await?;
        Ok(user)
    }

    /// Issues a one-time reset link for the account on `txn`: ends every
    /// session of the account ([`ActiveModel::revoke_sessions`]), voids its
    /// unused links, stores the new one and writes the `reset_link_issued`
    /// entry, and returns the stored link (ADR 0006 §2, §5; ADR 0011 §5).
    ///
    /// - `self`: the account, from [`Model::lock_live_by_id`], without changes.
    /// - `txn`: the transaction of the issue, which the caller commits, or
    ///   drops on any error.
    /// - `issuer`: who issues the link, the entry's actor. The caller has
    ///   asked `crate::domain::authz::check_credential_issue` whether they may.
    /// - `token_sha256`: the SHA-256 of the link's token.
    /// - `expires_at`: when the link stops working, from the app clock.
    /// - `request`: the request id and the issuer's client address.
    ///
    /// The password stays, so it signs the person in until the link is used.
    /// Like every account event, the issue writes no revision and leaves
    /// `updated_at` and `updated_by` alone (ADR 0011 §4). The revocation comes
    /// first: its row lock makes two issues for one account run one after the
    /// other, so the later one voids the earlier one's link.
    ///
    /// # Errors
    ///
    /// The errors of [`ActiveModel::revoke_sessions`] and
    /// [`activity_log::record`], and [`ModelError::DbErr`] when another
    /// statement fails.
    pub async fn issue_reset_link(
        self,
        txn: &DatabaseTransaction,
        issuer: Actor,
        token_sha256: [u8; 32],
        expires_at: DateTime<Utc>,
        request: RequestContext,
    ) -> ModelResult<password_reset_tokens::Model> {
        let user = self.revoke_sessions(txn).await?;
        password_reset_tokens::Model::void_unused(txn, user.id).await?;
        let link =
            password_reset_tokens::Model::store(txn, issuer, user.id, token_sha256, expires_at)
                .await?;
        activity_log::record(
            txn,
            issuer,
            account_entry(Action::ResetLinkIssued, user.id, request),
        )
        .await?;
        Ok(link)
    }

    /// Gives the account a temporary password on `txn`: stores its hash with
    /// `must_change_password`, its expiry and its issuer, ends every session
    /// of the account ([`ActiveModel::revoke_sessions`], in the same
    /// `UPDATE`), voids its unused reset links, ends the lock that failed
    /// sign-ins put on its e-mail address and writes the
    /// `temporary_password_issued` entry, and returns the account as stored
    /// afterwards (ADR 0006 §2, §5; ADR 0011 §5; ADR 0070).
    ///
    /// - `self`: the account, without changes, locked on `txn`: from
    ///   [`Model::lock_live_by_id`], or the row that `txn` has just inserted
    ///   ([`Model::create_with_grants`], as the `create_account` task does),
    ///   which no other transaction sees before the commit.
    /// - `txn`: the transaction of the issue, which the caller commits, or
    ///   drops on any error.
    /// - `issuer`: who issues it, the entry's actor and the stored
    ///   `temp_password_issued_by`: an account, which the caller has asked
    ///   `crate::domain::authz::check_credential_issue` about, or
    ///   [`Actor::System`] for the `create_account` task (parity AUTH-09),
    ///   stored as NULL.
    /// - `password_hash`: the Argon2id hash of the temporary password
    ///   ([`hash_password`] of `crate::domain::credentials::TemporaryPassword`).
    /// - `expires_at`: from when the password opens nothing, from the app
    ///   clock (`admin_auth.temp_password_ttl_secs` after the issue).
    /// - `request`: the request id and the issuer's client address, or none
    ///   for the system.
    ///
    /// The old password stops working at once, unlike with a reset link: the
    /// account has one password. The first sign-in with the new one opens
    /// only the forced password change (`crate::domain::password_step`), which
    /// takes another password and clears the temporary password's columns
    /// again ([`Model::change_password`], ADR 0061). Every sign-in with it
    /// first asks the issue's rule again with the issuer that this stores
    /// ([`ActiveModel::require_password_change`], ADR 0070 §2). A deactivated
    /// account gets it and stays deactivated.
    ///
    /// The lock that failed sign-ins put on the account's e-mail address ends
    /// here, as after a used reset link ([`login_throttle::end_lock`] of the
    /// address as stored now, under the row lock; ADR 0066 §3, ADR 0070 §3;
    /// research: DECISIONS R53 (D232)), so that the person signs in with the
    /// new password at once. The failures of client addresses stay, and no
    /// `account_unlocked` entry is written: `temporary_password_issued`
    /// records the issue, and that action stays the unlock from the account's
    /// page.
    ///
    /// Like every account event, the issue writes no revision and leaves
    /// `updated_at` and `updated_by` alone (ADR 0011 §4). The `UPDATE` comes
    /// first, so two issues for one account run one after the other on its
    /// row lock, as two reset links do.
    ///
    /// # Errors
    ///
    /// The errors of [`ActiveModel::revoke_sessions`] and
    /// [`activity_log::record`], and [`ModelError::DbErr`] when another
    /// statement fails, the foreign key's refusal of an issuer that is no
    /// account included. Nothing is changed once `txn` is dropped.
    pub async fn issue_temporary_password(
        mut self,
        txn: &DatabaseTransaction,
        issuer: Actor,
        password_hash: String,
        expires_at: DateTime<Utc>,
        request: RequestContext,
    ) -> ModelResult<Model> {
        self.password_hash = ActiveValue::Set(Some(password_hash));
        self.must_change_password = ActiveValue::Set(true);
        self.temp_password_expires_at = ActiveValue::Set(Some(expires_at.into()));
        self.temp_password_issued_by = ActiveValue::Set(issuer.user_id());
        let user = self.revoke_sessions(txn).await?;
        password_reset_tokens::Model::void_unused(txn, user.id).await?;
        // The address as stored now, under the account's row lock. An
        // account without one is anonymised, and `lock_live_by_id` has
        // refused it.
        if let Some(email) = user.email.as_deref() {
            login_throttle::end_lock(txn, &ThrottleKey::email(email)).await?;
        }
        activity_log::record(
            txn,
            issuer,
            account_entry(Action::TemporaryPasswordIssued, user.id, request),
        )
        .await?;
        Ok(user)
    }

    /// Ends every session of this account: increments `token_version` by one
    /// and returns the account as stored afterwards (ADR 0006 §2).
    ///
    /// - `db`: the connection or transaction to write to.
    ///
    /// Every token carries the version it was issued at (`tv`), and the
    /// admin session check refuses one that differs from the stored
    /// value, so after this call every token issued before it fails on its
    /// next request: cookies and Bearer tokens alike, on every device. A
    /// token issued from the returned row's `token_version` holds.
    ///
    /// The increment is one statement, `token_version = token_version + 1`,
    /// not a read and a write: PostgreSQL locks the row for it, so two
    /// concurrent revocations move the version twice, and the one that
    /// commits second moves it past the value the first returned. A token
    /// that an event issues from its returned value (the new cookie of a
    /// password change) therefore ends with every later revocation, and a
    /// read-then-write could have let it survive one.
    ///
    /// The changes that this active model holds, if any, are written in the
    /// same `UPDATE`, so an account event that also changes a column (a
    /// deactivation, a new password) revokes in the statement that makes the
    /// change. Logout holds none.
    ///
    /// It writes nothing else: no revision, and neither `updated_at` nor
    /// `updated_by` unless the caller set them, because a revocation is an
    /// account event, not a content update (ADR 0011 §4). The `UPDATE` goes
    /// past the model's save hooks; [`ActiveModelBehavior::before_save`] of
    /// this module acts on inserts only. The column is an `integer`: after
    /// 2,147,483,647 increments PostgreSQL refuses the next one, which a
    /// school's accounts never reach.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with [`RevokeSessionsError::NoId`] when the active
    /// model has no `id`, and with [`RevokeSessionsError::TokenVersionSet`]
    /// when the caller set `token_version`; both before any query.
    /// [`ModelError::EntityNotFound`] when no row has the id (accounts are
    /// anonymised, never deleted, so a stored row's id always matches).
    /// [`ModelError::DbErr`] when the statement fails.
    pub async fn revoke_sessions<C>(self, db: &C) -> ModelResult<Model>
    where
        C: ConnectionTrait,
    {
        self.revoke_sessions_stamping(db, None).await
    }

    /// [`ActiveModel::revoke_sessions`], which also sets `stamp`, if any, to
    /// `CURRENT_TIMESTAMP` in the same `UPDATE`: an account event whose
    /// column records when it happened, from PostgreSQL's clock, as every
    /// stored audit instant (research: DECISIONS R15, D90), so that it equals
    /// the instant of the event's activity entry on the same transaction.
    ///
    /// - `db`: the connection or transaction to write to.
    /// - `stamp`: the column of the event's instant, such as
    ///   `totp_enabled_at` when two-factor sign-in is turned on; `None` for
    ///   an event without one.
    ///
    /// # Errors
    ///
    /// Those of [`ActiveModel::revoke_sessions`].
    async fn revoke_sessions_stamping<C>(
        mut self,
        db: &C,
        stamp: Option<Column>,
    ) -> ModelResult<Model>
    where
        C: ConnectionTrait,
    {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(RevokeSessionsError::NoId)),
        };
        if self.token_version.is_set() {
            return Err(ModelError::wrap(RevokeSessionsError::TokenVersionSet));
        }
        // The id addresses the row; it is never part of the `SET` list.
        self.id = ActiveValue::NotSet;
        let mut update = Entity::update_many()
            .set(self)
            .col_expr(Column::TokenVersion, token_version_plus_one());
        if let Some(column) = stamp {
            update = update.col_expr(column, Expr::current_timestamp());
        }
        update
            .filter(Column::Id.eq(id))
            .exec_with_returning(db)
            .await?
            .into_iter()
            .next()
            .ok_or(ModelError::EntityNotFound)
    }
}

/// What [`Model::seed_account`] found.
#[derive(Debug)]
pub enum SeedOutcome {
    /// No account had the seed account's address, so it was created.
    Created(Model),
    /// An account already has the address, in whatever state; the seed left
    /// it as it is.
    AlreadyPresent(Model),
}

/// Spends one Argon2id verification of `password` against
/// [`DUMMY_PASSWORD_HASH`] and discards the result.
///
/// - `password`: the plain-text password of the failed attempt.
///
/// A failed sign-in calls it when no Argon2id hash was verified for it, so
/// that every failure takes the same time (ADR 0006 §4; research: DECISIONS
/// R39 (D171)). Nothing depends on the verification's outcome.
///
/// It blocks: async code calls it inside [`PasswordHashing::run`].
pub fn verify_dummy_password(password: &str) {
    // The value is discarded on purpose: only the time spent matters.
    let _ = hash::verify_password(password, DUMMY_PASSWORD_HASH);
}

/// Spends one bcrypt verification of `password` against
/// [`DUMMY_BCRYPT_HASH`] and discards the result: [`verify_dummy_password`]
/// for a sign-in for which no bcrypt hash was verified.
///
/// - `password`: the plain-text password of the attempt.
///
/// It blocks: async code calls it inside [`PasswordHashing::run`].
pub fn verify_dummy_legacy_password(password: &str) {
    let _ = bcrypt::verify(password, DUMMY_BCRYPT_HASH);
}

/// Spends what a failed sign-in costs when nothing stored was verified for
/// it: both dummies.
///
/// - `password`: the plain-text password of the failed attempt.
fn verify_both_dummies(password: &str) {
    verify_dummy_password(password);
    verify_dummy_legacy_password(password);
}

/// The part of [`Model::authenticate`] that hashes: checks `password` for
/// `user` and decides the outcome. It blocks.
///
/// - `user`: the live account with the typed address, or `None`.
/// - `password`: the password as typed.
/// - `force_change_short_legacy_password` and `now`: as `authenticate` takes
///   them.
///
/// Every path computes exactly one bcrypt and one Argon2id hash.
///
/// # Errors
///
/// The error of [`hash_password`], for the rehash of a legacy password.
fn check_sign_in(
    user: Option<Model>,
    password: &str,
    force_change_short_legacy_password: bool,
    now: DateTime<Utc>,
) -> ModelResult<SignInOutcome> {
    let Some(user) = user else {
        verify_both_dummies(password);
        return Ok(SignInOutcome::UnknownAccount);
    };
    // The password first, before any state check could end the evaluation,
    // so an account that may not sign in costs what a wrong password costs.
    let check = check_stored_password(user.password_hash.as_deref(), password);
    let legacy = check == PasswordCheck::MatchesLegacy;
    let short_legacy =
        legacy && legacy_password_must_change(password, force_change_short_legacy_password);
    let state = PasswordState {
        must_change: user.must_change_password,
        temporary_until: user.temp_password_expires_at.map(|until| until.to_utc()),
        short_legacy,
    };
    // `None`: the sign-in fails. Two-factor changes nothing here: the
    // password rules decide the same step, which the TOTP step applies
    // (ADR 0006 §4, "Order of steps"), and the cost stays the same.
    let step = if check.matched() && user.active {
        password_step(state, now)
    } else {
        None
    };
    // `Fails` has run both kinds; a match has run its own kind only.
    let rehashed_password = match check {
        PasswordCheck::Fails => None,
        PasswordCheck::Matches => {
            verify_dummy_legacy_password(password);
            None
        }
        PasswordCheck::MatchesLegacy if step.is_some() => Some(hash_password(password)?),
        PasswordCheck::MatchesLegacy => {
            verify_dummy_password(password);
            None
        }
    };
    let Some(step) = step else {
        return Ok(SignInOutcome::Refused {
            account_id: user.id,
        });
    };
    let two_factor = user.totp_enabled_at.is_some();
    let sign_in = Box::new(AcceptedSignIn {
        user,
        rehashed_password,
    });
    if two_factor {
        return Ok(SignInOutcome::TwoFactorDue { sign_in, step });
    }
    Ok(match step {
        PasswordStep::Done => SignInOutcome::Accepted(sign_in),
        PasswordStep::ChangePassword => SignInOutcome::MustChangePassword(sign_in),
    })
}

/// Whether `current` is the password of `stored`, at the same cost either
/// way: one bcrypt and one Argon2id hash. It blocks.
///
/// - `stored`: the account's `users.password_hash`.
/// - `current`: the current password as typed.
fn check_current_password(stored: Option<&str>, current: &str) -> bool {
    let check = check_stored_password(stored, current);
    // `Fails` has run both kinds; a match has run its own kind only.
    match check {
        PasswordCheck::Fails => {}
        PasswordCheck::Matches => verify_dummy_legacy_password(current),
        PasswordCheck::MatchesLegacy => verify_dummy_password(current),
    }
    check.matched()
}

/// The part of [`Model::check_password_change`] that hashes: checks the
/// current password and hashes the new one. It blocks while `hash_new` does.
///
/// - `stored`: the account's `users.password_hash`.
/// - `current`: the current password as typed.
/// - `new`: the new password, which met the password rule.
/// - `must_differ`: whether `new` may not be `current` again.
/// - `hash_new`: the hashing of the new password, given `new` once on every
///   path but the one below, before `current` is checked, so that it cannot
///   depend on the answer. It is [`Model::check_password_change_with`]'s,
///   which says why it is an argument.
///
/// Every path computes one bcrypt and one Argon2id hash for `current`
/// ([`check_current_password`]) and `hash_new` once, but for a `new` that is
/// refused as the same: nothing would store its hash, so a right and a wrong
/// `current` both leave it out. The shorter time tells the caller only that
/// the two passwords it sent are the same.
///
/// # Errors
///
/// The error of `hash_new`; `current` is not checked after it.
fn check_own_password(
    stored: Option<&str>,
    current: &str,
    new: &str,
    must_differ: bool,
    hash_new: impl FnOnce(&str) -> ModelResult<String>,
) -> ModelResult<PasswordChangeCheck> {
    let new_hash = if must_differ && is_same_password(current, new) {
        None
    } else {
        Some(hash_new(new)?)
    };
    Ok(match (check_current_password(stored, current), new_hash) {
        (false, _) => PasswordChangeCheck::WrongCurrent,
        (true, None) => PasswordChangeCheck::Unchanged,
        (true, Some(password_hash)) => PasswordChangeCheck::Accepted { password_hash },
    })
}

/// What [`Model::confirm_password_and_recovery_code`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryCodeCheck {
    /// The current password is wrong. The recovery code was compared all the
    /// same, at the same cost, and the result dropped.
    WrongPassword,
    /// The password is right, and the recovery code is none of the open
    /// codes that were read.
    WrongCode,
    /// The password is right, and the recovery code is the open code of this
    /// row (`user_recovery_codes.id`), which the caller marks as used.
    Matched(i64),
}

/// The Argon2id hash of one code of a new set of recovery codes, made with
/// [`hash_password`] (ADR 0006 §6: "Stored as Argon2id hashes"). It blocks.
///
/// - `code`: a new code, from
///   [`crate::domain::recovery_codes::recovery_code_set`].
///
/// It is the hashing that [`Model::confirm_password_for_new_codes`] gives
/// [`check_password_for_new_codes`], with nothing around it. It is public so
/// that a test gives that helper this same hashing while it counts the codes
/// that it hashes (`tests/models/users_recovery_codes.rs`; the count does
/// not reach the method, so that test also holds it to a floor of half of
/// the set's hashes by its time).
///
/// Async code calls it inside [`PasswordHashing::run`].
///
/// # Errors
///
/// The error of [`hash_password`].
pub fn hash_recovery_code(code: &RecoveryCode) -> ModelResult<String> {
    hash_password(code.as_str())
}

/// One Argon2id verification of the typed recovery code `typed` against
/// `hash`: whether `typed` is the code that `hash` was made of. It blocks.
///
/// - `typed`: the code as typed, in its canonical form.
/// - `hash`: an open code's Argon2id PHC string, or
///   [`DUMMY_PASSWORD_HASH`].
///
/// It is the verification that [`Model::find_recovery_code`] and
/// [`Model::confirm_password_and_recovery_code`] give the comparison
/// ([`find_open_recovery_code`]), each with nothing around it. It is public
/// so that a test gives the comparison this same verification while it
/// counts what the comparison spends (`tests/models/users_recovery_codes.rs`;
/// the count does not reach the two methods, so that test also holds each
/// of them to a floor of half of it by its time).
///
/// Async code calls it inside [`PasswordHashing::run`].
#[must_use]
pub fn verify_recovery_code(typed: &RecoveryCode, hash: &str) -> bool {
    hash::verify_password(typed.as_str(), hash)
}

/// The row of the open recovery code that the verification `verify` finds
/// in `open`, or `None`: [`recovery_codes::find_open_code`] over the codes'
/// hashes. It blocks while `verify` does.
///
/// - `open`: the account's open codes, as
///   [`user_recovery_codes::Model::open_of`] read them.
/// - `verify`: one verification of the typed code against the hash it is
///   given. [`Model::find_recovery_code`] and
///   [`Model::confirm_password_and_recovery_code`] pass
///   [`verify_recovery_code`] with the typed code; a test passes one that
///   also counts.
///
/// Every call costs
/// [`RECOVERY_CODE_COUNT`](recovery_codes::RECOVERY_CODE_COUNT) verifications,
/// whatever it finds: the comparison never stops at a match, and it verifies
/// the dummy hash for each code that the set no longer has open, so that the
/// time of a refusal tells neither which code matched nor how many are left
/// (ADR 0006 §4, "Same answer for every failure"). The verification is an
/// argument so that a test proves that number by counting, which a check of
/// the time cannot do on a busy machine (`tests/support/hashing_cost.rs`);
/// a closure costs nothing at run time.
pub fn find_open_recovery_code(
    open: &[user_recovery_codes::OpenCode],
    verify: impl FnMut(&str) -> bool,
) -> Option<i64> {
    let hashes = open.iter().map(|code| code.code_hash.as_str());
    let found = recovery_codes::find_open_code(hashes, verify);
    found.and_then(|index| open.get(index)).map(|code| code.id)
}

/// The part of [`Model::confirm_password_for_new_codes`] that hashes: checks
/// the current password and hashes the new codes. It blocks while
/// `hash_code` does.
///
/// - `stored`: the account's `users.password_hash`.
/// - `current`: the current password as typed.
/// - `codes`: the new codes.
/// - `hash_code`: the hashing of one code, given each of `codes` once, in
///   order. [`Model::confirm_password_for_new_codes`] passes
///   [`hash_recovery_code`]. A test passes one that also counts, to prove
///   that a wrong password hashes the whole set too, and one that hashes
///   nothing, to measure the password's check on its own: a check of the
///   time of a whole set could not tell a skipped hash on a busy machine
///   (`tests/support/hashing_cost.rs`). A closure costs nothing at run time.
///
/// The codes are hashed whatever the password, and dropped for a wrong one,
/// so both cost what [`check_current_password`] and the codes' hashes cost.
/// The change can still be refused after the hashing, with an answer that a
/// wrong password can get too: `429` when other attempts locked the address
/// meanwhile, `503` without a place. The time of that answer must not tell
/// that the password was right (ADR 0023 §3; research: DECISIONS R39
/// (D171)), as in [`check_own_password`]. A wrong password is counted by the
/// sign-in throttle, so the codes it hashes in vain are bounded.
///
/// # Errors
///
/// The first error of `hash_code`; no code after it is hashed.
pub fn check_password_for_new_codes(
    stored: Option<&str>,
    current: &str,
    codes: &[RecoveryCode],
    hash_code: impl FnMut(&RecoveryCode) -> ModelResult<String>,
) -> ModelResult<Option<Vec<String>>> {
    let right = check_current_password(stored, current);
    let hashes = codes
        .iter()
        .map(hash_code)
        .collect::<ModelResult<Vec<_>>>()?;
    Ok(right.then_some(hashes))
}

/// The part of [`Model::confirm_password_and_recovery_code`] that hashes:
/// checks the current password and finds the recovery code among the open
/// ones ([`find_open_recovery_code`]). It blocks.
///
/// - `stored`: the account's `users.password_hash`.
/// - `current`: the current password as typed.
/// - `open`: the account's open recovery codes.
/// - `verify`: one verification of the typed recovery code against the hash
///   it is given, which [`find_open_recovery_code`] takes.
///   [`Model::confirm_password_and_recovery_code`] passes
///   [`verify_recovery_code`] with the typed code. A test passes one that
///   counts, to prove that a wrong password is compared too, and one that
///   hashes nothing, to measure the password's check on its own.
///
/// The recovery code is compared whatever the password, and the result
/// dropped for a wrong one, for the reason that
/// [`check_password_for_new_codes`] gives: every path costs one password
/// check and [`RECOVERY_CODE_COUNT`](recovery_codes::RECOVERY_CODE_COUNT)
/// verifications.
pub fn check_password_and_recovery_code(
    stored: Option<&str>,
    current: &str,
    open: &[user_recovery_codes::OpenCode],
    verify: impl FnMut(&str) -> bool,
) -> RecoveryCodeCheck {
    let right = check_current_password(stored, current);
    let found = find_open_recovery_code(open, verify);
    match (right, found) {
        (false, _) => RecoveryCodeCheck::WrongPassword,
        (true, None) => RecoveryCodeCheck::WrongCode,
        (true, Some(id)) => RecoveryCodeCheck::Matched(id),
    }
}

impl Model {
    /// Finds the live account whose e-mail address is `email`, ignoring case,
    /// for sign-in.
    ///
    /// - `db`: the connection or transaction to query.
    /// - `email`: the address as the user typed it.
    ///
    /// "Live" means not in the trash (`deleted_at IS NULL`) and not
    /// anonymised (`anonymised_at IS NULL`). The second filter is defence in
    /// depth: the anonymisation CHECKs already keep an anonymised row trashed
    /// and without an address. An inactive account is live: the caller
    /// decides what deactivation means for it (ADR 0006 §7).
    ///
    /// Both sides are folded with PostgreSQL's `lower()`, the expression of
    /// the unique index `users_lower_email_key`, so the lookup uses that
    /// index and always agrees with it on what counts as the same address.
    /// `lower()` follows the database's default collation: under the
    /// builtin `C.UTF-8` locale that production, compose and CI initialise
    /// PostgreSQL with, it folds accented letters too (Unicode simple case
    /// mapping), under the C locale only ASCII.
    ///
    /// An address that no account can hold
    /// ([`email_address::can_be_an_accounts`]) is not sent to the database:
    /// U+0000 would fail the whole query instead of matching nothing, and an
    /// address of megabytes would be folded for nothing.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no live account has the address,
    /// including when only a trashed or anonymised one has it and when no
    /// account can hold it;
    /// [`ModelError::DbErr`] when the query fails.
    pub async fn find_live_by_email<C>(db: &C, email: &str) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        if !email_address::can_be_an_accounts(email) {
            return Err(ModelError::EntityNotFound);
        }
        Entity::find()
            .filter(lower_email_equals(email))
            .filter(Column::DeletedAt.is_null())
            .filter(Column::AnonymisedAt.is_null())
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The account that a password sign-in is for, for
    /// [`Model::authenticate`]: [`Model::find_live_by_email`], with `None` when
    /// it finds nothing, which is no error of a sign-in.
    ///
    /// - `db`: the connection or transaction to query.
    /// - `email`: the address as the user typed it.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when the query fails.
    pub async fn find_for_sign_in<C>(db: &C, email: &str) -> ModelResult<Option<Self>>
    where
        C: ConnectionTrait,
    {
        match Self::find_live_by_email(db, email).await {
            Ok(account) => Ok(Some(account)),
            Err(ModelError::EntityNotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Finds the account whose public id is `pid`, whatever its state.
    ///
    /// - `db`: the connection or transaction to query.
    /// - `pid`: the account's UUID as text, as the JWT claims carry it
    ///   (ADR 0006 §1).
    ///
    /// Trashed, anonymised and inactive accounts are returned too: the
    /// session check rejects them itself, with the reason (ADR 0006 §1).
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no account has the id, and when
    /// `pid` is not a UUID, because then no account can have it;
    /// [`ModelError::DbErr`] when the query fails.
    pub async fn find_by_pid<C>(db: &C, pid: &str) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        let Ok(pid) = Uuid::parse_str(pid) else {
            return Err(ModelError::EntityNotFound);
        };
        Entity::find()
            .filter(Column::Pid.eq(pid))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// Whether `password` matches this account's stored password, an
    /// Argon2id hash or a legacy bcrypt one, with the equal-cost failure
    /// paths of [`check_stored_password`].
    ///
    /// - `password`: the plain-text password to check.
    ///
    /// The account's state (active, trashed) is not checked here; sign-in
    /// checks it after the password, so a disabled account costs the same.
    /// Nothing is rehashed: only a sign-in replaces a legacy hash.
    ///
    /// It blocks: async code calls it inside [`PasswordHashing::run`].
    #[must_use]
    pub fn verify_password(&self, password: &str) -> bool {
        verify_stored_password(self.password_hash.as_deref(), password)
    }

    /// Checks a password sign-in, the browser's or a script's, and returns
    /// its [`SignInOutcome`]: the account that may start a full `admin`
    /// session or must change its password first, or why the sign-in failed
    /// (ADR 0006 §3, §4).
    ///
    /// - `account`: the live account with the typed address, or `None`, from
    ///   [`Model::find_for_sign_in`]. The lookup is a step of its own, so that
    ///   no connection is in use while the password waits and is hashed.
    /// - `hashing`: the process's hashing permits.
    /// - `password`: the password as typed. A `String` is moved to the
    ///   hashing thread, not copied.
    /// - `force_change_short_legacy_password`:
    ///   `settings.admin_auth.force_change_short_legacy_password`
    ///   (ADR 0006 §6, §8), passed in by the caller (ADR 0008 rule 2).
    /// - `now`: the app clock's instant of the sign-in, which decides whether
    ///   a temporary password has expired.
    ///
    /// Every failure costs one bcrypt and one Argon2id verification ("Same
    /// answer for every failure"; research: DECISIONS R39 (D171)): an
    /// unknown, trashed or anonymised address, or one that no account can
    /// hold, verifies both dummy hashes ([`SignInOutcome::UnknownAccount`]).
    /// The account's state is checked only after its own password
    /// ([`check_stored_password`]), and a refused account whose password
    /// matched verifies the dummy of the other kind. An accepted sign-in pays
    /// the same, with the dummy bcrypt hash or the rehash, because it can
    /// still fail when the caller records it (the account changed, its
    /// address was locked, a write failed), and must then have cost what
    /// every failure costs. It cannot make up for it then: that would wait
    /// for a second permit, and on a busy server the longer answer would tell
    /// that the password was right (research: DECISIONS R41 (D182)).
    ///
    /// All of it is one [`PasswordHashing::run`], which every address waits
    /// for alike. Without a permit in time the outcome is
    /// [`SignInOutcome::Busy`], whether or not the address has an account.
    ///
    /// A sign-in of a live account fails
    /// ([`SignInOutcome::Refused`]) when the password is wrong, when the
    /// account has none, when it is inactive, and when its temporary password
    /// has expired.
    ///
    /// The right password of an account that must change it
    /// ([`password_step`]) is [`SignInOutcome::MustChangePassword`]. The
    /// right password of an account with two-factor sign-in on is
    /// [`SignInOutcome::TwoFactorDue`], whatever the password rules decided:
    /// such an account never gets a session from the password alone, and the
    /// TOTP step applies the decision once the code is right (ADR 0006 §4,
    /// "Order of steps"). It costs what every other outcome costs.
    ///
    /// The right password of an account that still has its legacy bcrypt
    /// hash comes with its Argon2id hash
    /// ([`AcceptedSignIn::rehashed_password`]), made here, where the
    /// password is at hand, and stored with the sign-in (ADR 0006 §4:
    /// verified once, "then immediately" replaced).
    ///
    /// It writes nothing: the caller records the outcome
    /// ([`ActiveModel::record_sign_in`],
    /// [`ActiveModel::require_password_change`],
    /// [`ActiveModel::record_password_step`],
    /// [`ActiveModel::record_sign_in_with_code`], [`record_failed_sign_in`]).
    /// Pass it the account that [`login_throttle::throttle_check`] let the
    /// caller look up, so that a locked address is refused before this hashes
    /// anything (ADR 0023 §3).
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the hashing panics or the rehash of a legacy
    /// password cannot be made, which with the hasher's default parameters
    /// only happens if the system random number generator fails. A failed
    /// sign-in is an `Ok` outcome, never an error.
    pub async fn authenticate(
        account: Option<Self>,
        hashing: &PasswordHashing,
        password: impl Into<String>,
        force_change_short_legacy_password: bool,
        now: DateTime<Utc>,
    ) -> ModelResult<SignInOutcome> {
        let password = password.into();
        let force_change = force_change_short_legacy_password;
        let checked = hashing
            .run(move || check_sign_in(account, &password, force_change, now))
            .await?;
        checked.unwrap_or_else(|busy| Ok(SignInOutcome::Busy(busy)))
    }

    /// Checks an own password change: whether `current` is this account's
    /// password, and if so whether `new` may replace it, with its hash
    /// (ADR 0006 §6).
    ///
    /// - `hashing`: the process's hashing permits.
    /// - `current`: the current password as typed.
    /// - `new`: the new password as typed, which the caller has checked
    ///   against the password rule
    ///   ([`crate::domain::password_rule::check_new_password`]).
    /// - `must_differ`: whether the new password may not be the current one
    ///   again ([`is_same_password`]): for a forced change, never for one that
    ///   a full session asks for (ADR 0061 §1).
    ///
    /// Returns what the check found, or [`Busy`] when no permit became free in
    /// time; nothing is known about the password then.
    ///
    /// The new password is hashed whether or not the current one is right,
    /// and a right one pays for the dummy of the other kind, in one
    /// [`PasswordHashing::run`]. An attempt can still be refused after this,
    /// because others locked the address meanwhile, and the time of that
    /// answer must not tell that the password was right, as at the sign-in
    /// ([`Model::authenticate`]; research: DECISIONS R39 (D171), R41 (D182)).
    /// A new password that `must_differ` refuses is not hashed, also when the
    /// current one is wrong, so the two still cost the same.
    ///
    /// The typed passwords are compared, not the new one with the stored hash.
    /// That misses nothing: the sign-in before a forced change has replaced a
    /// legacy hash, and bcrypt alone takes two passwords for one (it reads
    /// only 72 bytes).
    ///
    /// It writes nothing. Call it through [`login_throttle::throttle_check`],
    /// like every check of a password (ADR 0023 §3).
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the hashing panics or fails, which with the
    /// hasher's default parameters only happens if the system random number
    /// generator fails.
    pub async fn check_password_change(
        &self,
        hashing: &PasswordHashing,
        current: String,
        new: String,
        must_differ: bool,
    ) -> ModelResult<Result<PasswordChangeCheck, Busy>> {
        // `hash_password` is passed by name, not called here: `_with` calls it
        // in its permit, the call that the hashing lint checks
        // (`tests/architecture/password_hashing.rs`).
        self.check_password_change_with(hashing, current, new, must_differ, hash_password)
            .await
    }

    /// [`Model::check_password_change`] with the hashing of the new password
    /// as an argument, which it calls in the same permit.
    ///
    /// - `hashing`, `current`, `new`, `must_differ`: as for
    ///   [`Model::check_password_change`].
    /// - `hash_new`: the hashing of `new`, given it once on every path but the
    ///   one that `must_differ` refuses, before `current` is checked.
    ///   [`Model::check_password_change`] passes [`hash_password`]. A test
    ///   passes one that also counts, to prove that a wrong `current` hashes
    ///   `new` too, and one that hashes nothing, to measure the check of
    ///   `current` on its own: a check of the time of the whole path, three
    ///   hashes, could not tell a skipped one on a busy machine
    ///   (`tests/support/hashing_cost.rs`). The count is taken here, on the
    ///   method that holds the permit, and not on the blocking helper that it
    ///   runs, because a single hash gives a test of the method's time no
    ///   floor to hold it to, as the recovery codes' many hashes do. A
    ///   closure costs nothing at run time.
    ///
    /// Returns what the check found, or [`Busy`] when no permit became free in
    /// time; then `hash_new` has not run.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when `hash_new` or the check panics, and the error
    /// of `hash_new`.
    pub async fn check_password_change_with(
        &self,
        hashing: &PasswordHashing,
        current: String,
        new: String,
        must_differ: bool,
        hash_new: impl FnOnce(&str) -> ModelResult<String> + Send + 'static,
    ) -> ModelResult<Result<PasswordChangeCheck, Busy>> {
        let stored = self.password_hash.clone();
        let checked = hashing
            .run(move || {
                check_own_password(stored.as_deref(), &current, &new, must_differ, hash_new)
            })
            .await?;
        checked.map_or_else(|busy| Ok(Err(busy)), |check| check.map(Ok))
    }

    /// Gives this account a new password on `txn`, ends every session of the
    /// account ([`ActiveModel::revoke_sessions`]) and writes the
    /// `password_changed` entry, and returns the account as stored
    /// afterwards, from which the caller issues the new session cookie
    /// (ADR 0006 §2; ADR 0011 §5). The new password is the account's own, so
    /// it is neither temporary nor to be changed any more: that clears
    /// `must_change_password`, `temp_password_expires_at` and
    /// `temp_password_issued_by` (ADR 0006 §5, ADR 0070 §1).
    ///
    /// - `txn`: the transaction of the change, so that the password, the
    ///   revocation and the entry commit or roll back together. The caller
    ///   commits it.
    /// - `password_hash`: the new password's hash, from
    ///   [`Model::check_password_change`] on this same row.
    /// - `request`: the request id and the client address of the change.
    ///
    /// Returns `None`, with nothing written, when the account is no longer
    /// in the state that the request's session was checked against: it was
    /// deactivated or trashed, or its sessions ended, while the passwords
    /// were being hashed. The row is locked for the comparison. Every event
    /// that sets a password ends the sessions too (ADR 0006 §2), so a
    /// password that an `edit users` holder has just issued is never
    /// overwritten by a session that it ended.
    ///
    /// An account event: no revision, and `updated_at` and `updated_by` stay
    /// as they are (ADR 0011 §4). The entry's actor is the account itself,
    /// and its record is the account (`users/<id>`).
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a statement fails, and the error of
    /// [`activity_log::record`] when the entry is refused; the caller then
    /// drops `txn`, which rolls everything back.
    pub async fn change_password(
        &self,
        txn: &DatabaseTransaction,
        password_hash: String,
        request: RequestContext,
    ) -> ModelResult<Option<Self>> {
        let Some(stored) = self.lock_unless_session_ended(txn).await? else {
            return Ok(None);
        };
        stored
            .set_own_password(txn, password_hash, request)
            .await
            .map(Some)
    }

    /// The write of [`Model::change_password`] and
    /// [`Model::redeem_reset_link`]: the new password, the end of the sessions
    /// and the `password_changed` entry. Returns the account as stored
    /// afterwards.
    ///
    /// - `self`: the account as stored, its row locked on `txn`.
    /// - `txn`: the transaction of the change.
    /// - `password_hash`: the new password's hash.
    /// - `request`: the request id and the client address of the change.
    ///
    /// # Errors
    ///
    /// The errors of [`ActiveModel::revoke_sessions`] and
    /// [`activity_log::record`].
    async fn set_own_password(
        self,
        txn: &DatabaseTransaction,
        password_hash: String,
        request: RequestContext,
    ) -> ModelResult<Self> {
        let mut account = self.into_active_model();
        account.password_hash = ActiveValue::Set(Some(password_hash));
        account.must_change_password = ActiveValue::Set(false);
        // The temporary password, if any, ends with its issuer (ADR 0070 §1).
        account.temp_password_expires_at = ActiveValue::Set(None);
        account.temp_password_issued_by = ActiveValue::Set(None);
        let user = account.revoke_sessions(txn).await?;
        activity_log::record(
            txn,
            Actor::User(user.id),
            account_entry(Action::PasswordChanged, user.id, request),
        )
        .await?;
        Ok(user)
    }

    /// Uses a one-time reset link on `txn`: marks it used, gives its account
    /// the new password, ends every session of the account and writes the
    /// `password_changed` entry, and returns the account as stored afterwards
    /// (ADR 0006 §2, §5; ADR 0011 §5). The password is then the account's own,
    /// as after [`Model::change_password`].
    ///
    /// It also ends a lock that failed sign-ins put on the account's e-mail
    /// address, whatever spelling they typed ([`login_throttle::end_lock`],
    /// ADR 0066 §3; research: DECISIONS R50 (D221)), so that the person signs
    /// in with the new password at once. The failures of client addresses
    /// stay. No `account_unlocked` entry: `password_changed` records the
    /// redemption, and that action stays the unlock from the account's page.
    ///
    /// - `txn`: the transaction of the redemption, which has reset the link's
    ///   own throttle counter. The caller commits it, and rolls it back on
    ///   `None` or an error.
    /// - `token_sha256`: `crate::domain::credentials::reset_token_sha256` of
    ///   the token as sent.
    /// - `now`: the app clock's instant, for the expiry.
    /// - `password_hash`: the new password's hash ([`hash_password`]).
    /// - `request`: the request id and the client address of the redemption.
    ///
    /// Returns `None` when the link may not be used:
    ///
    /// - it is not open ([`password_reset_tokens`]);
    /// - its account is deactivated, in the trash or anonymised;
    /// - the account that issued it could not issue it now
    ///   (`Model::issued_credential_stands`).
    ///
    /// An account event: no revision, and `updated_at` and `updated_by` stay
    /// as they are (ADR 0011 §4). The entry's actor is the account itself,
    /// whose owner the link stands for.
    ///
    /// # Errors
    ///
    /// The errors of `Model::issued_credential_stands`,
    /// [`ActiveModel::revoke_sessions`] and [`activity_log::record`], and
    /// [`ModelError::DbErr`] when another statement fails.
    pub async fn redeem_reset_link(
        txn: &DatabaseTransaction,
        token_sha256: [u8; 32],
        now: DateTime<Utc>,
        password_hash: String,
        request: RequestContext,
    ) -> ModelResult<Option<Self>> {
        let link = password_reset_tokens::Model::find_open(txn, token_sha256, now).await?;
        let Some(link) = link else {
            return Ok(None);
        };
        let user = match Self::lock_live_by_id(txn, link.user_id).await {
            Ok(user) if user.active => user,
            Ok(_) | Err(ModelError::EntityNotFound) => return Ok(None),
            Err(error) => return Err(error),
        };
        if !user.issued_credential_stands(txn, link.issued_by).await? {
            return Ok(None);
        }
        if !link.mark_used(txn, now).await? {
            return Ok(None);
        }
        // The address as stored now, under the account's row lock. An
        // account without one is anonymised, and `lock_live_by_id` has
        // refused it.
        if let Some(email) = user.email.as_deref() {
            login_throttle::end_lock(txn, &ThrottleKey::email(email)).await?;
        }
        user.set_own_password(txn, password_hash, request)
            .await
            .map(Some)
    }

    /// Whether a credential that `issued_by` issued for this account may
    /// still be used: whether that account could issue it again now
    /// (ADR 0062 §2, as ADR 0070 §2 amends it). The one check at the use of
    /// both credentials: the redemption of a reset link
    /// ([`Model::redeem_reset_link`]) and the sign-in with a temporary
    /// password ([`Model::temporary_password_stands`]).
    ///
    /// - `self`: the account that the credential is for, as stored now, its
    ///   row locked on `txn`. The caller has checked its own state (live,
    ///   active).
    /// - `txn`: the transaction of the use.
    /// - `issued_by`: the account that issued the credential, or `None` for
    ///   one that the system issued, which has no such account and stands.
    ///   `None` means nothing else: the foreign keys of
    ///   `password_reset_tokens.issued_by` and `users.temp_password_issued_by`
    ///   keep the issuer's row.
    ///
    /// The issuer must be live (neither in the trash nor anonymised) and
    /// active, and [`credential_still_stands`] must allow it with the roles
    /// and extra grants that both accounts hold now: `edit users` for the
    /// issuer, then the issue's guards ([`check_credential_issue`](crate::domain::authz::check_credential_issue)).
    ///
    /// The account's row is locked before its grants are read, as at the
    /// issue, so a role or a grant given at the same moment is either seen
    /// here or comes after the use. The issuer's row is not locked: two
    /// people who issued credentials for each other could deadlock.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a query fails, and the errors of
    /// [`Model::grants`].
    async fn issued_credential_stands(
        &self,
        txn: &DatabaseTransaction,
        issued_by: Option<i64>,
    ) -> ModelResult<bool> {
        let Some(issuer_id) = issued_by else {
            return Ok(true);
        };
        let issuer = Self::find_live()
            .filter(Column::Id.eq(issuer_id))
            .filter(Column::Active.eq(true))
            .one(txn)
            .await?;
        let Some(issuer) = issuer else {
            return Ok(false);
        };
        let (held, target) = (issuer.grants(txn).await?, self.grants(txn).await?);
        Ok(credential_still_stands(
            &held,
            issuer.id == self.id,
            &target,
        ))
    }

    /// Whether this account's pending temporary password may still sign in:
    /// [`Model::issued_credential_stands`] for its issuer,
    /// `temp_password_issued_by` (ADR 0070 §2; research: DECISIONS R53
    /// (D231)).
    ///
    /// - `self`: the account as the sign-in's password step stored it, its
    ///   row locked on `txn` by that step's `UPDATE`, which also matched it
    ///   as live, active and at the `token_version` that the sign-in checked.
    /// - `txn`: the transaction of the password step's writes.
    ///
    /// Call it only for an account with a pending temporary password
    /// (`temp_password_expires_at` set): the issuer of none is NULL like the
    /// system's, which stands.
    ///
    /// # Errors
    ///
    /// Those of [`Model::issued_credential_stands`].
    async fn temporary_password_stands(&self, txn: &DatabaseTransaction) -> ModelResult<bool> {
        self.issued_credential_stands(txn, self.temp_password_issued_by)
            .await
    }

    /// Locks this account's row on `txn` and returns it as stored, or `None`
    /// when the account is no longer in the state that the request's session
    /// was checked against.
    ///
    /// - `txn`: the transaction of a change that the account makes to itself.
    ///   The lock is the one that its `UPDATE` takes anyway.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when the query fails.
    async fn lock_unless_session_ended(
        &self,
        txn: &DatabaseTransaction,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(self.id)
            .lock(LockType::NoKeyUpdate)
            .one(txn)
            .await?
            .filter(|stored| stored.session_state() == self.session_state()))
    }

    /// Checks whether `current` is this account's password, for a change that
    /// a signed-in person confirms with it (ADR 0006 §7, the own e-mail
    /// address; §6, turning two-factor sign-in on, as ADR 0069 amends it, and
    /// off).
    ///
    /// - `hashing`: the process's hashing permits.
    /// - `current`: the current password as typed.
    ///
    /// Returns [`Busy`] when no permit became free in time; nothing is known
    /// about the password then. A right and a wrong password cost the same,
    /// for the reason that [`Model::check_password_change`] gives, and like it
    /// this writes nothing and belongs behind
    /// [`login_throttle::throttle_check`].
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the hashing panics.
    pub async fn confirm_password(
        &self,
        hashing: &PasswordHashing,
        current: String,
    ) -> ModelResult<Result<bool, Busy>> {
        let stored = self.password_hash.clone();
        hashing
            .run(move || check_current_password(stored.as_deref(), &current))
            .await
    }

    /// Checks whether `current` is this account's password, as
    /// [`Model::confirm_password`] does, and when it is, hashes a new set of
    /// recovery codes in the same hashing permit: for turning two-factor
    /// sign-in on and for new codes (ADR 0006 §6).
    ///
    /// - `hashing`: the process's hashing permits.
    /// - `current`: the current password as typed.
    /// - `codes`: the new set, which the caller shows once the change is
    ///   committed.
    ///
    /// Returns the codes' Argon2id hashes, in order, for a right password,
    /// `None` for a wrong one, and [`Busy`] when no permit became free in
    /// time. The codes are hashed for a wrong password too, and the hashes
    /// dropped, so that a right and a wrong password cost the same: a
    /// refusal after the hashing must not tell by its time that the password
    /// was right (`check_password_for_new_codes`). An empty `codes` hashes
    /// nothing. The hashes are made before the change's step, because no
    /// database connection may wait for the hashing
    /// (`super::password_hashing`); a change that is then refused drops
    /// them. It writes nothing, and belongs behind
    /// [`login_throttle::throttle_check`].
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the hashing panics or fails.
    pub async fn confirm_password_for_new_codes(
        &self,
        hashing: &PasswordHashing,
        current: String,
        codes: Vec<RecoveryCode>,
    ) -> ModelResult<Result<Option<Vec<String>>, Busy>> {
        let stored = self.password_hash.clone();
        let checked = hashing
            .run(move || {
                // The hashing as it is, so that a test that counts with it
                // counts what this spends.
                check_password_for_new_codes(
                    stored.as_deref(),
                    &current,
                    &codes,
                    hash_recovery_code,
                )
            })
            .await?;
        checked.map_or_else(|busy| Ok(Err(busy)), |check| check.map(Ok))
    }

    /// Checks whether `current` is this account's password, as
    /// [`Model::confirm_password`] does, and when it is, which of the open
    /// recovery codes `typed` is, in the same hashing permit: for turning
    /// two-factor sign-in off with a recovery code (ADR 0006 §6).
    ///
    /// - `hashing`: the process's hashing permits.
    /// - `current`: the current password as typed.
    /// - `typed`: the recovery code as typed, in its canonical form.
    /// - `open`: the account's open codes, which the throttle check's step
    ///   read ([`user_recovery_codes::Model::open_of`]).
    ///
    /// Returns [`Busy`] when no permit became free in time; nothing is known
    /// then. The recovery code is compared for a wrong password too, so that
    /// both cost the same, for the reason that
    /// [`Model::confirm_password_for_new_codes`] gives. A match only says
    /// that the code was open when `open` was read:
    /// the change marks it as used, under the account's row lock, and only
    /// then is it spent ([`user_recovery_codes::Model::mark_used`]). It
    /// writes nothing, and belongs behind [`login_throttle::throttle_check`].
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the hashing panics.
    pub async fn confirm_password_and_recovery_code(
        &self,
        hashing: &PasswordHashing,
        current: String,
        typed: RecoveryCode,
        open: Vec<user_recovery_codes::OpenCode>,
    ) -> ModelResult<Result<RecoveryCodeCheck, Busy>> {
        let stored = self.password_hash.clone();
        hashing
            .run(move || {
                // The verification as it is, so that a test that counts with
                // it counts what this spends.
                let verify = |hash: &str| verify_recovery_code(&typed, hash);
                check_password_and_recovery_code(stored.as_deref(), &current, &open, verify)
            })
            .await
    }

    /// Which of the open recovery codes `typed` is, for the sign-in's TOTP
    /// step (ADR 0006 §4): the row's id, or `None`.
    ///
    /// - `hashing`: the process's hashing permits.
    /// - `typed`: the recovery code as typed, in its canonical form.
    /// - `open`: the account's open codes, which the throttle check's step
    ///   read.
    ///
    /// Returns [`Busy`] when no permit became free in time. Every call costs
    /// the same
    /// ([`RECOVERY_CODE_COUNT`](recovery_codes::RECOVERY_CODE_COUNT) Argon2id
    /// verifications), and a match is spent only when the sign-in marks it,
    /// as for [`Model::confirm_password_and_recovery_code`].
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the hashing panics.
    pub async fn find_recovery_code(
        hashing: &PasswordHashing,
        typed: RecoveryCode,
        open: Vec<user_recovery_codes::OpenCode>,
    ) -> ModelResult<Result<Option<i64>, Busy>> {
        hashing
            .run(move || find_open_recovery_code(&open, |hash| verify_recovery_code(&typed, hash)))
            .await
    }

    /// Saves the account's own name and, when `input` has a new one, its
    /// e-mail address on `txn`, with the next `users` revision and the
    /// `update` entry (ADR 0006 §7; ADR 0011 §4, §5), and returns the stored
    /// account with its roles and grants.
    ///
    /// - `txn`: the transaction of the save. The caller commits it, or rolls
    ///   it back on any error.
    /// - `input`: the checked fields. The caller has checked the current
    ///   password for a new address ([`Model::confirm_password`]).
    /// - `based_on`: the version of the account that the page read; the
    ///   locked row must still have it ([`stale_save::check_stored`],
    ///   ADR 0064).
    /// - `request_id`: Loco's request id, for the revision and the entry.
    ///
    /// Returns `None`, with nothing written, when the session ended since the
    /// request began, as [`Model::change_password`] does.
    ///
    /// A content update, unlike the account events: the account itself becomes
    /// `updated_by`, and the entry has no label and no client address. The
    /// sessions hold, because ADR 0006 §2 ends them for neither field.
    ///
    /// # Errors
    ///
    /// - [`ModelError::EntityAlreadyExists`] when another account has the
    ///   address ([`EMAIL_INDEX`]); `txn` is aborted then, and only a rollback
    ///   is left to do;
    /// - [`ModelError::Any`] holding a [`stale_save::RecordChanged`] when the
    ///   account was saved again after `based_on`;
    /// - every error of [`revisions::record_save`] and [`Model::grants`];
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit_own_account(
        &self,
        txn: &DatabaseTransaction,
        input: &OwnAccountInput,
        based_on: BasedOn,
        request_id: Option<String>,
    ) -> ModelResult<Option<(Self, AccountGrants)>> {
        let Some(stored) = self.lock_unless_session_ended(txn).await? else {
            return Ok(None);
        };
        stale_save::check_stored(stored.updated_at, based_on)?;
        let email = input.new_email().map(|email| Some(email.to_owned()));
        let changes = ActiveModel {
            name: ActiveValue::Set(input.name().to_owned()),
            email: email.map_or(ActiveValue::NotSet, ActiveValue::Set),
            updated_by: ActiveValue::Set(Some(self.id)),
            ..Default::default()
        };
        let user = update_live(txn, self.id, changes).await?;
        let grants = user.grants(txn).await?;
        let actor = Actor::User(user.id);
        record_save(txn, actor, &user, &grants, Reason::Update, None, request_id).await?;
        Ok(Some((user, grants)))
    }

    /// The account's revision snapshot (ADR 0011 §4): the allow-list of
    /// [`UserRevision`], from the stored row.
    ///
    /// - `grants`: the account's stored roles and extra grants, read on the
    ///   transaction of the save ([`Model::grants`]).
    #[must_use]
    pub fn revision_snapshot(&self, grants: &AccountGrants) -> UserRevision {
        UserRevision::of(&self.name, self.email.as_deref(), self.active, grants)
    }

    /// Creates the seed account `account`, with its roles, unless an account
    /// already has its address, for `Hooks::seed` (`crate::domain::seed`).
    ///
    /// - `db`: the application's connection pool. The password is hashed
    ///   before the transaction that writes the account begins.
    /// - `hashing`: the process's hashing permits.
    /// - `account`: the account to create; its password is hashed here, with
    ///   [`hash_password`] and a fresh salt, so no hash of it is ever
    ///   committed.
    ///
    /// The address is compared as sign-in compares it (`lower(email)`), over
    /// every row, trashed ones included, because the unique index
    /// `users_lower_email_key` covers them too. An account that has it is
    /// left exactly as it is, whatever its state and its roles, so seeding
    /// twice gives the result of seeding once, as `find_or_create_by` does in
    /// a Rails seed. To start over, recreate the database (`AGENTS.md`,
    /// "Commands").
    ///
    /// The new account is active, has a password and no two-factor, and needs
    /// no password change, so the browser sign-in gives it a full session. It
    /// holds `account.roles` (`user_roles`) and no extra grant; the account
    /// and its roles are written in one transaction, so no account is ever
    /// left without the roles the seed promises. `created_at` and
    /// `updated_at` come from PostgreSQL's clock, the columns' default
    /// (research: DECISIONS R15 (D90)), and `created_by` stays NULL: the
    /// system created it. No revision or activity entry is written: the seed
    /// fills only local development, test and E2E databases
    /// (`crate::domain::seed::check_environment`).
    ///
    /// The caller checks the environment first; this method does not see it.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when hashing fails, or with [`Busy`] when no
    /// hashing permit became free in time; [`ModelError::DbErr`] when a
    /// query fails, including the unique violation of a concurrent seed that
    /// inserted the same address first. Nothing is written then.
    pub async fn seed_account(
        db: &DatabaseConnection,
        hashing: &PasswordHashing,
        account: &SeedAccount,
    ) -> ModelResult<SeedOutcome> {
        if let Some(existing) = Entity::find()
            .filter(lower_email_equals(account.email))
            .one(db)
            .await?
        {
            return Ok(SeedOutcome::AlreadyPresent(existing));
        }
        let password = account.password;
        let password_hash = hashing
            .run(move || hash_password(password))
            .await?
            .map_err(ModelError::wrap)??;
        let txn = db.begin().await?;
        let created = ActiveModel {
            email: ActiveValue::Set(Some(account.email.to_owned())),
            name: ActiveValue::Set(account.name.to_owned()),
            password_hash: ActiveValue::Set(Some(password_hash)),
            ..Default::default()
        }
        .insert(&txn)
        .await?;
        for role in account.roles {
            user_roles::ActiveModel {
                user_id: ActiveValue::Set(created.id),
                role_id: ActiveValue::Set(role.id()),
            }
            .insert(&txn)
            .await?;
        }
        txn.commit().await?;
        Ok(SeedOutcome::Created(created))
    }

    /// The roles and the extra grants that this account holds, as stored now
    /// (ADR 0007 §3).
    ///
    /// - `db`: the connection or transaction to query.
    ///
    /// The admin session check (`open_session` in
    /// `controllers::admin::session`, which the admin route table's guard
    /// calls before the handler) calls it on every request, after the
    /// session rules, so a role or grant change applies on the account's
    /// next request (ADR 0007 §5, "Fresh data"; ADR 0006 §2); nothing is
    /// cached (ADR 0016). Both lists come from one statement, and so from one
    /// committed state ([`GRANTS_QUERY`] says why that matters). The account's
    /// state (trashed, inactive) is not checked here: the session check has
    /// done that.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when the query fails, and [`ModelError::Any`]
    /// with a [`crate::domain::authz::StoredGrantError`] when a stored role id
    /// or permission is not one that `crate::domain::authz` defines, which
    /// the schema's foreign key and CHECK rule out. Never
    /// [`ModelError::EntityNotFound`], which Loco would answer with `404`: an
    /// account without roles or grants has an empty [`AccountGrants`].
    pub async fn grants<C>(&self, db: &C) -> ModelResult<AccountGrants>
    where
        C: ConnectionTrait,
    {
        let rows = StoredGrant::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            GRANTS_QUERY,
            [self.id.into()],
        ))
        .all(db)
        .await?;
        AccountGrants::from_stored(
            rows.iter().filter_map(|row| row.role_id),
            rows.iter().filter_map(|row| row.permission.as_deref()),
        )
        .map_err(ModelError::wrap)
    }

    /// Signs a session token for this account (ADR 0006 §1).
    ///
    /// - `scope`: what the token may do.
    /// - `secret`: the base64 JWT secret, `auth.jwt.secret`.
    /// - `expiration`: the token's lifetime in seconds, `auth.jwt.expiration`.
    /// - `auth_time`: when the password step succeeded: at sign-in the app
    ///   clock's "now" that the caller read (ADR 0010 point 7), and at a
    ///   sliding refresh the `auth_time` of the session it renews, so the
    ///   absolute limit counts from the sign-in (ADR 0006 §1). The claim
    ///   holds it in whole seconds since the Unix epoch, a JWT `NumericDate`
    ///   like `exp`.
    ///
    /// The token is Loco's HS512 JWT: Loco's `pid` claim (this account's
    /// UUID) and `exp` (the current time plus `expiration`, which Loco
    /// computes), plus [`TOKEN_VERSION_CLAIM`] with `token_version`,
    /// [`SCOPE_CLAIM`] with `scope` and [`AUTH_TIME_CLAIM`]
    /// (the claim names of [`crate::domain::session`], which checks them).
    ///
    /// # Errors
    ///
    /// [`ModelError::Jwt`] when `secret` is not valid base64 or signing fails.
    pub fn generate_session_token(
        &self,
        scope: SessionScope,
        secret: &str,
        expiration: u64,
        auth_time: DateTime<Utc>,
    ) -> ModelResult<String> {
        let mut claims = serde_json::Map::new();
        claims.insert(TOKEN_VERSION_CLAIM.to_owned(), self.token_version.into());
        claims.insert(SCOPE_CLAIM.to_owned(), scope.claim().into());
        claims.insert(AUTH_TIME_CLAIM.to_owned(), auth_time.timestamp().into());
        Ok(JWT::new(secret).generate_token(expiration, self.pid.to_string(), claims)?)
    }

    /// The columns of this row that decide whether its sessions still hold,
    /// for [`crate::domain::session::check_session`] (ADR 0006 §1).
    ///
    /// The admin session check (`open_session` in
    /// `controllers::admin::session`) calls it on the row it has just read
    /// for the request, so the check always sees the stored state: a deactivation, a
    /// trash or a `token_version` increment applies on the next request
    /// (ADR 0006 §2, ADR 0016).
    #[must_use]
    pub fn session_state(&self) -> AccountState {
        AccountState {
            trashed: self.deleted_at.is_some(),
            anonymised: self.anonymised_at.is_some(),
            active: self.active,
            token_version: self.token_version,
        }
    }

    /// Decrypts this account's stored TOTP secret
    /// (`users.totp_secret_encrypted`, ADR 0006 §6).
    ///
    /// - `key`: the derived key from `settings.admin_auth`, passed in by the
    ///   caller (ADR 0008 rule 2).
    ///
    /// The value is authenticated with this row's `id`, so bytes that were
    /// copied here from another account's row do not decrypt. Whether
    /// two-factor is on is `totp_enabled_at`, not this column: during
    /// enrolment the secret is stored before the first code confirms it.
    ///
    /// # Errors
    ///
    /// [`DecryptError::Length`] or [`DecryptError::Authentication`] when the
    /// stored value is not this row's secret under `key`. Either means the
    /// row was changed outside backend3 or the key is not the one the
    /// secret was stored with; the caller refuses the code.
    pub fn totp_secret(&self, key: &TotpEncryptionKey) -> Result<Option<TotpSecret>, DecryptError> {
        self.totp_secret_encrypted
            .as_deref()
            .map(|stored| totp_secret::decrypt(key, self.id, stored))
            .transpose()
    }
}

/// Lets Loco's `JWTWithUser<users::Model>` extractor load the account that a
/// session token names (ADR 0006 §1).
#[async_trait::async_trait]
impl Authenticable for Model {
    /// backend3 has no API keys: the starter's `api_key` column is not
    /// created (ADR 0006 §4), and scripts use Bearer session tokens, so no
    /// key ever matches.
    ///
    /// - `_db`: unused.
    /// - `_api_key`: unused.
    async fn find_by_api_key(_db: &DatabaseConnection, _api_key: &str) -> ModelResult<Self> {
        Err(ModelError::EntityNotFound)
    }

    /// Loads the account whose `pid` the token's `pid` claim holds, whatever
    /// its state: the admin session check rejects trashed, anonymised and
    /// inactive accounts with the reason (ADR 0006 §1).
    ///
    /// - `db`: the application's connection.
    /// - `claims_key`: the token's `pid` claim.
    async fn find_by_claims_key(db: &DatabaseConnection, claims_key: &str) -> ModelResult<Self> {
        Self::find_by_pid(db, claims_key).await
    }
}

/// The reads of the „Felhasználók” screens (parity RBAC-02, NEW-10).
impl Model {
    /// The select of every live account: not in the trash and not anonymised
    /// (ADR 0011 §3). A deactivated account is live.
    #[must_use]
    pub fn find_live() -> sea_orm::Select<Entity> {
        Entity::find()
            .filter(Column::DeletedAt.is_null())
            .filter(Column::AnonymisedAt.is_null())
    }

    /// One page of the live accounts and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::users::LIST`).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`super::list_page::fetch`]).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_live_page(
        db: &DatabaseConnection,
        query: &crate::domain::list_query::ListQuery,
    ) -> ModelResult<super::list_page::Page<Self>> {
        super::list_page::fetch(db, Self::find_live(), query).await
    }

    /// The account with `id`, live or in the trash, but not anonymised: what
    /// an account's own page shows.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the account's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no account has the id or it is
    /// anonymised; [`ModelError::DbErr`] when the query fails.
    pub async fn find_not_anonymised_by_id<C>(db: &C, id: i64) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        Entity::find_by_id(id)
            .filter(Column::AnonymisedAt.is_null())
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The roles and the extra grants of each account of a list page, by
    /// account id; an account that holds nothing has an empty
    /// [`AccountGrants`].
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `accounts`: the accounts, at most a page of them.
    ///
    /// For showing only. The roles and the grants come from two statements,
    /// so a change between them can give a mixture that was never stored;
    /// whatever decides what an account may do reads [`Model::grants`].
    ///
    /// # Errors
    ///
    /// As [`Model::grants`].
    pub async fn grants_of<C>(
        db: &C,
        accounts: &[Self],
    ) -> ModelResult<std::collections::BTreeMap<i64, AccountGrants>>
    where
        C: ConnectionTrait,
    {
        let ids: Vec<i64> = accounts.iter().map(|account| account.id).collect();
        let roles = user_roles::Entity::find()
            .filter(user_roles::Column::UserId.is_in(ids.iter().copied()))
            .all(db)
            .await?;
        let permissions = super::user_permissions::Entity::find()
            .filter(super::user_permissions::Column::UserId.is_in(ids.iter().copied()))
            .all(db)
            .await?;
        ids.into_iter()
            .map(|id| {
                let grants = AccountGrants::from_stored(
                    roles
                        .iter()
                        .filter(|row| row.user_id == id)
                        .map(|row| row.role_id),
                    permissions
                        .iter()
                        .filter(|row| row.user_id == id)
                        .map(|row| row.permission.as_str()),
                )
                .map_err(ModelError::wrap)?;
                Ok((id, grants))
            })
            .collect()
    }
}

impl Trashable for Entity {
    type Snapshot = UserRevision;

    /// No label: an account is a person, and the log keeps only the id
    /// (ADR 0011 §5).
    ///
    /// - `_record`: unused.
    fn entry_label(_record: &Model) -> Option<String> {
        None
    }

    fn label_expr() -> Option<Expr> {
        None
    }

    /// Not anonymised: an anonymised account keeps its `deleted_at`, but it
    /// is never in the trash and cannot be restored (ADR 0006 §7).
    fn trash_condition() -> Option<Expr> {
        Some(Column::AnonymisedAt.is_null())
    }
}

/// The trash of the accounts, „Lomtár” (parity RBAC-02, NEW-05; ADR 0006 §2,
/// §7; ADR 0011 §3, §8). An account's row is never deleted: its permanent
/// delete is the anonymisation ([`ActiveModel::anonymise`], ADR 0011 §6).
impl Model {
    /// One page of the accounts in the trash and their total, each with when
    /// and by whom it was deleted, as a checked list request asks
    /// (`trashed=true`). An anonymised account is not among them.
    ///
    /// - `db`: the pool.
    /// - `query`: the request, checked against `crate::domain::users::LIST`.
    ///
    /// # Errors
    ///
    /// Those of [`trash::trashed_page`].
    pub async fn list_trashed_page(
        db: &DatabaseConnection,
        query: &crate::domain::list_query::ListQuery,
    ) -> ModelResult<super::list_page::Page<(Self, Deletion)>> {
        trash::trashed_page::<Entity>(db, query).await
    }

    /// The account with `id` in the trash, locked until `txn` ends: what a
    /// restore brings back or a permanent delete anonymises, whose roles
    /// their guards read (`crate::domain::authz::check_state_change`).
    ///
    /// - `txn`: the restore's or the permanent delete's transaction.
    /// - `id`: the account's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no account has the id, or it is
    /// live or anonymised; [`ModelError::DbErr`] when the query fails.
    pub async fn lock_trashed_by_id(txn: &DatabaseTransaction, id: i64) -> ModelResult<Self> {
        Entity::find_by_id(id)
            .filter(trash::in_trash::<Entity>()?)
            .lock(LockType::NoKeyUpdate)
            .one(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }
}

impl ActiveModel {
    /// Moves this live account to the trash as `actor`, deactivated and with
    /// its sessions ended, writes the `delete` entry, and returns the stored
    /// row (ADR 0006 §2, §7; ADR 0011 §3).
    ///
    /// - `self`: the account, from a stored row. Only its `id` is read.
    /// - `txn`: the delete's transaction, which holds the account locked
    ///   ([`Model::lock_live_by_id`]); the caller commits it, or rolls it back
    ///   on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`, NULL for
    ///   [`Actor::System`].
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// The caller has checked who may do it
    /// (`crate::domain::authz::check_state_change`, [`Model::is_last_admin`]).
    ///
    /// The one `UPDATE` of the trash also sets `active` to false and
    /// increments `token_version` ([`ActiveModel::revoke_sessions`] says
    /// why), so every session of the account ends on its next request. It
    /// writes no revision (ADR 0011 §4): the latest revision keeps the
    /// `active` from before the delete, which [`ActiveModel::restore`] brings
    /// back. Neither `user_deactivated` nor an `update` entry: the `delete`
    /// entry is the step's one entry.
    ///
    /// # Errors
    ///
    /// Those of [`trash::move_to_trash`]: [`ModelError::EntityNotFound`] when
    /// no live account has the id.
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let also = vec![
            (Column::Active, Expr::value(false)),
            (Column::TokenVersion, token_version_plus_one()),
        ];
        trash::move_to_trash_with::<Entity>(txn, actor, self, also, request_id).await
    }

    /// Brings this account back from the trash as `actor`, as active as it
    /// was before its delete, writes the `restore` entry, and returns the
    /// stored row (ADR 0006 §7, "active flag as before"; ADR 0011 §3).
    ///
    /// - `self`: the account, from a stored row. Only its `id` is read.
    /// - `txn`: the restore's transaction, which holds the account locked
    ///   ([`Model::lock_trashed_by_id`]); the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`].
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// The caller has checked who may do it
    /// (`crate::domain::authz::check_state_change`).
    ///
    /// The `active` comes from the account's latest revision
    /// ([`active_before_delete`]). The sessions that the delete ended stay
    /// ended: the person signs in again, with the password they had.
    ///
    /// # Errors
    ///
    /// - those of [`trash::restore`]: [`ModelError::EntityNotFound`] when no
    ///   account in the trash has the id, an anonymised one included;
    /// - [`ModelError::Any`] with the [`revisions::ReadSnapshotError`] of a
    ///   latest revision that cannot be read.
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = trash::record_id::<Entity>(&self)?;
        let active = active_before_delete(txn, id).await?;
        let also = vec![(Column::Active, Expr::value(active))];
        trash::restore_with::<Entity>(txn, actor, self, also, request_id).await
    }
}

/// Whether account `id` was active before it was moved to the trash: the
/// `active` of its latest revision.
///
/// - `txn`: the restore's transaction.
/// - `id`: the account's id.
///
/// Every change of `active` is a save with a revision ([`Model::set_active`],
/// and the create and the import before it), and the delete writes none, so
/// the latest revision holds the value from before the delete. An account
/// without a revision was written by none of them: only a seed or a test
/// writes one. It stays deactivated, which an editor undoes with one click,
/// whereas an account that came back active by mistake could sign in.
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails, and [`ModelError::Any`] with
/// the [`revisions::ReadSnapshotError`] of a revision that cannot be read as
/// a [`UserRevision`].
async fn active_before_delete(txn: &DatabaseTransaction, id: i64) -> ModelResult<bool> {
    let latest = revisions::Entity::find()
        .filter(revisions::Column::EntityType.eq(ENTITY_TYPE))
        .filter(revisions::Column::EntityId.eq(id))
        .order_by_desc(revisions::Column::RevisionNo)
        .one(txn)
        .await?;
    let Some(latest) = latest else {
        return Ok(false);
    };
    let snapshot = latest
        .read_snapshot::<UserRevision>()
        .map_err(ModelError::wrap)?;
    Ok(snapshot.active)
}

/// Why [`ActiveModel::edit`] refused an account before it wrote anything. A
/// programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditUserError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "edit needs the account's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
}

/// The writes of the user editor, „Felhasználók” (parity RBAC-02, NEW-10).
impl Model {
    /// The live account with `id`, locked until `txn` ends: what the user
    /// editor saves.
    ///
    /// - `txn`: the save's transaction.
    /// - `id`: the account's id.
    ///
    /// With the lock, the address, the roles and the grants that the save is
    /// checked against are the ones that it replaces. Without it, an editor's
    /// save of their own account could put back the address that they are
    /// changing in „Fiókom”, without the password
    /// (`crate::domain::users::changes_own_email`). It is the lock that the
    /// `UPDATE` takes, so it does not hold up writes that name the account as
    /// their actor.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no account has the id, or it is in
    /// the trash or anonymised; [`ModelError::DbErr`] when the query fails.
    pub async fn lock_live_by_id(txn: &DatabaseTransaction, id: i64) -> ModelResult<Self> {
        Self::find_live()
            .filter(Column::Id.eq(id))
            .lock(LockType::NoKeyUpdate)
            .one(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// Whether this account is the last active, live holder of the `admin`
    /// role, who keeps it (ADR 0007 §6,
    /// `crate::domain::authz::GrantGuard::LastAdmin`).
    ///
    /// - `txn`: the transaction of the change that would take the role from
    ///   the account, before that change. It holds the account's row locked
    ///   ([`Model::lock_live_by_id`]).
    ///
    /// Until `txn` ends, no other transaction gets an answer: each locks the
    /// `admin` row of `roles` first, and then reads what the one before it
    /// committed. Otherwise two admins who take the role from each other at
    /// the same moment would each count the other, and nobody would be left.
    /// Every change that can take an active admin away asks here, also one
    /// that deactivates or deletes the account.
    ///
    /// Lock every account that the transaction changes before the first call,
    /// or two such transactions can wait for each other.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a query fails.
    pub async fn is_last_admin(&self, txn: &DatabaseTransaction) -> ModelResult<bool> {
        // `NO KEY UPDATE` lets other saves give roles meanwhile: their rows'
        // foreign key takes `KEY SHARE`.
        roles::Entity::find_by_id(Role::Admin.id())
            .lock(LockType::NoKeyUpdate)
            .one(txn)
            .await?;
        let holders: Vec<i64> = Self::find_live()
            .select_only()
            .column(Column::Id)
            .inner_join(user_roles::Entity)
            .filter(user_roles::Column::RoleId.eq(Role::Admin.id()))
            .filter(Column::Active.eq(true))
            // The second is enough to know that there are more.
            .limit(2)
            .into_tuple()
            .all(txn)
            .await?;
        Ok(holders == [self.id])
    }

    /// Creates an account as `actor`: the row, then its revision 1 and its
    /// `create` entry, in `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it; its user id becomes `created_by` and
    ///   `updated_by`, NULL for [`Actor::System`] (ADR 0011 §2).
    /// - `input`: the checked name and e-mail address.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// The account is pending (ADR 0006 §7): active, without a password, so
    /// nobody can sign in to it until a credential is issued, and without a
    /// role or a grant.
    ///
    /// # Errors
    ///
    /// - [`ModelError::EntityAlreadyExists`] when an account, one in the trash
    ///   included, has the address ([`EMAIL_INDEX`]); `txn` is aborted then,
    ///   and only a rollback is left to do;
    /// - every error of [`revisions::record_save`];
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &UserInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        // A new account of the user editor holds nothing.
        Self::create_with_grants(txn, actor, input, &AccountGrants::default(), request_id).await
    }

    /// Creates an account as `actor` that holds `grants` from the start: the
    /// row, its roles and extra grants, then its revision 1 and its `create`
    /// entry, in `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it; its user id becomes `created_by` and
    ///   `updated_by`, NULL for [`Actor::System`] (ADR 0011 §2).
    /// - `input`: the checked name and e-mail address.
    /// - `grants`: the roles and extra grants the account starts with. The
    ///   caller has decided that they may be given: the user editor gives
    ///   none ([`Model::create`]), and the account-creation task of parity
    ///   AUTH-09 gives the one role that its operator named
    ///   (`crate::tasks::create_account`).
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// Revision 1 holds the grants, so the account's history starts with
    /// what it holds, and the first edit lists the roles among its changed
    /// fields only when it changes them. The save writes only its `create`
    /// entry: `roles_changed` and `grants_changed` record a change of what
    /// an account held (ADR 0011 §5), and a new account held nothing before
    /// its revision 1, as an imported one holds its roles from its `import`
    /// revision without such an entry.
    ///
    /// The account is pending (ADR 0006 §7): active and without a password,
    /// so nobody can sign in to it until a credential is issued.
    ///
    /// # Errors
    ///
    /// As [`Model::create`].
    pub async fn create_with_grants(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &UserInput,
        grants: &AccountGrants,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let user = ActiveModel {
            created_by: ActiveValue::Set(actor.user_id()),
            // Every other column stays unset: `before_save` gives the `pid`,
            // and the database the rest, a NULL `password_hash` among them.
            ..saved_columns(actor, input)
        }
        .insert(txn)
        .await
        .map_err(|error| unique_index::conflict_or_error(error, EMAIL_INDEX))?;
        let none = AccountGrants::default();
        // The user editor's create gives nothing, so it sends no statement here.
        if *grants != none {
            user_roles::Model::replace_roles(txn, user.id, &none.roles, &grants.roles).await?;
            user_permissions::Model::replace_permissions(txn, user.id, &none.extra, &grants.extra)
                .await?;
        }
        record_save(txn, actor, &user, grants, Reason::Create, None, request_id).await?;
        Ok(user)
    }

    /// Deactivates this account as `actor`, or activates it again, in `txn`,
    /// and returns the stored row (ADR 0006 §2, §7).
    ///
    /// - `self`: the account, from [`Model::lock_live_by_id`].
    /// - `txn`: the transaction that holds the account locked; the caller
    ///   commits it, or rolls it back on any error.
    /// - `actor`: who does it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`].
    /// - `active`: whether the account may sign in from now on.
    /// - `request`: the request id, written on the revision and on both
    ///   entries, and the client address, written on the action's entry only.
    ///
    /// The caller has checked who may do it
    /// (`crate::domain::authz::check_state_change`, [`Model::is_last_admin`]).
    ///
    /// An account that is already so is left alone, without a revision or an
    /// entry: a repeated request, or two editors at once, record one change.
    ///
    /// A deactivation ends the account's sessions. An activation does not
    /// bring them back: the person signs in again, with the password they had.
    ///
    /// It is a save of the account, through the edit's save path: the next
    /// revision, an `update`, and its `update` entry, which names `active` as
    /// the changed field, then `user_deactivated` or `user_activated` beside
    /// it, about the same revision and with the same request id (research:
    /// DECISIONS R49 (D210)). Only the action's entry holds the client
    /// address, as on an edit (ADR 0011 §5). Without the revision, the next
    /// edit would list `active` among the fields that it changed.
    ///
    /// # Errors
    ///
    /// - [`ModelError::EntityNotFound`] when the account is no longer live,
    ///   which the lock rules out;
    /// - every error of [`revisions::record_save`], [`activity_log::record`]
    ///   and [`Model::grants`];
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn set_active(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        active: bool,
        request: RequestContext,
    ) -> ModelResult<Self> {
        if self.active == active {
            return Ok(self);
        }
        let id = self.id;
        let changes = ActiveModel {
            active: ActiveValue::Set(active),
            updated_by: ActiveValue::Set(actor.user_id()),
            ..Default::default()
        };
        if !active {
            let mut revoked = changes.clone();
            revoked.id = ActiveValue::Unchanged(id);
            revoked.revoke_sessions(txn).await?;
        }
        // After a revocation, which leaves `updated_at` alone, this only adds
        // the save's instant.
        let user = update_live(txn, id, changes).await?;
        let grants = user.grants(txn).await?;
        let request_id = request.request_id.clone();
        let revision_id =
            record_save(txn, actor, &user, &grants, Reason::Update, None, request_id).await?;
        let action = if active {
            Action::UserActivated
        } else {
            Action::UserDeactivated
        };
        record_actions(txn, actor, id, revision_id, [action], request).await?;
        Ok(user)
    }
}

impl ActiveModel {
    /// Saves `input` and `grants` over this live account as `actor`: the row,
    /// its roles and extra grants, then its next revision and the `update`
    /// entry (`revert` for a save that was loaded from an earlier revision)
    /// with the names of the changed fields, in `txn` (ADR 0011 §7), and
    /// returns the stored row.
    ///
    /// - `self`: the account, from [`Model::lock_live_by_id`]. Only its `id`
    ///   is read, so a column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`].
    /// - `input`: the name and the e-mail address, checked against the locked
    ///   row's. The caller has refused a change of the actor's own address
    ///   (`crate::domain::users::changes_own_email`).
    /// - `grants`: every role and extra grant that the account is to hold. The
    ///   caller has checked the change against the stored ones
    ///   (`crate::domain::authz::check_grant_change`,
    ///   [`Model::is_last_admin`]).
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert").
    /// - `request`: the request id, written on the revision and the entries,
    ///   and the client address, written on the account entries only.
    ///
    /// A change of the roles also writes `roles_changed`, and one of the
    /// grants `grants_changed` (ADR 0011 §5), both with the new revision, so
    /// that the log can be read for them alone. They come beside the `update`
    /// entry and never in its place (research: DECISIONS R49 (D210)).
    ///
    /// The account's sessions hold, because ADR 0006 §2 ends them for none of
    /// the fields: new roles apply on its next request. Its state stays as it
    /// is, also on a revert.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditUserError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live account has the id;
    /// - [`ModelError::EntityAlreadyExists`] as for [`Model::create`], when
    ///   another account has the address;
    /// - every error of [`revisions::record_save`], among them a `revert_of`
    ///   that names no revision of the account
    ///   ([`revisions::unknown_revert_of`]);
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &UserInput,
        grants: &AccountGrants,
        revert_of: Option<i32>,
        request: RequestContext,
    ) -> ModelResult<Model> {
        let (ActiveValue::Set(id) | ActiveValue::Unchanged(id)) = self.id else {
            return Err(ModelError::wrap(EditUserError::NoId));
        };
        let user = update_live(txn, id, saved_columns(actor, input)).await?;
        let stored = user.grants(txn).await?;
        user_roles::Model::replace_roles(txn, id, &stored.roles, &grants.roles).await?;
        user_permissions::Model::replace_permissions(txn, id, &stored.extra, &grants.extra).await?;
        let reason = Reason::of_edit(revert_of);
        let request_id = request.request_id.clone();
        let revision_id =
            record_save(txn, actor, &user, grants, reason, revert_of, request_id).await?;
        let actions = [
            (stored.roles != grants.roles, Action::RolesChanged),
            (stored.extra != grants.extra, Action::GrantsChanged),
        ]
        .into_iter()
        .filter_map(|(changed, action)| changed.then_some(action));
        record_actions(txn, actor, id, revision_id, actions, request).await?;
        Ok(user)
    }
}

/// Writes an entry of each account action in `actions` beside the entry of
/// the save that wrote the revision `revision_id` of an account, in `txn`
/// (ADR 0011 §5): an action's entry never takes the place of the save's own
/// (research: DECISIONS R49 (D210)).
///
/// - `txn`: the save's transaction, which wrote the revision.
/// - `actor`: who saved the account, the actor of the save's entry too.
/// - `account_id`: the saved account, each entry's record.
/// - `revision_id`: the id of the revision that [`record_save`] returned for
///   the save; each entry names it.
/// - `actions`: the account actions that the save took, in the order in which
///   they are written; none writes nothing.
/// - `request`: the request id, which the caller gave [`record_save`] for the
///   revision and the save's entry too, and the client address, which only
///   these entries hold: the save's entry is a content entry.
///
/// # Errors
///
/// Every error of [`activity_log::record`]; the entries written before it
/// stay in `txn`, which the caller rolls back.
async fn record_actions(
    txn: &DatabaseTransaction,
    actor: Actor,
    account_id: i64,
    revision_id: i64,
    actions: impl IntoIterator<Item = Action>,
    request: RequestContext,
) -> ModelResult<()> {
    for action in actions {
        let entry = Entry {
            revision_id: Some(revision_id),
            ..account_entry(action, account_id, request.clone())
        };
        activity_log::record(txn, actor, entry).await?;
    }
    Ok(())
}

/// The columns that the user editor's create and edit both write; the others
/// stay unset.
///
/// - `actor`: who saves the account.
/// - `input`: the checked name and e-mail address.
fn saved_columns(actor: Actor, input: &UserInput) -> ActiveModel {
    ActiveModel {
        name: ActiveValue::Set(input.name().to_owned()),
        email: ActiveValue::Set(Some(input.email().to_owned())),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    }
}

/// Writes `columns` and the save's instant on the live account `id`, and
/// returns the stored row: the content update of an account.
///
/// - `txn`: the save's transaction.
/// - `id`: the account's id.
/// - `columns`: the columns to write; an unset one stays as it is.
///
/// # Errors
///
/// [`ModelError::EntityNotFound`] when no live account has the id,
/// [`ModelError::EntityAlreadyExists`] when another account has the address
/// ([`EMAIL_INDEX`]), and [`ModelError::DbErr`].
async fn update_live(
    txn: &DatabaseTransaction,
    id: i64,
    columns: ActiveModel,
) -> ModelResult<Model> {
    Entity::update_many()
        .set(columns)
        .col_expr(Column::UpdatedAt, Expr::current_timestamp())
        .filter(Column::Id.eq(id))
        .filter(Column::DeletedAt.is_null())
        .filter(Column::AnonymisedAt.is_null())
        .exec_with_returning(txn)
        .await
        .map_err(|error| unique_index::conflict_or_error(error, EMAIL_INDEX))?
        .into_iter()
        .next()
        .ok_or(ModelError::EntityNotFound)
}

/// Writes the revision of a save of `user` and its activity entry, without a
/// label (ADR 0011 §4, §5), and returns the revision's id: the second half of
/// every content write here.
///
/// - `txn`: the save's transaction, which wrote `user`.
/// - `actor`: who saved it.
/// - `user`: the stored row after the write.
/// - `grants`: the account's roles and extra grants after the write.
/// - `reason`: [`Reason::Create`], [`Reason::Update`], or an edit's
///   [`Reason::of_edit`].
/// - `revert_of`: the revision that a revert was loaded from.
/// - `request_id`: Loco's request id, if any.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    user: &Model,
    grants: &AccountGrants,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<i64> {
    let snapshot = user.revision_snapshot(grants);
    let save = Save {
        revert_of,
        request_id,
        ..Save::new(user.id, reason, &snapshot)
    };
    let saved = revisions::record_save(txn, actor, save).await?;
    Ok(saved.revision.id)
}
