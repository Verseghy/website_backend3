//! What the tests of `m20261221_090000_no_vacuum_truncate` share: the four
//! tables that vacuum must not truncate, rows that each of them takes, and
//! the storage parameters that the catalog holds for them.
//!
//! The migration's own list is private to the migration crate, so
//! [`NO_TRUNCATE_TABLES`] repeats it; `tests/migration/vacuum_truncate.rs`
//! compares it with the catalog, so the two cannot drift apart unseen.
//!
//! The rows have the shapes that the server writes: a failed sign-in's
//! `login_failed` entry by the system, with a client address from RFC 5737's
//! documentation range; a revision of a create; a throttle counter keyed by
//! a SHA-256; and a client network from RFC 3849's IPv6 documentation range,
//! stored as its /64 as the throttle stores one. The history tables' rows
//! carry a long, hardly compressible value (an entry's `details`, a
//! revision's `snapshot`), so that they go to the table's TOAST table, as a
//! revision's snapshot of a post's body does.

use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};

/// The tables whose storage parameters say `vacuum_truncate = false` and
/// `toast.vacuum_truncate = false`, in the migration's order.
pub const NO_TRUNCATE_TABLES: [&str; 4] = [
    "activity_log",
    "revisions",
    "login_throttle_accounts",
    "login_throttle_addresses",
];

/// A text of about 3 KiB that PostgreSQL's compression hardly shortens, made
/// from the number `g` of the row: enough to leave the row and go to the
/// TOAST table.
const LONG_TEXT: &str =
    "(SELECT string_agg(md5(g::text || '.' || h::text), '') FROM generate_series(1, 100) h)";

/// An `INSERT` of `count` rows into `table`, numbered from `first`, each
/// valid under the table's constraints; rows of two calls whose numbers do
/// not overlap never share a key.
///
/// - `table`: one of [`NO_TRUNCATE_TABLES`].
/// - `first`: the number of the first row, from 1; the throttle tables take
///   up to 65535.
/// - `count`: how many rows, at least 1.
///
/// # Panics
///
/// When `table` is not one of [`NO_TRUNCATE_TABLES`].
pub fn insert_rows(table: &str, first: u32, count: u32) -> String {
    let last = first + count - 1;
    let rows = format!("FROM generate_series({first}, {last}) g");
    match table {
        "activity_log" => format!(
            "INSERT INTO activity_log (actor_kind, action, entity_type, entity_id, details, ip) \
             SELECT 'system', 'login_failed', 'users', g, jsonb_build_object('probe', {LONG_TEXT}), \
             '192.0.2.1' {rows}"
        ),
        "revisions" => format!(
            "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, schema_version, \
             snapshot) SELECT 'probes', g, 1, 'create', 1, jsonb_build_object('body', {LONG_TEXT}) \
             {rows}"
        ),
        "login_throttle_accounts" => format!(
            "INSERT INTO login_throttle_accounts (key_sha256, failures, last_failed_at) \
             SELECT sha256(convert_to('probe-' || g, 'UTF8')), 1, CURRENT_TIMESTAMP {rows}"
        ),
        "login_throttle_addresses" => format!(
            "INSERT INTO login_throttle_addresses (address, failed_at) \
             SELECT format('2001:db8:%s::/64', to_hex(g))::inet, ARRAY[CURRENT_TIMESTAMP] {rows}"
        ),
        other => panic!("{other} is not one of the tables that vacuum must not truncate"),
    }
}

/// One table of schema `public` whose storage parameters, or its TOAST
/// table's, name `vacuum_truncate`, as the catalog holds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableOptions {
    /// The table's name.
    pub table: String,
    /// The table's own `reloptions`, as text (`{vacuum_truncate=false}`), or
    /// `None` when it has none.
    pub heap: Option<String>,
    /// The `reloptions` of its TOAST table, as text, or `None` when it has
    /// none or no TOAST table.
    pub toast: Option<String>,
    /// Whether the table has a TOAST table at all: PostgreSQL drops a
    /// `toast.` parameter of a table without one.
    pub has_toast_table: bool,
}

/// Every ordinary or partitioned table of schema `public` whose storage
/// parameters, or its TOAST table's, name `vacuum_truncate`, by name, and
/// the tables of `tables` beside them even when they name nothing, so that
/// a table that lost its parameters shows as one without them.
///
/// - `db`: a connection to the test's database.
/// - `tables`: tables to report whatever their parameters, normally
///   [`NO_TRUNCATE_TABLES`].
pub async fn vacuum_truncate_options(
    db: &DatabaseConnection,
    tables: &[&str],
) -> Vec<TableOptions> {
    let names = tables
        .iter()
        .map(|table| format!("'{table}'"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT c.relname::text, c.reloptions::text, t.reloptions::text, c.reltoastrelid <> 0 \
         FROM pg_class c LEFT JOIN pg_class t ON t.oid = c.reltoastrelid \
         WHERE c.relnamespace = 'public'::regnamespace AND c.relkind IN ('r', 'p') \
         AND (c.relname IN ({names}) \
         OR EXISTS (SELECT FROM unnest(c.reloptions || t.reloptions) AS o \
         WHERE o LIKE 'vacuum\\_truncate=%')) \
         ORDER BY c.relname"
    );
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, &sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .iter()
        .map(|row| TableOptions {
            table: row.try_get_by_index(0).expect("the name"),
            heap: row.try_get_by_index(1).expect("the table's options"),
            toast: row.try_get_by_index(2).expect("the TOAST table's options"),
            has_toast_table: row
                .try_get_by_index(3)
                .expect("whether it has a TOAST table"),
        })
        .collect()
}

/// What [`vacuum_truncate_options`] reads once the migration has run: each
/// of [`NO_TRUNCATE_TABLES`], by name, with a TOAST table, both with
/// `vacuum_truncate=false` and nothing else.
pub fn expected_options() -> Vec<TableOptions> {
    let mut expected: Vec<TableOptions> = NO_TRUNCATE_TABLES
        .iter()
        .map(|table| TableOptions {
            table: (*table).to_owned(),
            heap: Some("{vacuum_truncate=false}".to_owned()),
            toast: Some("{vacuum_truncate=false}".to_owned()),
            has_toast_table: true,
        })
        .collect();
    expected.sort_by(|left, right| left.table.cmp(&right.table));
    expected
}
