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
    tasks::import_mysql::{
        row::{LegacyRow, Unread, decoded, source_rows},
        source::select_rows,
    },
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
         published, CAST(0 AS UNSIGNED) AS zero, CAST(9223372036854775808 AS UNSIGNED) AS \
         author_id, CAST(NULL AS DATETIME) AS created_at, CAST(NULL AS JSON) AS images",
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
        (
            "created_at",
            row.utc_datetime("created_at").err(),
            "the value is NULL, but the legacy column is NOT NULL",
        ),
        (
            "images",
            row.json("images").err(),
            "the value is NULL, but the legacy column is NOT NULL",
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
/// nullable `longtext`, a nullable `smallint unsigned` and a `TIMESTAMP`,
/// read through the source layer.
#[tokio::test]
async fn the_legacy_column_types_decode() {
    with_legacy_rows(
        "INSERT INTO users (id, name, email, password, created_at) VALUES (5, 'Próba Elek', \
         'elek@example.test', '', '2024-10-27 00:30:15'); \
         INSERT INTO posts_labels (id, name, color) VALUES (4294967295, 'Őszi hír', '#1e88E5'); \
         INSERT INTO colleagues_data (id, name, jobs, category) VALUES (7, NULL, 'tanár', 1), \
         (8, 'Próba Péter', NULL, 65535), (9, 'Más Mária', NULL, NULL); \
         INSERT INTO posts_data (id, title, color, images, created_at, updated_at, featured, \
         published) VALUES (9, 'Hír', '#000000', '[]', '2021-01-01', '2021-01-01', 2, 1); \
         INSERT INTO menu_items (id, name, lft) VALUES (2, 'Egy', 4294967295), (3, 'Kettő', 0), \
         (4, 'Három', NULL);",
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

            let row = read("colleagues_data", &["id", "name", "jobs", "category"]).await;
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
            // A code is read as it stands, the greatest included; whether the
            // target knows it is the step's rule.
            let codes: Vec<Option<u16>> =
                select_rows(&source, "colleagues_data", &["id", "category"], &["id"])
                    .await
                    .unwrap_or_else(|error| panic!("{error}"))
                    .iter()
                    .map(|row| {
                        LegacyRow::new(table("colleagues_data"), row, &["id"])
                            .expect("a key")
                            .optional_code("category")
                            .expect("smallint unsigned")
                    })
                    .collect();
            assert_eq!(codes, [Some(1), Some(u16::MAX), None]);

            // A number that is no id: 0 and the greatest are read as they are.
            let places: Vec<Option<u32>> =
                select_rows(&source, "menu_items", &["id", "lft"], &["id"])
                    .await
                    .unwrap_or_else(|error| panic!("{error}"))
                    .iter()
                    .map(|row| {
                        LegacyRow::new(table("menu_items"), row, &["id"])
                            .expect("a key")
                            .optional_number("lft")
                            .expect("int unsigned")
                    })
                    .collect();
            assert_eq!(places, [Some(u32::MAX), Some(0), None]);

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

/// The readers of the posts step: a nullable `int unsigned` reference, a
/// `DATETIME`, a nullable `DATE` and a `json` column, read through the source
/// layer from their real column types, and MySQL's zero date and zero
/// `DATETIME`, which the driver reads as NULL.
#[tokio::test]
async fn the_post_column_types_decode() {
    with_legacy_rows(
        "INSERT INTO posts_data (id, title, color, author_id, images, date, created_at, \
         updated_at, featured, published) VALUES \
         (9, 'Hír', '#000000', 4294967295, '{\"10\": \"c.jpg\", \"2\": \"b.jpg\"}', \
         '2021-03-28', '2021-03-28 01:30:00', '2021-10-31 02:30:59', 0, 1), \
         (10, 'Vázlat', '#000000', NULL, '[]', NULL, '2021-01-01 00:00:00', \
         '2021-01-01 00:00:00', 0, 0); \
         SET SESSION sql_mode = ''; \
         INSERT INTO posts_data (id, title, color, images, date, created_at, updated_at, \
         featured, published) VALUES (11, 'Nulla nap', '#000000', '[]', '0000-00-00', \
         '0000-00-00 00:00:00', '2021-01-01 00:00:00', 0, 0);",
        |url| async move {
            let source = task_pool(&url);
            let columns = [
                "id",
                "title",
                "author_id",
                "images",
                "date",
                "created_at",
                "updated_at",
            ];
            let rows = select_rows(&source, "posts_data", &columns, &["id"])
                .await
                .unwrap_or_else(|error| panic!("{error}"));
            let post = LegacyRow::new(table("posts_data"), &rows[0], &["id"]).expect("a key");
            assert_eq!(
                post.optional_reference("author_id")
                    .expect("the greatest id"),
                Some(i64::from(u32::MAX))
            );
            assert_eq!(
                post.json("images").expect("JSON"),
                serde_json::json!({ "2": "b.jpg", "10": "c.jpg" })
            );
            assert_eq!(
                post.optional_date("date").expect("DATE"),
                Some(chrono::NaiveDate::from_ymd_opt(2021, 3, 28).expect("a day"))
            );
            // Read as UTC, unchanged, even in the hours that a Budapest clock
            // skips or shows twice.
            assert_eq!(
                post.utc_datetime("created_at").expect("DATETIME"),
                "2021-03-28T01:30:00Z"
                    .parse::<chrono::DateTime<chrono::Utc>>()
                    .expect("RFC 3339")
            );
            assert_eq!(
                post.utc_datetime("updated_at").expect("DATETIME"),
                "2021-10-31T02:30:59Z"
                    .parse::<chrono::DateTime<chrono::Utc>>()
                    .expect("RFC 3339")
            );

            let draft = LegacyRow::new(table("posts_data"), &rows[1], &["id"]).expect("a key");
            assert_eq!(draft.optional_reference("author_id").expect("NULL"), None);
            assert_eq!(draft.optional_date("date").expect("NULL"), None);
            assert_eq!(draft.json("images").expect("JSON"), serde_json::json!([]));
            // A step's mistake: the column has another type.
            for message in [
                draft.json("title").expect_err("text").to_string(),
                draft.optional_date("title").expect_err("text").to_string(),
                draft.utc_datetime("title").expect_err("text").to_string(),
            ] {
                assert!(
                    message.starts_with(
                        "reading `posts_data`.`title` (id 10) from the source failed: "
                    ),
                    "{message}"
                );
            }
            // MySQL's zero date and zero DATETIME, which a server without
            // NO_ZERO_DATE stores: the driver reads both as NULL (the readers'
            // documentation), so the zero date is no date, and the zero
            // DATETIME of a NOT NULL column stops the run, naming the row.
            let zero = LegacyRow::new(table("posts_data"), &rows[2], &["id"]).expect("a key");
            assert_eq!(zero.optional_date("date").expect("read as NULL"), None);
            let message = zero
                .utc_datetime("created_at")
                .expect_err("0000-00-00 00:00:00")
                .to_string();
            assert!(
                message.starts_with(
                    "refusing to import: the legacy table `posts_data`, id 11, column \
                     `created_at`: the value is NULL, but the legacy column is NOT NULL"
                ),
                "{message}"
            );
            source.close().await;
        },
    )
    .await;
}

/// An event's `DATETIME`s are read as the wall times they hold, with no
/// conversion of time zone, even one that a Budapest clock skips: the events
/// step converts them (ADR 0010 point 6). A zero `DATETIME` of a `NOT NULL`
/// column stops the run, naming the row.
#[tokio::test]
async fn an_event_datetime_is_read_as_its_wall_time() {
    with_legacy_rows(
        "INSERT INTO events_data (id, date_from, date_to, title, color, created_at, updated_at) \
         VALUES (4, '2019-03-31 02:30:00', '2019-10-27 02:30:59', 'Óraátállítás', '#111111', \
         '2019-03-01 08:00:00', '2019-03-01 08:00:00'); \
         SET SESSION sql_mode = ''; \
         INSERT INTO events_data (id, date_from, date_to, title, color, created_at, updated_at) \
         VALUES (6, '2019-05-02 10:00:00', '0000-00-00 00:00:00', 'Nulla', '#111111', \
         '2019-03-01 08:00:00', '2019-03-01 08:00:00');",
        |url| async move {
            let source = task_pool(&url);
            let rows = select_rows(
                &source,
                "events_data",
                &["id", "date_from", "date_to"],
                &["id"],
            )
            .await
            .unwrap_or_else(|error| panic!("{error}"));
            let wall = |text: &str| {
                chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S")
                    .expect("a wall time")
            };
            let event = LegacyRow::new(table("events_data"), &rows[0], &["id"]).expect("a key");
            assert_eq!(
                event.wall_datetime("date_from").expect("DATETIME"),
                wall("2019-03-31 02:30:00")
            );
            assert_eq!(
                event.wall_datetime("date_to").expect("DATETIME"),
                wall("2019-10-27 02:30:59")
            );
            // A step's mistake: the column has another type.
            let message = event.wall_datetime("id").expect_err("an id").to_string();
            assert!(
                message.starts_with("reading `events_data`.`id` (id 4) from the source failed: "),
                "{message}"
            );
            let zero = LegacyRow::new(table("events_data"), &rows[1], &["id"]).expect("a key");
            let message = zero
                .wall_datetime("date_to")
                .expect_err("0000-00-00 00:00:00")
                .to_string();
            assert!(
                message.starts_with(
                    "refusing to import: the legacy table `events_data`, id 6, column \
                     `date_to`: the value is NULL, but the legacy column is NOT NULL"
                ),
                "{message}"
            );
            source.close().await;
        },
    )
    .await;
}

/// What the session read of a table, which V1 and V2 compare the target with
/// (data-migration.md §10): every row counts, with its id, and an empty read
/// is an empty table. A row whose id no `bigint` holds stops the run, although
/// the step's own decoding refuses it first.
#[tokio::test]
async fn the_source_rows_count_every_row_with_its_id() {
    let colleagues = table("colleagues_data");
    let rows = sqlx::query(
        "SELECT CAST(9 AS UNSIGNED) AS id UNION ALL SELECT CAST(3 AS UNSIGNED) UNION ALL \
         SELECT CAST(5 AS UNSIGNED)",
    )
    .fetch_all(&compose_source().await)
    .await
    .expect("three rows");
    let read = source_rows(colleagues, &rows).expect("three ids");
    assert_eq!(read.table(), colleagues);
    assert_eq!(read.rows(), 3);
    assert_eq!(read.ids().iter().copied().collect::<Vec<_>>(), [3, 5, 9]);

    let none = source_rows(colleagues, &[]).expect("no rows");
    assert_eq!((none.rows(), none.ids().len()), (0, 0));

    let rows = [literal_row("SELECT CAST(9223372036854775808 AS UNSIGNED) AS id").await];
    let message = source_rows(colleagues, &rows)
        .expect_err("no bigint")
        .to_string();
    // The key is the id itself, so no key names the row (§5.3).
    assert!(
        message.starts_with(
            "refusing to import: the legacy table `colleagues_data`, a row without a readable \
             key, column `id`: the value is 9223372036854775808, but a legacy id is a number \
             from 1 to 4294967295 (data-migration.md §5.3)"
        ),
        "{message}"
    );
}

/// The canteen columns: `canteen_menus.type`, a `smallint unsigned` that is
/// `NOT NULL`, read as it stands, the greatest included, and
/// `canteen_data.date`, a `DATE`, with its audit value read as the wall time
/// it holds; a NULL in either stops the run (data-migration.md §5.3).
#[tokio::test]
async fn a_required_code_and_a_required_date_decode() {
    with_legacy_rows(
        "INSERT INTO canteen_menus (id, menu, type, created_at, updated_at) VALUES \
         (3, 'Leves', 65535, '2019-08-29 06:00:00', '2019-08-29 06:00:00'); \
         INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
         (4, '2019-09-02', '2019-08-30 08:00:00', '2022-01-21 00:00:00');",
        |url| async move {
            let source = task_pool(&url);
            let menus = select_rows(&source, "canteen_menus", &["id", "type"], &["id"])
                .await
                .unwrap_or_else(|error| panic!("{error}"));
            let dish = LegacyRow::new(table("canteen_menus"), &menus[0], &["id"]).expect("a key");
            assert_eq!(dish.code("type").expect("smallint unsigned"), u16::MAX);
            let days = select_rows(
                &source,
                "canteen_data",
                &["id", "date", "created_at", "updated_at"],
                &["id"],
            )
            .await
            .unwrap_or_else(|error| panic!("{error}"));
            let day = LegacyRow::new(table("canteen_data"), &days[0], &["id"]).expect("a key");
            assert_eq!(
                day.date("date").expect("DATE"),
                chrono::NaiveDate::from_ymd_opt(2019, 9, 2).expect("a day")
            );
            assert_eq!(
                day.wall_datetime("created_at").expect("DATETIME"),
                chrono::NaiveDate::from_ymd_opt(2019, 8, 30)
                    .and_then(|date| date.and_hms_opt(8, 0, 0))
                    .expect("a wall time")
            );
            source.close().await;
        },
    )
    .await;

    let row = literal_row(
        "SELECT CAST(5 AS UNSIGNED) AS id, CAST(NULL AS UNSIGNED) AS type, CAST(NULL AS DATE) \
         AS date",
    )
    .await;
    let row = LegacyRow::new(table("canteen_data"), &row, &["id"]).expect("a key");
    for (column, refusal) in [
        ("type", row.code("type").err()),
        ("date", row.date("date").err()),
    ] {
        let message = refusal.expect(column).to_string();
        assert!(
            message.starts_with(&format!(
                "refusing to import: the legacy table `canteen_data`, id 5, column `{column}`: \
                 the value is NULL, but the legacy column is NOT NULL"
            )),
            "{message}"
        );
    }
}

/// A row's error as a step returns it.
fn bad(message: &str) -> loco_rs::Error {
    loco_rs::Error::Message(message.to_owned())
}

/// Every row that cannot be decoded is named, in the order of the source, and
/// a single error stays what it was.
#[test]
fn the_decoding_of_a_table_names_every_bad_row() {
    let rows = decoded([Ok(1), Ok(2)].into_iter()).expect("no bad row");
    assert_eq!(rows, [1, 2]);
    assert_eq!(
        decoded(std::iter::empty::<loco_rs::Result<i32>>()).expect("no row"),
        Vec::<i32>::new()
    );

    let one = decoded([Ok(1), Err(loco_rs::Error::NotFound), Ok(3)].into_iter())
        .expect_err("a bad row")
        .into_error();
    assert!(matches!(one, loco_rs::Error::NotFound), "{one:?}");

    let several = decoded([Err(bad("row 1")), Ok(2), Err(bad("row 3"))].into_iter())
        .expect_err("two bad rows");
    // As a caller with `?` gets it.
    assert_eq!(loco_rs::Error::from(several).to_string(), "row 1\nrow 3");
}

/// The decoded table of `rows`, each of which is bad with its own message.
fn bad_table(rows: impl IntoIterator<Item = String>) -> Result<Vec<i32>, Unread> {
    decoded(rows.into_iter().map(|row| Err(bad(&row))))
}

/// The run keeps the errors of every table and says each row once, also when
/// two steps read its table and find other rows of it bad beside it.
#[test]
fn the_run_names_the_bad_rows_of_every_table_once() {
    let mut unread = Unread::default();
    assert_eq!(unread.keep(Ok::<_, Unread>(7)), Some(7));
    let of_menu = ["menu 4", "menu 9"].map(str::to_owned);
    for table in [
        bad_table(["label 1".to_owned()]),
        bad_table(of_menu.clone()),
        bad_table(of_menu.into_iter().chain(["menu 12".to_owned()])),
    ] {
        assert_eq!(unread.keep(table), None);
    }
    // A rule about a whole table comes as a plain error.
    assert_eq!(unread.keep::<i32>(Err(bad("the pages"))), None);
    assert_eq!(
        unread.into_error().to_string(),
        "label 1\nmenu 4\nmenu 9\nmenu 12\nthe pages"
    );
}

/// The message shows the first 50 rows of all tables together, not of each,
/// and a row that is said once counts once.
#[test]
fn the_message_shows_fifty_rows_of_all_tables_together() {
    let rows = |table: &str, count: usize| -> Vec<String> {
        (1..=count).map(|row| format!("{table} {row}")).collect()
    };
    let message = |tables: [Vec<String>; 3]| {
        let mut unread = Unread::default();
        for table in tables {
            unread.keep(bad_table(table));
        }
        unread.into_error().to_string()
    };
    let text = message([rows("dish", 30), rows("day", 21), rows("day", 22)]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 51);
    assert_eq!(lines[29..31], ["dish 30", "day 1"]);
    assert_eq!(lines[49..], ["day 20", "and 2 more"]);

    let text = message([rows("dish", 30), rows("day", 20), rows("day", 20)]);
    assert_eq!(text.lines().count(), 50);
    assert!(text.ends_with("\nday 20"), "{text}");
}
