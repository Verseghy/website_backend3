//! `posts.content_policy` and `posts.content_mac`: the sanitiser policy and
//! the integrity tag of a post's body (ADR 0013 §6, editor.md §8.1), which the
//! `pages` table has had since its own migration.
//!
//! - `content_policy` is the `POLICY_VERSION` that the content write service
//!   (`src/models/content.rs`) sanitised the stored body under, the one
//!   current at that write (editor.md §8.1 names today's). It is NULL for a
//!   post whose body the write service never wrote: a new post, which has no
//!   body, and every post until its first body is written.
//! - `content_mac` is the body's integrity tag, `k<key id>:` and a hex
//!   HMAC-SHA256 under a server-held key, made for the row that the write
//!   service stores the body in (`StoredContent::post_columns`,
//!   `src/domain/rich_text/integrity.rs`). It is NULL wherever
//!   `content_policy` is.
//!
//! Only the content write service sets the two, in the same `UPDATE` as
//! `content` (ADR 0013 §6). Neither has a CHECK: what a valid policy name or
//! tag is belongs to the code that writes and reads them, which treats any
//! other value as unverified and re-sanitises the body (editor.md §8.2), so a
//! CHECK would add a second definition without protecting anything.
//!
//! The columns are added at the end of the table, after the audit columns,
//! where `ALTER TABLE` puts them; the order of a table's columns carries no
//! meaning here. Every existing row gets NULL in both, which is what a body
//! that the write service did not write has. Adding a nullable column without
//! a default rewrites no row, so the `ACCESS EXCLUSIVE` lock is short.

use sea_orm_migration::prelude::*;

/// Adds `posts.content_policy` and `posts.content_mac`.
#[derive(DeriveMigrationName)]
pub struct Migration;

/// The statements of [`Migration::up`], in order.
const STATEMENTS: &[&str] = &[
    "ALTER TABLE posts ADD COLUMN content_policy text",
    "ALTER TABLE posts ADD COLUMN content_mac text",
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

    /// Drops both columns. The bodies stay; without a policy and a tag they
    /// read as bodies that the write service did not write.
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                "ALTER TABLE posts DROP COLUMN content_mac, DROP COLUMN content_policy",
            )
            .await?;
        Ok(())
    }
}
