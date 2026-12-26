//! The `public_read_counts` table: how often the public API served each post
//! and each page on each day (ADR 0019 §6, public-api.md §15, parity NEW-13).
//!
//! One row per day and record, and only for a record that was read that day:
//!
//! - `day` is the Europe/Budapest calendar day of the reads, stored as that
//!   day's midnight like every calendar day (ADR 0010 point 2), with the check
//!   written as `tests/tz_parity` evaluates it (ADR 0041, "Follow-up").
//! - `resource` is `post` or `page` (`Resource::name` in
//!   `src/domain/read_count.rs`).
//! - `resource_id` is the id of the post or the page.
//! - `reads` is the number of reads, at least 1.
//!
//! The rows hold no personal data: no address, user agent, referrer, cookie or
//! time of day.
//!
//! **No foreign key**, for two reasons. `resource_id` belongs to one of two
//! tables, which a foreign key cannot say. And a permanent delete of a post or
//! a page keeps its counts: they are the history of the site, not a part of
//! the record, and a delete that had to remove them would wait for a flush.
//! So an id here may have no post or page any more, or one that the public API
//! no longer serves; public-api.md §15 says what that means for a reader. An
//! id is never given twice, so a count never passes to another record (ADR
//! 0009, identity columns).
//!
//! **The key serves both uses.** The flush finds its row by
//! `(day, resource, resource_id)`, and the later dashboard sums a range of
//! days of one resource, a prefix of the same key. There is no other index:
//! each would cost every flush a write, and a changed index column would end
//! the cheap updates below.
//!
//! **Storage parameters: none.** Measured on PostgreSQL 18.7 with the flush's
//! own statement, once for each minute of seven days, over 615 records of
//! which some are read far more often than others: 4,305 rows, 334,857 updates.
//!
//! - *Dead rows and HOT updates.* `reads` is in no index, so an update stays on
//!   its page and writes no index entry (a HOT update) whenever the page has
//!   room. 99.8 % of the updates did at the default `fillfactor` of 100,
//!   because the next statement that comes by a page removes its dead versions
//!   without a vacuum: 812 were left at the end, and the table took 312 KB. A
//!   `fillfactor` of 90 made it 100 % and the table 23 % larger, one of 50
//!   nearly twice as large. Only the rows of the current day are ever updated,
//!   so that space would stay empty in every older page for ever. The default
//!   stays.
//! - *Truncation.* `m20261221_090000_no_vacuum_truncate` turns vacuum's
//!   truncation off for tables that lose their last rows over and over while a
//!   sign-in or a save waits for them. Neither holds here. Nothing deletes a
//!   row today, so the last pages empty only when a large flush rolls back,
//!   and the only statements on the table are the flush, which has a time
//!   limit and tries again a minute later, and the dashboard's.
//!
//! **Growth.** Nothing deletes a row today; whether old rows should go one day
//! is open (public-api.md §15). A row with its index entry takes about 100
//! bytes (224,475 rows took 22 MB). With the 541 published posts and 39
//! pages of data-migration.md §6.1 and §6.10, a year in which every one of them
//! is read every day adds 211,700 rows, about 21 MB. A sum over 30 days of such
//! a table took 14 ms.
//!
//! Plain SQL, because Loco's `create_table` would add an `id` and the
//! timestamps. The migration only adds a table, so the image before it runs on
//! beside it and never touches it.

use sea_orm_migration::prelude::*;

/// Creates `public_read_counts`.
#[derive(DeriveMigrationName)]
pub struct Migration;

/// The table. The CHECKs get descriptive names, so a refused row's error
/// says which rule refused it.
const CREATE_TABLE: &str = "CREATE TABLE public_read_counts (\
         day timestamptz NOT NULL, \
         resource text NOT NULL, \
         resource_id bigint NOT NULL, \
         reads bigint NOT NULL, \
         CONSTRAINT public_read_counts_pkey PRIMARY KEY (day, resource, resource_id), \
         CONSTRAINT public_read_counts_day_budapest_midnight \
             CHECK ((day AT TIME ZONE 'Europe/Budapest')::time = time '00:00'), \
         CONSTRAINT public_read_counts_resource_known \
             CHECK (resource IN ('post', 'page')), \
         CONSTRAINT public_read_counts_reads_positive CHECK (reads > 0))";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection().execute_unprepared(CREATE_TABLE).await?;
        Ok(())
    }

    /// Drops the table, and with it every count. An image that still runs
    /// then keeps its new counts in memory and logs that it cannot write
    /// them.
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared("DROP TABLE public_read_counts")
            .await?;
        Ok(())
    }
}
