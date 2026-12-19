//! The `posts` migration (ADR 0009, ADR 0010 point 2, ADR 0018 §1; parity
//! POS-H03, POS-H11, POS-H13, SHR-14, POS-C10): the column set and its
//! defaults, every CHECK, the unique preview token, the references to authors
//! and accounts, and the links of `post_labels`, which go with their post or
//! label. Rows are written in SQL, so each test controls every column. Every
//! name is invented.
//!
//! The rollback is covered by `search_support`'s test, which migrates every
//! migration down and up again; the indexes and the comment on `publish_at`
//! are in the schema snapshot.

use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};

use crate::support::with_app;

/// The text in the first column of each row that `sql` returns.
async fn texts(db: &DatabaseConnection, sql: &str) -> Vec<String> {
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect(sql)
        .iter()
        .map(|row| row.try_get_by_index(0).expect("text"))
        .collect()
}

/// Runs `sql`, which PostgreSQL must accept.
async fn execute(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Runs `sql`, expects PostgreSQL to refuse it, and checks that the refusal
/// names `constraint`.
async fn assert_refused(db: &DatabaseConnection, sql: &str, constraint: &str) {
    let error = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("refused by {constraint}: {sql}"));
    assert!(
        error.to_string().contains(constraint),
        "expected {constraint}, got: {error}"
    );
}

/// `INSERT INTO posts` of one draft with a preview token of its own and
/// `column` set to `value`, a SQL expression.
fn draft_with(column: &str, value: &str) -> String {
    format!(
        "INSERT INTO posts (title, color, preview_token, {column}) \
         VALUES ('Próba', '#123456', gen_random_uuid()::text, {value})"
    )
}

/// Inserts the author 1 and the draft 1 with everything that a published
/// post needs.
async fn complete_draft(db: &DatabaseConnection) {
    execute(
        db,
        "INSERT INTO authors (id, name) VALUES (1, 'Próba szakkör'); \
         INSERT INTO posts (id, title, color, preview_token, author_id, date, index_image) \
         VALUES (1, 'Próba', '#123456', 'egy', 1, '2026-12-06 23:00+00', 'index/a.jpg')",
    )
    .await;
}

#[tokio::test]
async fn the_tables_have_exactly_the_planned_columns() {
    with_app(|_router, ctx| async move {
        let columns = |table: &str| {
            format!(
                "SELECT column_name || ' ' || data_type || ' ' || is_nullable \
                 FROM information_schema.columns WHERE table_name = '{table}' ORDER BY 1"
            )
        };
        assert_eq!(
            texts(&ctx.db, &columns("posts")).await,
            [
                "author_id bigint YES",
                "color text NO",
                "content text YES",
                "content_mac text YES",
                "content_policy text YES",
                "content_text text NO",
                "created_at timestamp with time zone NO",
                "created_by bigint YES",
                "date timestamp with time zone YES",
                "deleted_at timestamp with time zone YES",
                "deleted_by bigint YES",
                "description text YES",
                "featured boolean NO",
                "id bigint NO",
                "images jsonb NO",
                "index_image text YES",
                "preview_token text NO",
                "publish_at timestamp with time zone YES",
                "published boolean NO",
                "title text NO",
                "updated_at timestamp with time zone NO",
                "updated_by bigint YES",
            ]
        );
        assert_eq!(
            texts(&ctx.db, &columns("post_labels")).await,
            ["label_id bigint NO", "post_id bigint NO"]
        );
    })
    .await;
}

#[tokio::test]
async fn a_draft_needs_a_title_a_colour_and_a_preview_token_only() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // ADR 0009, primary-key rules 1 and 2: the importer inserts legacy
        // ids.
        execute(
            db,
            "INSERT INTO posts (id, title, color, preview_token) \
             VALUES (42, 'Próba', '#123456', 'egy')",
        )
        .await;
        // An unpublished post without a body, a date, an author or an image,
        // with an empty search text and an empty gallery, and without the
        // policy and the integrity tag of a body that the write service
        // stored (`models::content`).
        assert_eq!(
            texts(
                db,
                "SELECT jsonb_build_array(id, description, content, content_text, content_policy, \
                 content_mac, index_image, author_id, images, date, featured, published, \
                 publish_at)::text FROM posts",
            )
            .await,
            [r#"[42, null, null, "", null, null, null, null, [], null, false, false, null]"#]
        );
        for (columns, values, missing) in [
            ("color, preview_token", "'#123456', 'a'", "\"title\""),
            ("title, preview_token", "'Próba', 'b'", "\"color\""),
            ("title, color", "'Próba', '#123456'", "\"preview_token\""),
        ] {
            assert_refused(
                db,
                &format!("INSERT INTO posts ({columns}) VALUES ({values})"),
                missing,
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn the_colour_is_hash_and_six_hex_digits() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        complete_draft(db).await;
        for color in ["#1e88e5", "#1E88E5", "#000000"] {
            execute(db, &format!("UPDATE posts SET color = '{color}'")).await;
        }
        for color in [
            "1E88E5",
            "#1E88E",
            "#1E88E55",
            "#GGGGGG",
            "#1e88e5\n",
            "",
            "red",
        ] {
            assert_refused(
                db,
                &format!("UPDATE posts SET color = '{color}'"),
                "posts_color_format",
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn the_gallery_is_a_json_array() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for images in ["'[]'", r#"'["b.jpg", "a.jpg"]'"#] {
            execute(db, &draft_with("images", images)).await;
        }
        // The legacy gallery also came as an object; JSON null is no array
        // either.
        for images in [r#"'{"0": "a.jpg"}'"#, r#"'"a.jpg"'"#, "'null'", "'1'"] {
            assert_refused(db, &draft_with("images", images), "posts_images_array").await;
        }
        assert_refused(db, &draft_with("images", "NULL"), "\"images\"").await;
    })
    .await;
}

#[tokio::test]
async fn a_date_is_a_budapest_midnight() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for midnight in [
            // Winter (+01:00) and summer (+02:00).
            "'2026-01-14 23:00:00+00'",
            "'2026-07-14 22:00:00+00'",
            // The two days of 2026 on which the clocks change, later in the
            // night.
            "'2026-03-28 23:00:00+00'",
            "'2026-10-24 22:00:00+00'",
            // The same instant written with another offset.
            "'2026-01-15 12:45:00+13:45'",
            // Only drafts have no date.
            "NULL",
        ] {
            execute(db, &draft_with("date", midnight)).await;
        }
        for other in [
            // UTC midnights.
            "'2026-01-15 00:00:00+00'",
            "'2026-07-15 00:00:00+00'",
            // The winter offset in summer, and the summer offset in winter.
            "'2026-07-14 23:00:00+00'",
            "'2026-01-14 22:00:00+00'",
            "'2026-01-14 23:00:00.000001+00'",
            "'2026-01-14 22:59:59.999999+00'",
            "'2026-01-15 11:00:00+00'",
        ] {
            assert_refused(
                db,
                &draft_with("date", other),
                "posts_date_budapest_midnight",
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_published_post_has_an_author_a_date_and_an_index_image() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        complete_draft(db).await;
        for (column, constraint) in [
            ("author_id", "posts_published_has_author"),
            ("date", "posts_published_has_date"),
            ("index_image", "posts_published_has_index_image"),
        ] {
            // Neither publishing without it nor clearing it afterwards.
            assert_refused(
                db,
                &format!("UPDATE posts SET published = true, {column} = NULL"),
                constraint,
            )
            .await;
            execute(db, "UPDATE posts SET published = true").await;
            assert_refused(db, &format!("UPDATE posts SET {column} = NULL"), constraint).await;
            // The trash does not lift the rule, so a restore never meets a
            // published post without it.
            assert_refused(
                db,
                &format!(
                    "UPDATE posts SET deleted_at = TIMESTAMPTZ '2026-12-07 08:00:00+00', \
                     {column} = NULL"
                ),
                constraint,
            )
            .await;
            execute(db, "UPDATE posts SET published = false").await;
        }
        // A draft may lack all three, also a featured one.
        execute(
            db,
            "UPDATE posts SET featured = true, author_id = NULL, date = NULL, index_image = NULL",
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_preview_token_is_unique_also_among_trashed_posts() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        execute(
            db,
            "INSERT INTO posts (title, color, preview_token, deleted_at) \
             VALUES ('Próba', '#123456', 'Aa1', '2026-12-07 08:00:00+00')",
        )
        .await;
        let insert = |token: &str| {
            format!(
                "INSERT INTO posts (title, color, preview_token) \
                 VALUES ('Más', '#123456', '{token}')"
            )
        };
        assert_refused(db, &insert("Aa1"), "posts_preview_token_key").await;
        // Tokens are compared byte for byte.
        execute(db, &insert("aa1")).await;
    })
    .await;
}

#[tokio::test]
async fn a_post_keeps_its_author_and_its_accounts_from_being_deleted() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // SHR-14: the database refuses the delete; backend1 cleared the
        // author of the posts instead. A trashed post counts too.
        complete_draft(db).await;
        assert_refused(db, "DELETE FROM authors", "posts_author_id_fkey").await;
        execute(db, "UPDATE posts SET deleted_at = '2026-12-07 08:00:00+00'").await;
        assert_refused(db, "DELETE FROM authors", "posts_author_id_fkey").await;
        execute(db, "DELETE FROM posts; DELETE FROM authors").await;

        execute(
            db,
            "INSERT INTO users (pid, name, email) \
             VALUES (gen_random_uuid(), 'Próba', 'bejegyzes@example.test')",
        )
        .await;
        for column in ["created_by", "updated_by", "deleted_by"] {
            let constraint = format!("posts_{column}_fkey");
            execute(db, &draft_with(column, "(SELECT id FROM users)")).await;
            assert_refused(db, "DELETE FROM users", &constraint).await;
            execute(db, "DELETE FROM posts").await;
        }
        // An id that names no row is refused.
        for column in ["author_id", "created_by", "updated_by", "deleted_by"] {
            assert_refused(
                db,
                &draft_with(column, "-1"),
                &format!("posts_{column}_fkey"),
            )
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_label_link_exists_once_and_goes_with_its_post_or_label() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let links = "SELECT post_id || '-' || label_id FROM post_labels ORDER BY 1";
        execute(
            db,
            "INSERT INTO posts (id, title, color, preview_token) \
             VALUES (1, 'Egy', '#123456', 'egy'), (2, 'Kettő', '#123456', 'ketto'); \
             INSERT INTO labels (id, name, color) \
             VALUES (10, 'Hírek', '#123456'), (20, 'Sport', '#123456'); \
             INSERT INTO post_labels (post_id, label_id) \
             VALUES (1, 10), (1, 20), (2, 10), (2, 20)",
        )
        .await;
        let insert = |post: i64, label: i64| {
            format!("INSERT INTO post_labels (post_id, label_id) VALUES ({post}, {label})")
        };
        assert_refused(db, &insert(1, 10), "post_labels_pkey").await;
        assert_refused(db, &insert(3, 10), "post_labels_post_id_fkey").await;
        assert_refused(db, &insert(1, 30), "post_labels_label_id_fkey").await;

        // The trash leaves the links alone (ADR 0011 §3).
        execute(
            db,
            "UPDATE posts SET deleted_at = '2026-12-07 08:00:00+00' WHERE id = 1; \
             UPDATE labels SET deleted_at = '2026-12-07 08:00:00+00' WHERE id = 10",
        )
        .await;
        assert_eq!(texts(db, links).await, ["1-10", "1-20", "2-10", "2-20"]);
        // A permanent delete takes them along.
        execute(db, "DELETE FROM posts WHERE id = 1").await;
        assert_eq!(texts(db, links).await, ["2-10", "2-20"]);
        execute(db, "DELETE FROM labels WHERE id = 10").await;
        assert_eq!(texts(db, links).await, ["2-20"]);
    })
    .await;
}
