//! `users.temp_password_issued_by`: who issued an account's temporary
//! password, so that the sign-in can ask the issue's rule again (ADR 0070
//! §1, which amends ADR 0006 §5 and §7 and ADR 0062 §2).
//!
//! A sign-in with a temporary password is its use, as the redemption is a
//! reset link's, and the rule of ADR 0062, that a credential reaches no
//! account with more rights than its issuer, is asked again then with both
//! accounts' current grants and states. A reset link names its issuer in
//! `password_reset_tokens.issued_by`; a temporary password is a column set of
//! the account itself (`password_hash`, `must_change_password`,
//! `temp_password_expires_at`), so its issuer is a column of the account too:
//!
//! - `temp_password_issued_by` is the account that issued the pending
//!   temporary password, NULL for one that the system issued and while the
//!   account has none. NULL means nothing else: the foreign key keeps the
//!   issuer's row, as `password_reset_tokens.issued_by` does.
//! - The foreign key restricts like the audit columns (`users_created_by_fkey`
//!   and the others): a user row is never deleted, permanent delete anonymises
//!   it (ADR 0011 §6), and `RESTRICT` makes the database hold the application
//!   to that. ADR 0009 gives every foreign key an index.
//! - The CHECK `users_temp_password_issuer_pending` keeps an issuer only
//!   beside a temporary password's expiry, so a write that ends the temporary
//!   password (the own change, the use of a reset link) cannot leave its
//!   issuer behind. A new temporary password replaces it in the same `UPDATE`.
//!
//! The column is added at the end of the table, after the audit columns,
//! where `ALTER TABLE` puts it; the order of a table's columns carries no
//! meaning here. Every existing row gets NULL. Names follow PostgreSQL's own
//! `<table>_<column>_<suffix>` pattern, but for the CHECK, whose name says
//! which rule refused a row, as the CHECKs of the `users` migration do.

use sea_orm_migration::prelude::*;

/// Adds `users.temp_password_issued_by` with its foreign key, index and
/// CHECK.
#[derive(DeriveMigrationName)]
pub struct Migration;

/// The statements of [`Migration::up`], in order: the column, its foreign
/// key and the index that the key needs (ADR 0009), then the CHECK.
const STATEMENTS: &[&str] = &[
    "ALTER TABLE users ADD COLUMN temp_password_issued_by bigint",
    "ALTER TABLE users ADD CONSTRAINT users_temp_password_issued_by_fkey \
     FOREIGN KEY (temp_password_issued_by) REFERENCES users (id) ON DELETE RESTRICT",
    "CREATE INDEX users_temp_password_issued_by_idx ON users (temp_password_issued_by)",
    "ALTER TABLE users ADD CONSTRAINT users_temp_password_issuer_pending \
     CHECK (temp_password_issued_by IS NULL OR temp_password_expires_at IS NOT NULL)",
];

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let db = m.get_connection();
        for statement in STATEMENTS {
            db.execute_unprepared(statement).await?;
        }
        Ok(())
    }

    /// Drops the column; its foreign key, index and CHECK go with it. A
    /// pending temporary password stays, judged as the system's.
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared("ALTER TABLE users DROP COLUMN temp_password_issued_by")
            .await?;
        Ok(())
    }
}
