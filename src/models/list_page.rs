//! One page of an admin list and its total, read in one snapshot: the
//! database half of the shared admin list contract (parity SHR-02, SHR-03,
//! SHR-04; ADR 0020 §3 and §4). A model module without an entity (ADR 0008
//! rule 5): every entity's list finder shares it.
//!
//! The pure half, `crate::domain::list_query`, has checked the request
//! against the resource's allow-list and says what to read: the filters,
//! the `ORDER BY` terms and the window. [`fetch`] applies them to the
//! entity's select, which the caller has already narrowed to the rows the
//! list shows: the live rows, from the entity's live-row helper (ADR 0011
//! §3), or the rows in the trash for a request that asks for them
//! ([`ListQuery::in_trash`], §8).
//!
//! Four choices that a reader might not expect:
//!
//! - **One snapshot.** The total and the page are two statements, and a
//!   save between them could make the total disagree with the rows (a page
//!   that shows a row the total does not count). They run in one read-only
//!   `REPEATABLE READ` transaction, so both see the same committed state.
//!   That is why [`fetch`] takes the pool rather than any connection: it
//!   opens the transaction itself, and a transaction cannot be opened with
//!   an isolation level inside another one.
//! - **Collation in the query, by name.** A text sort is
//!   `<column> COLLATE hu_icu` (ADR 0020 §4). sea-query has no expression
//!   for a collation, so [`order_expr`] writes it with `Expr::cust_with_expr`
//!   around the typed column. The collation name is a constant of the
//!   domain module (`Collation::sql_name`) and the column comes from the
//!   spec, never from the request. A sort that leaves a prefix out
//!   (`Collation::HungarianWithoutPrefix`, the colleagues' `Dr. `) wraps the
//!   column in `regexp_replace` first, with the domain's escaped pattern as
//!   a bound value.
//! - **A filter by role or extra grant is a subquery.** `<id> IN (SELECT
//!   user_id FROM user_roles ...)` lets a row match once however many roles
//!   its account holds; a join would repeat rows and change the total.
//! - **Columns by name.** The spec names its columns as text, so they are
//!   resolved through the entity's `Column::from_str`. A name the entity
//!   does not have is a defect in the spec, answered as an error (a `500`),
//!   which each entity's list tests would catch first. A joined table's
//!   column, `<table>.<column>`, is written as the quoted name it is: the
//!   caller's select must join the table, or PostgreSQL refuses the query.

use std::str::FromStr;

use loco_rs::prelude::*;
use sea_orm::{
    AccessMode, Condition, DatabaseConnection, DatabaseTransaction, ExprTrait, FromQueryResult,
    IntoSimpleExpr, IsolationLevel, Order, PaginatorTrait, QueryOrder, QuerySelect, QueryTrait,
    Select, TransactionTrait,
    sea_query::{Alias, Expr, NullOrdering},
};

use super::{search, user_permissions, user_roles};
use crate::domain::list_query::{
    ACTOR_COLUMNS, Collation, Direction, Filter, FilterValue, ListQuery, OrderTerm, prefix_pattern,
};

/// One page of a list: its rows, and how many rows the whole list has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<M> {
    /// The rows of the page, in the list's order; fewer than the page size
    /// on the last page, none past it.
    pub rows: Vec<M>,
    /// The number of rows the list has with its filters, on every page.
    pub total: u64,
}

/// Reads one page of `select` and its total, as `query` asks, in one
/// read-only snapshot.
///
/// - `db`: the pool. The read opens its own transaction (the module
///   documentation says why it cannot join the caller's).
/// - `select`: the entity's select, already narrowed to the rows the list
///   shows, such as the live rows. It must have no order, offset or limit
///   of its own.
/// - `query`: the checked request: filters, order and window.
///
/// # Errors
///
/// A database error, or a [`ModelError::Message`] when the spec of `query`
/// names a column that the entity does not have.
pub async fn fetch<E>(
    db: &DatabaseConnection,
    select: Select<E>,
    query: &ListQuery,
) -> ModelResult<Page<E::Model>>
where
    E: EntityTrait,
    E::Model: Sync,
{
    fetch_rows::<E, E::Model>(db, select, query).await
}

/// [`fetch`] for a list whose rows are not the entity's whole model: a select
/// that names its columns, such as one that leaves out a post's body or adds
/// a joined table's column.
///
/// - `db`: the pool, as for [`fetch`].
/// - `select`: the entity's narrowed select, as for [`fetch`], with the
///   columns that `R` reads, and joined to every table whose columns the
///   list's spec names. A join must give at most one row per record, or the
///   total counts a record more than once.
/// - `query`: the checked request.
///
/// # Errors
///
/// As for [`fetch`]. A joined column that the select does not join is a
/// database error.
pub async fn fetch_rows<E, R>(
    db: &DatabaseConnection,
    select: Select<E>,
    query: &ListQuery,
) -> ModelResult<Page<R>>
where
    E: EntityTrait,
    E::Model: Sync,
    R: FromQueryResult + Send + Sync,
{
    let filtered = filter(select, query)?;
    let window = sort(filtered.clone(), query)?
        .offset(query.offset())
        .limit(query.limit());

    let txn = begin_snapshot(db).await?;
    let total = filtered.count(&txn).await?;
    let rows = window.into_model::<R>().all(&txn).await?;
    // A read-only transaction has nothing to keep; committing ends it
    // without the warning a dropped transaction logs.
    txn.commit().await?;
    Ok(Page { rows, total })
}

/// Begins the read-only `REPEATABLE READ` transaction in which a list reads
/// its total and its page (the module documentation says why).
///
/// - `db`: the pool.
///
/// # Errors
///
/// [`ModelError::DbErr`] when the transaction cannot begin.
pub(super) async fn begin_snapshot(db: &DatabaseConnection) -> ModelResult<DatabaseTransaction> {
    let txn = db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;
    Ok(txn)
}

/// `select` with every filter of `query`: the rows must match all of them.
///
/// - `select`: the entity's narrowed select.
/// - `query`: the checked request.
fn filter<E: EntityTrait>(select: Select<E>, query: &ListQuery) -> ModelResult<Select<E>> {
    query.filters.iter().try_fold(select, |select, filter| {
        Ok(select.filter(condition(filter, column_expr::<E>)?))
    })
}

/// What one filter asks of a row, in at least one of the filter's columns.
///
/// - `filter`: the checked filter.
/// - `column_of`: the expression of a column that the spec names.
///
/// # Errors
///
/// What `column_of` answers for a column that it does not have.
pub(super) fn condition(
    filter: &Filter,
    column_of: impl Fn(&str) -> ModelResult<Expr>,
) -> ModelResult<Condition> {
    let columns = match &filter.value {
        // One column of the two: the importer's and the system's entries have
        // no account, and an account's are found through the index on its id.
        FilterValue::Actor(actor) => &ACTOR_COLUMNS[usize::from(actor.user_id().is_none())..][..1],
        _ => filter.key.kind.columns(),
    };
    let mut any_column = Condition::any();
    for name in columns {
        let column = column_of(name)?;
        any_column = any_column.add(match &filter.value {
            FilterValue::Ids(ids) => column.is_in(ids.iter().copied()),
            FilterValue::Search(term) => search::contains(column, term),
            FilterValue::Role(role) => column.in_subquery(
                user_roles::Entity::find()
                    .select_only()
                    .column(user_roles::Column::UserId)
                    .filter(user_roles::Column::RoleId.eq(role.id()))
                    .into_query(),
            ),
            FilterValue::ExtraPermission(permission) => column.in_subquery(
                user_permissions::Entity::find()
                    .select_only()
                    .column(user_permissions::Column::UserId)
                    .filter(user_permissions::Column::Permission.eq(permission.name()))
                    .into_query(),
            ),
            FilterValue::IsNull => column.is_null(),
            FilterValue::Trashed => column.is_not_null(),
            FilterValue::Before(end) => column.lt(*end),
            FilterValue::From(start) => column.gte(*start),
            FilterValue::Actor(actor) => match actor.user_id() {
                Some(id) => column.eq(id),
                None => column.eq(actor.kind()),
            },
            FilterValue::Action(action) => column.eq(action.as_str()),
            FilterValue::TypeName(name) => column.eq(name.as_str()),
            FilterValue::Flag(flag) => column.eq(*flag),
        });
    }
    Ok(any_column)
}

/// `select` in the order of `query`, its `ORDER BY` terms one after the other.
///
/// - `select`: the filtered select, without an order of its own.
/// - `query`: the checked request.
fn sort<E: EntityTrait>(select: Select<E>, query: &ListQuery) -> ModelResult<Select<E>> {
    let mut select = select;
    for term in query.order() {
        let (expr, direction) = (order_expr::<E>(&term)?, order(term.direction));
        select = match nulls(&term) {
            Some(nulls) => select.order_by_with_nulls(expr, direction, nulls),
            None => select.order_by(expr, direction),
        };
    }
    Ok(select)
}

/// Where the NULLs of a term go, or `None` to leave it to PostgreSQL, which
/// sorts NULL after every value.
///
/// - `term`: the term, from [`ListQuery::order`].
const fn nulls(term: &OrderTerm) -> Option<NullOrdering> {
    match (term.collation, term.direction) {
        (Collation::NullSmallest, Direction::Asc) => Some(NullOrdering::First),
        (Collation::NullSmallest, Direction::Desc) => Some(NullOrdering::Last),
        (Collation::Default | Collation::Hungarian | Collation::HungarianWithoutPrefix(_), _) => {
            None
        }
    }
}

/// The expression one `ORDER BY` term sorts on: the column, table-qualified,
/// with `COLLATE hu_icu` for a text field (ADR 0020 §4), and, for a field
/// whose order leaves a prefix out, the column without that prefix,
/// `regexp_replace(<column>, '^<prefix>', '') COLLATE hu_icu`.
///
/// - `term`: the term, from [`ListQuery::order`].
///
/// # Errors
///
/// [`ModelError::Message`] when the entity has no column of the term's name.
pub fn order_expr<E: EntityTrait>(term: &OrderTerm) -> ModelResult<Expr> {
    let column = column_expr::<E>(term.column)?;
    // `$1` and `$2` are sea-query's placeholders for the expressions. The
    // pattern is a bound value, escaped by the domain so that the prefix
    // matches letter for letter; the third argument, the replacement, is the
    // empty text. Without a flag, `regexp_replace` is case-sensitive.
    let compared = match term.collation.ignored_prefix() {
        None => column,
        Some(prefix) => Expr::cust_with_exprs(
            "regexp_replace($1, $2, '')",
            [column, Expr::val(prefix_pattern(prefix))],
        ),
    };
    Ok(match term.collation.sql_name() {
        None => compared,
        // The collation name is the domain's constant, an identifier that
        // needs no quoting.
        Some(collation) => Expr::cust_with_expr(format!("$1 COLLATE {collation}"), compared),
    })
}

/// sea-orm's order for a direction of the list contract.
pub(super) const fn order(direction: Direction) -> Order {
    match direction {
        Direction::Asc => Order::Asc,
        Direction::Desc => Order::Desc,
    }
}

/// The table-qualified column that a spec calls `name`: the entity's own, or
/// a joined table's as `<table>.<column>`.
///
/// # Errors
///
/// As for [`column`], for a name without a table.
fn column_expr<E: EntityTrait>(name: &str) -> ModelResult<Expr> {
    Ok(match name.split_once('.') {
        Some((table, column)) => Expr::col((Alias::new(table), Alias::new(column))),
        None => column::<E>(name)?.into_simple_expr(),
    })
}

/// The entity's column called `name`.
///
/// # Errors
///
/// [`ModelError::Message`], naming the column and the table, when the entity
/// has none of that name: the list spec and the schema disagree.
fn column<E: EntityTrait>(name: &str) -> ModelResult<E::Column> {
    E::Column::from_str(name).map_err(|_| {
        ModelError::Message(format!(
            "the list spec names the column {name:?}, which the table {:?} does not have; \
                 make the spec name one of its columns",
            E::default().table_name()
        ))
    })
}

#[cfg(test)]
mod tests {
    use sea_orm::DbBackend;

    use super::*;
    use crate::{
        domain::{
            history::LOG,
            labels::LIST,
            list_query::{FilterKey, ListSpec, SortKey, TIE_BREAK, parse},
        },
        models::_entities::{activity_log, labels},
    };

    /// A list over the labels' table with a sort and a filter of each kind
    /// that the labels' own list does not have. `deleted_at` stands in for a
    /// nullable instant, and `owners` for a joined table.
    const OTHER_KINDS: ListSpec = ListSpec {
        sort_keys: &[
            SortKey::plain("id", "id"),
            SortKey::null_smallest("at", "deleted_at"),
            SortKey::text("owner", "owners.name"),
        ],
        default_sort: "id",
        filters: &[
            FilterKey::role("role", "id"),
            FilterKey::extra_permission("permission", "id"),
            FilterKey::is_null("never", "deleted_at"),
            FilterKey::before_day("before", "deleted_at"),
            FilterKey::search(&["name", "owners.name"]),
            FilterKey::flag("open", "id"),
            FilterKey::trash(),
        ],
        ..LIST
    };

    /// The SQL of the window that the query `raw` asks of the labels' list, as
    /// [`fetch`] builds it, for PostgreSQL.
    fn sql(raw: &str) -> String {
        sql_of(&LIST, raw)
    }

    /// [`sql`] for another list over the labels' table, declared by `spec`.
    fn sql_of(spec: &ListSpec, raw: &str) -> String {
        let query = parse(spec, Some(raw)).expect("a valid query");
        let filtered = filter(labels::Entity::find(), &query).expect("filters");
        sort(filtered, &query)
            .expect("sort columns")
            .offset(query.offset())
            .limit(query.limit())
            .build(DbBackend::Postgres)
            .to_string()
    }

    #[test]
    fn a_text_sort_names_the_hungarian_collation_and_ends_on_the_id() {
        let sql = sql("sort=name&order=DESC&page=3&perPage=10");
        assert!(
            sql.ends_with(
                r#"ORDER BY "labels"."name" COLLATE hu_icu DESC, "labels"."id" DESC LIMIT 10 OFFSET 20"#
            ),
            "{sql}"
        );
    }

    #[test]
    fn a_sort_that_leaves_a_prefix_out_replaces_it_before_the_collation() {
        // ADR 0020 §4, the colleagues' name order, over the labels' table.
        // The pattern is a bound value, shown inline by `to_string`, where
        // sea-query doubles nothing but quotes; PostgreSQL gets it as a
        // parameter. Both directions keep the tie-break descending.
        const WITHOUT_DR: ListSpec = ListSpec {
            sort_keys: &[
                SortKey::text_without_prefix("name", "name", "Dr. "),
                SortKey::plain("id", "id"),
            ],
            default_sort: "name",
            ..LIST
        };
        for (raw, direction) in [("", "ASC"), ("sort=name&order=DESC", "DESC")] {
            let sql = sql_of(&WITHOUT_DR, raw);
            let expected = format!(
                r#"ORDER BY regexp_replace("labels"."name", E'^Dr\\. ', '') COLLATE hu_icu {direction}, "labels"."id" DESC LIMIT 25 OFFSET 0"#
            );
            assert!(sql.ends_with(&expected), "{sql}");
        }
        let query = parse(&WITHOUT_DR, None).expect("the default");
        let bound = sort(labels::Entity::find(), &query)
            .expect("sort columns")
            .build(DbBackend::Postgres);
        assert!(
            bound
                .sql
                .contains(r#"regexp_replace("labels"."name", $1, '')"#),
            "{}",
            bound.sql
        );
        assert_eq!(
            bound.values.map(|values| values.0),
            Some(vec![sea_orm::Value::from(r"^Dr\. ")])
        );
    }

    #[test]
    fn an_id_sort_has_no_tie_break_and_no_collation() {
        let sql = sql("sort=id&order=ASC");
        assert!(
            sql.ends_with(r#"ORDER BY "labels"."id" ASC LIMIT 25 OFFSET 0"#),
            "{sql}"
        );
    }

    #[test]
    fn an_id_filter_is_an_in_list_of_bound_values() {
        let sql = sql("id=7&id=3");
        assert!(sql.contains(r#"WHERE "labels"."id" IN (3, 7)"#), "{sql}");
    }

    #[test]
    fn a_search_is_one_condition_beside_the_other_filters() {
        // The predicate itself is pinned in `models::search`.
        let sql = sql("q=%C5%90z&id=7");
        assert!(
            sql.contains(
                r#"WHERE "labels"."id" IN (7) AND (unaccent(lower("labels"."name" COLLATE hu_icu)) LIKE"#
            ),
            "{sql}"
        );
        assert_eq!(sql.matches(" LIKE ").count(), 1, "{sql}");
    }

    #[test]
    fn a_search_over_several_columns_matches_in_any_of_them() {
        // The labels search one column, which cannot tell OR from AND.
        const TWO_COLUMNS: ListSpec = ListSpec {
            filters: &[
                FilterKey::ids("id", "id"),
                FilterKey::search(&["name", "color"]),
            ],
            ..LIST
        };
        let sql = sql_of(&TWO_COLUMNS, "q=x&id=7");
        let (_, search) = sql
            .split_once(r#"WHERE "labels"."id" IN (7) AND (("#)
            .unwrap_or_else(|| panic!("the search is one group beside the id filter: {sql}"));
        let (name, color) = search
            .split_once(") OR (")
            .unwrap_or_else(|| panic!("the columns are alternatives: {sql}"));
        for (predicate, column) in [(name, "name"), (color, "color")] {
            let start = format!(r#"unaccent(lower("labels"."{column}" COLLATE hu_icu)) LIKE"#);
            assert!(predicate.starts_with(&start), "{sql}");
        }
        assert_eq!(sql.matches(" LIKE ").count(), 2, "{sql}");
    }

    #[test]
    fn a_nullable_sort_keeps_the_rows_without_a_value_at_the_oldest_end() {
        for (order, nulls) in [("ASC", "FIRST"), ("DESC", "LAST")] {
            let sql = sql_of(&OTHER_KINDS, &format!("sort=at&order={order}"));
            assert!(
                sql.contains(&format!(
                    r#"ORDER BY "labels"."deleted_at" {order} NULLS {nulls}, "labels"."id" DESC"#
                )),
                "{sql}"
            );
        }
    }

    #[test]
    fn a_role_or_an_extra_grant_is_looked_up_in_a_subquery() {
        for (raw, condition) in [
            (
                "role=supervisor",
                r#"WHERE "labels"."id" IN (SELECT "user_roles"."user_id" FROM "user_roles" WHERE "user_roles"."role_id" = 3)"#,
            ),
            (
                "permission=edit+posts",
                r#"WHERE "labels"."id" IN (SELECT "user_permissions"."user_id" FROM "user_permissions" WHERE "user_permissions"."permission" = 'edit posts')"#,
            ),
        ] {
            let sql = sql_of(&OTHER_KINDS, raw);
            assert!(sql.contains(condition), "{sql}");
        }
    }

    #[test]
    fn no_value_and_before_a_day_are_plain_comparisons() {
        let sql = sql_of(&OTHER_KINDS, "never=true&before=2026-07-15");
        assert!(
            sql.contains(
                r#"WHERE "labels"."deleted_at" IS NULL AND "labels"."deleted_at" < '2026-07-14 22:00:00"#
            ),
            "{sql}"
        );
    }

    #[test]
    fn the_log_s_filters_are_plain_comparisons_of_one_column_each() {
        // Over the log's own table, which has the columns of an actor.
        let sql_of_log = |raw: &str| {
            let query = parse(&LOG, Some(raw)).expect("a valid query");
            filter(activity_log::Entity::find(), &query)
                .expect("filters")
                .build(DbBackend::Postgres)
                .to_string()
        };
        for (raw, condition) in [
            ("actor=7", r#""activity_log"."actor_id" = 7"#),
            ("actor=system", r#""activity_log"."actor_kind" = 'system'"#),
            ("actor=import", r#""activity_log"."actor_kind" = 'import'"#),
            (
                "action=totp_reset",
                r#""activity_log"."action" = 'totp_reset'"#,
            ),
            (
                "entity_type=labels&entity_id=7",
                r#""activity_log"."entity_type" = 'labels' AND "activity_log"."entity_id" IN (7)"#,
            ),
        ] {
            let sql = sql_of_log(raw);
            assert!(sql.ends_with(&format!("WHERE {condition}")), "{sql}");
        }
        let sql = sql_of_log("occurred_from=2026-07-15&occurred_until=2026-07-15");
        for bound in [
            r#"WHERE "activity_log"."occurred_at" >= '2026-07-14 22:00:00"#,
            r#"AND "activity_log"."occurred_at" < '2026-07-15 22:00:00"#,
        ] {
            assert!(sql.contains(bound), "{sql}");
        }
    }

    #[test]
    fn a_joined_column_is_sorted_and_searched_under_its_own_table() {
        let sql = sql_of(&OTHER_KINDS, "sort=owner&q=x");
        assert!(
            sql.contains(r#"OR (unaccent(lower("owners"."name" COLLATE hu_icu)) LIKE"#),
            "{sql}"
        );
        assert!(
            sql.contains(r#"ORDER BY "owners"."name" COLLATE hu_icu ASC, "labels"."id" DESC"#),
            "{sql}"
        );
    }

    #[test]
    fn a_flag_is_a_plain_comparison() {
        for flag in ["true", "false"] {
            let sql = sql_of(&OTHER_KINDS, &format!("open={flag}"));
            let condition = format!(r#"WHERE "labels"."id" = {}"#, flag.to_uppercase());
            assert!(sql.contains(&condition), "{sql}");
        }
    }

    #[test]
    fn the_trash_filter_lets_only_trashed_rows_through() {
        // So a finder of live rows, given the filter by mistake, lists none.
        let sql = sql_of(&OTHER_KINDS, "trashed=true");
        assert!(
            sql.contains(r#"WHERE "labels"."deleted_at" IS NOT NULL ORDER BY"#),
            "{sql}"
        );
    }

    #[test]
    fn a_column_the_entity_lacks_is_an_error_that_names_it() {
        let error = column::<labels::Entity>("colour").expect_err("no such column");
        let message = error.to_string();
        assert!(message.contains("\"colour\""), "{message}");
        assert!(message.contains("\"labels\""), "{message}");
        assert!(order_expr::<labels::Entity>(&TIE_BREAK).is_ok());
    }

    #[test]
    fn the_directions_map_to_sea_orm_s() {
        assert_eq!(order(Direction::Asc), Order::Asc);
        assert_eq!(order(Direction::Desc), Order::Desc);
    }
}
