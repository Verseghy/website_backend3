//! V8 (docs/design/data-migration.md §10): sends the query of every invariant
//! ([`Invariant`]) to the target, inside the import's transaction and after
//! the last table.
//!
//! The step reads only. What the answers mean, and why the queries repeat
//! what the schema already holds, is `domain::import_mysql::invariants`'; a
//! broken invariant fails the run where all its other problems do, in
//! `ReportParts::conclude`.

use loco_rs::{Error, Result};
use sea_orm::{ConnectionTrait, DbBackend, Statement};

use crate::domain::import_mysql::invariants::{
    Invariant, InvariantResult, InvariantsPart, SHOWN_IDS,
};

/// Runs V8.
///
/// - `txn`: the import's transaction, which has written every table.
///
/// # Errors
///
/// A query that failed. A broken invariant is a result, not an error.
pub async fn check(txn: &impl ConnectionTrait) -> Result<InvariantsPart> {
    let mut results = Vec::with_capacity(Invariant::ALL.len());
    for invariant in Invariant::ALL {
        let row = txn
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                invariant.query(),
                [SHOWN_IDS.into()],
            ))
            .await?
            .ok_or_else(|| {
                Error::Message(format!("the V8 query {} returned no row", invariant.name()))
            })?;
        let found: i64 = row.try_get("", "found")?;
        results.push(InvariantResult {
            invariant,
            found: usize::try_from(found).map_err(Error::msg)?,
            first: row.try_get("", "ids")?,
        });
    }
    InvariantsPart::new(results)
        .ok_or_else(|| Error::string("V8 did not get an answer for every invariant"))
}
