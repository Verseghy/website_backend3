//! What the tests of the public read counts share (ADR 0019 §6, public-api.md
//! §15): the rows of `public_read_counts` as short texts, a flush of the
//! application's own counts, and limits that a flush without an obstacle never
//! reaches.

use std::time::Duration;

use backend3::{
    controllers::v1::read_count::read_counts,
    models::public_read_counts::{FlushLimits, Flushed},
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement};

use super::{fixtures::posts::GALLERY, time_limit};

/// Limits that a flush without an obstacle never reaches, also on a slow
/// machine.
pub fn generous() -> FlushLimits {
    FlushLimits {
        connection: time_limit(Duration::from_secs(30)),
        statement: time_limit(Duration::from_secs(30)),
        whole: time_limit(Duration::from_secs(60)),
    }
}

/// The rows as `<Budapest day> <resource> <id> <reads>`, in the order of the
/// primary key.
///
/// - `db`: a connection to the test's database.
pub async fn count_rows(db: &DatabaseConnection) -> Vec<String> {
    db.query_all_raw(Statement::from_string(
        DbBackend::Postgres,
        "SELECT concat_ws(' ', (day AT TIME ZONE 'Europe/Budapest')::date, resource, \
         resource_id, reads) FROM public_read_counts ORDER BY day, resource, resource_id",
    ))
    .await
    .expect("read the counts")
    .iter()
    .map(|row| row.try_get_by_index(0).expect("text"))
    .collect()
}

/// How many reads of the fixtures' published post ([`GALLERY`]) are stored,
/// over all days: a test may run at midnight.
///
/// - `db`: a connection to the test's database.
///
/// # Panics
///
/// When reads of another record are stored.
pub async fn stored_reads(db: &DatabaseConnection) -> i64 {
    count_rows(db)
        .await
        .iter()
        .map(|row| {
            let (record, reads) = row.rsplit_once(' ').expect("a count");
            assert!(record.ends_with(&format!(" post {GALLERY}")), "{row}");
            reads.parse::<i64>().expect("a number")
        })
        .sum()
}

/// Writes what the application of `ctx` counted so far, as the loop of a
/// running server does, and returns what that flush wrote.
///
/// - `ctx`: the test's context.
pub async fn flush_counts(ctx: &AppContext) -> Flushed {
    read_counts(ctx)
        .expect("App::after_context stores the counts")
        .flush(&ctx.db, generous())
        .await
        .expect("nothing is in the way of the flush")
}

/// A pool of its own on the database of `ctx`, as another process has, whose
/// sessions get the PostgreSQL options `options`. Close it before the test
/// ends, or the test's database cannot be dropped.
///
/// - `ctx`: the test's context.
/// - `options`: the sessions' settings, each as `-c <name>=<value>`.
pub async fn another_pool(ctx: &AppContext, options: &str) -> DatabaseConnection {
    let mut url = url::Url::parse(&ctx.config.database.uri).expect("the test database URL");
    url.query_pairs_mut().append_pair("options", options);
    Database::connect(url.as_str())
        .await
        .expect("open another pool")
}
