//! The size of every public list (public-api.md §5.1, §10, §16.3; ADR 0023
//! §4; parity PLT-38), from the sizes that `ROUTE_SAMPLES` gives
//! (`tests/support/public_sizes.rs`), never by a route's name, so that a list
//! that a later slice adds is checked as soon as it has its entry, which
//! `tests/requests/public_global.rs` demands.
//!
//! - A **paged list** answers 20 rows without a `limit` and as many as a
//!   `limit` from 1 to 100 asks for, and refuses every other `limit` with
//!   `400 invalid_limit`. For a page the database is asked for one row more
//!   than it holds and never for the whole list: the row that sets
//!   `hasPreviousPage` (§5.4).
//! - Every **other list** whose bound is in the code names the test that shows
//!   it with a row just outside, and that test exists and is not switched off.
//!
//! The order in which several wrong parameters are reported (§8) is each
//! route's own, so the tests of the route have it, as they have the number of
//! its queries.

use std::fs;

use backend3::domain::v1_params::{LIMIT_PARAM, Limit};
use loco_rs::app::AppContext;

use super::{
    admin_posts_write::write,
    public_archive::{answer_and_statements, assert_cacheable, with_recorded_server},
    public_authors::assert_refused,
    public_posts_list::ids_of,
};
use crate::support::{
    fixtures::{
        self,
        posts::{BUSY_AUTHOR, BUSY_LABEL, INDEX_IMAGE, POST_COLOR},
    },
    public_samples::{ROUTE_SAMPLES, RouteSamples, fixtures_of},
    public_sizes::{ListSize, RequestTest},
    repository_root, with_server,
};

/// Every spelling of a `limit` that is no integer from 1 to 100 (§2.5),
/// decoded: `+5` is sent with a real plus sign (`%2B5`), and ` 5` is what a
/// bare `+5` in an address decodes to.
const REFUSED: [&str; 7] = ["0", "101", "+5", " 5", "", "-1", "2.0"];

/// The error of each of them (§8): its code and its description.
const INVALID_LIMIT: (&str, &str) = (
    "invalid_limit",
    "limit must be an integer between 1 and 100",
);

/// Writes one post more than the longest page holds into every paged list.
///
/// The lists' base requests ask for the posts of [`BUSY_AUTHOR`] or with
/// [`BUSY_LABEL`], and the search for `ünnep`; each of these posts has all
/// three. A paged list of other rows, or another sample, needs its own rows
/// here: until it has them, the test finds fewer than 100 on its longest page.
///
/// - `ctx`: the app context of the test's own database, with the fixtures of
///   the paged routes.
async fn fill_the_paged_lists(ctx: &AppContext) {
    let posts = u32::from(Limit::MAX.get()) + 1;
    write(
        ctx,
        &format!(
            "INSERT INTO posts (id, title, color, index_image, author_id, date, published, \
             preview_token) \
             SELECT 900 + n, 'Ünnepi műsor ' || n, '{POST_COLOR}', '{INDEX_IMAGE}', \
             {BUSY_AUTHOR}, \
             (DATE '2025-05-01' - n)::timestamp AT TIME ZONE 'Europe/Budapest', true, \
             'BulkPost' || n \
             FROM generate_series(1, {posts}) AS n; \
             INSERT INTO post_labels (post_id, label_id) \
             SELECT 900 + n, {BUSY_LABEL} FROM generate_series(1, {posts}) AS n"
        ),
    )
    .await;
}

/// The most rows that `statement` asks for, or `None` without a `LIMIT`.
///
/// - `statement`: the SQL with its values in their places.
fn rows_asked_for(statement: &str) -> Option<u64> {
    let (_, limit) = statement.rsplit_once(" LIMIT ")?;
    limit.split(' ').next()?.parse().ok()
}

/// Asserts that `sent`, the statements of a page of `limit` rows, read one row
/// more than the page holds, once, and nothing that is not bounded by it.
fn assert_rows_asked_for(sent: &[String], limit: u64, context: &str) {
    for statement in sent {
        match rows_asked_for(statement) {
            Some(rows) => assert!(rows <= limit + 1, "{context}: {statement}"),
            // The authors and the labels of the page's posts, by their ids.
            None => assert!(statement.contains(" = ANY("), "{context}: {statement}"),
        }
    }
    let pages = sent
        .iter()
        .filter(|statement| rows_asked_for(statement) == Some(limit + 1));
    assert_eq!(pages.count(), 1, "{context}: {sent:#?}");
}

#[tokio::test]
async fn every_paged_list_answers_20_rows_or_a_limit_from_1_to_100_and_refuses_any_other() {
    let paged: Vec<RouteSamples> = ROUTE_SAMPLES
        .iter()
        .copied()
        .filter(|samples| samples.size == ListSize::Paged)
        .collect();
    assert!(!paged.is_empty(), "no route of the table is paged");
    with_server(|_server, ctx| async move {
        // One database for every route: the posts of `fill_the_paged_lists`
        // are in each list.
        fixtures::load(&ctx.db, &fixtures_of(&paged)).await;
        fill_the_paged_lists(&ctx).await;
        with_recorded_server(&ctx, ToString::to_string, |server, statements| async move {
            for samples in &paged {
                let base = samples
                    .target()
                    .expect("complete samples")
                    .without_param(LIMIT_PARAM);
                let with_limit = |limit: &str| base.with_param(LIMIT_PARAM, limit).0.uri();
                for (path, rows) in [
                    (base.uri(), 20_u8),
                    (with_limit("1"), 1),
                    // Leading zeros are digits (§2.5).
                    (with_limit("007"), 7),
                    (with_limit("100"), 100),
                ] {
                    let (response, sent) = answer_and_statements(&server, &statements, &path).await;
                    let page = assert_cacheable(&server, &response, samples.route, &path).await;
                    assert_eq!(ids_of(&page).len(), usize::from(rows), "{path}");
                    // At least one post more than the longest page is there.
                    assert_eq!(page["pageInfo"]["hasPreviousPage"], true, "{path}");
                    assert_rows_asked_for(&sent, u64::from(rows), &path);
                }
                for limit in REFUSED {
                    let path = with_limit(limit);
                    let (response, sent) = answer_and_statements(&server, &statements, &path).await;
                    assert_refused(&server, &response, samples.route, INVALID_LIMIT, &path).await;
                    assert_eq!(sent, Vec::<String>::new(), "{path}");
                }
            }
        })
        .await;
    })
    .await;
}

/// Whether `source`, a file of request tests, has the test `name` at its top
/// level and runs it: its one attribute is `#[tokio::test]`, so it is neither
/// commented out nor `#[ignore]`d nor compiled for some builds only.
///
/// - `source`: the file's text.
/// - `name`: the test function's name.
fn runs_the_test(source: &str, name: &str) -> bool {
    let lines: Vec<&str> = source.lines().collect();
    let start = format!("async fn {name}()");
    let Some(at) = lines.iter().position(|line| line.starts_with(&start)) else {
        return false;
    };
    // The attributes and the comments of an item have no blank line in them.
    lines[..at]
        .iter()
        .rev()
        .take_while(|line| !line.is_empty())
        .filter(|line| !line.starts_with("//"))
        .eq([&"#[tokio::test]"])
}

#[test]
fn only_a_test_that_runs_shows_a_bound() {
    let runs = |lines: &[&str]| {
        let test = lines.join("\n");
        runs_the_test(
            &format!("use a::b;\n\n{test}\n    a().await;\n}}\n"),
            "shown",
        )
    };
    assert!(runs(&["#[tokio::test]", "async fn shown() {"]));
    assert!(runs(&[
        "/// Why.",
        "#[tokio::test]",
        "// How.",
        "async fn shown() {"
    ]));
    for switched_off in [
        &["#[tokio::test]", "async fn shown_too() {"][..],
        &["#[tokio::test]", "// async fn shown() {"],
        &["// #[tokio::test]", "async fn shown() {"],
        &["async fn shown() {"],
        &["#[tokio::test]", "#[ignore]", "async fn shown() {"],
        &[
            "#[ignore = \"slow\"]",
            "#[tokio::test]",
            "async fn shown() {",
        ],
        &["#[cfg(windows)]", "#[tokio::test]", "async fn shown() {"],
    ] {
        assert!(!runs(switched_off), "{switched_off:?}");
    }
}

#[test]
fn every_other_bound_of_the_code_names_a_test_that_runs() {
    for samples in ROUTE_SAMPLES {
        let route = samples.route;
        if let ListSize::Newest { most, .. } = samples.size {
            // The cap is no way around the longest page.
            assert!(most <= u64::from(Limit::MAX.get()), "{route}: {most} rows");
        }
        let Some(RequestTest { file, name }) = samples.size.shown_by() else {
            continue;
        };
        let path = repository_root().join("tests/requests").join(file);
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{route}: {}: {error}", path.display()));
        assert!(
            runs_the_test(&source, name),
            "{route}: tests/requests/{file} has no test `{name}` with `#[tokio::test]` as its \
             only attribute, which tests/support/public_sizes.rs says shows the bound of the list"
        );
    }
}
