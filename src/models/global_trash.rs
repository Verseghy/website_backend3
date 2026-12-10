//! The global trash, „Lomtár” across all types (parity NEW-05; ADR 0011 §6,
//! §8): one page of the records in every type's trash, each with its label
//! and when and by whom it was deleted. A model module without an entity
//! (ADR 0008 rule 5): it reads several tables at once.
//!
//! - **One query over all types.** Every type gives a select of the same
//!   five columns ([`trashed_rows`]), and [`page`] reads their `UNION ALL`,
//!   so PostgreSQL sorts and pages the whole trash.
//! - **Only those columns.** A trashed post's body is not read to show its
//!   title.
//! - **Filtered as a whole.** The filters by type and id narrow the union,
//!   whose columns they name; PostgreSQL pushes them down into each select.
//! - **A total order.** An id is unique only within its type, so the type
//!   ends the order after the list contract's `id`.
//! - **Reads only.** A restore and a purge go through each resource's own
//!   methods (`controllers::admin::trash` dispatches them).

use std::collections::BTreeSet;

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, ExprTrait, FromQueryResult, IntoSimpleExpr, Order, QuerySelect, QueryTrait,
    prelude::DateTimeWithTimeZone,
    sea_query::{Alias, Asterisk, Expr, Query, SelectStatement, UnionType},
};

use super::{
    history,
    list_page::{self, Page},
    trash::{Deletion, Trashable, column, in_trash},
};
use crate::domain::{history::ShownActor, list_query::ListQuery};

/// A record in the trash, whatever its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashedRecord {
    /// Its type: the ra-core resource name that its select carries.
    pub resource: String,
    /// Its id, unique within the type.
    pub id: i64,
    /// Its display label; `None` for people (ADR 0011 §5).
    pub label: Option<String>,
    /// When it was deleted, and by whom.
    pub deletion: Deletion,
}

/// One row of a type's select, as stored.
#[derive(FromQueryResult)]
struct TrashRow {
    resource: String,
    id: i64,
    label: Option<String>,
    deleted_at: DateTimeWithTimeZone,
    deleted_by: Option<i64>,
}

/// The select of one type's records in the trash, with the columns that
/// [`page`] reads from every type: `resource`, `id`, `label`, `deleted_at`
/// and `deleted_by`.
///
/// - `resource`: the type's ra-core resource name.
///
/// A type whose trash leaves out some rows with a `deleted_at` says so in
/// its [`Trashable::trash_condition`]: an anonymised account is never in
/// the trash (ADR 0006 §7).
///
/// # Errors
///
/// [`ModelError::Message`] when the table lacks a column of the trash.
pub fn trashed_rows<E: Trashable>(resource: &'static str) -> ModelResult<SelectStatement> {
    let deleted_at = column::<E>("deleted_at")?;
    // The casts give every type's `resource` and `label` one SQL type: a bound
    // value or a bare NULL has none of its own.
    let label = E::label_expr().unwrap_or_else(Expr::null);
    Ok(E::find()
        .select_only()
        .column_as(Expr::val(resource).cast_as("text"), "resource")
        .column_as(column::<E>("id")?.into_simple_expr(), "id")
        .column_as(label.cast_as("text"), "label")
        .column_as(deleted_at.into_simple_expr(), "deleted_at")
        .column_as(column::<E>("deleted_by")?.into_simple_expr(), "deleted_by")
        .filter(in_trash::<E>()?)
        .into_query())
}

/// One page of the global trash and its total.
///
/// - `db`: the pool; the page and the total are read in one snapshot
///   ([`list_page::begin_snapshot`]), and the accounts' names after it, as
///   `super::trash::trashed_page` does.
/// - `types`: one select per type, each from [`trashed_rows`]; none is an
///   empty trash.
/// - `query`: the request, checked against `crate::domain::trash::LIST`.
///
/// The caller has checked that the account may see the global trash
/// (ADR 0011 §6).
///
/// # Errors
///
/// [`ModelError::DbErr`] when a query fails, and every error of
/// [`history::shown_accounts`].
pub async fn page(
    db: &DatabaseConnection,
    types: Vec<SelectStatement>,
    query: &ListQuery,
) -> ModelResult<Page<TrashedRecord>> {
    let Some((count, window)) = statements(types, query)? else {
        return Ok(Page {
            rows: Vec::new(),
            total: 0,
        });
    };
    let txn = list_page::begin_snapshot(db).await?;
    let total: i64 = txn
        .query_one(&count)
        .await?
        .ok_or_else(|| ModelError::msg("COUNT(*) of the global trash returned no row"))?
        .try_get_by_index(0)?;
    let rows = txn
        .query_all(&window)
        .await?
        .iter()
        .map(|row| TrashRow::from_query_result(row, ""))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    txn.commit().await?;

    let ids: BTreeSet<i64> = rows.iter().filter_map(|row| row.deleted_by).collect();
    let accounts = history::shown_accounts(db, &ids).await?;
    let rows = rows.into_iter().map(|row| TrashedRecord {
        resource: row.resource,
        id: row.id,
        label: row.label,
        deletion: Deletion {
            at: row.deleted_at,
            by: row
                .deleted_by
                .and_then(|id| accounts.get(&id).cloned())
                .unwrap_or(ShownActor::System),
        },
    });
    Ok(Page {
        rows: rows.collect(),
        total: u64::try_from(total).map_err(ModelError::wrap)?,
    })
}

/// The count and the window of the union of `types`, or `None` without a
/// type.
///
/// - `types`: one select per type.
/// - `query`: the checked request.
fn statements(
    types: Vec<SelectStatement>,
    query: &ListQuery,
) -> ModelResult<Option<(SelectStatement, SelectStatement)>> {
    let Some(mut all) = types.into_iter().reduce(|mut union, rows| {
        union.union(UnionType::All, rows);
        union
    }) else {
        return Ok(None);
    };
    let column = |name: &str| Ok(Expr::col(Alias::new(name)));
    let filters = query
        .filters
        .iter()
        .map(|filter| list_page::condition(filter, column))
        .collect::<ModelResult<Vec<_>>>()?;
    let trash = Alias::new("trash");
    let mut count = Query::select();
    count
        .expr(Expr::col(Asterisk).count())
        .from_subquery(all.clone(), trash.clone());
    let mut window = Query::select();
    window.column(Asterisk).from_subquery(all.take(), trash);
    for condition in filters {
        count.cond_where(condition.clone());
        window.cond_where(condition);
    }
    for term in query.order() {
        window.order_by(Alias::new(term.column), list_page::order(term.direction));
    }
    window
        .order_by(Alias::new("resource"), Order::Asc)
        .offset(query.offset())
        .limit(query.limit());
    Ok(Some((count, window)))
}

#[cfg(test)]
mod tests {
    use sea_orm::sea_query::PostgresQueryBuilder;

    use super::*;
    use crate::{
        domain::{list_query::parse, trash::LIST},
        models::labels,
    };

    /// The SQL of the count and the window over `types` types of labels.
    fn sql(types: usize, raw: &str) -> Option<(String, String)> {
        let query = parse(&LIST, Some(raw)).expect("a valid query");
        let rows = trashed_rows::<labels::Entity>("labels").expect("labels have a trash");
        statements(vec![rows; types], &query)
            .expect("the trash has every column of its spec")
            .map(|(count, window)| {
                (
                    count.to_string(PostgresQueryBuilder),
                    window.to_string(PostgresQueryBuilder),
                )
            })
    }

    #[test]
    fn a_type_s_rows_are_its_trash_with_the_five_shared_columns() {
        let rows = trashed_rows::<labels::Entity>("labels").expect("labels have a trash");
        assert_eq!(
            rows.to_string(PostgresQueryBuilder),
            concat!(
                r#"SELECT CAST('labels' AS text) AS "resource", "labels"."id" AS "id", "#,
                r#"CAST("labels"."name" AS text) AS "label", "#,
                r#""labels"."deleted_at" AS "deleted_at", "labels"."deleted_by" AS "deleted_by" "#,
                r#"FROM "labels" WHERE "labels"."deleted_at" IS NOT NULL"#
            )
        );
    }

    #[test]
    fn the_union_is_counted_and_paged_as_a_whole_in_a_total_order() {
        let (count, window) = sql(3, "page=3&perPage=10").expect("three types");
        for sql in [&count, &window] {
            assert_eq!(sql.matches("UNION ALL").count(), 2, "{sql}");
        }
        assert!(count.starts_with("SELECT COUNT(*) FROM ("), "{count}");
        assert!(
            window.ends_with(
                r#"AS "trash" ORDER BY "deleted_at" DESC, "id" DESC, "resource" ASC LIMIT 10 OFFSET 20"#
            ),
            "{window}"
        );
    }

    #[test]
    fn the_type_and_the_id_narrow_the_whole_union() {
        let (count, window) = sql(2, "id=7&resource=labels").expect("two types");
        let matches = r#"AS "trash" WHERE "resource" = 'labels' AND "id" IN (7)"#;
        assert!(count.ends_with(matches), "{count}");
        assert!(window.contains(&format!("{matches} ORDER BY")), "{window}");
    }

    #[test]
    fn no_type_is_no_query() {
        assert_eq!(sql(0, ""), None);
    }
}
