//! How the import reads the values of a legacy row
//! (`tasks::import_mysql::row`, data-migration.md §5.3), on rows that a real
//! MySQL server answered: every global rule's refusal names the table, the
//! row and the column.
//!
//! Most rows come from literals, which the compose source answers without
//! holding any; the last test reads the real column types from a database
//! with rows of its own.

use backend3::{
    domain::import_mysql::{source_tables::SourceTable, tables::TargetRule},
    tasks::import_mysql::{row::LegacyRow, source::select_rows},
};
use sqlx::mysql::MySqlRow;

use super::{
    import_mysql_source::{compose_source, task_pool},
    legacy_rows::with_legacy_rows,
};

fn table(name: &str) -> SourceTable {
    SourceTable::from_name(name).expect("allow-listed")
}

/// The one row of `statement`, answered by the compose source.
async fn literal_row(statement: &'static str) -> MySqlRow {
    sqlx::query(statement)
        .fetch_one(&compose_source().await)
        .await
        .unwrap_or_else(|error| panic!("{statement}: {error}"))
}

#[tokio::test]
async fn values_within_the_rules_are_read_verbatim() {
    let row = literal_row(
        "SELECT CAST(5 AS UNSIGNED) AS id, ' Hírek &amp; 😀 ' AS name, CAST(NULL AS CHAR) AS \
         description, '' AS jobs, 1 AS published, 0 AS featured",
    )
    .await;
    let row = LegacyRow::new(table("posts_data"), &row, &["id"]).expect("a key");
    assert_eq!(row.id("id").expect("an id").get(), 5);
    assert_eq!(row.text("name").expect("text"), " Hírek &amp; 😀 ");
    assert_eq!(row.optional_text("description").expect("NULL"), None);
    assert_eq!(
        row.optional_text("jobs").expect("text"),
        Some(String::new())
    );
    assert!(row.boolean("published").expect("1"));
    assert!(!row.boolean("featured").expect("0"));
}

#[tokio::test]
async fn every_refusal_names_the_table_the_row_and_the_column() {
    let row = literal_row(
        "SELECT CAST(5 AS UNSIGNED) AS id, CAST(X'48FF' AS BINARY) AS title, CONCAT('a', CHAR(0)) \
         AS description, CAST(NULL AS CHAR) AS color, 2 AS featured, CAST(NULL AS SIGNED) AS \
         published, CAST(0 AS UNSIGNED) AS zero, CAST(9223372036854775808 AS UNSIGNED) AS author_id",
    )
    .await;
    let row = LegacyRow::new(table("posts_data"), &row, &["id"]).expect("a key");
    for (column, refusal, problem) in [
        (
            "title",
            row.text("title").err(),
            "the text is not valid UTF-8 (the first invalid byte is at offset 1)",
        ),
        (
            "title",
            row.optional_text("title").err(),
            "the text is not valid UTF-8 (the first invalid byte is at offset 1)",
        ),
        (
            "description",
            row.text("description").err(),
            "the text holds the character U+0000",
        ),
        (
            "color",
            row.text("color").err(),
            "the value is NULL, but the legacy column is NOT NULL",
        ),
        (
            "featured",
            row.boolean("featured").err(),
            "the value is 2, but a tinyint(1) flag is 0 or 1",
        ),
        (
            "published",
            row.boolean("published").err(),
            "the value is NULL, but the legacy column is NOT NULL",
        ),
        (
            "zero",
            row.id("zero").err(),
            "the value is 0, but a legacy id is a number from 1 to 4294967295",
        ),
        (
            "author_id",
            row.reference("author_id").err(),
            "the value is 9223372036854775808, but a legacy id is a number from 1 to 4294967295",
        ),
    ] {
        let message = refusal.expect(column).to_string();
        assert!(
            message.starts_with(&format!(
                "refusing to import: the legacy table `posts_data`, id 5, column `{column}`: \
                 {problem}"
            )),
            "{message}"
        );
    }
}

/// The second id is 0, which refers to no row: the target's foreign key
/// refuses it, not the decoding (ADR 0047 §2).
#[tokio::test]
async fn a_join_table_s_row_is_named_by_both_of_its_ids() {
    let row = literal_row(
        "SELECT CAST(3 AS UNSIGNED) AS labels_id, CAST(0 AS UNSIGNED) AS posts_id, 'x' AS name",
    )
    .await;
    let pivot = table("posts_pivot_labels_data");
    let key = ["labels_id", "posts_id"];
    let legacy = LegacyRow::new(pivot, &row, &key).expect("a key");
    assert_eq!(legacy.reference("posts_id").expect("a reference"), 0);
    // A mistake of a step, not of the data: the column is not in the row, or
    // it has another type.
    for (message, problem) in [
        (
            legacy.text("color").expect_err("missing").to_string(),
            "reading `posts_pivot_labels_data`.`color` (labels_id 3, posts_id 0) from the source \
             failed: ",
        ),
        (
            legacy.boolean("name").expect_err("text").to_string(),
            "reading `posts_pivot_labels_data`.`name` (labels_id 3, posts_id 0) from the source \
             failed: ",
        ),
    ] {
        assert!(message.starts_with(problem), "{message}");
    }

    let row = literal_row("SELECT CAST(NULL AS UNSIGNED) AS labels_id").await;
    let message = LegacyRow::new(pivot, &row, &key[..1])
        .err()
        .expect("a NULL key")
        .to_string();
    assert!(
        message.starts_with(
            "refusing to import: the legacy table `posts_pivot_labels_data`, a row without a \
             readable key, column `labels_id`: the value is NULL"
        ),
        "{message}"
    );
}

/// The legacy column types, `int unsigned`, `tinyint(1)`, `varchar`, a
/// nullable `longtext` and a `TIMESTAMP`, read through the source layer.
#[tokio::test]
async fn the_legacy_column_types_decode() {
    with_legacy_rows(
        "INSERT INTO users (id, name, email, password, created_at) VALUES (5, 'Próba Elek', \
         'elek@example.test', '', '2024-10-27 00:30:15'); \
         INSERT INTO posts_labels (id, name, color) VALUES (4294967295, 'Őszi hír', '#1e88E5'); \
         INSERT INTO colleagues_data (id, name, jobs, category) VALUES (7, NULL, 'tanár', 1); \
         INSERT INTO posts_data (id, title, color, images, created_at, updated_at, featured, \
         published) VALUES (9, 'Hír', '#000000', '[]', '2021-01-01', '2021-01-01', 2, 1);",
        |url| async move {
            let source = task_pool(&url);
            let read = async |name: &str, columns: &[&str]| {
                select_rows(&source, name, columns, &["id"])
                    .await
                    .unwrap_or_else(|error| panic!("{error}"))
                    .remove(0)
            };
            let row = read("posts_labels", &["id", "name", "color"]).await;
            let label = LegacyRow::new(table("posts_labels"), &row, &["id"]).expect("a key");
            assert_eq!(label.id("id").expect("the greatest id").get(), u32::MAX);
            assert_eq!(label.text("name").expect("varchar"), "Őszi hír");

            let row = read("colleagues_data", &["id", "name", "jobs"]).await;
            let colleague = LegacyRow::new(table("colleagues_data"), &row, &["id"]).expect("a key");
            // `colleagues.name` is NOT NULL: the step refuses the row.
            let name = colleague.optional_text("name").expect("NULL");
            assert_eq!(
                TargetRule::not_null("name", name)
                    .expect_err("refused")
                    .to_string(),
                "NOT NULL name"
            );
            assert_eq!(
                colleague.optional_text("jobs").expect("longtext"),
                Some("tanár".to_owned())
            );

            let row = read("posts_data", &["id", "featured", "published"]).await;
            let post = LegacyRow::new(table("posts_data"), &row, &["id"]).expect("a key");
            assert!(post.boolean("published").expect("1"));
            let message = post.boolean("featured").expect_err("2").to_string();
            assert!(
                message.contains("`posts_data`, id 9, column `featured`: the value is 2"),
                "{message}"
            );

            // A UTC instant, in an hour that a Budapest clock shows twice.
            let row = read("users", &["id", "name", "created_at", "updated_at"]).await;
            let user = LegacyRow::new(table("users"), &row, &["id"]).expect("a key");
            assert_eq!(
                user.optional_instant("created_at").expect("TIMESTAMP"),
                Some("2024-10-27T00:30:15Z".parse().expect("RFC 3339"))
            );
            assert_eq!(user.optional_instant("updated_at").expect("NULL"), None);
            let message = user.optional_instant("name").expect_err("text").to_string();
            assert!(
                message.starts_with("reading `users`.`name` (id 5) from the source failed: "),
                "{message}"
            );
            source.close().await;
        },
    )
    .await;
}
