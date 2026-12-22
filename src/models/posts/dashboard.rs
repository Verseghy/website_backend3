//! What the dashboard reads of the posts (ADR 0019 §6; parity NEW-12): how
//! many published ones each month, author and label has, and the drafts that
//! wait for a publisher. `crate::models::dashboard` caches both, and
//! `crate::domain::dashboard` says which posts and months count.
//!
//! The figures are counted in SQL, never from rows read into the process. A
//! post's month is that of its date in Budapest, so the query names the zone
//! (ADR 0010 point 10), while the window's bounds are instants that Rust made
//! of the calendar (point 5), which the index `posts_published_date_id_idx`
//! serves.

use loco_rs::model::ModelResult;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, FromQueryResult, IntoSimpleExpr, Order,
    QueryFilter, QueryOrder, QuerySelect, Select,
    prelude::{DateTimeWithTimeZone, Expr},
};

use super::{
    super::{authors, labels, list_page},
    Column, Entity, Model,
};
use crate::domain::dashboard::{
    NamedCount, PostStatistics, RANKING_ROWS, Ranking, StatisticsWindow, WAITING_DRAFT_ROWS,
    WaitingDraft, WaitingDrafts,
};

/// The first day of the calendar month of `posts.date` in Budapest, a `date`.
const MONTH_SQL: &str = "(date_trunc('month', posts.date AT TIME ZONE 'Europe/Budapest'))::date";

/// How many posts a group holds.
const POSTS_SQL: &str = "COUNT(*)";

/// How many rows a select has before its `LIMIT`; with a `GROUP BY`, how many
/// groups. PostgreSQL counts a window after the grouping and before the limit.
const ALL_ROWS_SQL: &str = "COUNT(*) OVER ()";

/// One month of the statistics as the database groups it.
#[derive(Debug, FromQueryResult)]
struct MonthRow {
    /// The month's first day.
    month: chrono::NaiveDate,
    /// Its posts.
    posts: i64,
}

/// One author or label of a ranking as the database groups it.
#[derive(Debug, FromQueryResult)]
struct RankedRow {
    /// The record's id.
    id: i64,
    /// The record's name.
    name: String,
    /// Its posts.
    posts: i64,
    /// How many records the ranking has before it is cut.
    ranked: i64,
}

/// One waiting draft, with how many there are.
#[derive(Debug, FromQueryResult)]
struct DraftRow {
    /// `posts.id`.
    id: i64,
    /// `posts.title`.
    title: String,
    /// `authors.name` of the draft's author.
    author_name: Option<String>,
    /// `posts.created_at`.
    created_at: DateTimeWithTimeZone,
    /// How many live drafts there are.
    total: i64,
}

/// The records that `posts`, joined with their table, name most often: by the
/// number of posts, then by name in the Hungarian alphabet (ADR 0020 §4), then
/// by id, so that the order never depends on the database's plan.
///
/// - `db`: the snapshot to read in.
/// - `posts`: the counted posts, joined with the records.
/// - `id`: the id column of the records' table.
/// - `name`: its name column.
async fn ranking<C, N>(db: &C, posts: Select<Entity>, id: N, name: N) -> ModelResult<Ranking>
where
    C: ConnectionTrait,
    N: ColumnTrait,
{
    let rows = posts
        .select_only()
        .column_as(id, "id")
        .column_as(name, "name")
        .expr_as(Expr::cust(POSTS_SQL), "posts")
        .expr_as(Expr::cust(ALL_ROWS_SQL), "ranked")
        .group_by(id)
        .group_by(name)
        .order_by(Expr::cust(POSTS_SQL), Order::Desc)
        .order_by(
            Expr::cust_with_expr("$1 COLLATE hu_icu", name.into_simple_expr()),
            Order::Asc,
        )
        .order_by_asc(id)
        .limit(RANKING_ROWS)
        .into_model::<RankedRow>()
        .all(db)
        .await?;
    // No row at all means that no post names a record, and none is left over.
    let ranked = rows.first().map_or(0, |row| row.ranked);
    let rows: Vec<NamedCount> = rows
        .into_iter()
        .map(|row| NamedCount {
            id: row.id,
            name: row.name,
            posts: row.posts,
        })
        .collect();
    let named = i64::try_from(rows.len()).unwrap_or(i64::MAX);
    Ok(Ranking {
        rows,
        others: ranked.saturating_sub(named),
    })
}

impl Model {
    /// The posts of `window` that the public website shows, counted by month,
    /// by author and by live label (ADR 0019 §6).
    ///
    /// - `db`: the pool; the three counts are read in one snapshot, so that
    ///   they are of the same posts.
    /// - `window`: the months to count, by the posts' own dates.
    ///
    /// A label in the trash is left out, as the public website leaves it out
    /// of its posts (parity LBL-05). The authors are not filtered so: a
    /// published post always has a live one (ADR 0018 §1.3).
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn dashboard_statistics(
        db: &DatabaseConnection,
        window: &StatisticsWindow,
    ) -> ModelResult<PostStatistics> {
        let posts = Self::find_live_visible()
            .filter(Column::Date.gte(window.from()))
            .filter(Column::Date.lt(window.until()));
        let txn = list_page::begin_snapshot(db).await?;
        let months: Vec<_> = posts
            .clone()
            .select_only()
            .expr_as(Expr::cust(MONTH_SQL), "month")
            .expr_as(Expr::cust(POSTS_SQL), "posts")
            .group_by(Expr::cust(MONTH_SQL))
            .into_model::<MonthRow>()
            .all(&txn)
            .await?
            .into_iter()
            .map(|row| (row.month, row.posts))
            .collect();
        let authors = ranking(
            &txn,
            posts.clone().inner_join(authors::Entity),
            authors::Column::Id,
            authors::Column::Name,
        )
        .await?;
        let labels = ranking(
            &txn,
            posts
                .inner_join(labels::Entity)
                .filter(labels::Column::DeletedAt.is_null()),
            labels::Column::Id,
            labels::Column::Name,
        )
        .await?;
        // A read-only transaction has nothing to keep; the commit ends it.
        txn.commit().await?;
        Ok(PostStatistics {
            months: window.fill(&months),
            authors,
            labels,
        })
    }

    /// The live drafts: how many there are, and the oldest of them, by when
    /// they were created and then by id (ADR 0019 §6). A draft in the trash
    /// waits for nobody (ADR 0011 §3).
    ///
    /// - `db`: the connection or transaction to read with; one query reads the
    ///   rows and their number.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn waiting_drafts<C>(db: &C) -> ModelResult<WaitingDrafts>
    where
        C: ConnectionTrait,
    {
        let rows = Self::find_live()
            .filter(Column::Published.eq(false))
            .left_join(authors::Entity)
            .select_only()
            .columns([Column::Id, Column::Title, Column::CreatedAt])
            .column_as(authors::Column::Name, "author_name")
            .expr_as(Expr::cust(ALL_ROWS_SQL), "total")
            .order_by_asc(Column::CreatedAt)
            .order_by_asc(Column::Id)
            .limit(WAITING_DRAFT_ROWS)
            .into_model::<DraftRow>()
            .all(db)
            .await?;
        Ok(WaitingDrafts {
            // Without a draft there is no row to read the number from.
            total: rows.first().map_or(0, |row| row.total),
            oldest: rows
                .into_iter()
                .map(|row| WaitingDraft {
                    id: row.id,
                    title: row.title,
                    author_name: row.author_name,
                    created_at: row.created_at.to_utc(),
                })
                .collect(),
        })
    }
}
