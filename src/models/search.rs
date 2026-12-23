//! The one case- and accent-insensitive substring match (parity SHR-04;
//! ADR 0020 §3). A model module without an entity (ADR 0008 rule 5): the
//! admin list search (`super::list_page`) matches through [`contains`], and
//! so do the type-ahead pickers ([`type_ahead`], [`type_ahead_rows`]; the
//! dish picker of ADR 0018 §4.3 is the first) and the public post search
//! (`super::posts::VisibleList::Search`). So they cannot disagree, and no
//! query writes the predicate by hand. Where two names must be the same
//! rather than one contain the other (the dish picker's inline create and its
//! repeated names), both sides go through the same fold, [`folded`]
//! ([`same_folded`]).
//!
//! The predicate, for a column and a term:
//!
//! ```sql
//! unaccent(lower(column COLLATE hu_icu)) LIKE ('%' ||
//!   replace(replace(replace(unaccent(lower($term COLLATE hu_icu)),
//!     '\', '\\'), '%', '\%'), '_', '\_')
//!   || '%') ESCAPE '\'
//! ```
//!
//! - **Folding** is `unaccent(lower(x COLLATE hu_icu))` on both sides.
//!   `lower()` follows the collation of its argument, and under production's
//!   default locale it need not be ICU's: naming `hu_icu` makes `Ü` and `Ő`
//!   fold the same on every database.
//! - **Escaping comes after folding**, in SQL. `unaccent` turns six code
//!   points into `%`, `_` or `\` (U+FF05 `％`, for example), so a term
//!   escaped in Rust could still bring a wildcard into the pattern. `\` is
//!   escaped first, so the escapes of the other two are not escaped again.
//! - **The term is one bound parameter**, exactly as [`SearchTerm`] holds
//!   it.
//!
//! `unaccent` drops the combining accents that its rules name: in PostgreSQL
//! 18 U+0300 to U+0362, every accent of Hungarian among them, and the
//! enclosing marks U+20DD to U+20E0 and U+20E2 to U+20E4. So a decomposed „ü”
//! (`u` and U+0308, as macOS writes file names) matches a composed one, and a
//! term of nothing but such accents folds to the empty text, which every
//! non-NULL value contains. Every other combining mark stays in the fold.
//!
//! There is no index: at this size a scan is cheap, and PostgreSQL refuses
//! `unaccent`, which is `STABLE`, in an index expression (ADR 0020 §3).

use loco_rs::prelude::*;
use sea_orm::{Condition, FromQueryResult, QuerySelect, Select, sea_query::Expr};

use crate::domain::search_term::{SearchTerm, TYPE_AHEAD_LIMIT};

/// The predicate of ADR 0020 §3, with sea-query's placeholders: `$1` is the
/// column and `$2` the term. sea-query reads the `'\'` literals as
/// PostgreSQL does (no backslash escapes in a plain string).
const CONTAINS: &str = r"unaccent(lower($1 COLLATE hu_icu)) LIKE ('%' || replace(replace(replace(unaccent(lower($2 COLLATE hu_icu)), '\', '\\'), '%', '\%'), '_', '\_') || '%') ESCAPE '\'";

/// The fold of ADR 0020 §3, with sea-query's placeholder `$1` for the text:
/// the one that [`CONTAINS`] applies to both of its sides.
const FOLD: &str = "unaccent(lower($1 COLLATE hu_icu))";

/// The text of `text` without regard to case and accents: ADR 0020 §3's
/// `fold(x)`, as [`contains`] folds both of its sides.
///
/// - `text`: a text column or value, table-qualified where the query joins.
///
/// Two names are the same to the dish picker when their folds are equal
/// (ADR 0018 §4.3, `crate::domain::dish_picker`): its inline create refuses
/// such a name in the course, and it marks such names as repeated. A name
/// whose fold equals another's also [`contains`] it, so the picker and the
/// refusal never disagree. PostgreSQL refuses `unaccent` in an index
/// expression (it is `STABLE`), so a query that compares folds scans, which
/// this table size allows (ADR 0020 §3, "No index").
#[must_use]
pub fn folded(text: Expr) -> Expr {
    Expr::cust_with_exprs(FOLD, [text])
}

/// Whether the text of `column` is `text` without regard to case and
/// accents: their [`folded`] forms are equal.
///
/// - `column`: the text column, table-qualified where the query joins. A
///   NULL equals nothing.
/// - `text`: the text to compare with, as typed: it is bound as one
///   parameter and folded by PostgreSQL, never in Rust.
#[must_use]
pub fn same_folded(column: Expr, text: &str) -> Expr {
    use sea_orm::ExprTrait as _;
    folded(column).eq(folded(Expr::val(text)))
}

/// Whether the text of `column` contains `term`, without regard to case and
/// accents; `%`, `_` and `\` in the term mean themselves.
///
/// - `column`: the text column, table-qualified where the query joins
///   (`Column::Name.into_simple_expr()`). A NULL contains nothing.
/// - `term`: the checked term.
#[must_use]
pub fn contains(column: Expr, term: &SearchTerm) -> Expr {
    Expr::cust_with_exprs(CONTAINS, [column, Expr::val(term.as_str())])
}

/// Whether any of `columns` contains `term` ([`contains`]).
///
/// - `columns`: the text columns to search, at least one (a list's spec is
///   checked for that, `ListSpec::problems`).
/// - `term`: the checked term.
#[must_use]
pub fn any_contains(columns: impl IntoIterator<Item = Expr>, term: &SearchTerm) -> Condition {
    columns.into_iter().fold(Condition::any(), |any, column| {
        any.add(contains(column, term))
    })
}

/// The rows a type-ahead offers: the first [`TYPE_AHEAD_LIMIT`] rows of
/// `select` in which one of `columns` contains `term`.
///
/// - `db`: the connection or transaction to read through.
/// - `select`: the entity's select, narrowed to the rows the picker offers
///   (the live rows) and in the picker's order.
/// - `columns`: the text columns to search.
/// - `term`: the checked term, or `None` before the editor has typed one:
///   then nothing is filtered.
///
/// # Errors
///
/// A database error.
pub async fn type_ahead<E: EntityTrait>(
    db: &impl ConnectionTrait,
    select: Select<E>,
    columns: impl IntoIterator<Item = Expr>,
    term: Option<&SearchTerm>,
) -> ModelResult<Vec<E::Model>> {
    type_ahead_rows::<E, E::Model>(db, select, columns, term).await
}

/// [`type_ahead`] for a select whose columns are not the entity's own, such
/// as the dish picker's, which adds each dish's usage count
/// (`super::dishes::Model::picker`): the first [`TYPE_AHEAD_LIMIT`] rows of
/// `select` in which one of `columns` contains `term`, read as `R`.
///
/// - `db`: the connection or transaction to read through.
/// - `select`: the select, narrowed to the rows the picker offers and in the
///   picker's order, with the columns that `R` reads.
/// - `columns`: the text columns to search.
/// - `term`: the checked term, or `None`: then nothing is filtered.
///
/// # Errors
///
/// A database error, among them a row that `R` cannot read.
pub async fn type_ahead_rows<E, R>(
    db: &impl ConnectionTrait,
    select: Select<E>,
    columns: impl IntoIterator<Item = Expr>,
    term: Option<&SearchTerm>,
) -> ModelResult<Vec<R>>
where
    E: EntityTrait,
    R: FromQueryResult,
{
    let matching = match term {
        Some(term) => select.filter(any_contains(columns, term)),
        None => select,
    };
    Ok(matching
        .limit(TYPE_AHEAD_LIMIT)
        .into_model::<R>()
        .all(db)
        .await?)
}

#[cfg(test)]
mod tests {
    use sea_orm::{DbBackend, IntoSimpleExpr, QueryTrait, Value};

    use super::*;
    use crate::models::_entities::labels;

    /// The predicate of ADR 0020 §3 for a column and a placeholder.
    fn predicate(column: &str, term: &str) -> String {
        [
            "unaccent(lower(",
            column,
            r" COLLATE hu_icu)) LIKE ('%' || replace(replace(replace(unaccent(lower(",
            term,
            r" COLLATE hu_icu)), '\', '\\'), '%', '\%'), '_', '\_') || '%') ESCAPE '\'",
        ]
        .concat()
    }

    /// The checked term of `raw`.
    fn term(raw: &str) -> SearchTerm {
        SearchTerm::parse(raw)
            .expect("a valid term")
            .expect("not empty")
    }

    /// The statement and the bound values of a labels query with `condition`.
    fn statement(condition: Condition) -> (String, Vec<Value>) {
        let statement = labels::Entity::find()
            .filter(condition)
            .build(DbBackend::Postgres);
        (
            statement.sql,
            statement.values.map(|values| values.0).unwrap_or_default(),
        )
    }

    #[test]
    fn the_predicate_folds_then_escapes_one_bound_term() {
        let name = labels::Column::Name.into_simple_expr();
        // The term goes in as typed: never folded or escaped in Rust.
        let typed = r"100% _Ő\";
        let (sql, values) = statement(Condition::all().add(contains(name, &term(typed))));
        let expected = predicate(r#""labels"."name""#, "$1");
        assert!(sql.ends_with(&format!(" WHERE {expected}")), "{sql}");
        assert_eq!(values, [Value::from(typed)]);
    }

    #[test]
    fn several_columns_are_alternatives() {
        let columns = [labels::Column::Name, labels::Column::Color];
        let (sql, values) = statement(any_contains(
            columns.map(IntoSimpleExpr::into_simple_expr),
            &term("x"),
        ));
        let name = predicate(r#""labels"."name""#, "$1");
        let color = predicate(r#""labels"."color""#, "$2");
        assert!(
            sql.ends_with(&format!(" WHERE ({name}) OR ({color})")),
            "{sql}"
        );
        assert_eq!(values, [Value::from("x"), Value::from("x")]);
    }

    #[test]
    fn the_fold_is_the_one_that_the_predicate_applies() {
        // Equal folds, as the dish picker compares two names: both sides go
        // through ADR 0020 §3's fold, the value as one bound parameter.
        let name = labels::Column::Name.into_simple_expr();
        let typed = "Rántott HÚS";
        let (sql, values) = statement(Condition::all().add(same_folded(name, typed)));
        assert!(
            sql.ends_with(
                r#" WHERE (unaccent(lower("labels"."name" COLLATE hu_icu))) = (unaccent(lower($1 COLLATE hu_icu)))"#
            ),
            "{sql}"
        );
        assert_eq!(values, [Value::from(typed)]);
        // The predicate's two sides are this fold.
        assert!(CONTAINS.starts_with(FOLD));
        assert!(CONTAINS.contains(&FOLD.replace("$1", "$2")));
    }
}
