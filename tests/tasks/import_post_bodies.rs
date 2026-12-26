//! The bodies and the labels of the posts, as the `import_mysql` task
//! imports them (data-migration.md §6.1, §6.3, §7, parity POS-C06 and
//! POS-C07), run as Loco runs the task from synthetic legacy rows into the
//! test's own database.
//!
//! - A dry run and `apply` over a body whose letters are HTML entities, a
//!   NULL body (D4), an empty body, which is not NULL, a body at its fixed
//!   point, one with a dead-host link, one with images without alternative
//!   text, one with an accepted unplanned removal (N7), and a pair of links
//!   that D8 makes equal: the stored columns with their integrity tag, the
//!   revisions, the links, the report, the two lists of the sign-off sheet,
//!   the bodies as the admin reads them, and `content_normalize`, which has
//!   nothing left to do (V13).
//! - An unplanned removal without an entry and a body that the normaliser
//!   refuses: a dry run lists both with the rules and goes on, `apply` stops
//!   at each, and neither writes anything.
//! - A title with an HTML tag, which is refused without being shown.
//! - The public search over what was imported (ADR 0020, "What must be true
//!   in code and tests"; public-api.md §7.2, §17.2): a body whose letters are
//!   HTML entities is found by its words, markup is not, and no imported
//!   title holds a tag.
//! - The public label routes over the labels that D8 merges (public-api.md
//!   §7.5, §17.2): the kept label has every post once, and the merged id is a
//!   missing label.
//!
//! Every name, title and body is invented.

use std::{collections::BTreeMap, fmt::Write as _, fs};

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::{
    controllers::{
        admin::content_sanitising,
        v1::{
            labels::{POSTS_ROUTE as LABEL_POSTS_ROUTE, ROUTE as LABEL_ROUTE},
            posts::SEARCH_ROUTE,
        },
    },
    domain::{
        content_normalize::{self, Mode, NormalizeOptions},
        posts::PostRevision,
        rich_text::{
            POLICY_VERSION, html_to_search_text,
            integrity::{Verdict, verify},
        },
    },
    models::{post_labels, posts, revisions},
    settings::Settings,
    tasks::content_normalize::normalize,
};
use loco_rs::app::AppContext;
use sea_orm::{EntityTrait, QueryOrder};
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, Run, run_reported, start, target_row_counts, with_source},
    legacy_rows::with_legacy_rows,
};
use crate::{
    requests::admin_posts_write::writer,
    support::{
        ScratchDir, assert_public_not_found, public_get, trash::call, with_app_at, with_server_at,
    },
};

/// The index image of every published post.
pub(super) const INDEX_IMAGE: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee.jpg";

/// A body as the legacy editor stored it: letters and a space as entities.
const ENTITIES: &str = "<p>K&ouml;nyvt&aacute;ri&nbsp;h&iacute;rek &amp; <b>r&oacute;ka</b></p>";

/// What is stored for [`ENTITIES`]: the letters, the no-break space as the
/// serialiser writes it, and `<strong>`.
const DECODED: &str = "<p>Könyvtári&nbsp;hírek &amp; <strong>róka</strong></p>";

/// A body at its fixed point.
const FIXED: &str = "<p>Kész <strong>szöveg</strong></p>";

/// A link into the old administration, which N6 has no new address for.
pub(super) const DEAD_HOST: &str = r#"<p><a href="https://backend.verseghy-gimnazium.net/admin" target="_blank" rel="noopener noreferrer">Belépés</a></p>"#;

/// Three images: without `alt`, with one, and with a blank one.
const IMAGES: &str = r#"<p><img src="/storage/uploads/a.jpg"></p><p><img src="/storage/uploads/b.jpg" alt="Kép"></p><p><img src="/storage/uploads/c.jpg" alt=" "></p>"#;

/// What is stored for [`IMAGES`]: N5b gives each its locked style.
const SHAPED_IMAGES: &str = concat!(
    r#"<p><img src="/storage/uploads/a.jpg" style="display: block; height: auto; margin: 0 auto; max-width: 100%"></p>"#,
    r#"<p><img src="/storage/uploads/b.jpg" alt="Kép" style="display: block; height: auto; margin: 0 auto; max-width: 100%"></p>"#,
    r#"<p><img src="/storage/uploads/c.jpg" alt=" " style="display: block; height: auto; margin: 0 auto; max-width: 100%"></p>"#,
);

/// A `div`, which the sanitiser unwraps and no normaliser step plans.
const UNPLANNED: &str = r#"<div class="doboz"><p>Doboz</p></div>"#;

/// A legacy post: its id, whether it is published, its title and its body.
pub(super) type Row<'a> = (u32, bool, &'a str, Option<&'a str>);

/// The SQL of the author 4 and of `posts`. No body or title may hold an
/// apostrophe or a backslash.
pub(super) fn posts_sql(posts: &[Row<'_>]) -> String {
    let mut sql = "INSERT INTO posts_authors (id, name) VALUES (4, 'Próba Író'); ".to_owned();
    for (id, published, title, content) in posts {
        let content = content.map_or("NULL".to_owned(), |body| format!("'{body}'"));
        let (published, image) = (u8::from(*published), format!("index/{INDEX_IMAGE}"));
        // Writing into a `String` cannot fail.
        let _ = write!(
            sql,
            "INSERT INTO posts_data (id, title, color, content, index_image, author_id, images, \
             date, created_at, updated_at, featured, published) VALUES \
             ({id}, '{title}', '#111111', {content}, '{image}', 4, '[]', '2023-01-15', \
             '2023-01-15 09:00:00', '2023-01-15 09:00:00', 0, {published}); "
        );
    }
    sql
}

/// Runs the task in `mode` over the source `url` with `resolutions` as the
/// resolution file and the index image below `storage_root`.
async fn import(ctx: &AppContext, url: &str, mode: &str, resolutions: &str) -> Run {
    let paths = Paths::new();
    fs::write(paths.resolutions(), format!("version = 1\n{resolutions}")).expect("resolutions");
    let index = paths.storage_root().join("posts_images").join("index");
    fs::create_dir_all(&index).expect("posts_images/index");
    fs::write(index.join(INDEX_IMAGE), b"an image").expect("the index image");
    run_reported(&with_source(ctx, url), mode, &paths).await
}

/// The signed `N7-accept` entry of post `id` with the source body `body`.
fn accept(id: u32, body: &str) -> String {
    format!(
        "[[N7-accept]]\npost_id = {id}\nexpect_content_sha256 = \"{}\"\n",
        content_normalize::sha256_hex(body)
    )
}

/// Asserts that no run left a row in the target.
pub(super) async fn assert_nothing_written(ctx: &AppContext, case: &str) {
    for (table, rows) in target_row_counts(&ctx.db).await {
        assert_eq!(rows, 0, "{case}: {table}");
    }
}

/// The part of `summary.json` about the posts' bodies, which comes before
/// the pages' part.
fn bodies(run: &Run) -> &Value {
    let part = &run.summary["bodies"][0];
    assert_eq!(part["table"], "posts");
    part
}

/// The rows of [`legacy_rows`]: posts 5 (entities), 6 (a draft without a
/// body), 7 (at the fixed point), 8 (the dead host), 9 (a draft with
/// images), 10 (an unplanned removal) and 11 (an empty body, which is a body
/// and not a NULL); the labels 1 and 2 with names that are equal in the
/// legacy collation, and 3. Post 5 has all three labels, so its links with 1
/// and 2 become one; post 6 has label 2 alone.
fn legacy_rows() -> String {
    let posts = posts_sql(&[
        (5, true, "Betűk", Some(ENTITIES)),
        (6, false, "Üres", None),
        (7, true, "Kész", Some(FIXED)),
        (8, true, "Régi cím", Some(DEAD_HOST)),
        (9, false, "Képek", Some(IMAGES)),
        (10, true, "Doboz", Some(UNPLANNED)),
        (11, true, "Szöveg nélkül", Some("")),
    ]);
    format!(
        "{posts} INSERT INTO posts_labels (id, name, color) VALUES (1, 'Hírek', '#111111'), \
         (2, 'hirek', '#222222'), (3, 'Sport', '#333333'); \
         INSERT INTO posts_pivot_labels_data (labels_id, posts_id) VALUES \
         (1, 5), (2, 5), (3, 5), (2, 6), (3, 7);"
    )
}

/// The committed body, search text and policy of every post, by id.
async fn stored(ctx: &AppContext) -> BTreeMap<i64, posts::Model> {
    posts::Entity::find()
        .all(&ctx.db)
        .await
        .expect("the posts")
        .into_iter()
        .map(|post| (post.id, post))
        .collect()
}

/// Asserts the revisions of `post`: `import_original` with the legacy body
/// `original` and then `import`, or `import` alone when the import changed
/// nothing. The last one holds the post as it is stored, its labels
/// included.
async fn assert_revisions(ctx: &AppContext, post: &posts::Model, original: Option<&str>) {
    let mut history = revisions::Model::for_record(&ctx.db, "posts", post.id)
        .await
        .expect("revisions");
    history.sort_by_key(|revision| revision.revision_no);
    let reasons: Vec<(i32, &str)> = history
        .iter()
        .map(|revision| (revision.revision_no, revision.reason.as_str()))
        .collect();
    let current = post.revision_snapshot(&ctx.db).await.expect("the snapshot");
    let snapshots: Vec<PostRevision> = history
        .iter()
        .map(|revision| revision.read_snapshot().expect("a post snapshot"))
        .collect();
    match original {
        None => {
            assert_eq!(reasons, [(1, "import")], "post {}", post.id);
            assert_eq!(snapshots, [current], "post {}", post.id);
        }
        Some(original) => {
            assert_eq!(
                reasons,
                [(1, "import_original"), (2, "import")],
                "post {}",
                post.id
            );
            let before = PostRevision {
                content: Some(original.to_owned()),
                ..current.clone()
            };
            assert_eq!(snapshots, [before, current], "post {}", post.id);
        }
    }
}

/// Asserts the stored bodies, their search text, policy and integrity tag,
/// and the revisions, after `apply` over [`legacy_rows`].
async fn assert_bodies(ctx: &AppContext) {
    let sanitising = content_sanitising(ctx).expect("App::after_context stores it");
    let ring = sanitising.integrity();
    let posts = stored(ctx).await;
    for (id, content, text, original) in [
        (5, Some(DECODED), "Könyvtári hírek & róka", Some(ENTITIES)),
        (6, None, "", None),
        (7, Some(FIXED), "Kész szöveg", None),
        (8, Some(DEAD_HOST), "Belépés", None),
        (9, Some(SHAPED_IMAGES), "", Some(IMAGES)),
        (10, Some("<p>Doboz</p>"), "Doboz", Some(UNPLANNED)),
        // Not NULL: an empty body has its policy and tag like any other.
        (11, Some(""), "", None),
    ] {
        let post = &posts[&id];
        assert_eq!(post.content.as_deref(), content, "post {id}");
        assert_eq!(post.content_text, text, "post {id}");
        assert_eq!(
            post.content_policy.as_deref(),
            content.map(|_| POLICY_VERSION),
            "post {id}"
        );
        assert_eq!(post.content_mac.is_some(), content.is_some(), "post {id}");
        if content.is_some() {
            assert_eq!(
                verify(&post.stored_body(), ring),
                Verdict::Current,
                "post {id}"
            );
        }
        assert_revisions(ctx, post, original).await;
    }
}

/// data-migration.md §6.1, §6.3, §7: the dry run passes and writes nothing;
/// `apply` stores every body at its fixed point, tagged, and keeps the
/// original of each one it changed. The admin reads the stored bytes, and
/// `content_normalize` has nothing to do (V13).
#[tokio::test]
async fn apply_imports_the_bodies_at_their_fixed_point_and_the_labels_after_d8() {
    let resolutions = format!(
        "[[label_duplicate]]\nexpect_ids = [1, 2]\nkeep = 1\n{}",
        accept(10, UNPLANNED)
    );
    with_legacy_rows(&legacy_rows(), |url| async move {
        with_server_at(start(), |server, ctx, _clock| async move {
            let dry_run = import(&ctx, &url, "dry-run", &resolutions).await;
            assert_eq!(dry_run.error, None);
            assert_nothing_written(&ctx, "the dry run").await;
            let run = import(&ctx, &url, "apply", &resolutions).await;
            assert_eq!(run.error, None);
            for part in ["tables", "defects", "bodies"] {
                assert_eq!(run.summary[part], dry_run.summary[part], "{part}");
            }
            assert_eq!(run.sheet, dry_run.sheet);

            assert_bodies(&ctx).await;
            let links: Vec<(i64, i64)> = post_labels::Entity::find()
                .order_by_asc(post_labels::Column::PostId)
                .order_by_asc(post_labels::Column::LabelId)
                .all(&ctx.db)
                .await
                .expect("the links")
                .into_iter()
                .map(|link| (link.post_id, link.label_id))
                .collect();
            assert_eq!(links, [(5, 1), (5, 3), (6, 1), (7, 3)]);
            assert_links_table(&run);
            assert_bodies_report(&run);
            assert_sheet_lists(&run.sheet);

            // The admin reads the stored bytes, and `null` for the NULL body.
            let user = writer(&ctx).await;
            for (id, post) in stored(&ctx).await {
                let path = format!("/api/admin/posts/{id}/content");
                let response = call(&server, &ctx, Method::GET, &path, Some(&user)).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{path}");
                assert_eq!(
                    response.json::<Value>(),
                    json!({ "content": post.content }),
                    "{path}"
                );
            }
            Box::pin(assert_content_normalize_finds_nothing(&ctx, 6, 0)).await;
        })
        .await;
    })
    .await;
}

/// Asserts the report of `post_labels`: the five legacy pairs became four,
/// and the pair that D8 made equal is a documented drop of V1.
fn assert_links_table(run: &Run) {
    assert_eq!(
        run.table_without_digests("post_labels"),
        json!({
            "table": "post_labels", "source_table": "posts_pivot_labels_data", "source_rows": 5,
            "rows": 4, "dropped": [], "dropped_rows": 1, "merged": [], "refused": [],
            "exempted": [], "next_id": null,
            "checks": { "V1": "passed", "V4": "passed" }, "files": null,
        })
    );
}

/// Asserts what the report of [`legacy_rows`] says about the bodies: the
/// counts, N7's accepted body, each body's findings, D4's draft, which does
/// not include the post with the empty body, and the exemption of the images.
fn assert_bodies_report(run: &Run) {
    let part = bodies(run);
    for (count, expected) in [
        ("without_body", 1),
        ("unchanged", 3),
        ("changed", 3),
        ("refused", 0),
    ] {
        assert_eq!(part[count], expected, "{count}: {part}");
    }
    assert_eq!(part["table"], "posts");
    assert_eq!(part["n7"]["accepted"], json!([10]));
    assert_eq!(part["n7"]["unused_entries"], json!([]));
    assert_eq!(part["n7"]["refusals"], json!([]));
    let rows: BTreeMap<u64, &Value> = part["rows"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|row| (row["id"].as_u64().expect("an id"), row))
        .collect();
    assert_eq!(rows.keys().copied().collect::<Vec<_>>(), [5, 8, 9, 10]);
    assert_eq!(rows[&5]["rules"], json!({ "b_to_strong": 1 }));
    assert_eq!(rows[&8]["dead_host"][0]["place"], "a[href]");
    assert_eq!(rows[&8]["dead_host"][0]["count"], 1);
    assert_eq!(
        rows[&9]["images_without_alt"],
        json!([
            { "position": 1, "src": "/storage/uploads/a.jpg", "alt": "missing" },
            { "position": 3, "src": "/storage/uploads/c.jpg", "alt": "blank" },
        ])
    );
    assert_eq!(
        rows[&10]["unplanned"],
        json!({ "element_unwrapped div": 1 })
    );

    let d4: Vec<&Value> = run.summary["defects"]["records"]
        .as_array()
        .expect("a list")
        .iter()
        .filter(|record| record["defect"] == "D4")
        .collect();
    // A draft has no public page.
    assert_eq!(
        d4,
        [&json!({
            "defect": "D4", "subject": "post 6", "outcome": "unchanged", "rows": [6],
            "paths": [], "entry": null, "expected": null, "found": "none", "proposed": null,
        })]
    );
    assert_eq!(
        run.table("posts")["exempted"],
        json!([{
            "row": "id 9", "field": "content", "exemption": "image_alt_required",
            "detail": "2 images without alternative text; the next save that changes the body asks for it",
        }])
    );
}

/// Asserts the two lists of the sign-off sheet, which name the posts by id,
/// a published one with its page, and no address or text of a body. The
/// source has no page, so the pages' tables are empty.
fn assert_sheet_lists(sheet: &str) {
    for list in [
        "\n## Hivatkozások a megszűnt backend.verseghy-gimnazium.net címre\n",
        "\n### Bejegyzések\n\n| Azonosító | Megnyitás az élő honlapon | Előfordulások száma |\n\
         |---|---|---|\n| 8 | /posts/8 | 1 |\n\n### Oldalak\n\nAz import nem talált ilyen \
         oldalt.\n\n",
        "\n## Képek alternatív szöveg nélkül\n",
        "\n### Bejegyzések\n\n| Azonosító | Megnyitás az élő honlapon | Képek sorszáma |\n\
         |---|---|---|\n| 9 | - | 1, 3 |\n\n### Oldalak\n\n",
    ] {
        assert!(sheet.contains(list), "{list} in {sheet}");
    }
    for private in ["Belépés", "/admin", "uploads", "Doboz", "Betűk"] {
        assert!(!sheet.contains(private), "{private} in {sheet}");
    }
}

/// V13 (data-migration.md §10): a dry run of `content_normalize` after the
/// import leaves every body as it is.
///
/// - `ctx`: the context after an `apply`.
/// - `posts`, `pages`: how many bodies each table holds.
pub(super) async fn assert_content_normalize_finds_nothing(
    ctx: &AppContext,
    posts: usize,
    pages: usize,
) {
    let report = ScratchDir::new("import-then-normalize");
    let options = NormalizeOptions {
        mode: Mode::DryRun,
        report: report.path().to_path_buf(),
    };
    let settings = Settings::from_section(ctx.config.settings.as_ref()).expect("settings");
    let sanitising = content_sanitising(ctx).expect("App::after_context stores it");
    normalize(
        &ctx.db,
        &sanitising,
        &options,
        start(),
        &settings.media.root,
        &mut Vec::new(),
    )
    .await
    .expect("nothing is refused");
    let text = fs::read_to_string(report.path().join(content_normalize::SUMMARY_FILE))
        .expect("the summary");
    let summary: Value = serde_json::from_str(&text).expect("JSON");
    for (table, bodies) in [("posts", posts), ("pages", pages)] {
        assert_eq!(
            summary["totals"][table],
            json!({ "read": bodies, "left": bodies, "retag": 0, "rewrite": 0, "refused": 0, "skipped": 0 }),
            "{table}"
        );
    }
}

/// data-migration.md §4.2, §7.1, §8.2, ADR 0047 §2: an unplanned removal
/// without an entry and a body with more attributes on one tag than the
/// sanitiser reads. The dry run lists both, leaves the refused post out with
/// its link, and fails at its end. `apply` stops at N7 before `posts` is
/// written, and at the refused body once the removal is accepted.
#[tokio::test]
async fn unplanned_removals_and_refused_bodies_are_listed_by_a_dry_run_and_stop_apply() {
    let mut attributes = String::new();
    for number in 0..300 {
        let _ = write!(attributes, r#" data-a{number}="Titkos""#);
    }
    let refused = format!("<p{attributes}>Sok</p>");
    let rows = format!(
        "{} INSERT INTO posts_labels (id, name, color) VALUES (3, 'Sport', '#333333'); \
         INSERT INTO posts_pivot_labels_data (labels_id, posts_id) VALUES (3, 7), (3, 12);",
        posts_sql(&[
            (7, true, "Kész", Some(FIXED)),
            (11, false, "Doboz", Some(UNPLANNED)),
            (12, true, "Sok", Some(&refused)),
        ])
    );
    with_legacy_rows(&rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let run = import(&ctx, &url, "dry-run", "").await;
            let message = run.error.clone().expect("the dry run fails at its end");
            assert!(message.contains("N7 post 11"), "{message}");
            assert!(
                message.contains("\n- `posts` id 12 is refused by body rule: "),
                "{message}"
            );
            assert!(
                message.contains(
                    "\n- `post_labels` labels_id 3, posts_id 12 is refused by FOREIGN KEY \
                     post_labels_post_id_fkey"
                ),
                "{message}"
            );
            let part = bodies(&run);
            assert_eq!((&part["changed"], &part["refused"]), (&json!(1), &json!(1)));
            let refusals = part["n7"]["refusals"].as_array().expect("a list");
            assert_eq!(refusals.len(), 1, "{refusals:?}");
            let named = refusals[0].as_str().expect("a message");
            assert!(
                named.starts_with("N7, post 11: ") && named.contains("element_unwrapped div ×1"),
                "{named}"
            );
            assert_eq!(part["rows"][1]["id"], 12);
            assert_eq!(
                part["rows"][1]["refusal"]["reason"], "content_too_large",
                "{part}"
            );
            let table = run.table("posts");
            assert_eq!(
                (&table["source_rows"], &table["rows"]),
                (&json!(3), &json!(2))
            );
            // V5 says which of the two it judged only in part and which it did
            // not see, and has no failure of its own.
            let checked = &run.summary["body_checks"][0];
            assert_eq!(
                (&checked["not_judged"], &checked["not_stored"]),
                (&json!([11]), &json!([12]))
            );
            assert_eq!(checked["failures"], json!([]));
            // Which body and which rule, never its text.
            for text in [
                &message,
                &run.summary.to_string(),
                &run.markdown,
                &run.sheet,
            ] {
                assert!(!text.contains("Titkos"), "{text}");
            }
            assert_nothing_written(&ctx, "the dry run").await;

            let stopped = import(&ctx, &url, "apply", "").await;
            let message = stopped.error.clone().expect("apply stops");
            assert!(
                message.starts_with(
                    "refusing to import: N7, post 11: the sanitiser removed what no normaliser \
                     step planned: "
                ),
                "{message}"
            );
            assert_eq!(stopped.table("posts"), Value::Null);
            assert_eq!(bodies(&stopped)["n7"], Value::Null);
            assert_nothing_written(&ctx, "apply at N7").await;

            let entry = accept(11, UNPLANNED);
            let stopped = import(&ctx, &url, "apply", &entry).await;
            let message = stopped.error.clone().expect("apply stops");
            assert!(
                message.starts_with("refusing to import: `posts` id 12 is refused by body rule: "),
                "{message}"
            );
            assert_eq!(bodies(&stopped)["n7"]["accepted"], json!([11]));
            assert_nothing_written(&ctx, "apply at the refused body").await;
        })
        .await;
    })
    .await;
}

/// data-migration.md §6.1: no title may hold an HTML tag, because the sites
/// show a title as text. A dry run lists the post, `apply` stops at it, and
/// nothing shows the title.
#[tokio::test]
async fn a_title_with_an_html_tag_is_refused_in_both_modes() {
    let rows = posts_sql(&[
        (7, true, "3 < 5 és 7 > 4", Some(FIXED)),
        (8, true, "Titkos <b>hír</b>", Some(FIXED)),
    ]);
    with_legacy_rows(&rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let refusal = "`posts` id 8 is refused by legacy form rule: title is not plain text \
                           without an HTML tag";
            for mode in ["dry-run", "apply"] {
                let run = import(&ctx, &url, mode, "").await;
                let message = run.error.clone().expect(mode);
                assert!(message.contains(refusal), "{mode}: {message}");
                for text in [
                    &message,
                    &run.summary.to_string(),
                    &run.markdown,
                    &run.sheet,
                ] {
                    assert!(!text.contains("Titkos"), "{mode}: {text}");
                }
                assert_nothing_written(&ctx, mode).await;
            }
        })
        .await;
    })
    .await;
}

/// The ids of the posts that the public search finds for the encoded term
/// `q`, the newest first.
async fn searched(server: &TestServer, q: &str) -> Vec<i64> {
    let response = public_get(server, &format!("{SEARCH_ROUTE}?q={q}")).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{q}");
    let page: Value = response.json();
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_i64().expect("an id"))
        .collect()
}

/// ADR 0020: the old admin stored most accented letters of a body as HTML
/// entities, which no search over the stored HTML could match. After the
/// import, the search finds them by the words that a reader sees.
#[tokio::test]
async fn an_imported_body_with_html_entities_is_found_by_the_public_search() {
    // The first body is public-api.md §17.2's; in the second, inline markup
    // splits a word and a phrase. All posts have one date, so the higher id
    // comes first.
    let rows = posts_sql(&[
        (
            5,
            true,
            "Verseny",
            Some("<p>Eredm&eacute;nyek &ouml;sszes&iacute;t&eacute;se: ő és ű</p>"),
        ),
        (
            6,
            true,
            "Meghívó",
            Some("<p><b>&Uuml;n</b>nepi <strong>eredm&eacute;ny</strong>hirdet&eacute;s</p>"),
        ),
        (7, true, "3 < 5 és 7 > 4", Some(IMAGES)),
        (8, false, "Vázlat", Some("<p>Eredm&eacute;nyek</p>")),
    ]);
    with_legacy_rows(&rows, |url| async move {
        with_server_at(start(), |server, ctx, _clock| async move {
            let run = import(&ctx, &url, "apply", "").await;
            assert_eq!(run.error, None);
            for (q, ids) in [
                // The two terms of §17.2, without and with the accents.
                ("eredmenyek", &[5][..]),
                ("%C3%B6sszes%C3%ADt%C3%A9s", &[5]),
                // Across the markup, on both published posts; post 8 is a
                // draft.
                ("EREDM%C3%89NY", &[6, 5]),
                ("unnepi+eredmenyhirdetes", &[6]),
                // A letter that was never an entity.
                ("%C5%91+%C3%A9s+%C5%B1", &[5]),
                // Markup, and what only an attribute holds, is no text.
                ("eacute", &[]),
                ("strong", &[]),
                ("storage", &[]),
                ("K%C3%A9p", &[]),
                // A title is searched as it was imported, a text.
                ("3+%3C+5", &[7]),
            ] {
                assert_eq!(searched(&server, q).await, ids, "{q}");
            }
            // The search reads the titles as text, so none may hold a tag
            // (ADR 0020, "Context"): each is its own text.
            let titles: Vec<String> = stored(&ctx)
                .await
                .into_values()
                .map(|post| post.title)
                .collect();
            assert_eq!(titles, ["Verseny", "Meghívó", "3 < 5 és 7 > 4", "Vázlat"]);
            for title in &titles {
                assert_eq!(&html_to_search_text(title), title);
            }
            // A visitor gets the body decoded, as the search reads it.
            let post: Value = public_get(&server, "/api/v1/posts/5").await.json();
            assert_eq!(post["content"], "<p>Eredmények összesítése: ő és ű</p>");
        })
        .await;
    })
    .await;
}

/// The maintainer's answer on the links to the labels that D8 merges away
/// (research: DECISIONS R9 (D13); data-migration.md §13 item 6): `404`, as for
/// a label that never existed. The merge is in the run's report only, so the
/// API could not name the kept label if it wanted to.
#[tokio::test]
async fn a_merged_label_is_a_404_and_the_kept_one_has_its_posts() {
    // §17.2: two labels whose names differ only in case, on different posts,
    // and here also both on one. All posts have one date, so the higher id
    // comes first; post 8 is a draft.
    let posts = posts_sql(&[
        (5, true, "Mindkettő", None),
        (6, true, "Az egyik", None),
        (7, true, "A másik", None),
        (8, false, "Vázlat", None),
    ]);
    let rows = format!(
        "{posts} INSERT INTO posts_labels (id, name, color) VALUES (1, 'Hírek', '#111111'), \
         (2, 'HÍREK', '#222222'), (3, 'Sport', '#333333'); \
         INSERT INTO posts_pivot_labels_data (labels_id, posts_id) VALUES \
         (1, 5), (2, 5), (3, 5), (1, 6), (2, 7), (2, 8);"
    );
    with_legacy_rows(&rows, |url| async move {
        with_server_at(start(), |server, ctx, _clock| async move {
            let entry = "[[label_duplicate]]\nexpect_ids = [1, 2]\nkeep = 1\n";
            let run = import(&ctx, &url, "apply", entry).await;
            assert_eq!(run.error, None);
            assert_eq!(
                run.table("labels")["merged"],
                json!([{ "id": 2, "into": 1 }])
            );

            let kept = json!({ "id": 1, "name": "Hírek", "color": "#111111" });
            let label = public_get(&server, &LABEL_ROUTE.replace("{id}", "1")).await;
            assert_eq!(label.status_code(), StatusCode::OK);
            assert_eq!(label.json::<Value>(), kept);
            // Every post of either label once, each with the kept label once.
            let page = public_get(&server, &LABEL_POSTS_ROUTE.replace("{id}", "1")).await;
            assert_eq!(page.status_code(), StatusCode::OK);
            let page: Value = page.json();
            let items: Vec<(&Value, &Value)> = page["items"]
                .as_array()
                .expect("items")
                .iter()
                .map(|item| (&item["id"], &item["labels"]))
                .collect();
            let sport = json!({ "id": 3, "name": "Sport", "color": "#333333" });
            assert_eq!(
                items,
                [
                    (&json!(7), &json!([kept])),
                    (&json!(6), &json!([kept])),
                    (&json!(5), &json!([sport, kept])),
                ]
            );

            // The merged id, on both paths, has the bytes of an id that no
            // label ever had.
            for route in [LABEL_ROUTE, LABEL_POSTS_ROUTE] {
                let mut bodies = Vec::new();
                for id in ["2", "999"] {
                    let path = route.replace("{id}", id);
                    let response = public_get(&server, &path).await;
                    assert_public_not_found(&response, &path);
                    bodies.push(response.as_bytes().to_vec());
                }
                assert_eq!(bodies[0], bodies[1], "{route}");
            }
        })
        .await;
    })
    .await;
}
