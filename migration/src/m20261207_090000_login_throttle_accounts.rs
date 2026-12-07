//! The `login_throttle_accounts` table: the failed sign-in counters of the
//! per-account throttle (ADR 0023 §3).
//!
//! One row per e-mail address that a failed attempt named, whether an
//! account has the address or not, so that unknown addresses are counted and
//! locked exactly like known ones:
//!
//! - `key_sha256` is the SHA-256 of `lower('email:' || <the typed address>)`,
//!   the folded `ThrottleKey` (`src/domain/throttle.rs`), which the model's
//!   queries compute (`src/models/login_throttle.rs`). The hash keeps what
//!   people type into the address field, a password by mistake included, out
//!   of the table and its dumps, and gives every input the same 32 bytes,
//!   where a `text` key above about 2,700 bytes would not fit the index.
//! - `failures` is the number of consecutive failures. 0 exists only inside
//!   the transaction that inserts the row and then counts its first failure.
//! - `last_failed_at` is the instant of the last one, from the app clock,
//!   which decides every rule that compares with "now" (recipe 7 step 6 of
//!   the project skill).
//!
//! The end of a lock is not stored: it follows from the two columns and
//! `settings.login_throttle` (`src/domain/throttle.rs`).
//!
//! The table is bookkeeping, not an entity: no surrogate id, no audit
//! columns, no soft delete, no revisions, and no reference to `users`, which
//! an unknown address could not have. Loco's `create_table` always adds an id
//! and the `created_at` and `updated_at` pair, so this is plain SQL, as for
//! the join tables.

use sea_orm_migration::prelude::*;

/// Creates `login_throttle_accounts`.
#[derive(DeriveMigrationName)]
pub struct Migration;

/// The table. The CHECKs get descriptive names, so a refused row's error
/// says which rule refused it.
const CREATE_TABLE: &str = "CREATE TABLE login_throttle_accounts (\
         key_sha256 bytea NOT NULL, \
         failures integer NOT NULL, \
         last_failed_at timestamptz NOT NULL, \
         CONSTRAINT login_throttle_accounts_pkey PRIMARY KEY (key_sha256), \
         CONSTRAINT login_throttle_accounts_key_is_sha256 \
             CHECK (octet_length(key_sha256) = 32), \
         CONSTRAINT login_throttle_accounts_failures_not_negative CHECK (failures >= 0))";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection().execute_unprepared(CREATE_TABLE).await?;
        Ok(())
    }

    /// Drops the table, and with it every counter and lock.
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared("DROP TABLE login_throttle_accounts")
            .await?;
        Ok(())
    }
}
