//! Reads a written table back for V4 and V11 (docs/design/data-migration.md
//! §10): one pass over its rows, inside the import's transaction.
//!
//! Why apart from the steps: a check that took what it found from the step's
//! own values would check nothing. So the values come from the entity's
//! model by the names of the compared columns ([`DigestedTable`]), and no
//! step says how to read its row.
//!
//! The rows are streamed and each is hashed as it arrives
//! ([`FoundRows::insert`]), so the memory of a read-back is the digests of
//! the table's cells and one row, never the table: a table of bodies would
//! otherwise be held twice, once by the step and once here.

use chrono::{DateTime, Utc};
use futures_util::TryStreamExt as _;
use loco_rs::{Error, Result};
use sea_orm::{
    DatabaseTransaction, EntityTrait, IdenStatic as _, Iterable as _, ModelTrait as _, Value,
};

use crate::domain::import_mysql::{
    digests::{DigestValue, DigestedTable, FoundRows},
    times::FoundTimes,
};

/// How a row read back gives its id and the instants of the columns that V11
/// compares, in their order, `None` for a NULL
/// ([`super::writer::TimesPlan::found`]).
pub type TimesOf<M> = fn(&M) -> (i64, Vec<Option<DateTime<Utc>>>);

/// Reads every row of the table of `E` back.
///
/// - `txn`: the import's transaction.
/// - `digests`: the table's compared columns, for V4.
/// - `times`: for V11, how a row gives its stored instants; `None` for a
///   table whose times are not compared.
///
/// The table was empty before the import (§4.2), so every row in it is one
/// that its step wrote.
///
/// # Errors
///
/// A failed read, a compared column that the entity lacks, and a column of a
/// type that [`DigestValue`] has no form for: both are mistakes of the
/// step's [`DigestedTable`], and name the table and the column.
pub async fn read_back<E>(
    txn: &DatabaseTransaction,
    digests: &'static DigestedTable,
    times: Option<TimesOf<E::Model>>,
) -> Result<(FoundRows, FoundTimes)>
where
    E: EntityTrait,
{
    let columns: Vec<(&'static str, E::Column)> = digests
        .columns
        .iter()
        .map(|compared| {
            E::Column::iter()
                .find(|column| column.as_str() == compared.name)
                .map(|column| (compared.name, column))
                .ok_or_else(|| {
                    Error::Message(format!(
                        "V4 cannot read `{}`.`{}` back: the entity has no such column",
                        digests.table, compared.name
                    ))
                })
        })
        .collect::<Result<_>>()?;
    let mut found = FoundRows::new(digests);
    let mut instants = FoundTimes::new();
    let mut rows = std::pin::pin!(E::find().stream(txn).await?);
    while let Some(row) = rows.try_next().await? {
        let values: Vec<DigestValue> = columns
            .iter()
            .map(|(name, column)| {
                digest_value(row.get(*column)).ok_or_else(|| {
                    Error::Message(format!(
                        "V4 cannot compare `{}`.`{name}`: its type has no form in DigestValue \
                         (src/domain/import_mysql/digests.rs); add one",
                        digests.table
                    ))
                })
            })
            .collect::<Result<_>>()?;
        found.insert(&values).map_err(Error::msg)?;
        if let Some(times) = times {
            let (id, values) = times(&row);
            instants.insert(id, values);
        }
    }
    Ok((found, instants))
}

/// The form in which V4 hashes a column's value, or `None` for a type that no
/// column of the import's tables has.
///
/// - `value`: the value as the model gives it.
///
/// A UUID is hashed as its text, as [`DigestValue`] has no form of its own
/// for one. Every type is named, so that a column of another one is refused
/// instead of being hashed in a form that nobody chose.
fn digest_value(value: Value) -> Option<DigestValue> {
    Some(match value {
        Value::Bool(value) => value.map_or(DigestValue::Null, DigestValue::Flag),
        Value::SmallInt(value) => DigestValue::optional_integer(value.map(i64::from)),
        Value::Int(value) => DigestValue::optional_integer(value.map(i64::from)),
        Value::BigInt(value) => DigestValue::optional_integer(value),
        Value::String(value) => value.map_or(DigestValue::Null, DigestValue::Text),
        Value::Bytes(value) => value.map_or(DigestValue::Null, DigestValue::Bytes),
        Value::Json(value) => value.map_or(DigestValue::Null, |value| DigestValue::Json(*value)),
        Value::ChronoDateTimeWithTimeZone(value) => {
            DigestValue::optional_instant(value.map(|value| value.to_utc()))
        }
        Value::Uuid(value) => value.map_or(DigestValue::Null, |value| {
            DigestValue::Text(value.to_string())
        }),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use sea_orm::prelude::Uuid;
    use serde_json::json;

    use super::*;

    #[test]
    fn every_type_of_the_imports_columns_has_a_form() {
        let at: DateTime<Utc> = "2026-10-23T17:01:02.123456Z".parse().expect("an instant");
        for (value, expected) in [
            (Value::Bool(Some(true)), DigestValue::Flag(true)),
            (Value::SmallInt(Some(2)), DigestValue::Integer(2)),
            (Value::Int(Some(-3)), DigestValue::Integer(-3)),
            (
                Value::BigInt(Some(i64::MAX)),
                DigestValue::Integer(i64::MAX),
            ),
            (
                Value::String(Some("étel".into())),
                DigestValue::text("étel"),
            ),
            (
                Value::Bytes(Some(vec![0, 255])),
                DigestValue::Bytes(vec![0, 255]),
            ),
            (
                Value::Json(Some(Box::new(json!(["a.jpg"])))),
                DigestValue::Json(json!(["a.jpg"])),
            ),
            (
                Value::ChronoDateTimeWithTimeZone(Some(at.fixed_offset())),
                DigestValue::Instant(at),
            ),
            (
                Value::Uuid(Some(Uuid::nil())),
                DigestValue::text("00000000-0000-0000-0000-000000000000"),
            ),
        ] {
            assert_eq!(digest_value(value), Some(expected));
        }
    }

    #[test]
    fn null_is_null_in_every_type_and_an_unknown_type_is_refused() {
        for value in [
            Value::Bool(None),
            Value::SmallInt(None),
            Value::Int(None),
            Value::BigInt(None),
            Value::String(None),
            Value::Bytes(None),
            Value::Json(None),
            Value::ChronoDateTimeWithTimeZone(None),
            Value::Uuid(None),
        ] {
            assert_eq!(digest_value(value), Some(DigestValue::Null));
        }
        assert_eq!(digest_value(Value::Double(Some(1.5))), None);
        assert_eq!(digest_value(Value::Double(None)), None);
    }
}
