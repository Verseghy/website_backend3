//! The audit columns of ADR 0011 §2 in the live schema (parity NEW-08): the
//! table of every record type has all of them, with the type, the nullability
//! and the foreign key to `users` that the ADR gives them, and `deleted_at`
//! with `deleted_by` exactly when the type has a trash.
//!
//! The schema snapshot shows that nothing changed, not that a new table has
//! what it must. This test asks for that, by the list of
//! `tests/support/record_types.rs`, which itself is held to the schema
//! (`tests/requests/safety_net.rs`). A table with some of the columns and no
//! line as a record type fails too: either it is a record type, or its line
//! among the other tables names the columns and says why. The join tables and
//! `roles` have none of them (ADR 0009, "Columns per table"), so their
//! lines name none.
//!
//! The foreign keys are `ON DELETE RESTRICT`, which the migrations chose
//! (`migration/src/m20261025_044606_users.rs` says why): an account that a row
//! names cannot be deleted, only anonymised (ADR 0011 §6).

use std::collections::BTreeMap;

use sea_orm::{ConnectionTrait as _, DatabaseConnection, DbBackend, Statement};

use super::catalog::table_is_read;
use crate::support::{
    record_types::{Registry, Trash},
    with_app,
};

/// The columns that every record type's table has, with their definitions.
const ALWAYS: [&str; 4] = ["created_at", "created_by", "updated_at", "updated_by"];

/// The two that a type with a trash has too.
const WITH_A_TRASH: [&str; 2] = ["deleted_at", "deleted_by"];

/// How the schema must define `column`, as [`audit_columns`] writes it.
fn definition(column: &str) -> String {
    if column.ends_with("_by") {
        format!("bigint FOREIGN KEY ({column}) REFERENCES users(id) ON DELETE RESTRICT")
    } else if column == "deleted_at" {
        "timestamp with time zone".to_owned()
    } else {
        "timestamp with time zone NOT NULL".to_owned()
    }
}

/// The audit columns of every table, by table and name: the type, `NOT NULL`
/// and the foreign keys. A table without any is not in it.
async fn audit_columns(db: &DatabaseConnection) -> BTreeMap<(String, String), String> {
    let is_read = table_is_read("c");
    let names = [ALWAYS.as_slice(), &WITH_A_TRASH].concat().join("', '");
    let sql = format!(
        "SELECT c.relname::text, a.attname::text, \
                concat_ws(' ', format_type(a.atttypid, a.atttypmod), \
                          CASE WHEN a.attnotnull THEN 'NOT NULL' END, \
                          (SELECT string_agg(pg_get_constraintdef(k.oid), ' ' ORDER BY k.oid) \
                           FROM pg_constraint k \
                           WHERE k.conrelid = c.oid AND k.contype = 'f' \
                                 AND a.attnum = ANY (k.conkey))) \
         FROM pg_class c JOIN pg_attribute a ON a.attrelid = c.oid \
         WHERE {is_read} AND NOT a.attisdropped AND a.attname IN ('{names}')"
    );
    let statement = Statement::from_string(DbBackend::Postgres, &sql);
    let rows = db.query_all_raw(statement).await.expect(&sql);
    rows.iter()
        .map(|row| {
            let text = |index| {
                row.try_get_by_index::<String>(index)
                    .expect("a text of the catalog")
            };
            ((text(0), text(1)), text(2))
        })
        .collect()
}

/// What the schema and the list of the record types do not agree on.
///
/// - `live`: the audit columns of the schema.
fn deviations(registry: &Registry, live: &BTreeMap<(String, String), String>) -> Vec<String> {
    let mut expected: BTreeMap<(String, String), Option<String>> = BTreeMap::new();
    for kind in &registry.types {
        let Some(table) = kind.table else { continue };
        let trash = matches!(kind.trash, Trash::Kept);
        for column in ALWAYS.iter().chain(WITH_A_TRASH.iter().filter(|_| trash)) {
            let place = (table.to_owned(), (*column).to_owned());
            expected.insert(place, Some(definition(column)));
        }
    }
    for other in &registry.other_tables {
        for column in other.audit_columns {
            // Its own document says what it is; here it only has to be there.
            expected.insert((other.table.to_owned(), (*column).to_owned()), None);
        }
    }
    let mut found = Vec::new();
    for ((table, column), wanted) in &expected {
        match live.get(&(table.clone(), column.clone())) {
            None => found.push(format!("{table}.{column}: the column is missing")),
            Some(is) if wanted.as_ref().is_some_and(|wanted| wanted != is) => found.push(format!(
                "{table}.{column}: it is `{is}`, not `{}`",
                wanted.as_deref().unwrap_or_default()
            )),
            Some(_) => {}
        }
    }
    for (table, column) in live.keys() {
        if !expected.contains_key(&(table.clone(), column.clone())) {
            found.push(format!(
                "{table}.{column}: an audit column that the table's line in \
                 tests/support/record_types.rs does not have"
            ));
        }
    }
    found.sort();
    found
}

#[tokio::test]
async fn every_record_type_has_its_audit_columns() {
    with_app(|_router, ctx| async move {
        let found = deviations(&Registry::committed(), &audit_columns(&ctx.db).await);
        assert!(found.is_empty(), "ADR 0011 §2:\n{}", found.join("\n"));
    })
    .await;
}

#[tokio::test]
async fn every_deviation_is_named() {
    with_app(|_router, ctx| async move {
        ctx.db
            .execute_unprepared(
                "ALTER TABLE labels DROP COLUMN deleted_by; \
                 ALTER TABLE events ALTER COLUMN created_at DROP NOT NULL; \
                 ALTER TABLE pages ALTER COLUMN updated_at TYPE timestamp; \
                 ALTER TABLE notices DROP CONSTRAINT notices_updated_by_fkey, \
                     ADD FOREIGN KEY (updated_by) REFERENCES users (id) ON DELETE SET NULL; \
                 ALTER TABLE banners DROP CONSTRAINT banners_created_by_fkey; \
                 ALTER TABLE site_settings ADD COLUMN deleted_at timestamptz; \
                 CREATE TABLE sponsors (id bigint PRIMARY KEY, created_by bigint);",
            )
            .await
            .expect("break the schema");
        let found = deviations(&Registry::committed(), &audit_columns(&ctx.db).await);
        let not_listed = "an audit column that the table's line in \
                          tests/support/record_types.rs does not have";
        let restrict = "FOREIGN KEY (updated_by) REFERENCES users(id) ON DELETE";
        assert_eq!(
            found,
            [
                "banners.created_by: it is `bigint`, not `bigint FOREIGN KEY (created_by) \
                 REFERENCES users(id) ON DELETE RESTRICT`"
                    .to_owned(),
                "events.created_at: it is `timestamp with time zone`, not `timestamp with time \
                 zone NOT NULL`"
                    .to_owned(),
                "labels.deleted_by: the column is missing".to_owned(),
                format!(
                    "notices.updated_by: it is `bigint {restrict} SET NULL`, not `bigint \
                     {restrict} RESTRICT`"
                ),
                "pages.updated_at: it is `timestamp without time zone NOT NULL`, not `timestamp \
                 with time zone NOT NULL`"
                    .to_owned(),
                format!("site_settings.deleted_at: {not_listed}"),
                format!("sponsors.created_by: {not_listed}"),
            ]
        );
    })
    .await;
}
