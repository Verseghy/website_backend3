//! `GET /api/v1/posts/search`, the published posts that contain a term, the
//! newest first, a page at a time (public-api.md §5, §7.2; ADR 0020 §2, §3;
//! parity PUB-02, SHR-04), one test per rule.
//!
//! §7.2's tests: the fold of case and accents on the title, the description
//! and the body text, for each of á é í ó ö ő ú ü ű in upper and lower case;
//! a word that inline markup splits and a letter that is entity-encoded in
//! the stored HTML are found, tag names and attribute values never are
//! (§17.1: `Search texts`); `%`, `_` and `\` are text; a draft and a post in
//! the trash never match; and `q` has 1 to 200 characters and no U+0000.
//! Beyond those: the terms of ADR 0020's table; a term with combining accents;
//! the page info within the matches, with a cursor of a post that does not
//! match; the static path beside `/posts/{id}`; the refused parameters and
//! their order; that no answer repeats the term and no log line writes it in
//! its own fields (the exception is Loco's request span, which holds the whole
//! URI and stands beside the fields of a warning or an error logged inside
//! the request, `controllers::request_log`); the `500` without a handle and
//! without a database (§8); and the number of queries, which depends on
//! neither the matches nor `limit`.
//!
//! The predicate itself has tests of its own in `tests/models/search.rs`,
//! and that a body from the legacy import is found, which ADR 0020 asks for,
//! is tested in `tests/tasks/import_post_bodies.rs`. Every `200` is checked
//! against the schema that the served OpenAPI document declares, for the
//! headers of §16.2 and for twins. The rules that every public route shares
//! (methods, unknown and repeated parameters, `304`) are the global suite's,
//! `tests/requests/public_global.rs`. Every value is invented.

use axum::http::{Method, StatusCode};
use axum_test::TestServer;
use backend3::controllers::{
    row_warnings::{RowWarnings, row_warnings},
    v1::{
        media::{PublicMedia, public_media},
        posts::{LIST_ROUTE, ROUTE as POST_ROUTE, SEARCH_ROUTE},
    },
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::{
    admin_media_upload::use_volume,
    admin_posts_write::{LIST, PUBLISH, create, post, send, stored, write, writer},
    public_archive::{assert_cacheable, assert_internal_error, statements_of, with_counted_server},
    public_authors::assert_refused,
    public_posts_list::{encoded, ids_of},
    request_log::Log,
};
use crate::support::{
    fixtures::{
        self,
        posts::{
            BUSY_IDS, INDEX_IMAGE, LEGACY_DRAFT, POST_COLOR, SEARCH_ATTRIBUTE_BODY,
            SEARCH_ATTRIBUTE_DATE, SEARCH_ATTRIBUTE_POST, SEARCH_AUTHOR, SEARCH_DESCRIPTION,
            SEARCH_DESCRIPTION_POST, SEARCH_ENTITY_BODY, SEARCH_ENTITY_POST, SEARCH_PERCENT_POST,
            SEARCH_PERCENT_TITLE, SEARCH_SPLIT_BODY, SEARCH_SPLIT_DATE, SEARCH_SPLIT_POST,
            SEARCH_TITLE, SEARCH_TITLE_DATE, SEARCH_TITLE_POST, SEARCH_UNDERSCORE_POST,
            SEARCH_UNDERSCORE_TITLE, TRASHED_PUBLISHED, title,
        },
    },
    public_get, with_server,
};

/// The path of the search for the decoded term `q`, with the raw query string
/// `more` after it, or without one.
pub(super) fn search_path(q: &str, more: &str) -> String {
    let path = format!("{SEARCH_ROUTE}?q={}", encoded(q));
    if more.is_empty() {
        path
    } else {
        format!("{path}&{more}")
    }
}

/// The answer to `path`, a list of posts of `route`, checked by
/// [`assert_cacheable`].
async fn answer_of(server: &TestServer, route: &str, path: &str) -> Value {
    let response = public_get(server, path).await;
    assert_cacheable(server, &response, route, &format!("GET {path}")).await
}

/// A page of the search for `q`, as [`search_path`] takes the two.
async fn page_of(server: &TestServer, q: &str, more: &str) -> Value {
    answer_of(server, SEARCH_ROUTE, &search_path(q, more)).await
}

/// The ids of every post that the search for `q` finds, in order. There are
/// never more than a page holds.
async fn found(server: &TestServer, q: &str) -> Vec<i64> {
    let page = page_of(server, q, "limit=100").await;
    assert_eq!(page["pageInfo"]["hasPreviousPage"], false, "{q:?}");
    ids_of(&page)
}

/// Writes one published post by [`SEARCH_AUTHOR`] with these texts, one day
/// older for each higher id, so that the lowest id is the newest post.
///
/// - `ctx`: the app context, its database holding `Search texts`.
/// - `id`: the post's id, from 1000 to 1999.
/// - `title`, `description`, `text`: the post's title, its description and
///   its body text. The body itself stays NULL: the search never reads it.
async fn add_post(ctx: &AppContext, id: i64, title: &str, description: &str, text: &str) {
    assert!((1000..2000).contains(&id), "{id}");
    let quoted = |text: &str| format!("'{}'", text.replace('\'', "''"));
    write(
        ctx,
        &format!(
            "INSERT INTO posts (id, title, description, content_text, color, index_image, \
             author_id, date, published, preview_token) \
             VALUES ({id}, {}, {}, {}, '{POST_COLOR}', '{INDEX_IMAGE}', {SEARCH_AUTHOR}, \
             (DATE '2025-06-01' - {})::timestamp AT TIME ZONE 'Europe/Budapest', true, \
             'SearchPost{id}')",
            quoted(title),
            quoted(description),
            quoted(text),
            id - 1000,
        ),
    )
    .await;
}

#[tokio::test]
async fn a_term_is_found_in_the_title_the_description_and_the_body_as_text() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        let title_and_split = &[SEARCH_TITLE_POST, SEARCH_SPLIT_POST][..];
        for (q, ids) in [
            // The title, and the word that `<b>` splits in a stored body.
            ("ünnep", title_and_split),
            ("ÜNNEP", title_and_split),
            ("UNNEP", title_and_split),
            ("Unnep", title_and_split),
            // A substring, also inside a word.
            ("nnep", title_and_split),
            (SEARCH_TITLE, &[SEARCH_TITLE_POST]),
            // The description, stored in upper case.
            (SEARCH_DESCRIPTION, &[SEARCH_DESCRIPTION_POST]),
            ("őszi kirándulás", &[SEARCH_DESCRIPTION_POST]),
            ("oszi", &[SEARCH_DESCRIPTION_POST]),
            // The body whose stored HTML holds `&eacute;`.
            ("eredmények", &[SEARCH_ENTITY_POST]),
            ("eredmenyek", &[SEARCH_ENTITY_POST]),
            ("EREDMÉNY", &[SEARCH_ENTITY_POST]),
            // The wildcards of `LIKE` are text.
            ("50%", &[SEARCH_PERCENT_POST]),
            (SEARCH_PERCENT_TITLE, &[SEARCH_PERCENT_POST]),
            (SEARCH_UNDERSCORE_TITLE, &[SEARCH_UNDERSCORE_POST]),
            ("%", &[SEARCH_PERCENT_POST]),
            ("_", &[SEARCH_UNDERSCORE_POST]),
            // The one text of the post whose `ünnep` is an attribute's.
            ("meghívó", &[SEARCH_ATTRIBUTE_POST]),
            // No stemming, no word splitting, no other order of the words.
            ("ünnepek", &[]),
            ("kirándulás őszi", &[]),
            ("ŐSZI  KIRÁNDULÁS", &[]),
            ("nincs ilyen", &[]),
        ] {
            assert_eq!(found(&server, q).await, ids, "{q:?}");
        }
        // When nothing is found, the page is the empty one of §5.4.
        assert_eq!(
            page_of(&server, "nincs ilyen", "").await,
            json!({ "items": [], "pageInfo": { "endCursor": null, "hasPreviousPage": false } })
        );
    })
    .await;
}

#[tokio::test]
async fn markup_is_never_found() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        // The stored bodies do hold what is searched for below.
        for (id, body) in [
            (SEARCH_ENTITY_POST, SEARCH_ENTITY_BODY),
            (SEARCH_SPLIT_POST, SEARCH_SPLIT_BODY),
            (SEARCH_ATTRIBUTE_POST, SEARCH_ATTRIBUTE_BODY),
        ] {
            assert_eq!(stored(&ctx, id).await.content.as_deref(), Some(body));
        }
        for q in [
            "eacute",
            "&eacute;",
            "<b>",
            "</p>",
            "<",
            "img",
            "src",
            "alt",
            "width",
            "320",
            "style",
            "display",
            "/storage/",
            "unnep.jpg",
        ] {
            assert_eq!(found(&server, q).await, Vec::<i64>::new(), "{q:?}");
        }
        // `ünnep` is that post's `alt` text only, so it is not found by it,
        // while a reader of the post gets the attribute.
        let found = found(&server, "ünnep").await;
        assert!(!found.contains(&SEARCH_ATTRIBUTE_POST), "{found:?}");
        let path = POST_ROUTE.replace("{id}", &SEARCH_ATTRIBUTE_POST.to_string());
        let post: Value = public_get(&server, &path).await.json();
        assert_eq!(post["content"], SEARCH_ATTRIBUTE_BODY);
    })
    .await;
}

#[tokio::test]
async fn a_body_that_an_editor_saves_is_found_by_its_text_and_not_by_its_markup() {
    with_server(|server, ctx| async move {
        let _volume = use_volume(&ctx, 0);
        let user = writer(&ctx).await;
        let id = create(&server, &ctx, &user, "Hirdetmény").await;
        let mut edit = post("Hirdetmény");
        edit["content"] = json!(
            "<p class=\"kiemelt\"><strong>Ünnepi</strong> műsor, <em>pap</em>írgyűjtés &amp; \
             vásár: várjuk őt <a href=\"https://example.org/reszletek\" \
             target=\"_blank\">itt</a></p><p data-youtube-video=\"\"><iframe \
             src=\"https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ\" width=\"640\" \
             height=\"360\" title=\"Videó\"></iframe></p>"
        );
        let path = format!("{LIST}/{id}");
        let saved = send(&server, &ctx, &Method::PUT, &path, &user, &edit).await;
        assert_eq!(saved.status_code(), StatusCode::OK, "{}", saved.text());
        // A draft is not found, whatever it holds.
        assert_eq!(found(&server, "papirgyujtes").await, Vec::<i64>::new());
        write(&ctx, PUBLISH).await;
        // Among them the terms of ADR 0020 §3's table that need a body: one
        // across a tag, and `öt`, which is „őt” without its accents.
        for q in [
            "Ünnepi műsor",
            "öt",
            "PAPIRGYUJTES",
            "papírgyűjtés & vásár: várjuk őt itt",
        ] {
            assert_eq!(found(&server, q).await, [id], "{q:?}");
        }
        // Markup only: §7.2 names `href` and `class`, the table `width` and
        // `youtube`.
        for q in [
            "href",
            "class",
            "width",
            "youtube",
            "videó",
            "kiemelt",
            "strong",
            "target",
            "example.org",
            "reszletek",
            "&amp;",
        ] {
            assert_eq!(found(&server, q).await, Vec::<i64>::new(), "{q:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn every_hungarian_vowel_folds_in_each_field_and_in_both_cases() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        // Each vowel with its plain letter and the combining mark that makes
        // the accented one of it.
        let vowels = [
            ("á", "a", "\u{301}"),
            ("é", "e", "\u{301}"),
            ("í", "i", "\u{301}"),
            ("ó", "o", "\u{301}"),
            ("ö", "o", "\u{308}"),
            ("ő", "o", "\u{30b}"),
            ("ú", "u", "\u{301}"),
            ("ü", "u", "\u{308}"),
            ("ű", "u", "\u{30b}"),
        ];
        let mut id = 1000;
        let mut cases = Vec::new();
        for (index, (accented, plain, mark)) in vowels.into_iter().enumerate() {
            for field in ["cim", "leiras", "torzs"] {
                // A word of the field's and the vowel's own, because several
                // vowels fold to one letter.
                let word = |vowel: &str| format!("{field}{index}-b{vowel}k");
                // The accented vowel stored in lower case, then in upper case.
                let ids = [id, id + 1];
                for (id, stored) in ids
                    .into_iter()
                    .zip([word(accented), word(accented).to_uppercase()])
                {
                    let [title, description, text] = ["cim", "leiras", "torzs"]
                        .map(|name| if name == field { stored.as_str() } else { "x" });
                    add_post(&ctx, id, title, description, text).await;
                }
                id += 2;
                let decomposed = word(&format!("{plain}{mark}"));
                for q in [word(accented), word(plain), decomposed] {
                    cases.push((q.to_uppercase(), ids));
                    cases.push((q, ids));
                }
            }
        }
        assert_eq!(cases.len(), 9 * 3 * 6);
        for (q, ids) in cases {
            assert_eq!(found(&server, &q).await, ids, "{q:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn combining_accents_are_dropped_from_the_term_and_from_the_texts() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        // „ü” and „é” as a letter and a mark, as macOS writes file names.
        add_post(&ctx, 1000, "Zenei u\u{308}nnepse\u{301}g", "", "").await;
        for q in ["ünnepség", "u\u{308}nnepse\u{301}g", "unnepseg"] {
            assert_eq!(found(&server, q).await, [SEARCH_TITLE_POST, 1000], "{q:?}");
        }
        // A term of nothing but the accents that `unaccent` drops is the empty
        // text once folded, which every text contains: every visible post is
        // found, and it is no error, because §2.5 counts the characters as
        // typed. The last three are the ends of the ranges that §7.2 names.
        let listed = answer_of(&server, LIST_ROUTE, &format!("{LIST_ROUTE}?limit=100")).await;
        for q in [
            "\u{301}",
            "\u{301}\u{308}\u{30b}",
            "\u{300}\u{362}",
            "\u{20dd}\u{20e0}",
            "\u{20e2}\u{20e4}",
        ] {
            assert_eq!(page_of(&server, q, "limit=100").await, listed, "{q:?}");
        }
        // Every other mark is a character of its own, the neighbours of those
        // ranges included, and is found only where it stands.
        add_post(&ctx, 1001, "Jel: x\u{363}", "", "").await;
        assert_eq!(found(&server, "\u{363}").await, [1001]);
        for q in ["\u{483}", "\u{20dc}", "\u{20e1}", "\u{20e5}"] {
            assert_eq!(found(&server, q).await, Vec::<i64>::new(), "{q:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn wildcards_and_the_escape_character_are_found_as_themselves() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        // Beside each literal a text that the wildcard would match. A post of
        // the fixture has `50% kedvezmény` and one `a_b`.
        for (id, title) in [
            (1000, "500 kedvezmény"),
            (1001, "axb"),
            (1002, r"x\y"),
            (1003, "xy"),
            (1004, r"z\%_w"),
            (1005, "zqw"),
        ] {
            add_post(&ctx, id, title, "", "").await;
        }
        for (q, ids) in [
            ("50%", &[SEARCH_PERCENT_POST][..]),
            ("50% k", &[SEARCH_PERCENT_POST]),
            ("5%", &[]),
            ("a_b", &[SEARCH_UNDERSCORE_POST]),
            ("a__b", &[]),
            (r"x\", &[1002]),
            (r"x\y", &[1002]),
            (r"\\", &[]),
            (r"\%_", &[1004]),
            ("%", &[SEARCH_PERCENT_POST, 1004]),
            ("_", &[SEARCH_UNDERSCORE_POST, 1004]),
            // The six code points that `unaccent` folds to `\`, `%` and `_`
            // are those characters, and no wildcards (ADR 0020 §3).
            ("x\u{2216}", &[1002]),
            ("x\u{fe68}", &[1002]),
            ("x\u{ff3c}", &[1002]),
            ("50\u{fe6a}", &[SEARCH_PERCENT_POST]),
            ("50\u{ff05}", &[SEARCH_PERCENT_POST]),
            ("a\u{ff3f}b", &[SEARCH_UNDERSCORE_POST]),
        ] {
            assert_eq!(found(&server, q).await, ids, "{q:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_draft_and_a_post_in_the_trash_are_never_found() {
    with_server(|server, ctx| async move {
        let fixtures = [
            "Search texts",
            "Same-day posts",
            "Trashed posts",
            "Trashed author",
            "Draft with legacy token",
        ];
        fixtures::load(&ctx.db, &fixtures).await;
        // Each of them has a title of its own that a search would find, and
        // every visible post has a twin in the trash with the same texts.
        for id in [LEGACY_DRAFT, TRASHED_PUBLISHED] {
            assert_eq!(found(&server, &title(id)).await, Vec::<i64>::new(), "{id}");
        }
        assert_eq!(
            found(&server, SEARCH_TITLE).await,
            [SEARCH_TITLE_POST],
            "not the twin"
        );
        // A post that is hidden, or moved to the trash, is gone from the next
        // answer, and is found again once it is back.
        for (hide, show) in [
            ("published = false", "published = true"),
            ("deleted_at = CURRENT_TIMESTAMP", "deleted_at = NULL"),
        ] {
            for (change, ids) in [(hide, &[][..]), (show, &[SEARCH_TITLE_POST][..])] {
                write(
                    &ctx,
                    &format!("UPDATE posts SET {change} WHERE id = {SEARCH_TITLE_POST}"),
                )
                .await;
                assert_eq!(found(&server, SEARCH_TITLE).await, ids, "{change}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn the_items_and_their_order_are_those_of_the_post_list() {
    with_server(|server, ctx| async move {
        let fixtures = [
            "Search texts",
            "Backdated post",
            "Same-day posts",
            "Featured posts",
            "Label counts",
            "Trashed label",
            "Busy author and label",
        ];
        fixtures::load(&ctx.db, &fixtures).await;
        // The search for a word of every title but those of `Search texts`
        // that have their own, with the list as the reference.
        let own_titles = [
            SEARCH_TITLE_POST,
            SEARCH_PERCENT_POST,
            SEARCH_UNDERSCORE_POST,
        ];
        let listed = answer_of(&server, LIST_ROUTE, &format!("{LIST_ROUTE}?limit=100")).await;
        let expected: Vec<&Value> = listed["items"]
            .as_array()
            .expect("items")
            .iter()
            .filter(|item| !own_titles.contains(&item["id"].as_i64().expect("an id")))
            .collect();
        assert!(expected.len() > 15, "{}", expected.len());
        // Page by page, each page's `endCursor` as the next one's `before`.
        for limit in [1, 4, 100] {
            let mut seen = Vec::new();
            let mut more = format!("limit={limit}");
            loop {
                let page = page_of(&server, "probabejegyzes", &more).await;
                let items = page["items"].as_array().expect("items").clone();
                let last = items.last().expect("no page is empty");
                let cursor = format!(
                    "{}#{}",
                    last["date"].as_str().expect("a day"),
                    last["id"].as_i64().expect("an id")
                );
                assert_eq!(page["pageInfo"]["endCursor"], cursor);
                seen.extend(items);
                assert_eq!(
                    page["pageInfo"]["hasPreviousPage"],
                    seen.len() < expected.len(),
                    "limit {limit} after {cursor}"
                );
                if seen.len() >= expected.len() {
                    break;
                }
                more = format!("limit={limit}&before={}", encoded(&cursor));
            }
            assert_eq!(seen.iter().collect::<Vec<_>>(), expected, "limit {limit}");
        }
        // §7.2 has no `featured`: it is ignored, like every parameter that the
        // endpoint does not name (§2.1).
        for featured in ["true", "yes"] {
            let more = format!("limit=100&featured={featured}");
            let page = page_of(&server, "probabejegyzes", &more).await;
            assert_eq!(ids_of(&page).len(), expected.len(), "{featured}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_page_info_is_computed_within_the_matches() {
    with_server(|server, ctx| async move {
        // `Busy author and label` has newer posts that do not match, and
        // `Search texts` has one between the two that do and four older ones.
        fixtures::load(&ctx.db, &["Search texts", "Busy author and label"]).await;
        let newest = format!("{SEARCH_TITLE_DATE}#{SEARCH_TITLE_POST}");
        let oldest = format!("{SEARCH_SPLIT_DATE}#{SEARCH_SPLIT_POST}");
        let other = format!("{SEARCH_ATTRIBUTE_DATE}#{SEARCH_ATTRIBUTE_POST}");
        let below = |cursor: &str| format!("limit=1&before={}", encoded(cursor));
        for (more, ids, end_cursor, has_previous_page) in [
            // Another match is older: `true`, whatever lies between.
            (
                "limit=1".to_owned(),
                &[SEARCH_TITLE_POST][..],
                Some(&newest),
                true,
            ),
            // The last match, although older posts exist: `false`.
            (below(&newest), &[SEARCH_SPLIT_POST], Some(&oldest), false),
            (
                "limit=2".to_owned(),
                &[SEARCH_TITLE_POST, SEARCH_SPLIT_POST],
                Some(&oldest),
                false,
            ),
            // A cursor is a position: one of a post that does not match is
            // the place between the matches, and so is one of no post at all.
            (below(&other), &[SEARCH_SPLIT_POST], Some(&oldest), false),
            (
                below("2026-08-17#999"),
                &[SEARCH_SPLIT_POST],
                Some(&oldest),
                false,
            ),
            // Nothing below the last match.
            (below(&oldest), &[], None, false),
        ] {
            let page = page_of(&server, "ünnep", &more).await;
            assert_eq!(ids_of(&page), ids, "{more}");
            assert_eq!(
                page["pageInfo"],
                json!({ "endCursor": end_cursor, "hasPreviousPage": has_previous_page }),
                "{more}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_limit_defaults_to_20_and_takes_1_to_100() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        write(
            &ctx,
            &format!(
                "INSERT INTO posts (id, title, color, index_image, author_id, date, published, \
                 preview_token) \
                 SELECT 1000 + n, 'Tömeges ' || n, '{POST_COLOR}', '{INDEX_IMAGE}', \
                 {SEARCH_AUTHOR}, \
                 (DATE '2025-05-01' - n)::timestamp AT TIME ZONE 'Europe/Budapest', true, \
                 'BulkPost' || n \
                 FROM generate_series(1, 101) AS n"
            ),
        )
        .await;
        for (more, length) in [
            ("", 20),
            ("limit=1", 1),
            ("limit=100", 100),
            ("limit=007", 7),
        ] {
            let page = page_of(&server, "tomeges", more).await;
            assert_eq!(ids_of(&page).len(), length, "{more}");
            assert_eq!(page["pageInfo"]["hasPreviousPage"], true, "{more}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_term_is_the_first_q_decoded_and_trimmed() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        add_post(&ctx, 1000, "c++ szakkör", "", "").await;
        add_post(&ctx, 1001, "Nem %zz, hanem % zz", "", "").await;
        let longest = "ű".repeat(200);
        add_post(&ctx, 1002, "Hosszú", "", &longest).await;
        for (query, ids) in [
            // §2.1: `+` is a space, `%2B` a plus sign.
            (
                "q=%C5%91szi+kir%C3%A1ndul%C3%A1s",
                &[SEARCH_DESCRIPTION_POST][..],
            ),
            (
                "q=%C5%91szi%20kir%C3%A1ndul%C3%A1s",
                &[SEARCH_DESCRIPTION_POST],
            ),
            ("q=c%2B%2B", &[1000]),
            // White space around the term, Unicode's too, is not part of it.
            ("q=++%C2%A0unnepseg%E3%80%80%0A", &[SEARCH_TITLE_POST]),
            // The first value counts, also when a later one is refused.
            ("q=unnepseg&q=eredmenyek", &[SEARCH_TITLE_POST]),
            ("q=unnepseg&q=", &[SEARCH_TITLE_POST]),
            // Names compare exactly, and the order does not matter.
            ("Q=eredmenyek&limit=5&q=unnepseg", &[SEARCH_TITLE_POST]),
            // A `%` that starts no escape is itself, and bytes that are not
            // UTF-8 are the character U+FFFD, which no post holds.
            ("q=%zz", &[1001]),
            ("q=50%", &[SEARCH_PERCENT_POST]),
            ("q=%FF", &[]),
            ("q=unnepseg%FF", &[]),
        ] {
            let path = format!("{SEARCH_ROUTE}?{query}");
            let page = answer_of(&server, SEARCH_ROUTE, &path).await;
            assert_eq!(ids_of(&page), ids, "{query}");
        }
        // 200 characters, not bytes, once trimmed.
        for q in [longest.clone(), format!(" {longest}\t")] {
            assert_eq!(found(&server, &q).await, [1002], "{}", q.len());
        }
    })
    .await;
}

#[tokio::test]
async fn a_refused_parameter_is_its_400_limit_first_then_before_then_q() {
    with_server(|server, _ctx| async move {
        let empty = ("invalid_query", "q must not be empty");
        let too_long = (
            "invalid_query",
            "q is longer than 200 characters once trimmed",
        );
        let nul = (
            "invalid_query",
            "q holds the character U+0000, which no text contains",
        );
        let limit = (
            "invalid_limit",
            "limit must be an integer between 1 and 100",
        );
        let ascii = format!("q={}", "x".repeat(201));
        let accented = format!("q=+{}+", "%C5%B1".repeat(201));
        for (query, expected) in [
            // DEC-3b: a search needs a term.
            ("", empty),
            ("q", empty),
            ("q=", empty),
            ("q=+%09%0A", empty),
            ("q=%C2%A0%E2%80%83%E3%80%80", empty),
            ("Q=unnep", empty),
            ("q=&q=unnep", empty),
            (ascii.as_str(), too_long),
            (accented.as_str(), too_long),
            ("q=%00", nul),
            ("q=unnep%00", nul),
            ("q=unnep&limit=0", limit),
            ("q=unnep&limit=101", limit),
            ("q=unnep&limit=%2B5", limit),
            (
                "q=unnep&before=x",
                ("invalid_cursor", "Wrong cursor format"),
            ),
            (
                "q=unnep&before=2026-13-05%23241",
                ("invalid_cursor", "Wrong date format in cursor"),
            ),
            (
                "q=unnep&before=2026-10-05%230",
                ("invalid_cursor", "Invalid id in cursor"),
            ),
            // §8's order, whatever the order of the query.
            ("q=&before=x&limit=0", limit),
            ("q=%00&before=x", ("invalid_cursor", "Wrong cursor format")),
        ] {
            let path = format!("{SEARCH_ROUTE}?{query}");
            let response = public_get(&server, &path).await;
            assert_refused(&server, &response, SEARCH_ROUTE, expected, &path).await;
        }
        let response = public_get(&server, SEARCH_ROUTE).await;
        assert_refused(&server, &response, SEARCH_ROUTE, empty, "no query").await;
    })
    .await;
}

#[tokio::test]
async fn the_static_path_wins_over_the_id_of_a_post() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        // `/posts/search` is never the post with the id `search`: without a
        // term it is the search's own refusal, with a trailing slash too.
        let empty = ("invalid_query", "q must not be empty");
        for path in [SEARCH_ROUTE.to_owned(), format!("{SEARCH_ROUTE}/")] {
            let response = public_get(&server, &path).await;
            assert_refused(&server, &response, SEARCH_ROUTE, empty, &path).await;
        }
        let slash = format!("{SEARCH_ROUTE}/?q=unnepseg");
        assert_eq!(
            ids_of(&answer_of(&server, SEARCH_ROUTE, &slash).await),
            [SEARCH_TITLE_POST]
        );
        // Every other segment is still an id, or a refused one.
        let id = ("invalid_id", "id must be a positive integer");
        for segment in ["Search", "searches", "search%20", "SEARCH"] {
            let path = POST_ROUTE.replace("{id}", segment);
            let response = public_get(&server, &format!("{path}?q=unnepseg")).await;
            assert_refused(&server, &response, POST_ROUTE, id, &path).await;
        }
        let path = POST_ROUTE.replace("{id}", &SEARCH_TITLE_POST.to_string());
        let post: Value = public_get(&server, &path).await.json();
        assert_eq!(post["title"], SEARCH_TITLE);
    })
    .await;
}

#[tokio::test]
async fn no_answer_repeats_the_term_and_no_log_line_writes_it_in_its_own_fields() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        let (log, guard) = Log::capture();
        let too_long = "titkos".repeat(40);
        for (q, status) in [
            ("titkos", StatusCode::OK),
            ("titkos ünnep", StatusCode::OK),
            ("titkos\0", StatusCode::BAD_REQUEST),
            (too_long.as_str(), StatusCode::BAD_REQUEST),
        ] {
            let response = public_get(&server, &search_path(q, "")).await;
            assert_eq!(response.status_code(), status, "{q:?}");
            assert!(!response.text().contains("titkos"), "{}", response.text());
            // One line, the request log's, with the route's template.
            let lines = log.take();
            let [(text, line)] = &lines[..] else {
                panic!("{q:?}: one line expected, got {lines:?}");
            };
            assert_eq!(line["fields"]["route"], SEARCH_ROUTE, "{text}");
            assert!(!text.contains("titkos"), "{text}");
        }
        drop(guard);
        // A search that fails is logged by its kind and, by tower, by its
        // status. Neither line's own fields hold anything of the request;
        // Loco's span beside them does (`controllers::request_log`).
        ctx.db.close_by_ref().await.expect("close the pool");
        let (log, guard) = Log::capture();
        let path = search_path("titkos", "");
        assert_internal_error(&server, &path, SEARCH_ROUTE, "a closed pool").await;
        drop(guard);
        let failed: Vec<Value> = log
            .take()
            .into_iter()
            .map(|(_, line)| line)
            .filter(|line| line["level"] == "ERROR")
            .map(|line| line["fields"].clone())
            .collect();
        assert_eq!(failed.len(), 2, "{failed:?}");
        assert_eq!(failed[0]["error.kind"], "connection_closed", "{failed:?}");
        for fields in failed {
            assert!(!fields.to_string().contains("titkos"), "{fields}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_missing_handle_is_a_500_also_for_a_search_that_finds_nothing() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts"]).await;
        // Each handle alone, the other one in place.
        let media = public_media(&ctx).expect("App::after_context stores it");
        let warnings = row_warnings(&ctx).expect("App::after_context stores it");
        for missing in ["the media handle", "the once-log"] {
            if missing == "the media handle" {
                assert!(ctx.shared_store.remove::<PublicMedia>().is_some());
            } else {
                assert!(ctx.shared_store.remove::<RowWarnings>().is_some());
            }
            for q in ["ünnep", "nincs ilyen"] {
                let context = format!("{q} without {missing}");
                assert_internal_error(&server, &search_path(q, ""), SEARCH_ROUTE, &context).await;
            }
            ctx.shared_store.insert(media.clone());
            ctx.shared_store.insert(warnings.clone());
        }
        // With both back, the search answers again.
        assert_eq!(found(&server, SEARCH_TITLE).await, [SEARCH_TITLE_POST]);
    })
    .await;
}

#[tokio::test]
async fn a_database_failure_is_a_500_and_a_refused_term_still_a_400() {
    with_server(|server, ctx| async move {
        // The app's pool stays closed until the test's end, which closes it
        // again.
        ctx.db.close_by_ref().await.expect("close the pool");
        assert_internal_error(
            &server,
            &search_path("ünnep", ""),
            SEARCH_ROUTE,
            "a closed pool",
        )
        .await;
        // §8: a refused parameter needs no database.
        let response = public_get(&server, SEARCH_ROUTE).await;
        let empty = ("invalid_query", "q must not be empty");
        assert_refused(&server, &response, SEARCH_ROUTE, empty, "no term").await;
    })
    .await;
}

#[tokio::test]
async fn a_search_reads_the_posts_once_whatever_it_finds() {
    with_server(|_server, ctx| async move {
        fixtures::load(&ctx.db, &["Search texts", "Busy author and label"]).await;
        with_counted_server(&ctx, |server, statements| async move {
            let sent =
                async |path: &str, status| statements_of(&server, &statements, path, status).await;
            // The posts, with the row that sets `hasPreviousPage`, then their
            // authors and their labels, each in one query (§7.1, point 4).
            for more in ["limit=1", "limit=2", "limit=100"] {
                let path = search_path("probabejegyzes", more);
                let sent = sent(&path, StatusCode::OK).await;
                assert_eq!(sent.len(), 3, "{path}: {sent:#?}");
                assert!(sent[0].contains(r#"FROM "posts""#), "{path}: {sent:#?}");
                assert!(sent[1].contains(r#"FROM "authors""#), "{path}: {sent:#?}");
                assert!(sent[2].contains(r#"FROM "labels""#), "{path}: {sent:#?}");
                // The term is a bound value, no part of the statement.
                assert!(!sent[0].contains("probabejegyzes"), "{path}: {sent:#?}");
            }
            assert_eq!(BUSY_IDS.len(), 5, "more posts than two of the limits");
            // A search that finds nothing reads the posts alone, and a refused
            // one nothing.
            let nothing = sent(&search_path("nincs ilyen", ""), StatusCode::OK).await;
            assert_eq!(nothing.len(), 1, "{nothing:#?}");
            let refused = sent(SEARCH_ROUTE, StatusCode::BAD_REQUEST).await;
            assert_eq!(refused, Vec::<String>::new());
        })
        .await;
    })
    .await;
}
