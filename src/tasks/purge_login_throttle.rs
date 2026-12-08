//! `purge_login_throttle`: removes the rows of the sign-in throttle that no
//! longer count (ADR 0023 §3, "Storage"; ADR 0016 §4).
//!
//! Every e-mail address that somebody tries leaves a row in
//! `login_throttle_accounts`, and every client address, or IPv6 /64 network,
//! one in `login_throttle_addresses`. A completed sign-in removes only the
//! row of its own e-mail address, so a daily `CronJob` runs this task:
//!
//! ```sh
//! backend3-cli task purge_login_throttle
//! ```
//!
//! It removes only rows that the throttle ignores at that instant, so it
//! unlocks nobody and can run at any time, as often as you like. That includes
//! a failure that a wrong clock stored too far ahead: it is dropped for good,
//! instead of counting once the clock comes close to it.
//!
//! The rules come from `settings.login_throttle` and "now" from the app clock,
//! as for a sign-in. The work is [`login_throttle::purge_expired`], under the
//! task lock.

use loco_rs::prelude::*;

use crate::{
    app::clock,
    models::{
        login_throttle,
        task_lock::{TaskLockOutcome, with_task_lock},
    },
    settings::Settings,
};

/// The name the task registers and locks under.
pub const TASK_NAME: &str = "purge_login_throttle";

/// The task: `backend3-cli task purge_login_throttle`.
pub struct PurgeLoginThrottle;

#[async_trait]
impl Task for PurgeLoginThrottle {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Deletes the rows of the sign-in throttle that no longer count (ADR 0023 §3)"
                .to_owned(),
        }
    }

    /// Runs the purge and logs how many rows it removed.
    ///
    /// - `ctx`: the application context: the database, the settings and the
    ///   app clock.
    /// - `vars`: the arguments; the task takes none.
    ///
    /// # Errors
    ///
    /// Any argument is refused before the lock is taken, because a mistyped
    /// command should not look like one that worked. Also the errors of
    /// [`with_task_lock`] and [`login_throttle::purge_expired`].
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        if !vars.cli.is_empty() {
            let given: Vec<&str> = vars.cli.keys().map(String::as_str).collect();
            return Err(Error::Message(format!(
                "{TASK_NAME} takes no arguments, but got: {}; run it without them",
                given.join(", ")
            )));
        }
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        let rules = settings.login_throttle;
        let now = clock(ctx)?.now();
        let outcome = with_task_lock(&ctx.db, &self.task().name, || async {
            Ok(login_throttle::purge_expired(&ctx.db, rules, now).await?)
        })
        .await?;
        if let TaskLockOutcome::Ran(purged) = outcome {
            tracing::info!(
                task = TASK_NAME,
                accounts = purged.accounts,
                addresses = purged.addresses,
                "removed the expired rows of the sign-in throttle"
            );
        }
        Ok(())
    }
}
