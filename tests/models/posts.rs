//! The `posts` and `post_labels` models (ADR 0009, ADR 0011 §3; parity
//! POS-H11): the live finders leave trashed posts out and keep drafts, the
//! visible finders of the public read API read published live posts only
//! (public-api.md §3), the preview's finder reads a live draft by its id and
//! its token together, compared byte for byte (§7.3), a page of a public list
//! starts below its keyset in
//! `date DESC, id DESC` order with its live authors and labels (§5.3, §7.1),
//! also a page of one author's posts (§7.4), one of a label's (§7.5) and one
//! of the search (§7.2),
//! the archive counts and lists each visible post in the Budapest month of its
//! day, also around the clock changes (§7.6, §7.7; POS-H03),
//! an admin list orders, searches and filters them
//! (POS-L01 to POS-L03), an insert through the entities makes the preview
//! token (POS-H09) and leaves the rest to the database's defaults,
//! the file-owner registry finds a post's files in the column that stores them
//! (ADR 0011 §6), and `App::truncate` empties both tables before the authors
//! and labels they refer to. Every name is invented.

use std::collections::{BTreeMap, BTreeSet};

use backend3::{
    app::App,
    domain::{
        calendar_month::CalendarMonth, cursor::Cursor, list_query::parse,
        media_rules::EntityImageFolder, owned_files::FILE_OWNERS, posts::LIST,
        public_posts::PostState, search_term::SearchTerm, seed::SeedPost, v1_params,
    },
    dtos::shared::CalendarDate,
    models::{
        authors, labels,
        owned_files::is_referenced,
        post_labels,
        posts::{self, Model, VisibleList, VisiblePostPage},
    },
};
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{self, Set},
    ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, IntoActiveModel, PaginatorTrait,
    Statement, TransactionTrait,
};

use crate::support::{
    owned_file_probes::{new_name, path, stored},
    with_app,
};

/// The author 1, the label 1 and three posts with that label: the published
/// post 1, the draft 2 and the trashed, published post 3.
async fn insert_posts(db: &DatabaseConnection) {
    db.execute_unprepared(
        "INSERT INTO authors (id, name) VALUES (1, 'Próba szakkör'); \
         INSERT INTO labels (id, name, color) VALUES (1, 'Hírek', '#123456'); \
         INSERT INTO posts (id, title, color, preview_token, published, author_id, date, \
         index_image, deleted_at) VALUES \
         (1, 'Közzétett', '#123456', 'egy', true, 1, '2026-12-06 23:00+00', 'index/a.jpg', NULL), \
         (2, 'Piszkozat', '#123456', 'ketto', false, NULL, NULL, NULL, NULL), \
         (3, 'Törölt', '#123456', 'harom', true, 1, '2026-12-06 23:00+00', 'index/b.jpg', \
         '2026-12-07 08:00+00'); \
         INSERT INTO post_labels (post_id, label_id) VALUES (1, 1), (2, 1), (3, 1)",
    )
    .await
    .expect("the posts");
}

#[tokio::test]
async fn the_live_finders_keep_drafts_and_leave_trashed_posts_out() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_posts(db).await;
        let mut live: Vec<i64> = Model::find_live()
            .all(db)
            .await
            .expect("live posts")
            .iter()
            .map(|post| post.id)
            .collect();
        live.sort_unstable();
        assert_eq!(live, [1, 2]);
        for (id, title) in [(1, "Közzétett"), (2, "Piszkozat")] {
            let found = Model::find_live_by_id(db, id).await.expect(title);
            assert_eq!((found.id, found.title.as_str()), (id, title));
        }
        for missing in [3, 4, 0, -1] {
            assert!(
                matches!(
                    Model::find_live_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
    })
    .await;
}

/// The ids and the total of the admin list's page that the query `raw` asks
/// for.
async fn page(db: &DatabaseConnection, raw: &str) -> (Vec<i64>, u64) {
    let query = parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
    let page = Model::list_live_page(db, &query)
        .await
        .unwrap_or_else(|error| panic!("{raw}: {error}"));
    (page.rows.iter().map(|row| row.id).collect(), page.total)
}

#[tokio::test]
async fn the_visible_finders_read_published_live_posts_only() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_posts(db).await;
        // The fourth state: a draft in the trash, with a stale-tagged body.
        db.execute_unprepared(
            "INSERT INTO posts (id, title, color, preview_token, published, deleted_at) VALUES \
             (4, 'Törölt piszkozat', '#123456', 'negy', false, '2026-12-07 08:00+00'); \
             UPDATE posts SET description = 'Leírás', images = '[\"x.jpg\", \"y.JPG\"]', \
             content = '<p>Szöveg</p>', content_policy = 'v0', content_mac = 'tag' \
             WHERE id = 1",
        )
        .await
        .expect("the fourth post");
        // The finder agrees with the one rule of the visible state
        // (public-api.md §3) over every state that a post can be in.
        let states = [
            (
                1,
                PostState {
                    published: true,
                    in_trash: false,
                },
            ),
            (
                2,
                PostState {
                    published: false,
                    in_trash: false,
                },
            ),
            (
                3,
                PostState {
                    published: true,
                    in_trash: true,
                },
            ),
            (
                4,
                PostState {
                    published: false,
                    in_trash: true,
                },
            ),
        ];
        let visible: BTreeSet<i64> = Model::find_live_visible()
            .all(db)
            .await
            .expect("visible posts")
            .iter()
            .map(|post| post.id)
            .collect();
        let by_rule: BTreeSet<i64> = states
            .iter()
            .filter(|(_, state)| state.is_visible())
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(visible, by_rule);
        assert_eq!(visible, BTreeSet::from([1]));

        // One post's row holds the columns of its answer, as stored.
        let row = Model::find_live_visible_by_id(db, 1).await.expect("post 1");
        assert_eq!(
            (
                row.id,
                row.title.as_str(),
                row.description.as_deref(),
                row.color.as_str(),
                row.index_image.as_deref(),
                row.author_id,
            ),
            (
                1,
                "Közzétett",
                Some("Leírás"),
                "#123456",
                Some("index/a.jpg"),
                Some(1)
            )
        );
        assert_eq!(
            row.date.map(|date| date.to_rfc3339()),
            Some("2026-12-06T23:00:00+00:00".to_owned())
        );
        assert_eq!(row.images, serde_json::json!(["x.jpg", "y.JPG"]));
        let body = row.stored_body();
        assert_eq!(
            (body.id, body.content, body.policy, body.mac),
            (1, Some("<p>Szöveg</p>"), Some("v0"), Some("tag"))
        );
        for missing in [2, 3, 4, 5, 0, -1] {
            assert!(
                matches!(
                    Model::find_live_visible_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_preview_finder_reads_a_live_draft_by_its_id_and_its_token_together() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_posts(db).await;
        db.execute_unprepared(
            "INSERT INTO posts (id, title, color, preview_token, published, deleted_at) VALUES \
             (4, 'Törölt piszkozat', '#123456', 'negy', false, '2026-12-07 08:00+00'), \
             (5, 'Másik piszkozat', '#123456', 'ot', false, NULL)",
        )
        .await
        .expect("a draft in the trash and another draft");
        // Every state that a post can be in, each with its own token.
        let posts = [
            (1, "egy", true, false),
            (2, "ketto", false, false),
            (3, "harom", true, true),
            (4, "negy", false, true),
            (5, "ot", false, false),
        ];
        for (id, _, published, in_trash) in posts {
            let state = PostState {
                published,
                in_trash,
            };
            for (owner, token, ..) in posts {
                let found = Model::find_live_preview_by_id(db, id, token).await;
                if owner == id && state.is_previewable() {
                    assert_eq!(found.expect("the draft").id, id);
                } else {
                    assert!(
                        matches!(found, Err(ModelError::EntityNotFound)),
                        "post {id} with the token of post {owner}"
                    );
                }
            }
        }
        // A draft may lack what a published post always has.
        let row = Model::find_live_preview_by_id(db, 2, "ketto")
            .await
            .expect("post 2");
        assert_eq!(
            (row.title.as_str(), row.date, row.index_image, row.author_id),
            ("Piszkozat", None, None, None)
        );
        for missing in [6, 0, -1] {
            assert!(
                matches!(
                    Model::find_live_preview_by_id(db, missing, "ketto").await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_preview_token_is_compared_byte_for_byte() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // The precomposed é is two bytes; a token of the server is ASCII, but
        // the comparison must not depend on that.
        db.execute_unprepared(
            "INSERT INTO posts (id, title, color, preview_token) VALUES \
             (1, 'Piszkozat', '#123456', 'Tok\u{e9}n-1')",
        )
        .await
        .expect("a draft");
        Model::find_live_preview_by_id(db, 1, "Tok\u{e9}n-1")
            .await
            .expect("the same bytes");
        for other in [
            "",
            "tok\u{e9}n-1",
            "TOK\u{c9}N-1",
            "Token-1",
            // The same letter as e and a combining accent.
            "Toke\u{301}n-1",
            "Tok\u{e9}n-1 ",
            " Tok\u{e9}n-1",
            "Tok\u{e9}n-1\n",
            // Characters that a linguistic order would ignore.
            "Tok\u{e9}n1",
            "Tok\u{e9}n-1\u{200b}",
            "Tok\u{e9}n-%",
            "Tok\u{e9}n-_",
        ] {
            assert!(
                matches!(
                    Model::find_live_preview_by_id(db, 1, other).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{other:?}"
            );
        }
        // Why that is so on every database: the column compares under a
        // deterministic collation, in which only equal bytes are equal.
        let deterministic: bool = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT c.collisdeterministic FROM pg_attribute a \
                 JOIN pg_collation c ON c.oid = a.attcollation \
                 WHERE a.attrelid = 'posts'::regclass AND a.attname = 'preview_token'",
            ))
            .await
            .expect("the collation")
            .expect("one row")
            .try_get_by_index(0)
            .expect("a flag");
        assert!(deterministic);
    })
    .await;
}

/// One page of a public list as the ids of its posts and whether older posts
/// follow.
///
/// - `db`: the test's pool.
/// - `list`: which visible posts the list holds.
/// - `before`: a cursor `YYYY-MM-DD#<id>`, or `None` for the first page.
/// - `limit`: the page size, 1 to 100.
async fn visible_page(
    db: &DatabaseConnection,
    list: VisibleList,
    before: Option<&str>,
    limit: &str,
) -> (Vec<i64>, bool) {
    let page = read_visible_page(db, list, before, limit).await;
    (
        page.posts.rows.iter().map(|row| row.id).collect(),
        page.has_older,
    )
}

/// [`visible_page`]'s read, whole.
async fn read_visible_page(
    db: &DatabaseConnection,
    list: VisibleList,
    before: Option<&str>,
    limit: &str,
) -> VisiblePostPage {
    let keyset = before.map(|text| {
        Cursor::decode(text)
            .map(|cursor| cursor.keyset().expect("a keyset"))
            .expect("a cursor")
    });
    let limit = v1_params::limit(Some(limit)).expect("a limit");
    Model::find_live_visible_page(db, list, keyset, limit)
        .await
        .expect("a page")
}

#[tokio::test]
async fn a_visible_page_starts_below_its_keyset_in_date_then_id_order_with_live_authors_and_labels()
{
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Budapest midnights in summer time. Post 13 is backdated: a higher
        // id than 11 and 12, an older day. 14 is a featured draft, 15 a
        // published post in the trash; author 2 and label 2 are in the trash.
        db.execute_unprepared(
            "INSERT INTO authors (id, name) VALUES (1, 'Alma'), (2, 'Barack'); \
             UPDATE authors SET deleted_at = '2026-12-07 08:00+00' WHERE id = 2; \
             INSERT INTO labels (id, name, color) VALUES (1, 'Hírek', '#123456'), \
             (2, 'Régi', '#654321'); \
             UPDATE labels SET deleted_at = '2026-12-07 08:00+00' WHERE id = 2; \
             INSERT INTO posts (id, title, color, preview_token, published, featured, \
             author_id, date, index_image, deleted_at) VALUES \
             (10, 'A', '#123456', 't10', true, true, 1, '2026-10-01 00:00+02', 'index/a.jpg', NULL), \
             (11, 'B', '#123456', 't11', true, false, 1, '2026-09-01 00:00+02', 'index/a.jpg', NULL), \
             (12, 'C', '#123456', 't12', true, false, 2, '2026-09-01 00:00+02', 'index/a.jpg', NULL), \
             (13, 'D', '#123456', 't13', true, false, 1, '2026-08-01 00:00+02', 'index/a.jpg', NULL), \
             (14, 'E', '#123456', 't14', false, true, 1, '2026-12-01 00:00+01', 'index/a.jpg', NULL), \
             (15, 'F', '#123456', 't15', true, true, 1, '2026-11-01 00:00+01', 'index/a.jpg', \
             '2026-12-07 08:00+00'); \
             INSERT INTO post_labels (post_id, label_id) VALUES (10, 1), (10, 2), (11, 2)",
        )
        .await
        .expect("the posts");

        let whole = read_visible_page(db, VisibleList::All, None, "100").await;
        assert_eq!(
            whole
                .posts
                .rows
                .iter()
                .map(|row| row.id)
                .collect::<Vec<_>>(),
            [10, 12, 11, 13]
        );
        assert!(!whole.has_older);
        let whole = whole.posts;
        let first = &whole.rows[0];
        assert_eq!(
            (
                first.title.as_str(),
                first.color.as_str(),
                first.index_image.as_deref(),
                first.author_id
            ),
            ("A", "#123456", Some("index/a.jpg"), Some(1))
        );
        // The live author and labels only, one read each.
        assert_eq!(whole.authors.keys().copied().collect::<Vec<_>>(), [1]);
        assert_eq!(whole.labels.keys().copied().collect::<Vec<_>>(), [10]);
        assert_eq!(
            whole.labels[&10].iter().map(|label| label.id).collect::<Vec<_>>(),
            [1]
        );

        // The extra row only sets the flag.
        assert_eq!(
            visible_page(db, VisibleList::All, None, "2").await,
            (vec![10, 12], true)
        );
        // `(date, id) < (d, i)`: post 11 on the cursor's day, then the
        // backdated post 13, whose higher id `id < i` alone would skip.
        assert_eq!(
            visible_page(db, VisibleList::All, Some("2026-09-01#12"), "2").await,
            (vec![11, 13], false)
        );
        assert_eq!(
            visible_page(db, VisibleList::All, Some("2026-09-01#11"), "1").await,
            (vec![13], false)
        );
        // Featured: the live, published ones only, the flag within them.
        assert_eq!(
            visible_page(db, VisibleList::Featured, None, "1").await,
            (vec![10], false)
        );
        // An author's posts: the flag within them, although author 2 has the
        // older post 12 between them. Post 14 is a draft, 15 is in the trash.
        assert_eq!(
            visible_page(db, VisibleList::Author(1), None, "2").await,
            (vec![10, 11], true)
        );
        assert_eq!(
            visible_page(db, VisibleList::Author(1), Some("2026-09-01#12"), "2").await,
            (vec![11, 13], false)
        );
        // Whether the author is live is the caller's question: author 2 is in
        // the trash.
        assert_eq!(
            visible_page(db, VisibleList::Author(2), None, "1").await,
            (vec![12], false)
        );
        assert_eq!(
            visible_page(db, VisibleList::Author(3), None, "1").await,
            (vec![], false)
        );
        // Nothing below the cursor: an empty page without authors or labels.
        let empty = read_visible_page(db, VisibleList::All, Some("2026-01-01#99"), "5").await;
        assert!(empty.posts.rows.is_empty() && !empty.has_older);
        assert!(empty.posts.authors.is_empty() && empty.posts.labels.is_empty());
    })
    .await;
}

#[tokio::test]
async fn a_label_s_page_holds_each_visible_post_that_carries_it_once() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // One day a post, the lowest id the newest. Posts 1, 3 and 6 carry
        // label 1: post 1 with two more labels, one of them in the trash. Post
        // 2 carries label 2 alone and 7, the oldest, none; 4 is a draft and 5
        // in the trash, both with label 1. Label 4 is on no post.
        db.execute_unprepared(
            "INSERT INTO authors (id, name) VALUES (1, 'Alma'); \
             INSERT INTO labels (id, name, color, deleted_at) VALUES \
             (1, 'Hírek', '#111111', NULL), (2, 'Sport', '#222222', NULL), \
             (3, 'Régi', '#333333', '2026-12-07 08:00+00'), (4, 'Új', '#444444', NULL); \
             INSERT INTO posts (id, title, color, preview_token, published, author_id, date, \
             index_image, deleted_at) \
             SELECT id, 'Bejegyzés ' || id, '#123456', 't' || id, id <> 4, 1, \
             (DATE '2026-10-20' - id)::timestamp AT TIME ZONE 'Europe/Budapest', 'index/a.jpg', \
             CASE WHEN id = 5 THEN TIMESTAMPTZ '2026-12-07 08:00+00' END \
             FROM generate_series(1, 7) AS id; \
             INSERT INTO post_labels (post_id, label_id) VALUES \
             (1, 1), (1, 2), (1, 3), (2, 2), (3, 1), (3, 3), (4, 1), (5, 1), (6, 1)",
        )
        .await
        .expect("the posts");
        assert_eq!(
            visible_page(db, VisibleList::Label(1), None, "100").await,
            (vec![1, 3, 6], false)
        );
        assert_eq!(
            visible_page(db, VisibleList::Label(2), None, "100").await,
            (vec![1, 2], false)
        );
        // The flag is computed within the label: post 7 is older than all.
        assert_eq!(
            visible_page(db, VisibleList::Label(1), None, "2").await,
            (vec![1, 3], true)
        );
        assert_eq!(
            visible_page(db, VisibleList::Label(1), Some("2026-10-17#3"), "2").await,
            (vec![6], false)
        );
        // Below a post without the label, and below its last one.
        assert_eq!(
            visible_page(db, VisibleList::Label(1), Some("2026-10-18#2"), "1").await,
            (vec![3], true)
        );
        assert_eq!(
            visible_page(db, VisibleList::Label(1), Some("2026-10-14#6"), "2").await,
            (vec![], false)
        );
        // Whether the label is live is the caller's question: label 3 is in
        // the trash and keeps its links. Label 4 has none, 5 does not exist.
        assert_eq!(
            visible_page(db, VisibleList::Label(3), None, "100").await,
            (vec![1, 3], false)
        );
        for id in [4, 5] {
            assert_eq!(
                visible_page(db, VisibleList::Label(id), None, "100").await,
                (vec![], false),
                "label {id}"
            );
        }
        // The page brings every live label of its posts, not the asked one
        // alone, and their author, as every list's does.
        let page = read_visible_page(db, VisibleList::Label(1), None, "100").await;
        let labels: Vec<(i64, Vec<i64>)> = page
            .posts
            .labels
            .iter()
            .map(|(post, labels)| (*post, labels.iter().map(|label| label.id).collect()))
            .collect();
        assert_eq!(labels, [(1, vec![2, 1]), (3, vec![1]), (6, vec![1])]);
        assert_eq!(page.posts.authors.keys().copied().collect::<Vec<_>>(), [1]);
    })
    .await;
}

#[tokio::test]
async fn a_search_page_holds_the_visible_posts_with_the_term_in_any_of_the_three_texts() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // One day a post, the lowest id the newest. Posts 1 to 3 hold the
        // term in one text each, 4 in its body's HTML only, 5 nowhere and with
        // a NULL description, 6 is a draft and 7 in the trash; 8 is the oldest
        // match, below a post without the term.
        db.execute_unprepared(
            "INSERT INTO authors (id, name) VALUES (1, 'Alma'); \
             INSERT INTO posts (id, title, description, content, content_text, color, \
             preview_token, published, author_id, date, index_image, deleted_at) \
             SELECT id, title, description, content, content_text, '#123456', 't' || id, \
             id <> 6, 1, (DATE '2026-10-20' - id)::timestamp AT TIME ZONE 'Europe/Budapest', \
             'index/a.jpg', CASE WHEN id = 7 THEN TIMESTAMPTZ '2026-12-07 08:00+00' END \
             FROM (VALUES \
             (1, 'ŐSZI hét', NULL, NULL, ''), \
             (2, 'B', 'Az őszi szünet', NULL, ''), \
             (3, 'C', '', '<p><b>Ő</b>szi</p>', 'Őszi'), \
             (4, 'D', 'Tavaszi', '<p><img alt=\"őszi\"></p>', ''), \
             (5, 'E', NULL, NULL, ''), \
             (6, 'Őszi vázlat', NULL, NULL, ''), \
             (7, 'Őszi lomtár', NULL, NULL, ''), \
             (8, 'Őszi 50%', NULL, NULL, '')) \
             AS row (id, title, description, content, content_text)",
        )
        .await
        .expect("the posts");
        let search = |term: &str| {
            VisibleList::Search(SearchTerm::parse(term).expect("valid").expect("a term"))
        };

        assert_eq!(
            visible_page(db, search("oszi"), None, "100").await,
            (vec![1, 2, 3, 8], false)
        );
        // The flag is computed within the matches: posts 4 and 5 lie between
        // the third and the last.
        assert_eq!(
            visible_page(db, search("oszi"), None, "3").await,
            (vec![1, 2, 3], true)
        );
        // Below a post without the term.
        assert_eq!(
            visible_page(db, search("oszi"), Some("2026-10-15#5"), "3").await,
            (vec![8], false)
        );
        assert_eq!(
            visible_page(db, search("oszi"), Some("2026-10-12#8"), "3").await,
            (vec![], false)
        );
        // A wildcard is text, and a NULL description is no match of its own.
        assert_eq!(
            visible_page(db, search("%"), None, "100").await,
            (vec![8], false)
        );
        // The page brings its posts' authors, as every list's does.
        let page = read_visible_page(db, search("szünet"), None, "100").await;
        assert_eq!(page.posts.rows.len(), 1);
        assert_eq!(page.posts.authors.keys().copied().collect::<Vec<_>>(), [1]);
    })
    .await;
}

/// Calendar days around each edge that the archive's months must get right,
/// one post each, in no order: the first and last days of months and years,
/// the days when the clocks change, and the ends of what backend3 stores.
const ARCHIVE_DAYS: [&str; 24] = [
    // Around a new year, in winter time.
    "2026-01-01",
    "2025-12-31",
    "2026-01-31",
    "2026-02-01",
    // The leap day and the day after it.
    "2024-02-29",
    "2024-03-01",
    // Spring 2026: the clocks change on 03-29, so March starts in winter
    // time and April in summer time.
    "2026-03-01",
    "2026-03-29",
    "2026-03-30",
    "2026-03-31",
    "2026-04-01",
    // Autumn 2026: the clocks change on 10-25, so October starts in summer
    // time and November in winter time.
    "2026-10-01",
    "2026-10-25",
    "2026-10-26",
    "2026-10-31",
    "2026-11-01",
    // A month edge in summer time.
    "2026-06-30",
    "2026-07-01",
    // The two firsts of a month whose midnight came twice, and the days
    // before them.
    "1945-10-31",
    "1945-11-01",
    "1916-09-30",
    "1916-10-01",
    // The first day of the calendar and the last that backend3 stores (ADR
    // 0041 §2).
    "0001-01-01",
    "2099-12-31",
];

#[tokio::test]
async fn the_archive_counts_and_lists_each_visible_post_in_the_budapest_month_of_its_day() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared("INSERT INTO authors (id, name) VALUES (1, 'Próba szakkör')")
            .await
            .expect("the author");
        // On each day three posts: a published one, a draft and a published
        // one in the trash. Only the first counts.
        let mut values = Vec::new();
        for (index, day) in (1_i64..).zip(ARCHIVE_DAYS) {
            let midnight = day
                .parse::<CalendarDate>()
                .expect("a day")
                .to_midnight()
                .expect("a midnight");
            for (id, published, deleted_at) in [
                (index, true, "NULL"),
                (index + 100, false, "NULL"),
                (index + 200, true, "CURRENT_TIMESTAMP"),
            ] {
                values.push(format!(
                    "({id}, 'P', '#123456', 't{id}', {published}, 1, \
                     to_timestamp({}), 'index/a.jpg', {deleted_at})",
                    midnight.timestamp()
                ));
            }
        }
        db.execute_unprepared(&format!(
            "INSERT INTO posts (id, title, color, preview_token, published, author_id, date, \
             index_image, deleted_at) VALUES {}",
            values.join(", ")
        ))
        .await
        .expect("the posts");

        // The month of each day as the calendar writes it: its first seven
        // characters.
        let mut expected: BTreeMap<&str, Vec<(&str, i64)>> = BTreeMap::new();
        for (id, day) in (1_i64..).zip(ARCHIVE_DAYS) {
            expected.entry(&day[..7]).or_default().push((day, id));
        }

        // Read twice, the second time in a session whose zone is far from
        // the school's: the SQL names the zone, so the session's decides
        // nothing (ADR 0010 point 9).
        let months = Model::count_live_visible_by_month(db)
            .await
            .expect("the months");
        let read: Vec<(String, i64)> = months
            .iter()
            .map(|row| (row.first_day.format("%Y-%m").to_string(), row.posts))
            .collect();
        let counted: Vec<(String, i64)> = expected
            .iter()
            .rev()
            .map(|(month, posts)| {
                let count = i64::try_from(posts.len()).expect("a few posts");
                ((*month).to_owned(), count)
            })
            .collect();
        assert_eq!(read, counted, "the newest month first");
        let elsewhere = db.begin().await.expect("a transaction");
        elsewhere
            .execute_unprepared("SET LOCAL TimeZone = 'Pacific/Chatham'")
            .await
            .expect("another zone");
        assert_eq!(
            Model::count_live_visible_by_month(&elsewhere)
                .await
                .expect("the months"),
            months
        );
        elsewhere.rollback().await.expect("rolled back");

        // Each month lists exactly the posts it counted, by date and id.
        for row in &months {
            let month = CalendarMonth::containing(row.first_day).expect("a public year");
            let posts = Model::find_live_visible_between(db, month.bounds().expect("bounds"))
                .await
                .expect("the month's posts");
            let ids: Vec<i64> = posts.rows.iter().map(|post| post.id).collect();
            let name = row.first_day.format("%Y-%m").to_string();
            let mut listed = expected[name.as_str()].clone();
            listed.sort_unstable_by(|a, b| b.cmp(a));
            assert_eq!(
                ids,
                listed.iter().map(|(_, id)| *id).collect::<Vec<_>>(),
                "{name}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_range_of_dates_takes_its_start_leaves_its_end_and_brings_the_live_authors_and_labels() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Posts 2 and 1 share a day; 4 is on the range's start, 3 on its
        // end. Author 2 and label 2 are in the trash.
        db.execute_unprepared(
            "INSERT INTO authors (id, name) VALUES (1, 'Alma'), (2, 'Barack'); \
             UPDATE authors SET deleted_at = '2026-12-07 08:00+00' WHERE id = 2; \
             INSERT INTO labels (id, name, color) VALUES (1, 'Hírek', '#123456'), \
             (2, 'Régi', '#654321'); \
             UPDATE labels SET deleted_at = '2026-12-07 08:00+00' WHERE id = 2; \
             INSERT INTO posts (id, title, color, preview_token, published, author_id, date, \
             index_image) VALUES \
             (1, 'A', '#123456', 't1', true, 1, '2026-09-10 00:00+02', 'index/a.jpg'), \
             (2, 'B', '#123456', 't2', true, 2, '2026-09-10 00:00+02', 'index/a.jpg'), \
             (3, 'C', '#123456', 't3', true, 1, '2026-10-01 00:00+02', 'index/a.jpg'), \
             (4, 'D', '#123456', 't4', true, 1, '2026-09-01 00:00+02', 'index/a.jpg'); \
             INSERT INTO post_labels (post_id, label_id) VALUES (1, 1), (1, 2), (2, 2), (3, 1)",
        )
        .await
        .expect("the posts");
        let september = CalendarMonth::new(2026, 9)
            .expect("a month")
            .bounds()
            .expect("bounds");
        let posts = Model::find_live_visible_between(db, september)
            .await
            .expect("the posts");
        assert_eq!(
            posts.rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            [2, 1, 4]
        );
        assert_eq!(posts.authors.keys().copied().collect::<Vec<_>>(), [1]);
        assert_eq!(posts.labels.keys().copied().collect::<Vec<_>>(), [1]);
        assert_eq!(
            posts.labels[&1]
                .iter()
                .map(|label| label.id)
                .collect::<Vec<_>>(),
            [1]
        );
        // A month without posts: nothing, and no authors or labels.
        let november = CalendarMonth::new(2026, 11)
            .expect("a month")
            .bounds()
            .expect("bounds");
        let empty = Model::find_live_visible_between(db, november)
            .await
            .expect("no posts");
        assert!(empty.rows.is_empty() && empty.authors.is_empty() && empty.labels.is_empty());
    })
    .await;
}

#[tokio::test]
async fn the_admin_list_orders_searches_and_filters_the_live_posts() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Two authors share a name; 4 and 6 are drafts without a date, and 6
        // has no author; 7 is in the trash.
        db.execute_unprepared(
            "INSERT INTO authors (id, name) VALUES \
             (1, 'Őz szakkör'), (2, 'Csiga kör'), (3, 'Csiga kör'), (4, 'Cukor kör'); \
             INSERT INTO posts (id, title, color, preview_token, published, featured, author_id, \
             date, index_image, deleted_at) VALUES \
             (1, 'Zsák', '#333333', 'a', true, false, 1, '2026-10-23 22:00+00', 'index/c.jpg', NULL), \
             (2, 'Zúgó', '#111111', 'b', true, true, 2, '2026-12-06 23:00+00', 'index/b.jpg', NULL), \
             (3, 'Óra', '#222222', 'c', true, false, 3, '2026-10-23 22:00+00', 'index/a.jpg', NULL), \
             (4, 'Öröm', '#111111', 'd', false, false, 4, NULL, NULL, NULL), \
             (5, 'Őzike', '#111111', 'e', false, false, NULL, '2026-11-14 23:00+00', NULL, NULL), \
             (6, 'Olló', '#111111', 'f', false, false, NULL, NULL, NULL, NULL), \
             (7, 'Őz', '#111111', 'g', false, false, 1, NULL, NULL, '2026-12-07 08:00+00')",
        )
        .await
        .expect("the posts");
        for (raw, ids) in [
            // POS-L03: the latest first, ties by id, the undated drafts last.
            ("", &[2, 5, 3, 1, 6, 4][..]),
            ("sort=date&order=ASC", &[6, 4, 3, 1, 5, 2]),
            ("sort=title", &[6, 3, 4, 5, 2, 1]),
            ("sort=color", &[6, 5, 4, 2, 3, 1]),
            ("sort=index_image", &[3, 2, 1, 6, 5, 4]),
            // „Cukor” before „Csiga”, and the posts without an author last.
            ("sort=author_name", &[4, 3, 2, 1, 6, 5]),
            ("sort=featured&order=DESC", &[2, 6, 5, 4, 3, 1]),
            ("sort=published", &[6, 5, 4, 3, 2, 1]),
            ("sort=id", &[1, 2, 3, 4, 5, 6]),
            // The search by title or author (POS-L01), the drafts (POS-L02).
            ("q=oz", &[5, 1]),
            ("q=CSIGA", &[2, 3]),
            ("published=false", &[5, 6, 4]),
            ("published=true", &[2, 3, 1]),
            ("published=false&q=kor", &[4]),
            ("id=1&id=7", &[1]),
        ] {
            assert_eq!(page(db, raw).await, (ids.to_vec(), ids.len() as u64), "{raw}");
        }
        assert_eq!(page(db, "page=9&published=false").await, (vec![], 3));
    })
    .await;
}

#[tokio::test]
async fn a_row_is_read_by_id_with_its_author_and_labels_and_not_from_the_trash() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_posts(db).await;
        // The label 2 is in the trash; its link stays (ADR 0011 §3).
        db.execute_unprepared(
            "INSERT INTO labels (id, name, color, deleted_at) VALUES \
             (2, 'Törölt', '#123456', '2026-12-07 08:00+00'); \
             INSERT INTO post_labels (post_id, label_id) VALUES (1, 2); \
             DELETE FROM post_labels WHERE post_id = 2",
        )
        .await
        .expect("the links");
        for (id, title, author, label_ids) in [
            (1, "Közzétett", Some((1, "Próba szakkör")), &[1, 2][..]),
            (2, "Piszkozat", None, &[]),
        ] {
            let row = Model::find_live_row_by_id(db, id).await.expect(title);
            assert_eq!((row.id, row.title.as_str()), (id, title));
            assert_eq!(row.author_id.zip(row.author_name.as_deref()), author);
            assert_eq!(row.label_ids, label_ids);
        }
        for missing in [3, 4] {
            assert!(
                matches!(
                    Model::find_live_row_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn seed_posts_skips_live_titles_and_writes_nothing_without_the_author() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Ids that the seed's own inserts do not reach.
        db.execute_unprepared(
            "INSERT INTO authors (id, name) VALUES (900, 'Próba szakkör'); \
             INSERT INTO posts (id, title, color, preview_token, deleted_at) VALUES \
             (900, 'Élő', '#123456', 'egy', NULL), \
             (901, 'Törölt', '#123456', 'ketto', '2026-12-07 08:00+00')",
        )
        .await
        .expect("a live and a trashed post");
        let post = |title, author| SeedPost {
            title,
            author,
            date: None,
            featured: false,
            published: false,
        };
        let seed = [post("Élő", None), post("Törölt", Some("Próba szakkör"))];
        assert_eq!(Model::seed_posts(db, &seed).await.expect("first"), 1);
        assert_eq!(Model::seed_posts(db, &seed).await.expect("second"), 0);

        let unknown = [post("Új", None), post("Másik", Some("Nincs ilyen"))];
        let error = Model::seed_posts(db, &unknown)
            .await
            .expect_err("no author");
        assert!(error.to_string().contains("\"Nincs ilyen\""), "{error}");
        assert_eq!(posts::Entity::find().count(db).await.expect("count"), 3);
    })
    .await;
}

#[tokio::test]
async fn an_insert_leaves_the_unset_columns_to_the_database() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let label = labels::ActiveModel {
            name: Set("Hírek".to_owned()),
            color: Set("#123456".to_owned()),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("a label");
        let post = posts::ActiveModel {
            title: Set("Próba".to_owned()),
            color: Set("#123456".to_owned()),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("a draft");
        assert_eq!(post.images, serde_json::json!([]));
        assert_eq!(post.content_text, "");
        assert!(!post.published && !post.featured);
        assert_eq!(
            (post.content, post.date, post.author_id),
            (None, None, None)
        );
        // One statement, one instant, from PostgreSQL's clock.
        assert_eq!(post.created_at, post.updated_at);

        let link = post_labels::ActiveModel {
            post_id: Set(post.id),
            label_id: Set(label.id),
        }
        .insert(db)
        .await
        .expect("a link");
        assert_eq!((link.post_id, link.label_id), (post.id, label.id));
    })
    .await;
}

#[tokio::test]
async fn an_insert_makes_a_preview_token_of_letters_and_digits_and_nothing_changes_it() {
    // POS-H09, ADR 0018 §1.5: a `+` or a `%` in a token would not survive the
    // decoding of a query string.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let insert = async |token: ActiveValue<String>| {
            posts::ActiveModel {
                title: Set("Próba".to_owned()),
                color: Set("#123456".to_owned()),
                preview_token: token,
                ..Default::default()
            }
            .insert(db)
            .await
            .expect("a draft")
        };
        let mut tokens = BTreeSet::new();
        for _ in 0..50 {
            let token = insert(ActiveValue::NotSet).await.preview_token;
            assert_eq!(token.len(), 32, "{token}");
            assert!(
                token.bytes().all(|byte| byte.is_ascii_alphanumeric()),
                "{token}"
            );
            assert!(tokens.insert(token), "a repeated token");
        }

        // POS-H05: the import's own token stays, also one of 80 characters.
        let legacy = "Aa1".repeat(26) + "Zz";
        let imported = insert(Set(legacy.clone())).await;
        assert_eq!(imported.preview_token, legacy);
        let mut renamed = imported.into_active_model();
        renamed.title = Set("Más".to_owned());
        let renamed = renamed.update(db).await.expect("an update");
        assert_eq!(renamed.preview_token, legacy);
        // An update without the stored row leaves the token unset, as an
        // insert does, and still makes none.
        let partial = posts::ActiveModel {
            id: ActiveValue::Unchanged(renamed.id),
            title: Set("Harmadik".to_owned()),
            ..Default::default()
        };
        let partial = partial.update(db).await.expect("a partial update");
        assert_eq!(
            (partial.title.as_str(), partial.preview_token),
            ("Harmadik", legacy)
        );
    })
    .await;
}

/// The generator that the insert hook and the legacy import share (ADR 0018
/// §1.5): letters and digits only, of the documented length, and no repeat.
#[test]
fn the_token_generator_makes_tokens_of_letters_and_digits_that_do_not_repeat() {
    let tokens: BTreeSet<String> = (0..200).map(|_| posts::new_preview_token()).collect();
    assert_eq!(tokens.len(), 200, "a repeated token");
    for token in &tokens {
        assert_eq!(token.len(), posts::PREVIEW_TOKEN_CHARS, "{token}");
        assert!(
            token.bytes().all(|byte| byte.is_ascii_alphanumeric()),
            "{token}"
        );
    }
}

#[tokio::test]
async fn the_file_owner_registry_finds_a_posts_files_in_their_own_folders() {
    // With the two folders of the production registry swapped, the worker
    // would look for a gallery file in `index_image` and remove it while a
    // post still shows it.
    const INDEX: EntityImageFolder = EntityImageFolder::PostIndexImages;
    const GALLERY: EntityImageFolder = EntityImageFolder::PostImages;
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let trashed_at = "2026-12-07T08:00:00+00:00".parse().expect("an instant");
        for (token, deleted_at) in [("live", None), ("trashed", Some(trashed_at))] {
            let (index, gallery) = (new_name(), new_name());
            posts::ActiveModel {
                title: Set("Próba".to_owned()),
                color: Set("#123456".to_owned()),
                preview_token: Set(token.to_owned()),
                index_image: Set(Some(stored(INDEX, &index))),
                images: Set(serde_json::json!([stored(GALLERY, &gallery)])),
                deleted_at: Set(deleted_at),
                ..Default::default()
            }
            .insert(db)
            .await
            .expect(token);
            for (file, expected) in [
                (path(INDEX, &index), true),
                (path(GALLERY, &gallery), true),
                // The same names in the other folder are other files.
                (path(GALLERY, &index), false),
                (path(INDEX, &gallery), false),
            ] {
                assert_eq!(
                    is_referenced(db, FILE_OWNERS, &file).await.expect("query"),
                    expected,
                    "{token}: {file}"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_posts_and_what_they_refer_to() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        insert_posts(db).await;
        App::truncate(&ctx).await.expect("truncate");
        for left in [
            post_labels::Entity::find().count(db).await,
            posts::Entity::find().count(db).await,
            labels::Entity::find().count(db).await,
            authors::Entity::find().count(db).await,
        ] {
            assert_eq!(left.expect("count"), 0);
        }
    })
    .await;
}
