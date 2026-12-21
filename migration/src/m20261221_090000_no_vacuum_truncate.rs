//! Autovacuum and a plain `VACUUM` never truncate the four tables that every
//! sign-in or every write uses: `activity_log`, `revisions`,
//! `login_throttle_accounts` and `login_throttle_addresses` get the storage
//! parameters `vacuum_truncate = false` and `toast.vacuum_truncate = false`.
//! Only an operator's `VACUUM (TRUNCATE true)` still truncates them (see
//! "What changes").
//!
//! **Why.** When the last pages of a table hold no live row, a `VACUUM`, and
//! so autovacuum, cuts them off and gives the space back to the operating
//! system. That truncation takes an `ACCESS EXCLUSIVE` lock on the table,
//! which every statement on it waits for, a plain `SELECT` included, for as
//! long as the truncation takes (PostgreSQL 18 documentation of `VACUUM`,
//! its `TRUNCATE` option). Each of these tables loses its last rows over and
//! over in normal use, and each is on a path that must not wait:
//!
//! - `activity_log`: every failed sign-in inserts its entry, and for an
//!   address without a live account rolls it back to a savepoint, so that
//!   both cases cost the same (ADR 0023 §3, research: DECISIONS R32 (D150));
//!   every admin write inserts entries on its transaction, which a failure
//!   rolls back. Its rows are never deleted (ADR 0011 §5), so its last pages
//!   empty only through such rollbacks, which can empty a table with few
//!   committed entries again and again.
//! - `revisions`: every create and update inserts one on its transaction,
//!   which a failure rolls back, and a permanent delete deletes the record's
//!   revisions (ADR 0011 §4, §6). Its long snapshots live in its TOAST
//!   table.
//! - `login_throttle_accounts` and `login_throttle_addresses`: every sign-in
//!   reads both before anything else, and every failure inserts or updates
//!   its rows (ADR 0023 §3). An attempt found locked by then rolls its
//!   insert back, a success deletes its counter, and the daily
//!   `purge_login_throttle` task deletes every row that no longer counts
//!   (`models::login_throttle`), so either table can empty completely.
//!
//! **Autovacuum keeps to them.** An autovacuum worker runs a `VACUUM`
//! without a `TRUNCATE` option, and `vacuum_rel` takes the table's parameter
//! in that case, the server setting only when the table has none
//! (PostgreSQL 18 `src/backend/commands/vacuum.c`). Measured on PostgreSQL
//! 18.7: after rows inserted and rolled back, autovacuum truncated a table
//! without the parameters to nothing, heap and TOAST table, and left one
//! with both parameters at its size.
//!
//! **What changes.** Only when vacuum would cut pages off: the empty pages
//! stay allocated, and the free space map hands them to the next inserts, so
//! a table does not grow beyond the size it once had. The space of these
//! tables, a few pages each apart from the history, matters less than a
//! sign-in that waits. An operator who wants it back runs
//! `VACUUM (TRUNCATE true)`, whose option overrides the parameter, at a quiet
//! moment. PostgreSQL 18 also has a server setting `vacuum_truncate`; the
//! table's parameter overrides it, so the tables keep the parameter whatever
//! the server sets (the server's settings are the deployment's, `website_k8s`).
//!
//! **Both parameters.** Autovacuum vacuums a table's TOAST table on its own,
//! and truncates it under an `ACCESS EXCLUSIVE` lock of its own, which every
//! statement that stores or reads a long value of the table waits for. The
//! TOAST table reads only `toast.vacuum_truncate`, never the table's
//! `vacuum_truncate` (PostgreSQL 18 `src/backend/commands/vacuum.c`,
//! `vacuum_rel`: the TOAST table's parameters are copied before the table's
//! own are resolved; measured on PostgreSQL 18.7). `revisions` stores its
//! snapshots there; for the other three, whose rows are short, the second
//! parameter costs nothing and keeps one rule for the four tables.
//!
//! PostgreSQL keeps `toast.vacuum_truncate` only on a table that has a TOAST
//! table. On a table without one, which has no column of a variable-length
//! type, `ALTER TABLE ... SET` drops the `toast.` parameter without an
//! error, and a TOAST table that a later `ADD COLUMN` creates starts without
//! it (measured on PostgreSQL 18.7). Each of the four tables has a TOAST
//! table (a `text`, `jsonb`, `bytea`, `inet` or array column), which
//! `tests/migration/vacuum_truncate.rs` checks. A migration that gives a
//! table on this path its first column of a variable-length type sets
//! `toast.vacuum_truncate = false` again in the same migration.
//!
//! **Tables left alone.** The other tables keep the server's setting,
//! because normal use does not empty their last pages over and over:
//!
//! - `users`: every sign-in reads it, but its rows are never deleted (an
//!   account's permanent delete anonymises the row, ADR 0011 §6), and only
//!   an admin's creation of an account inserts one.
//! - `user_roles` and `user_permissions`: a sign-in and every admin request
//!   read them, but only an admin's change of an account's grants, an
//!   account's creation and its anonymisation write them, a few rows at a
//!   time.
//! - `password_reset_tokens` and `user_recovery_codes`: only an account's
//!   credential events write and delete their rows (a reset link issued or
//!   used, a set of recovery codes made, replaced or reset, a code used, an
//!   anonymisation), and only the requests that use a link or a recovery
//!   code read them.
//! - the tables of the entities and their join tables (`posts`,
//!   `post_labels`, `canteen_day_dishes`, ...): a permanent delete or a
//!   failed save empties their last pages only now and then, and a stall
//!   would hold up only the requests that read that entity.
//! - `pg_loco_queue`, Loco's job queue: Loco creates and owns it, and no
//!   migration touches it (ADR 0016 §3). On a new database it does not
//!   exist yet when the migrations run, because `db migrate` sets it up
//!   after them (ADR 0075), so a migration cannot give it the parameters.
//!
//! **The lock it takes.** Setting or resetting either parameter takes a
//! `SHARE UPDATE EXCLUSIVE` lock on the table and on its TOAST table
//! (PostgreSQL 18 `src/backend/access/common/reloptions.c`, the
//! `vacuum_truncate` entry), held until the migration commits. It conflicts
//! with no insert, update, delete or read, only with another `VACUUM`,
//! `ANALYZE`, `CREATE INDEX` or `ALTER TABLE` of the table, so the server's
//! requests go on while it waits and while it holds the lock. A running
//! autovacuum that is not one against wraparound is cancelled once the
//! migration has waited for it for `deadlock_timeout` (1 s by default,
//! `src/backend/storage/lmgr/proc.c`); every other wait ends at the
//! migrations' bound, `settings.migrations.lock_timeout_ms`, and rolls the
//! migration back (ADR 0079). Each statement sets storage parameters only:
//! a subcommand of another kind in the same statement would raise its lock
//! to `ACCESS EXCLUSIVE`. No row is rewritten, so the previous image works
//! on the migrated schema unchanged.
//!
//! The schema snapshot shows both parameters on the table's line
//! (`tests/schema/catalog.rs`), and `tests/migration/vacuum_truncate.rs` and
//! `tests/cli/vacuum_truncate.rs` test the parameters, their effect and the
//! lock.

use sea_orm_migration::prelude::*;

/// Turns vacuum's truncation off for the four tables.
#[derive(DeriveMigrationName)]
pub struct Migration;

/// The tables, in the order the statements change them.
const TABLES: &[&str] = &[
    "activity_log",
    "revisions",
    "login_throttle_accounts",
    "login_throttle_addresses",
];

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let db = m.get_connection();
        for table in TABLES {
            db.execute_unprepared(&format!(
                "ALTER TABLE {table} SET (vacuum_truncate = false, toast.vacuum_truncate = false)"
            ))
            .await?;
        }
        Ok(())
    }

    /// Resets both parameters, so that vacuum truncates the tables again as
    /// the server's `vacuum_truncate` says. No row changes either way.
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let db = m.get_connection();
        for table in TABLES {
            db.execute_unprepared(&format!(
                "ALTER TABLE {table} RESET (vacuum_truncate, toast.vacuum_truncate)"
            ))
            .await?;
        }
        Ok(())
    }
}
