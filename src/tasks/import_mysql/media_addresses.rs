//! V15 (docs/design/data-migration.md §10): reads every value that names a
//! file back from the target, inside the import's transaction and after the
//! last table, and has the address that the public API makes of it compared
//! with the one that backend2 made of the legacy row.
//!
//! The step reads only. What an address is on either side, and what a
//! difference means, is `domain::import_mysql::media_addresses`'; one fails the
//! run where all its other problems do, in `ReportParts::conclude`. Whether the
//! file exists is V7's question, which [`super::files`] asks of the same values.

use loco_rs::{Error, Result};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult, QuerySelect, Select,
    sea_query::Expr,
};
use serde_json::Value;

use crate::{
    domain::{
        base_url::BaseUrl,
        import_mysql::media_addresses::{
            AddressColumn, ColumnAddresses, LegacyValues, MediaAddressesPart, Values,
        },
    },
    models::_entities::{authors, colleagues, posts},
};

/// Runs V15.
///
/// - `txn`: the import's transaction, which has written every table.
/// - `base`: `media.public_base_url`, which the public API's addresses start
///   with.
/// - `legacy`: the values of the legacy rows, as the source session read them.
///
/// # Errors
///
/// A query that failed. A differing address is a result, not an error.
pub async fn check(
    txn: &impl ConnectionTrait,
    base: &BaseUrl,
    legacy: &LegacyValues,
) -> Result<MediaAddressesPart> {
    let mut results = Vec::with_capacity(AddressColumn::ALL.len());
    for column in AddressColumn::ALL {
        let stored = match column {
            AddressColumn::AuthorImage => {
                values::<authors::Entity>(txn, authors::Column::Id, authors::Column::Image).await?
            }
            AddressColumn::ColleagueImage => {
                values::<colleagues::Entity>(txn, colleagues::Column::Id, colleagues::Column::Image)
                    .await?
            }
            AddressColumn::PostIndexImage => {
                values::<posts::Entity>(txn, posts::Column::Id, posts::Column::IndexImage).await?
            }
            AddressColumn::PostImages => {
                values::<posts::Entity>(txn, posts::Column::Id, posts::Column::Images).await?
            }
        };
        results.push(ColumnAddresses::compare(base, column, legacy, &stored));
    }
    MediaAddressesPart::new(results)
        .ok_or_else(|| Error::string("V15 did not compare every column that names a file"))
}

/// One stored value with the id of its row.
#[derive(FromQueryResult)]
struct StoredValue {
    id: i64,
    /// A text column as a JSON string, the gallery as it is.
    value: Option<Value>,
}

/// The stored values of `column` in the table of `E`, by the id of their rows.
///
/// - `txn`: the import's transaction.
/// - `id`: the table's id column.
/// - `column`: the column that names files, a text or a `jsonb`.
async fn values<E: EntityTrait>(
    txn: &impl ConnectionTrait,
    id: E::Column,
    column: E::Column,
) -> Result<Values> {
    let rows: Select<E> = E::find();
    let rows = rows
        .select_only()
        .column_as(id, "id")
        .column_as(
            Expr::cust_with_expr("to_jsonb($1)", column.into_expr()),
            "value",
        )
        .into_model::<StoredValue>()
        .all(txn)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.id, row.value.unwrap_or(Value::Null)))
        .collect())
}
