//! The posts step of the `import_mysql` task (data-migration.md §6.1), run as
//! Loco runs the task, from a legacy MySQL database with synthetic rows into
//! the test's own database: the imported posts with their revisions,
//! activity entry and sequence, the legacy shapes of public-api.md §17.2 (an
//! object gallery, a non-image entry, a draft's legacy token, a NULL token,
//! an upper-case `.JPG`), the exemptions of §4.3, V4 and V7, the rows that
//! the table's CHECKs and the kept rules refuse (a legacy token of another
//! form among them), a gallery that stops the run, and the legacy `type`
//! column, which the fingerprint refuses (§3.3, §9.2). The imported drafts
//! open through the public API with their preview tokens.
//!
//! Every name, token and file name is invented.

use std::{fs, path::Path};

use axum::http::StatusCode;
use backend3::{
    controllers::v1::posts::ROUTE,
    domain::{import_mysql::posts::DIGESTS, posts::PostRevision},
    models::{activity_log, posts, revisions},
};
use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, Run, run_reported, start, target_row_counts, with_source},
    legacy_rows::with_legacy_rows,
};
use crate::support::{assert_public_not_found, public_get, test_server, with_app_at};

/// A gallery file name: 32 lower-case hex digits of `digit` and `extension`.
fn file(digit: char, extension: &str) -> String {
    format!("{}.{extension}", digit.to_string().repeat(32))
}

/// A legacy preview token: 80 letters and digits, `seed` repeated.
fn legacy_token(seed: &str) -> String {
    seed.chars().cycle().take(80).collect()
}

/// An instant written as RFC 3339.
fn instant(text: &str) -> DateTime<Utc> {
    text.parse().expect("RFC 3339")
}

/// Writes the gallery files `gallery` into `storage_root/posts_images/` and
/// the index images `index` into `storage_root/posts_images/index/`.
fn write_images(storage_root: &Path, gallery: &[String], index: &[String]) {
    let folder = storage_root.join("posts_images");
    fs::create_dir_all(folder.join("index")).expect("posts_images/index");
    for name in gallery {
        fs::write(folder.join(name), b"an image").expect("a gallery file");
    }
    for name in index {
        fs::write(folder.join("index").join(name), b"an image").expect("an index image");
    }
}

/// Runs the task in `mode` with the images of [`write_images`].
async fn import(ctx: &AppContext, mode: &str, gallery: &[String], index: &[String]) -> Run {
    let paths = Paths::new();
    write_images(&paths.storage_root(), gallery, index);
    run_reported(ctx, mode, &paths).await
}

/// The legacy rows of the main test: the author 4 and four posts.
///
/// - 3: published and featured, with an object gallery whose keys sort
///   otherwise as text, an upper-case `.JPG` index image, a summer day and a
///   legacy token; its title keeps its spaces.
/// - 5: published, with an array gallery whose first entry is a PDF, a
///   winter day, a blank description and a legacy token.
/// - 8: a draft without an author, a date, an index image and a token, with
///   an empty gallery and a description over the admin's limit.
/// - 9: a draft with its author, a date, an index image and a legacy token,
///   whose preview link keeps working (public-api.md §17.2).
///
/// The dated posts were created after D1's cut-off, so their days are
/// imported as they are; `import_post_dates.rs` has D1 and D5. The
/// `AUTO_INCREMENT` is above every row: post 20 was deleted.
fn main_rows() -> String {
    let (a, b, c, d) = (
        file('a', "jpg"),
        file('b', "jpg"),
        file('c', "jpg"),
        file('d', "pdf"),
    );
    let long = "ű".repeat(1025);
    format!(
        "INSERT INTO posts_authors (id, name) VALUES (4, 'Próba Író'); \
         INSERT INTO posts_data (id, title, color, description, content, index_image, author_id, \
         images, date, created_at, updated_at, featured, published, previewToken) VALUES \
         (5, 'Téli hír', '#00aaFF', '  ', '<p>Szöveg</p>', 'index/{f}', 4, '[\"{d}\", \"{a}\"]', \
         '2023-01-15', '2023-01-14 09:00:00', '2023-01-16 10:30:00', 0, 1, '{t5}'), \
         (3, ' Ballagás  2019 ', '#A0b1C2', NULL, NULL, 'index/{e}', 4, \
         '{{\"10\": \"{c}\", \"2\": \"{b}\", \"0\": \"{a}\"}}', '2022-05-03', \
         '2022-05-03 08:15:00', '2022-05-04 09:00:30', 1, 1, '{t3}'), \
         (8, 'Vázlat', '#123456', '{long}', NULL, NULL, NULL, '[]', NULL, \
         '2021-02-01 12:00:00', '2021-02-01 12:00:00', 0, 0, NULL), \
         (9, 'Piszkozat', '#ABCDEF', 'Rövid leírás', NULL, 'index/{g}', 4, '[]', '2022-03-10', \
         '2022-03-09 10:00:00', '2022-03-09 11:00:00', 0, 0, '{t9}'); \
         ALTER TABLE posts_data AUTO_INCREMENT = 21;",
        e = file('e', "JPG"),
        f = file('f', "png"),
        g = file('7', "jpeg"),
        t3 = legacy_token("Ab3"),
        t5 = legacy_token("x9Z"),
        t9 = legacy_token("Dr4ft"),
    )
}

/// What every imported post shares: no audit user and no trash, its body
/// (only post 5 has one, which is at its fixed point; `import_post_bodies.rs`
/// has the others), and the one `import` revision, which holds the post's
/// state.
async fn assert_import_state(ctx: &AppContext, post: &posts::Model) {
    assert_eq!((post.created_by, post.updated_by), (None, None));
    assert_eq!((post.deleted_at, post.deleted_by), (None, None));
    let body = if post.id == 5 {
        (Some("<p>Szöveg</p>"), "Szöveg")
    } else {
        (None, "")
    };
    assert_eq!(
        (post.content.as_deref(), post.content_text.as_str()),
        body,
        "post {}",
        post.id
    );
    let history = revisions::Model::for_record(&ctx.db, "posts", post.id)
        .await
        .expect("revisions");
    assert_eq!(history.len(), 1, "post {}", post.id);
    assert_eq!(
        (history[0].reason.as_str(), history[0].schema_version),
        ("import", 2)
    );
    assert_eq!(
        history[0].read_snapshot::<PostRevision>(),
        Ok(post.revision_snapshot(&ctx.db).await.expect("the snapshot"))
    );
}

/// The values of the four posts of [`main_rows`] as `apply` imported them.
///
/// - `imported`: the posts, in id order.
fn assert_imported_values(imported: &[posts::Model]) {
    let [three, five, eight, nine] = imported else {
        panic!("four posts: {imported:?}");
    };
    // SHR-16: the object becomes the array of its values in the
    // numeric order of its keys; an array keeps its order, the PDF too.
    assert_eq!(
        three.images,
        json!([file('a', "jpg"), file('b', "jpg"), file('c', "jpg")])
    );
    assert_eq!(five.images, json!([file('d', "pdf"), file('a', "jpg")]));
    assert_eq!(eight.images, json!([]));
    // Verbatim: the title's spaces, the colour's case, the upper-case
    // extension, the author and the flags.
    assert_eq!(
        (three.title.as_str(), three.color.as_str()),
        (" Ballagás  2019 ", "#A0b1C2")
    );
    assert_eq!(
        three.index_image,
        Some(format!("index/{}", file('e', "JPG")))
    );
    assert_eq!(
        (three.author_id, three.featured, three.published),
        (Some(4), true, true)
    );
    // The day as its Budapest midnight, in summer and in winter.
    assert_eq!(
        three.date.map(|date| date.to_utc()),
        Some(instant("2022-05-02T22:00:00Z"))
    );
    assert_eq!(
        five.date.map(|date| date.to_utc()),
        Some(instant("2023-01-14T23:00:00Z"))
    );
    // Laravel's UTC DATETIMEs, unchanged.
    assert_eq!(
        (three.created_at.to_utc(), three.updated_at.to_utc()),
        (
            instant("2022-05-03T08:15:00Z"),
            instant("2022-05-04T09:00:30Z")
        )
    );
    // SHR-09: a blank description is stored as NULL.
    assert_eq!(five.description, None);
    // POS-H05: legacy tokens byte for byte, a draft's too, so its preview
    // link keeps working; the draft without one gets a new one of ADR 0018
    // §1.5.
    assert_eq!(three.preview_token, legacy_token("Ab3"));
    assert_eq!(five.preview_token, legacy_token("x9Z"));
    assert_eq!(nine.preview_token, legacy_token("Dr4ft"));
    assert_eq!(eight.preview_token.len(), posts::PREVIEW_TOKEN_CHARS);
    assert!(
        eight
            .preview_token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric()),
        "{}",
        eight.preview_token
    );
    assert_eq!(
        (eight.author_id, eight.date, eight.index_image.as_deref()),
        (None, None, None)
    );
    // A complete draft is imported as it is, with no exemption.
    assert_eq!(
        (
            nine.title.as_str(),
            nine.color.as_str(),
            nine.description.as_deref()
        ),
        ("Piszkozat", "#ABCDEF", Some("Rövid leírás"))
    );
    assert_eq!(
        (nine.author_id, nine.featured, nine.published),
        (Some(4), false, false)
    );
    assert_eq!(
        nine.date.map(|date| date.to_utc()),
        Some(instant("2022-03-09T23:00:00Z"))
    );
}

/// An exempted row as `summary.json` lists it.
fn exempted(row: &str, field: &str, exemption: &str, detail: &str) -> Value {
    json!({ "row": row, "field": field, "exemption": exemption, "detail": detail })
}

/// The `posts` part of the report of the `apply` run of [`main_rows`],
/// which the dry run's equals.
///
/// - `run`, `dry_run`: the two runs.
/// - `new_token`: the token that the draft without one got, which no
///   report shows.
fn assert_posts_report(run: &Run, dry_run: &Run, new_token: &str) {
    // Both runs report the same tables: the new token is left out of
    // the digests (data-migration.md §11.2).
    assert_eq!(run.summary["tables"], dry_run.summary["tables"]);
    let table = run.table("posts");
    assert_eq!(
        (
            &table["source_rows"],
            &table["rows"],
            &table["next_id"],
            &table["refused"]
        ),
        (&json!(4), &json!(4), &json!(21), &json!([]))
    );
    assert_eq!(
        table["exempted"],
        json!([
            exempted(
                "id 5",
                "images",
                "images_only",
                "entry 1 is no JPEG, PNG, GIF or WebP image"
            ),
            exempted(
                "id 8",
                "description",
                "length_limit",
                "1025 characters, over the limit of 1024"
            ),
            exempted(
                "id 8",
                "date",
                "date_required",
                "a draft without a date; its next save sets one"
            ),
            exempted(
                "id 8",
                "index_image",
                "index_image_required",
                "a draft without an index image; its next save sets one"
            ),
        ])
    );
    assert_eq!(
        table["checks"],
        json!({
            "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
            "V7": "passed",
        })
    );
    // Three index images and five gallery entries.
    assert_eq!(table["files"], json!({ "checked": 8, "missing": [] }));
    // The legacy token of draft 9 is compared with its legacy value; the digests
    // leave out draft 8's new token and the integrity tag (§11.2).
    let digests = table["digests"].as_array().expect("V4's columns");
    assert_eq!(digests.len(), DIGESTS.columns.len());
    for digest in digests {
        let of_the_run = match digest["column"].as_str().expect("a name") {
            // Draft 8's new token, and the tag of the one body, post 5's.
            "preview_token" | "content_mac" => 1,
            _ => 0,
        };
        assert_eq!(
            (&digest["rows"], &digest["generated"]),
            (&json!(4 - of_the_run), &json!(of_the_run)),
            "{digest}"
        );
        assert_eq!(digest["expected"], digest["found"], "{digest}");
        assert_eq!(digest["outcome"], "passed", "{digest}");
    }
    assert!(
        run.markdown.contains(
            "| posts | posts\\_data | 4 | 4 | 0 | 0 | 21 | passed | passed | passed | \
             passed | passed | - |\n"
        ),
        "{}",
        run.markdown
    );
    assert!(
        run.markdown
            .contains("| posts | id 5 | images | entry 1 is no JPEG, PNG, GIF or WebP image |"),
        "{}",
        run.markdown
    );
    // No report shows a token, a file name or a description.
    for text in [&run.summary.to_string(), &run.markdown, &run.sheet] {
        for value in [
            legacy_token("Ab3"),
            legacy_token("x9Z"),
            legacy_token("Dr4ft"),
            new_token.to_owned(),
            file('d', "pdf"),
            "űűű".to_owned(),
        ] {
            assert!(!text.contains(&value), "{value} in {text}");
        }
    }
}

/// The drafts of [`main_rows`] in preview, through the public API
/// (public-api.md §7.3, §17.2): the link that an editor shared before the
/// import still opens draft 9 by its legacy token, and draft 8, which has
/// neither an author nor a date, shows no author and today's day.
///
/// - `router`: the app's router.
/// - `imported`: the posts, in id order.
async fn assert_drafts_in_preview(router: axum::Router, imported: &[posts::Model]) {
    let server = test_server(router);
    for (post, token, date, author) in [
        (
            &imported[3],
            legacy_token("Dr4ft"),
            "2022-03-10",
            json!("Próba Író"),
        ),
        (
            &imported[2],
            imported[2].preview_token.clone(),
            "2026-10-31",
            Value::Null,
        ),
    ] {
        let path = ROUTE.replace("{id}", &post.id.to_string());
        let hidden = public_get(&server, &path).await;
        assert_public_not_found(&hidden, &path);
        let preview = public_get(&server, &format!("{path}?token={token}")).await;
        assert_eq!(preview.status_code(), StatusCode::OK, "{path}");
        let body: Value = preview.json();
        assert_eq!(body["title"], json!(post.title), "{path}");
        assert_eq!(body["date"], date, "{path}");
        assert_eq!(body["author"]["name"], author, "{path}");
    }
}

/// data-migration.md §6.1, §4.3, §10: a dry run and then `apply` import the
/// legacy shapes of [`main_rows`] with the gallery, date, token and
/// description rules, the exemptions, one `import` revision per post and one
/// activity entry, and pass V1 to V4 and V7; a second run is refused.
#[tokio::test]
async fn apply_imports_the_posts_with_their_galleries_dates_and_tokens() {
    let gallery = [
        file('a', "jpg"),
        file('b', "jpg"),
        file('c', "jpg"),
        file('d', "pdf"),
    ];
    let index = [file('e', "JPG"), file('f', "png"), file('7', "jpeg")];
    with_legacy_rows(&main_rows(), |url| async move {
        with_app_at(start(), |router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let dry_run = import(&ctx, "dry-run", &gallery, &index).await;
            assert_eq!(dry_run.error, None);
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "the dry run left a row in {table}");
            }
            let run = import(&ctx, "apply", &gallery, &index).await;
            assert_eq!(run.error, None);

            let imported = posts::Entity::find()
                .order_by_asc(posts::Column::Id)
                .all(&ctx.db)
                .await
                .expect("the posts");
            assert_eq!(
                imported.iter().map(|post| post.id).collect::<Vec<_>>(),
                [3, 5, 8, 9]
            );
            assert_imported_values(&imported);
            for post in &imported {
                assert_import_state(&ctx, post).await;
            }

            let entries = activity_log::Entity::find()
                .filter(activity_log::Column::EntityType.eq("posts"))
                .all(&ctx.db)
                .await
                .expect("entries");
            assert_eq!(entries.len(), 1, "one entry per table");
            let details = entries[0].details.as_ref().expect("details");
            assert_eq!(
                (&details["source_table"], &details["rows"]),
                (&json!("posts_data"), &json!(4))
            );

            assert_posts_report(&run, &dry_run, &imported[2].preview_token);
            assert_drafts_in_preview(router, &imported).await;

            let again = import(&ctx, "apply", &gallery, &index).await;
            let message = again.error.expect("a second run");
            assert!(
                message.starts_with("refusing to import: the target table `")
                    && message.contains("` already holds a row."),
                "{message}"
            );
        })
        .await;
    })
    .await;
}

/// data-migration.md §4.2, ADR 0047 §2: the published posts without an
/// author (D2), without a date and without an index image (D3) are refused
/// by the table's CHECKs, a colour off the pattern by the field rule, a
/// legacy token of another form than §6.1's by the legacy form rule, and an
/// author that does not exist by the foreign key. A dry run lists them all,
/// leaves them out of V4 and V7 and fails at its end; `apply` stops at the
/// first. No message or report shows the refused token.
#[tokio::test]
async fn posts_that_a_rule_of_the_target_refuses_are_collected_by_a_dry_run_and_stop_apply() {
    // The dated posts were created after D1's cut-off, so no defect
    // problem comes before the refusals. A legacy token of no form that
    // §6.1 knows: short, with hyphens.
    const BAD_TOKEN: &str = "Rovid-Token-92";
    let index = file('e', "jpg");
    let rows = format!(
        "INSERT INTO posts_authors (id, name) VALUES (4, 'Próba Író'); \
         INSERT INTO posts_data (id, title, color, index_image, author_id, images, date, \
         created_at, updated_at, featured, published, previewToken) VALUES \
         (2, 'Rendben', '#111111', 'index/{index}', 4, '[]', '2022-09-01', \
         '2022-09-01 08:00:00', '2022-09-01 08:00:00', 0, 1, '{t2}'), \
         (55, 'Szerző nélkül', '#111111', 'index/{index}', NULL, '[]', '2022-05-01', \
         '2022-05-01 08:00:00', '2022-05-01 08:00:00', 0, 1, '{t55}'), \
         (61, 'Dátum nélkül', '#111111', 'index/{index}', 4, '[]', NULL, \
         '2018-06-01 08:00:00', '2018-06-01 08:00:00', 0, 1, '{t61}'), \
         (70, 'Kép nélkül', '#111111', NULL, 4, '[\"{gone}\"]', '2022-07-01', \
         '2022-07-01 08:00:00', '2022-07-01 08:00:00', 0, 1, '{t70}'), \
         (90, 'Rossz szín', '#12345g', NULL, NULL, '[]', NULL, \
         '2018-08-01 08:00:00', '2018-08-01 08:00:00', 0, 0, NULL), \
         (91, 'Ismeretlen szerző', '#111111', NULL, 99, '[]', NULL, \
         '2018-09-01 08:00:00', '2018-09-01 08:00:00', 0, 0, '{t91}'), \
         (92, 'Rossz token', '#111111', NULL, 4, '[]', NULL, \
         '2018-10-01 08:00:00', '2018-10-01 08:00:00', 0, 0, '{BAD_TOKEN}');",
        t2 = legacy_token("a2"),
        t55 = legacy_token("b5"),
        t61 = legacy_token("c6"),
        t70 = legacy_token("d7"),
        t91 = legacy_token("e9"),
        gone = file('9', "jpg"),
    );
    with_legacy_rows(&rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let images = [index.clone()];
            let run = import(&ctx, "dry-run", &[], &images).await;
            let message = run
                .error
                .clone()
                .expect("a dry run with refused rows fails");
            assert!(
                message.starts_with("a rule of the target refuses 6 rows"),
                "{message}"
            );
            for refusal in [
                "\n- `posts` id 90 is refused by field rule: color",
                "\n- `posts` id 55 is refused by CHECK posts_published_has_author",
                "\n- `posts` id 61 is refused by CHECK posts_published_has_date",
                "\n- `posts` id 70 is refused by CHECK posts_published_has_index_image",
                "\n- `posts` id 91 is refused by FOREIGN KEY posts_author_id_fkey",
                "\n- `posts` id 92 is refused by legacy form rule: preview_token is not 80 ASCII \
                 letters and digits",
            ] {
                assert!(message.contains(refusal), "{refusal} in {message}");
            }
            let table = run.table("posts");
            assert_eq!(
                (&table["source_rows"], &table["rows"]),
                (&json!(7), &json!(1))
            );
            assert_eq!(
                table["checks"],
                json!({
                    "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed",
                    "V7": "passed",
                }),
                "the checks describe what the dry run wrote (ADR 0047 §2)"
            );
            // The gallery of the refused post 70 is not looked for, and the
            // digests cover the written post alone.
            assert_eq!(table["files"], json!({ "checked": 1, "missing": [] }));
            for digest in table["digests"].as_array().expect("V4's columns") {
                let covered = digest["rows"].as_u64().zip(digest["generated"].as_u64());
                assert_eq!(covered.map(|(rows, run)| rows + run), Some(1), "{digest}");
            }
            assert_eq!(
                table["row_digests"].as_object().map(serde_json::Map::len),
                Some(1)
            );
            for text in [&message, &run.summary.to_string(), &run.markdown] {
                assert!(!text.contains(BAD_TOKEN), "{text}");
            }
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "the dry run left a row in {table}");
            }

            let run = import(&ctx, "apply", &[], &images).await;
            let message = run.error.clone().expect("apply stops");
            assert!(
                message.starts_with(
                    "refusing to import: `posts` id 90 is refused by field rule: color"
                ),
                "{message}"
            );
            assert_eq!(run.table("posts")["checks"]["V4"], "not_run");
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{table}");
            }
        })
        .await;
    })
    .await;
}

/// data-migration.md §6.1: a gallery of a shape that no rule describes stops
/// both modes while the rows are decoded, before the first table is written.
/// Neither the error nor the report shows the entry.
#[tokio::test]
async fn a_gallery_of_another_shape_stops_both_modes_before_a_table_is_written() {
    let secret = "Titkos Kép.jpg";
    let rows = format!(
        "INSERT INTO posts_data (id, title, color, images, created_at, updated_at, featured, \
         published) VALUES \
         (4, 'Hír', '#111111', '{{\"0\": \"{a}\", \"1\": \"{secret}\"}}', \
         '2020-01-01 00:00:00', '2020-01-01 00:00:00', 0, 0), \
         (6, 'Másik', '#111111', '\"{a}\"', '2020-01-01 00:00:00', '2020-01-01 00:00:00', 0, 0);",
        a = file('a', "jpg"),
    );
    with_legacy_rows(&rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            for mode in ["dry-run", "apply"] {
                let run = import(&ctx, mode, &[], &[]).await;
                let message = run.error.clone().expect(mode);
                assert_eq!(
                    message,
                    "refusing to import: the legacy table `posts_data`, id 4, column `images`: \
                     entry 2 is no file name of the form <32 lower-case hex digits>.<letters and \
                     digits> (data-migration.md §6.1). The editors fix it in the current admin \
                     before the final dump, or, where the admin cannot repair the value, the \
                     importer needs a rule for it. Never edit the legacy database (ADR 0017 §4)",
                    "{mode}"
                );
                assert_eq!(run.summary["tables"], json!([]), "{mode}");
                for text in [&message, &run.summary.to_string(), &run.markdown] {
                    assert!(!text.contains("Titkos"), "{mode}: {text}");
                }
                for (table, rows) in target_row_counts(&ctx.db).await {
                    assert_eq!(rows, 0, "{mode}: {table}");
                }
            }
        })
        .await;
    })
    .await;
}

/// data-migration.md §4.1: a post written after `snapshot_at` means the dump
/// is not the snapshot the run names, and the run is refused.
#[tokio::test]
async fn a_post_written_after_snapshot_at_refuses_the_run() {
    let rows = "INSERT INTO posts_data (id, title, color, images, created_at, updated_at, \
                featured, published) VALUES (4, 'Hír', '#111111', '[]', '2026-10-01 00:00:00', \
                '2026-10-23 17:01:03', 0, 0);";
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            let run = import(&ctx, "dry-run", &[], &[]).await;
            let message = run.error.expect("refused");
            assert!(
                message.starts_with(
                    "refusing to import: snapshot_at is 2026-10-23T17:01:02Z, earlier than the \
                     latest timestamp in the source, `posts_data`.`updated_at` at \
                     2026-10-23T17:01:03Z (data-migration.md §4.1)."
                ),
                "{message}"
            );
            assert_eq!(run.summary["tables"], json!([]));
        })
        .await;
    })
    .await;
}

/// data-migration.md §3.3, §9.2: backend1's `posts_data.type` was dropped by
/// hand between October 2020 and July 2021, and the expected DDL has no such
/// column. A dump that still has it is not the dump the import was written
/// for: the fingerprint refuses it before a row is read, naming the column,
/// so its values are never imported.
#[tokio::test]
async fn a_legacy_type_column_is_refused_by_the_fingerprint() {
    let rows = "ALTER TABLE posts_data ADD COLUMN `type` smallint unsigned NULL; \
                INSERT INTO posts_data (id, title, color, images, created_at, updated_at, \
                featured, published, `type`) VALUES (4, 'Hír', '#111111', '[]', \
                '2020-01-01 00:00:00', '2020-01-01 00:00:00', 0, 0, 2);";
    with_legacy_rows(rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let ctx = with_source(&ctx, &url);
            for mode in ["dry-run", "apply"] {
                let run = import(&ctx, mode, &[], &[]).await;
                let message = run.error.clone().expect(mode);
                assert!(
                    message.starts_with(
                        "refusing to import: the source schema differs from the expected legacy \
                         DDL (data-migration.md §3.3) in 1 place: "
                    ),
                    "{mode}: {message}"
                );
                assert!(
                    message.contains(
                        "`posts_data`.`type` (smallint unsigned) is not in the expected DDL"
                    ),
                    "{mode}: {message}"
                );
                assert_eq!(run.summary["tables"], json!([]), "{mode}");
                assert_eq!(run.summary["source"], Value::Null, "{mode}");
            }
        })
        .await;
    })
    .await;
}
