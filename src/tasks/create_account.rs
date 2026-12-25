//! `create_account`: creates an account with one role and a temporary
//! password, and shows the password once (parity AUTH-09, ADR 0006 §4, §5).
//!
//! ```sh
//! backend3-cli task create_account email:<e-mail address> "name:<name>" role:<writer|secretary|supervisor|admin>
//! backend3-cli task create_account ... before_import:yes   # staging only: before its rehearsal import
//! ```
//!
//! It makes the first admin of a fresh development or staging database, where
//! no `edit users` holder exists yet to create one in the admin („Felhasználók”).
//! Production's first accounts come only from the cut-over import (ADR 0006
//! §4, ADR 0003), so in production, which staging also runs as, the task
//! refuses until the activity log holds an `import` entry, unless the operator
//! passes `before_import:yes` ([`ImportGuard`]; `AGENTS.md`, "The pre-import
//! invariant"). After the import it creates an account there as anywhere
//! else, though an `edit users` holder in the admin stays the usual way.
//!
//! What a run writes, in one transaction, all as [`Actor::System`]
//! (ADR 0011 §2):
//!
//! - the account, active, with the name and the address that the user
//!   editor's rules checked, the one role, and its revision 1 and `create`
//!   entry, which hold that role ([`users::Model::create_with_grants`]);
//! - a temporary password that the system issues
//!   ([`users::ActiveModel::issue_temporary_password`]): its Argon2id hash
//!   with `must_change_password`, an expiry `admin_auth.temp_password_ttl_secs`
//!   after the run (72 hours by default), the next `token_version`, and the
//!   `temporary_password_issued` entry. Its issuer,
//!   `users.temp_password_issued_by`, is NULL: the system has no account, so
//!   the CHECK `users_temp_password_issuer_pending` holds (an issuer only
//!   beside an expiry), and the sign-in's second ask of the issue's rule
//!   finds no issuer to ask about and lets it stand (ADR 0070 §1, §2). The
//!   sign-in still asks what it asks of every account (live, active, the
//!   `token_version`), refuses the password from its expiry on, and opens
//!   with it only the forced password change, which needs another password
//!   (ADR 0006 §4, ADR 0061). An account with this role made in the admin
//!   would get the same credential from an `edit users` holder, whose rule
//!   the sign-in would ask again; the task has no such holder.
//!
//! The password is made by the one generator of temporary passwords, which
//! the admin's issue uses too ([`new_temporary_password`]: 16 characters
//! without look-alikes), and hashed under the process's hashing permits
//! before the task lock is taken. It is written once to stdout, never to the
//! log ([`created_notice`]), right before the commit: a run that fails before
//! it shows nothing. A commit that fails after it cannot say whether the
//! account exists (the server may have committed before the connection
//! broke), so its message says how to find out: a second run refuses the
//! address as taken when the first one created the account, and the printed
//! password is then that account's. The log line of a run names the
//! account's id and role, never its address or name.
//!
//! Every refusal names its argument (`domain::create_account`): an unknown
//! key, an argument given twice, a missing `email`, `name` or `role`, a name
//! or an address that the user editor would refuse, a role that is none of
//! the four, a `before_import` other than `yes`; and an address that an
//! account already has, also one in the trash, compared as the sign-in
//! compares it. The task never changes an existing account, so a second run
//! with the same address is refused and writes nothing, and a run that the
//! lock skips writes nothing either (ADR 0016 §4). It is no `CronJob` task:
//! an operator runs it by hand, in an interactive session (`oc exec`), so the
//! password reaches only that terminal.
//!
//! Like every task, it depends on `src/models/` and `src/domain/`, never on
//! `src/controllers/` (ADR 0008, "Allowed dependencies"): the generator comes
//! from [`crate::models::credentials`], and the hashing permits straight from
//! the shared store, where `App::after_context` puts them.

use std::{
    collections::BTreeSet,
    io::{self, Write},
};

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::TransactionTrait;

use crate::{
    app::clock,
    domain::{
        activity::Actor,
        authz::AccountGrants,
        create_account::{AccountOptions, EMAIL, ImportGuard, TASK_NAME, created_notice},
        credentials::{TemporaryPassword, expires_at},
    },
    models::{
        activity_log::{self, RequestContext},
        credentials::new_temporary_password,
        password_hashing::PasswordHashing,
        task_lock::{TaskLockOutcome, with_task_lock},
        users,
    },
    settings::Settings,
};

/// The task: `backend3-cli task create_account email:... name:... role:...`.
pub struct CreateAccount;

#[async_trait]
impl Task for CreateAccount {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Creates an account with one role and a temporary password, which it shows \
                     once (parity AUTH-09): email:<address> name:<name> \
                     role:<writer|secretary|supervisor|admin> [before_import:yes]"
                .to_owned(),
        }
    }

    /// Checks the arguments, makes and hashes the password, and creates the
    /// account under the task lock ([`create_account`]), printing the
    /// password to stdout once.
    ///
    /// - `ctx`: the application context: the database, the settings, the
    ///   environment's name, the app clock and the hashing permits.
    /// - `vars`: the `key:value` arguments, both as Loco reads them
    ///   (`Vars::cli`) and as they were given (`Vars::args`), from which a
    ///   repeated argument is told.
    ///
    /// # Errors
    ///
    /// Every refusal of [`AccountOptions::from_arguments`], before anything
    /// else; a busy or failed hashing, or a failed random source, before the
    /// lock; and the errors of [`with_task_lock`] and [`create_account`].
    /// Nothing is created then, but for a commit that fails after the notice
    /// ([`create_account`] says why that one cannot be sure). A run that
    /// finds the lock held returns `Ok(())` and writes nothing.
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let options = AccountOptions::from_arguments(&vars.cli, vars.args())
            .map_err(|error| Error::Message(error.to_string()))?;
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        let guard = ImportGuard::new(&ctx.environment.to_string(), options.before_import);
        let expires_at = expires_at(
            clock(ctx)?.now(),
            settings.admin_auth.temp_password_ttl_secs,
        );
        let password = new_temporary_password()?;
        let password_hash = hash_under_permit(ctx, &password).await?;
        let account = NewAccount {
            options: &options,
            guard: &guard,
            password: &password,
            password_hash,
            expires_at,
        };
        let outcome = with_task_lock(&ctx.db, &self.task().name, move || async move {
            create_account(&ctx.db, account, &mut io::stdout()).await
        })
        .await?;
        if let TaskLockOutcome::Ran(user) = outcome {
            tracing::info!(
                task = TASK_NAME,
                user_id = user.id,
                role = %options.role,
                before_import = options.before_import,
                "created the account; its temporary password went to stdout only"
            );
        }
        Ok(())
    }
}

/// The permits under which this process hashes passwords, from the shared
/// store, where `App::after_context` puts them for the controllers and the
/// tasks alike. The task reads them itself: the controllers' accessor is
/// theirs, and a task does not depend on a controller (ADR 0008, "Allowed
/// dependencies").
///
/// - `ctx`: the task's context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context that Loco
/// builds for a task has them, one built by hand does not.
fn hashing_permits(ctx: &AppContext) -> Result<PasswordHashing> {
    ctx.shared_store.get::<PasswordHashing>().ok_or_else(|| {
        Error::Message(format!(
            "{TASK_NAME}: the password hashing permits are missing from the shared store; \
             App::after_context registers them, so this context was not built by App::boot. \
             Nothing was written."
        ))
    })
}

/// Hashes `password` with Argon2id under the process's hashing permits, as
/// the admin's issue does.
///
/// - `ctx`: the task's context, which holds the permits.
/// - `password`: the new temporary password.
///
/// # Errors
///
/// [`Error::Message`] when the context holds no permits or none became free
/// in time, which only another hashing in the same process can cause, and
/// the errors of the hashing.
async fn hash_under_permit(ctx: &AppContext, password: &TemporaryPassword) -> Result<String> {
    let hashing = hashing_permits(ctx)?;
    let text = password.as_str().to_owned();
    let hashed = hashing
        .run_with(move |hasher| hasher.hash_argon2id(&text))
        .await?
        .map_err(|busy| {
            Error::Message(format!(
                "{TASK_NAME}: no password hashing permit became free in time; run the task \
                 again in {} seconds. Nothing was written.",
                busy.retry_after_secs
            ))
        })?;
    Ok(hashed?)
}

/// What [`create_account`] writes: the checked arguments, the guard and the
/// credential. It holds the password and its hash, so it has no `Debug`.
pub struct NewAccount<'a> {
    /// The checked arguments: the name and the address, the role.
    pub options: &'a AccountOptions,
    /// Whether the run needs the cut-over import's trace first.
    pub guard: &'a ImportGuard,
    /// The temporary password, which the notice shows.
    pub password: &'a TemporaryPassword,
    /// Its Argon2id hash, which the account stores.
    pub password_hash: String,
    /// From when it opens nothing, from the app clock.
    pub expires_at: DateTime<Utc>,
}

/// The refusal of an address that an account already has.
fn email_taken() -> Error {
    Error::Message(format!(
        "an account already has the e-mail address of the argument `{EMAIL}` (an account in the \
         trash counts too, and case does not matter); {TASK_NAME} never changes an existing \
         account. Give another address. Nothing was written."
    ))
}

/// Creates the account of `account` on a transaction of its own, writes the
/// notice with its password to `out`, commits, and returns the stored
/// account. The task runs it under its lock.
///
/// - `db`: the application's pool.
/// - `account`: what to write; its guard decides whether the import must
///   have run first.
/// - `out`: where the notice goes: stdout in the task, a buffer in a test.
///
/// The order: the guard ([`activity_log::has_import_entry`], read only where
/// the guard is on), the account with its role and its `create` entry
/// ([`users::Model::create_with_grants`]), the temporary password with its
/// `temporary_password_issued` entry
/// ([`users::ActiveModel::issue_temporary_password`], with no request and no
/// client address), the notice, and the commit. The account's row is the one
/// this transaction inserted, so it is locked until the commit, as the
/// issue's `self` must be.
///
/// # Errors
///
/// - the [`BeforeImportRefusal`](crate::domain::create_account::BeforeImportRefusal)
///   of the guard, as [`Error::Message`];
/// - the refusal of an address that an account already has, as
///   [`Error::Message`] naming the argument `email`;
/// - [`Error::Message`] when the notice cannot be written, and when the
///   commit fails after it;
/// - the database errors of the model methods.
///
/// Nothing is created after any error before the commit: the transaction is
/// rolled back. A failed commit is the one error that cannot say so. The
/// server may have committed before the connection broke and its answer was
/// lost, so the message says that the account may exist, and that a second
/// run tells: it refuses the address as taken when the account exists, and
/// the password printed before the failure is then its password.
pub async fn create_account(
    db: &DatabaseConnection,
    account: NewAccount<'_>,
    out: &mut (dyn Write + Send),
) -> Result<users::Model> {
    let NewAccount {
        options,
        guard,
        password,
        password_hash,
        expires_at,
    } = account;
    let txn = db.begin().await?;
    if guard.needs_import() {
        let import_ran = activity_log::has_import_entry(&txn).await?;
        guard
            .check(import_ran)
            .map_err(|refusal| Error::Message(refusal.to_string()))?;
    }
    let grants = AccountGrants {
        roles: BTreeSet::from([options.role]),
        extra: BTreeSet::new(),
    };
    let created =
        users::Model::create_with_grants(&txn, Actor::System, &options.input, &grants, None).await;
    let user = match created {
        Ok(user) => user,
        Err(ModelError::EntityAlreadyExists) => {
            // The unique index's refusal aborted `txn`.
            txn.rollback().await?;
            return Err(email_taken());
        }
        Err(error) => return Err(error.into()),
    };
    let user = user
        .into_active_model()
        .issue_temporary_password(
            &txn,
            Actor::System,
            password_hash,
            expires_at,
            RequestContext::default(),
        )
        .await?;
    let notice = created_notice(user.id, options.role, password.as_str(), expires_at);
    // Before the commit: an account whose password nobody saw would have to
    // be made again on a recreated database (the task never changes one).
    out.write_all(notice.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|error| {
            Error::Message(format!(
                "{TASK_NAME}: the temporary password could not be written to stdout ({error}); \
                 nothing was written"
            ))
        })?;
    txn.commit().await.map_err(|error| {
        Error::Message(format!(
            "{TASK_NAME}: the commit was not confirmed ({error}), so the account may or may not \
             exist: the database may have committed it before the connection broke. Run the task \
             again with the same arguments. If it refuses the address as taken, the account was \
             created and the password printed above is its password; if it creates the account, \
             use the password that it prints, and the one above opens nothing."
        ))
    })?;
    Ok(user)
}
