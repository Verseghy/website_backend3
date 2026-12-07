//! The one case- and accent-insensitive substring match (parity SHR-04;
//! ADR 0020 §3). A model module without an entity (ADR 0008 rule 5): the
//! admin list search (`super::list_page`) matches through [`contains`], and
//! so must the type-ahead pickers and the public post search when their
//! slices add them. So they cannot disagree, and no query writes the
//! predicate by hand.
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
//! `unaccent` drops combining marks. So a decomposed „ü” (`u` and U+0308,
//! as macOS writes file names) matches a composed one, and a term of nothing
//! but combining marks folds to the empty text, which every non-NULL value
//! contains.
//!
//! There is no index: at this size a scan is cheap, and PostgreSQL refuses
//! `unaccent`, which is `STABLE`, in an index expression (ADR 0020 §3).

use loco_rs::prelude::*;
use sea_orm::{Condition, QuerySelect, Select, sea_query::Expr};

use crate::domain::search_term::{SearchTerm, TYPE_AHEAD_LIMIT};

/// The predicate of ADR 0020 §3, with sea-query's placeholders: `$1` is the
/// column and `$2` the term. sea-query reads the `'\'` literals as
/// PostgreSQL does (no backslash escapes in a plain string).
const CONTAINS: &str = r"unaccent(lower($1 COLLATE hu_icu)) LIKE ('%' || replace(replace(replace(unaccent(lower($2 COLLATE hu_icu)), '\', '\\'), '%', '\%'), '_', '\_') || '%') ESCAPE '\'";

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
    let matching = match term {
        Some(term) => select.filter(any_contains(columns, term)),
        None => select,
    };
    Ok(matching.limit(TYPE_AHEAD_LIMIT).all(db).await?)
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
}
