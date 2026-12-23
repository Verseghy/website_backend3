//! `GET /api/v1/labels/{id}`, one label, and `GET /api/v1/labels/{id}/posts`,
//! the published posts that carry it a page at a time (public-api.md §5, §6.3,
//! §6.4, §7.5; parity LBL-05, PUB-05), one test per rule.
//!
//! §7.5's tests, those of the author routes (§7.4) among them: a label with
//! more than `limit` posts pages completely (§17.1: `Busy author and label`);
//! the page info is computed within the label, while other posts are newer and
//! older, so a label with one post has no older one (`Lonely label`); posts of
//! one day are ordered by id, the highest first; a post with several labels is
//! once in each label's list (`Label counts`); and a label in the trash is
//! `404` on both paths and is missing from its posts' `labels` (`Trashed
//! label`). Beyond those: the `404` of a trashed label is that of a missing
//! one, byte for byte; a label that no published post carries is `200` with
//! the empty page; a cursor of a post that does not carry the label, or no
//! longer does, is a position; the label is its three public fields; the items
//! are the post list's; the refused parameters and their order; the `500`
//! without a handle and without a database (§8); and the number of queries,
//! which does not depend on `limit`.
//!
//! The ids of the labels that the import merged away are tested where such a
//! label comes from, through an import (§17.2;
//! `tests/tasks/import_post_bodies.rs`). What the author routes check in the
//! same way is in `public_record_routes`. The rules that every public route
//! shares (trailing slash, methods, unknown and repeated parameters, `304`)
//! are the global suite's, `tests/requests/public_global.rs`. Every value is
//! invented.

use backend3::controllers::{
    row_warnings::RowWarnings,
    v1::{
        labels::{POSTS_ROUTE, ROUTE},
        media::PublicMedia,
        posts::{LIST_ROUTE, ROUTE as POST_ROUTE},
    },
};
use serde_json::{Value, json};

use super::{
    admin_posts_write::write,
    public_archive::assert_internal_error,
    public_posts_list::{encoded, ids_of},
    public_record_routes::{MISSING, RecordRoutes, empty_page},
};
use crate::support::{
    fixtures::{
        self,
        posts::{
            BUSY_DATES, BUSY_DRAFT, BUSY_DRAFT_DATE, BUSY_IDS, BUSY_LABEL, DATE, INDEX_IMAGE,
            KEPT_LABEL, LONELY_LABEL, LONELY_POST, POST_COLOR, SAME_DAY_AUTHOR, SAME_DAY_DATE,
            SAME_DAY_IDS, SIX_LABEL_IDS, SIX_LABELS, TRASHED_LABEL, TRASHED_LABEL_POST,
            label_color, label_name,
        },
        twin_id,
    },
    public_get, with_server,
};

/// The routes under test.
const LABELS: RecordRoutes = RecordRoutes {
    record: ROUTE,
    posts: POSTS_ROUTE,
    table: "labels",
};

/// The post fixtures without [`BUSY_LABEL`] and [`LONELY_LABEL`], whose posts
/// are newer than, older than and on the same days as those with them, some
/// with other labels, so that a page or a flag that counted them is wrong.
const OTHER_POSTS: [&str; 7] = [
    "Backdated post",
    "Same-day posts",
    "Featured posts",
    "Month edges",
    "Gallery",
    "Label counts",
    "Trashed label",
];

/// The label `id` of the fixtures as the API answers it: exactly §6.4's
/// members, so no audit column and no trash state is on the wire.
fn wire(id: i64) -> Value {
    json!({ "id": id, "name": label_name(id), "color": label_color(id) })
}

#[tokio::test]
async fn a_label_is_its_three_public_fields_and_agrees_with_the_labels_of_its_posts() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Label counts"]).await;
        let mut answered = Vec::new();
        for id in SIX_LABEL_IDS {
            let label = LABELS.record(&server, id).await;
            assert_eq!(label, wire(id));
            answered.push(label);
        }
        // LBL-05: the chips of a post are the same labels, on the post's page
        // and on its card, the highest id first.
        answered.sort_by_key(|label| std::cmp::Reverse(label["id"].as_i64()));
        let post = POST_ROUTE.replace("{id}", &SIX_LABELS.to_string());
        let post: Value = public_get(&server, &post).await.json();
        assert_eq!(post["labels"], json!(answered));
        let page = LABELS.page_of(&server, SIX_LABEL_IDS[0], "").await;
        assert_eq!(page["items"][0]["labels"], json!(answered));
        // Leading zeros name the same label (§2.5).
        let zeros = LABELS.record_path(&format!("000{}", SIX_LABEL_IDS[0]));
        assert_eq!(
            public_get(&server, &zeros).await.json::<Value>(),
            wire(SIX_LABEL_IDS[0])
        );
    })
    .await;
}

#[tokio::test]
async fn a_label_in_the_trash_is_the_same_404_as_a_missing_one_while_a_post_still_carries_it() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Trashed label", "Lonely label"]).await;
        // No label ever had this id.
        let missing = LABELS
            .assert_both_not_found(&server, MISSING, "a missing label")
            .await;
        for (id, what) in [
            (TRASHED_LABEL, "a label in the trash"),
            (twin_id(KEPT_LABEL), "a label's trashed twin"),
        ] {
            assert_eq!(
                LABELS.assert_both_not_found(&server, id, what).await,
                missing,
                "{what} is told apart from a missing one"
            );
        }
        // The post that carries both is in the live label's list, once and
        // without the other.
        let page = LABELS.page_of(&server, KEPT_LABEL, "").await;
        assert_eq!(ids_of(&page), [TRASHED_LABEL_POST]);
        assert_eq!(page["items"][0]["labels"], json!([wire(KEPT_LABEL)]));

        // As the admin's delete and restore leave the rows: the link stays
        // (ADR 0011 §3), and each is public on the next request (§9).
        let set_deleted_at = |value: &str| {
            format!("UPDATE labels SET deleted_at = {value} WHERE id = {LONELY_LABEL}")
        };
        write(&ctx, &set_deleted_at("CURRENT_TIMESTAMP")).await;
        assert_eq!(
            LABELS
                .assert_both_not_found(&server, LONELY_LABEL, "trashed with a post")
                .await,
            missing
        );
        let post = POST_ROUTE.replace("{id}", &LONELY_POST.to_string());
        let post: Value = public_get(&server, &post).await.json();
        assert_eq!(post["labels"], json!([]));
        write(&ctx, &set_deleted_at("NULL")).await;
        assert_eq!(
            LABELS.record(&server, LONELY_LABEL).await,
            wire(LONELY_LABEL)
        );
        let page = LABELS.page_of(&server, LONELY_LABEL, "").await;
        assert_eq!(ids_of(&page), [LONELY_POST]);
    })
    .await;
}

#[tokio::test]
async fn a_post_with_several_labels_is_once_in_the_list_of_each() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Label counts", "Busy author and label"]).await;
        // A post of each fixture gets a label of the other, so that a list
        // holds posts with one label and with several.
        let shared = SIX_LABEL_IDS[0];
        write(
            &ctx,
            &format!(
                "INSERT INTO post_labels (post_id, label_id) VALUES \
                 ({SIX_LABELS}, {BUSY_LABEL}), ({}, {shared})",
                BUSY_IDS[0]
            ),
        )
        .await;
        for id in &SIX_LABEL_IDS[1..] {
            let page = LABELS.page_of(&server, *id, "").await;
            assert_eq!(ids_of(&page), [SIX_LABELS], "label {id}");
            assert_eq!(page["pageInfo"]["hasPreviousPage"], false, "label {id}");
        }
        assert_eq!(
            ids_of(&LABELS.page_of(&server, shared, "").await),
            [BUSY_IDS[0], SIX_LABELS]
        );
        // `Label counts` is on 2026-09-01, above the backdated post alone.
        let [newest, second, third, fourth, backdated] = BUSY_IDS;
        assert_eq!(
            ids_of(&LABELS.page_of(&server, BUSY_LABEL, "").await),
            [newest, second, third, fourth, SIX_LABELS, backdated]
        );
    })
    .await;
}

#[tokio::test]
async fn paging_visits_every_visible_post_of_the_label_once_with_the_label_s_own_page_info() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Busy author and label"]).await;
        fixtures::load(&ctx.db, &OTHER_POSTS).await;
        // Other posts are newer than the label's newest and older than its
        // oldest, so a flag or a cursor over every post is wrong.
        let every = public_get(&server, &format!("{LIST_ROUTE}?limit=100")).await;
        let every: Value = every.json();
        let dates: Vec<&str> = every["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["date"].as_str().expect("a date"))
            .collect();
        assert!(dates.first().is_some_and(|newest| *newest > BUSY_DATES[0]));
        assert!(dates.last().is_some_and(|oldest| *oldest < BUSY_DATES[4]));

        let cursor = |index: usize| format!("{}#{}", BUSY_DATES[index], BUSY_IDS[index]);
        // Five posts in pages of two: §5.3's order, the two of one day by id,
        // the highest first, and the backdated one last. The draft, newer
        // than all of them, and every post's twin carry the label too and are
        // not among them.
        let mut query = "limit=2".to_owned();
        for (index, (ids, end, more)) in [
            (&BUSY_IDS[..2], cursor(1), true),
            (&BUSY_IDS[2..4], cursor(3), true),
            (&BUSY_IDS[4..], cursor(4), false),
        ]
        .into_iter()
        .enumerate()
        {
            let page = LABELS.page_of(&server, BUSY_LABEL, &query).await;
            assert_eq!(ids_of(&page), ids, "page {index}");
            assert_eq!(
                page["pageInfo"],
                json!({ "endCursor": end, "hasPreviousPage": more }),
                "page {index}"
            );
            query = format!("limit=2&before={}", encoded(&end));
        }
        // Below the last cursor no post has the label, while other posts are
        // older.
        assert_eq!(
            LABELS.page_of(&server, BUSY_LABEL, &query).await,
            empty_page()
        );
        let others = public_get(&server, &format!("{LIST_ROUTE}?{query}")).await;
        assert_ne!(ids_of(&others.json()), [] as [i64; 0]);
        // A page that ends on the label's oldest post says so, too.
        for (limit, more) in [(4, true), (5, false)] {
            let page = LABELS
                .page_of(&server, BUSY_LABEL, &format!("limit={limit}"))
                .await;
            assert_eq!(ids_of(&page), BUSY_IDS[..limit], "limit {limit}");
            assert_eq!(page["pageInfo"]["hasPreviousPage"], more, "limit {limit}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_label_with_one_post_has_no_older_one_while_older_posts_exist() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Lonely label"]).await;
        fixtures::load(&ctx.db, &OTHER_POSTS).await;
        // §13 row 2: backend2 answers `true` here.
        let end = format!("{DATE}#{LONELY_POST}");
        for query in ["", "limit=1", "limit=100"] {
            let page = LABELS.page_of(&server, LONELY_LABEL, query).await;
            assert_eq!(ids_of(&page), [LONELY_POST], "{query}");
            assert_eq!(
                page["pageInfo"],
                json!({ "endCursor": end, "hasPreviousPage": false }),
                "{query}"
            );
        }
        let below = format!("before={}", encoded(&end));
        assert_eq!(
            LABELS.page_of(&server, LONELY_LABEL, &below).await,
            empty_page()
        );
        let others = public_get(&server, &format!("{LIST_ROUTE}?{below}")).await;
        assert_ne!(ids_of(&others.json()), [] as [i64; 0]);
    })
    .await;
}

#[tokio::test]
async fn a_label_that_no_published_post_carries_is_200_with_the_empty_page() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Lonely label", "Same-day posts"]).await;
        for (change, what) in [
            ("UPDATE posts SET published = false", "only a draft"),
            (
                "UPDATE posts SET published = true, deleted_at = CURRENT_TIMESTAMP",
                "only a post in the trash",
            ),
        ] {
            write(&ctx, &format!("{change} WHERE id = {LONELY_POST}")).await;
            let page = LABELS.page_of(&server, LONELY_LABEL, "").await;
            assert_eq!(page, empty_page(), "{what}");
            // The label itself is public, whatever carries it.
            assert_eq!(
                LABELS.record(&server, LONELY_LABEL).await,
                wire(LONELY_LABEL),
                "{what}"
            );
        }
        write(
            &ctx,
            &format!("DELETE FROM post_labels WHERE label_id = {LONELY_LABEL}"),
        )
        .await;
        assert_eq!(
            LABELS.page_of(&server, LONELY_LABEL, "").await,
            empty_page(),
            "no post"
        );
        assert_eq!(
            LABELS.record(&server, LONELY_LABEL).await,
            wire(LONELY_LABEL),
            "no post"
        );
    })
    .await;
}

#[tokio::test]
async fn a_cursor_is_a_position_whether_its_post_carries_the_label_or_not() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Busy author and label", "Same-day posts"]).await;
        let [newest, same_day_high, same_day_low, older, backdated] = BUSY_IDS;
        // §5.2: a cursor names no row. A post of the same day that never had
        // the label: its id is lower than both of the label's, so they are
        // above it.
        let [other, _, _] = SAME_DAY_IDS;
        assert!(other < same_day_low);
        assert_eq!(
            LABELS
                .ids_below(&server, BUSY_LABEL, &format!("{SAME_DAY_DATE}#{other}"))
                .await,
            [older, backdated]
        );
        // A post with the label, taken out of the list since in each way that
        // a post can leave it.
        let own = format!("{SAME_DAY_DATE}#{same_day_high}");
        let below = [same_day_low, older, backdated];
        assert_eq!(LABELS.ids_below(&server, BUSY_LABEL, &own).await, below);
        for change in [
            format!("UPDATE posts SET published = false WHERE id = {same_day_high}"),
            format!(
                "UPDATE posts SET published = true, deleted_at = CURRENT_TIMESTAMP \
                 WHERE id = {same_day_high}"
            ),
            // Back, and without the label.
            format!("UPDATE posts SET deleted_at = NULL WHERE id = {same_day_high}"),
            format!("DELETE FROM post_labels WHERE post_id = {same_day_high}"),
        ] {
            write(&ctx, &change).await;
            assert_eq!(
                LABELS.ids_below(&server, BUSY_LABEL, &own).await,
                below,
                "after {change}"
            );
            let first = ids_of(&LABELS.page_of(&server, BUSY_LABEL, "").await);
            if change.contains("deleted_at = NULL") {
                assert_eq!(first, BUSY_IDS, "after {change}");
            } else {
                assert_eq!(
                    first,
                    [newest, same_day_low, older, backdated],
                    "after {change}"
                );
            }
        }
        // The draft with the label is a position as well, and never a post of
        // the list.
        assert_eq!(
            LABELS
                .ids_below(
                    &server,
                    BUSY_LABEL,
                    &format!("{BUSY_DRAFT_DATE}#{BUSY_DRAFT}")
                )
                .await,
            [newest, same_day_low, older, backdated]
        );
    })
    .await;
}

#[tokio::test]
async fn the_items_are_the_items_of_the_post_list_that_carry_the_label() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Busy author and label"]).await;
        fixtures::load(&ctx.db, &OTHER_POSTS).await;
        // §7.5 and §7.1 answer the same `PostSummary`.
        // tests/requests/public_posts_list.rs checks each field, so here it is
        // enough that each label's items are the list's, in its order.
        let every = public_get(&server, &format!("{LIST_ROUTE}?limit=100")).await;
        let every: Value = every.json();
        for id in [BUSY_LABEL, SIX_LABEL_IDS[0], KEPT_LABEL] {
            let expected: Vec<Value> = every["items"]
                .as_array()
                .expect("items")
                .iter()
                .filter(|item| {
                    let labels = item["labels"].as_array().expect("labels");
                    labels.iter().any(|label| label["id"] == id)
                })
                .cloned()
                .collect();
            assert!(!expected.is_empty(), "{id}");
            let page = LABELS.page_of(&server, id, "limit=100").await;
            assert_eq!(page["items"], json!(expected), "{id}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_limit_defaults_to_20_and_takes_1_to_100() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Same-day posts", "Lonely label"]).await;
        // 101 more published posts with the label, one a day, older than the
        // fixture's one.
        write(
            &ctx,
            &format!(
                "INSERT INTO posts (id, title, color, index_image, author_id, date, published, \
                 preview_token) \
                 SELECT 900 + n, 'Tömeges ' || n, '{POST_COLOR}', '{INDEX_IMAGE}', \
                 {SAME_DAY_AUTHOR}, \
                 (DATE '2025-05-01' - n)::timestamp AT TIME ZONE 'Europe/Budapest', true, \
                 'BulkPost' || n \
                 FROM generate_series(1, 101) AS n; \
                 INSERT INTO post_labels (post_id, label_id) \
                 SELECT 900 + n, {LONELY_LABEL} FROM generate_series(1, 101) AS n"
            ),
        )
        .await;
        let every: Vec<i64> = std::iter::once(LONELY_POST).chain(901..=1001).collect();
        for (query, length) in [
            ("", 20),
            ("limit=1", 1),
            ("limit=100", 100),
            ("limit=007", 7),
        ] {
            let page = LABELS.page_of(&server, LONELY_LABEL, query).await;
            assert_eq!(ids_of(&page), every[..length], "{query}");
            assert_eq!(page["pageInfo"]["hasPreviousPage"], true, "{query}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_refused_parameter_is_its_400_the_id_first_then_limit_then_before() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Busy author and label"]).await;
        LABELS.assert_refusals(&server, BUSY_LABEL, &BUSY_IDS).await;
    })
    .await;
}

#[tokio::test]
async fn a_missing_handle_is_a_500_of_the_posts_alone_whether_the_label_exists_or_not() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Lonely label"]).await;
        assert!(ctx.shared_store.remove::<PublicMedia>().is_some());
        assert!(ctx.shared_store.remove::<RowWarnings>().is_some());
        // Also for a label that does not exist, whose answer would need no
        // handle: the handles are read before the database is asked, so a
        // wrong set-up shows on every request.
        for id in [LONELY_LABEL, MISSING] {
            let path = LABELS.posts_path(&id.to_string(), "");
            assert_internal_error(&server, &path, POSTS_ROUTE, &path).await;
        }
        // The label's own answer has no media URL and no warning, so it needs
        // neither.
        assert_eq!(
            LABELS.record(&server, LONELY_LABEL).await,
            wire(LONELY_LABEL)
        );
    })
    .await;
}

#[tokio::test]
async fn a_database_failure_is_a_500_without_internal_details_on_both_paths() {
    with_server(|server, ctx| async move {
        LABELS
            .assert_database_failure(&server, &ctx, BUSY_LABEL)
            .await;
    })
    .await;
}

#[tokio::test]
async fn a_failure_after_the_label_was_found_is_a_500_too() {
    with_server(|server, ctx| async move {
        fixtures::load(&ctx.db, &["Lonely label"]).await;
        LABELS
            .assert_failure_after_the_record(&server, &ctx, LONELY_LABEL)
            .await;
    })
    .await;
}

#[tokio::test]
async fn the_number_of_queries_does_not_depend_on_the_limit() {
    with_server(|_server, ctx| async move {
        fixtures::load(&ctx.db, &["Busy author and label", "Lonely label"]).await;
        write(
            &ctx,
            &format!("UPDATE posts SET published = false WHERE id = {LONELY_POST}"),
        )
        .await;
        LABELS.assert_queries(&ctx, BUSY_LABEL, LONELY_LABEL).await;
    })
    .await;
}
