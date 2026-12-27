//! The legacy data shapes of public-api.md §17.2, from the legacy format through
//! the real import into the answers of `/api/v1`.
//!
//! Every step of the import has its own tests, over its own rows, and most of
//! them look at the database or at the report. What a visitor gets of a legacy
//! row is the sum of the import, the stored form and the endpoint, and that sum
//! is what lets backend2 retire (ADR 0019 §2). So this module writes one source
//! with every shape of §17.2 that an import accepts, imports it once with
//! `apply`, as the cut-over does, and then asks the application over its router.
//!
//! - **The import runs once.** The questions only read, so they share it; one
//!   import per row of the table would multiply the slowest part of the suite.
//! - **Every expected answer is written out**, whole, and never made with a
//!   function of backend3: no address comes from `domain::public_media`, no body
//!   from the normaliser, no order from a query. Each answer is also held to the
//!   schema that the served OpenAPI document declares for its route.
//! - **Every row of the table is asked for.** A question names its row, and at
//!   the end the names must be exactly the rows whose test column names this
//!   test (`domain::legacy_shape_table`). A shape of ADR 0019 §2 that names this
//!   test in §17.2's second table and is no row of the first is held in the same
//!   way, by its number. The variants whose expected answer is that the import
//!   stops have no answer to ask for; the table names their own tests.
//! - **The media rule of §16.4** is held for all answers together: the addresses
//!   that they hold are exactly `{base}/{disk}/{stored value}` of the legacy
//!   rows, percent-encoded (§2.3), and each names a file below `storage_root`, as
//!   does every address in a body. In the rehearsal, V15 and V7 say the same of
//!   every real row; [`a_changed_media_address_fails_both_modes_and_names_no_file`]
//!   breaks V15 in a whole run.
//!
//! The rows are invented.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::Path,
};

use axum::http::StatusCode;
use axum_test::TestServer;
use backend3::controllers::v1::{
    archive::{INDEX_ROUTE as ARCHIVE_ROUTE, MONTH_ROUTE},
    authors::{POSTS_ROUTE as AUTHOR_POSTS_ROUTE, ROUTE as AUTHOR_ROUTE},
    canteen::ROUTE as CANTEEN_ROUTE,
    colleagues::ROUTE as COLLEAGUES_ROUTE,
    events::ROUTE as EVENTS_ROUTE,
    labels::{POSTS_ROUTE as LABEL_POSTS_ROUTE, ROUTE as LABEL_ROUTE},
    menu::ROUTE as MENU_ROUTE,
    pages::ROUTE as PAGE_ROUTE,
    posts::{LIST_ROUTE, ROUTE as POST_ROUTE, SEARCH_ROUTE},
};
use percent_encoding::percent_decode_str;
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use super::{
    import_inline_images::{SQUARE, base64},
    import_mysql::{
        Paths, passed_checks, run_reported, start, target_row_counts, with_importable_source,
        with_source,
    },
    legacy_rows::with_legacy_rows,
};
use crate::{
    domain::legacy_shape_table::{rows_that_name, shapes_that_name},
    support::{
        TestClock, assert_public_not_found,
        openapi_schema::{assert_matches_operation, served_document},
        public_get, with_server_at,
    },
};

/// This module's test in the table of public-api.md §17.2.
const THIS_TEST: &str =
    "import_public_api::one_import_answers_every_legacy_shape_through_the_public_api";

/// `media.public_base_url` of the test configuration.
const MEDIA: &str = "http://localhost/storage";

/// Every value of the source that names a file, with the disk that backend2 put
/// before it: `{base}/{disk}/{value}` is the address that the old site sent. The
/// `a.jpg` of §17.2's gallery is here 32 times that letter, because a post's
/// file has 32 hexadecimal digits for a name (data-migration.md §6.1).
const LEGACY_FILES: [(&str, &str); 23] = [
    ("authors_images", "próba író.JPG"),
    ("colleagues_images", "cinege.png"),
    ("posts_images", "index/00000000000000000000000000000020.jpg"),
    ("posts_images", "index/00000000000000000000000000000021.jpg"),
    ("posts_images", "index/00000000000000000000000000000022.jpg"),
    ("posts_images", "index/00000000000000000000000000000023.jpg"),
    ("posts_images", "index/00000000000000000000000000000024.jpg"),
    ("posts_images", "index/00000000000000000000000000000025.jpg"),
    ("posts_images", "index/00000000000000000000000000000026.jpg"),
    ("posts_images", "index/00000000000000000000000000000027.jpg"),
    ("posts_images", "index/00000000000000000000000000000028.jpg"),
    ("posts_images", "index/00000000000000000000000000000029.jpg"),
    ("posts_images", "index/00000000000000000000000000000030.JPG"),
    ("posts_images", "index/00000000000000000000000000000031.jpg"),
    ("posts_images", "index/00000000000000000000000000000034.jpg"),
    ("posts_images", "index/00000000000000000000000000000035.jpg"),
    ("posts_images", "index/00000000000000000000000000000036.jpg"),
    ("posts_images", "index/00000000000000000000000000000037.jpg"),
    ("posts_images", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.jpg"),
    ("posts_images", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.jpg"),
    ("posts_images", "cccccccccccccccccccccccccccccccc.jpg"),
    ("posts_images", "dddddddddddddddddddddddddddddddd.png"),
    ("posts_images", "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee.pdf"),
];

/// The files that the bodies name below `uploads/`, which the old admin's file
/// manager wrote.
const BODY_FILES: [&str; 3] = ["a.jpg", "csoport.jpg", "tablo.jpg"];

/// The embed of `AbCdEfGhIjK` in the editor's form (editor.md §3.7).
const YOUTUBE: &str = r#"<p data-youtube-video=""><iframe src="https://www.youtube-nocookie.com/embed/AbCdEfGhIjK" width="640" height="360" title="Videó" style="aspect-ratio: 16 / 9; height: auto; max-width: 640px; min-height: 200px; width: 100%" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share" allowfullscreen="" referrerpolicy="strict-origin-when-cross-origin"></iframe></p>"#;

/// The board `abc123def456`, 400 px high, in the editor's form (editor.md §3.7).
const PADLET: &str = r#"<p data-padlet-embed=""><iframe src="https://padlet.com/embed/abc123def456" width="100%" height="400" title="Padlet" style="height: 400px; width: 100%" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share" allowfullscreen="" referrerpolicy="strict-origin-when-cross-origin"></iframe></p>"#;

/// The style of an image of a body (editor.md §3.7).
const IMAGE_STYLE: &str = "display: block; height: auto; margin: 0 auto; max-width: 100%";

/// The legacy preview token of the draft `id`, 80 letters and digits. It is made
/// here, because a literal of that length would look like a committed key to
/// `boot::published_keys`.
fn token(id: i64) -> String {
    format!("Ab3x{id}Z9").repeat(10)
}

/// The visible posts of the source, the newest first (public-api.md §5.1), by
/// the dates that the import gives them: 34 has the date of its D5 entry, 22 and
/// 23 one date, and the last two are older than posts with lower ids.
const NEWEST_FIRST: [i64; 16] = [
    34, 37, 35, 31, 30, 29, 28, 27, 26, 25, 24, 23, 22, 20, 21, 36,
];

/// The entries of the synthetic resolution list.
const RESOLUTIONS: &str = r#"version = 1

[[post_date_shift]]
post_id = 21
expect_date = 2021-09-30

[[post_author]]
post_id = 26
expect_author_id = "none"
set_author = 6

[[post_author]]
post_id = 27
expect_author_id = "none"
set_author = "generic"

[[post_index_image]]
post_id = 28
expect_index_image = "index/00000000000000000000000000000028.jpg"

[[post_sentinel_date]]
post_id = 32
expect_date = 1970-01-01

[[post_sentinel_date]]
post_id = 34
expect_date = 1970-01-01
set_date = 2022-06-03

[[label_duplicate]]
expect_ids = [1, 2]
keep = 1

[[canteen_duplicate]]
date = 2021-11-24
expect_ids = [21, 22]
keep = 21

[[canteen_duplicate]]
date = 2022-04-01
expect_ids = [23, 24]
keep = 24

[[menu_unpositioned]]
parent_id = 40
expect_null_lft = [44, 46]
served_order = [46, 44]
"#;

/// A row of `posts_data`. No text may hold an apostrophe or a backslash.
struct LegacyPost {
    id: u32,
    title: &'static str,
    body: Option<String>,
    index_image: Option<&'static str>,
    author: Option<u32>,
    images: &'static str,
    date: Option<&'static str>,
    /// The day on which the row was made, at 10:00 UTC.
    created: &'static str,
    /// Whether the row has the preview token of its id.
    has_token: bool,
    published: bool,
}

impl LegacyPost {
    /// A published post of `date` with nothing odd in it; its index image is the
    /// one of its id.
    fn new(id: u32, title: &'static str, date: &'static str) -> Self {
        let own = format!("index/{id:032}.");
        let index_image = LEGACY_FILES.iter().find(|(_, file)| file.starts_with(&own));
        Self {
            id,
            title,
            body: Some("<p>Sz&ouml;veg</p>".to_owned()),
            index_image: index_image.map(|(_, file)| *file),
            author: Some(4),
            images: "[]",
            date: Some(date),
            created: date,
            has_token: false,
            published: true,
        }
    }

    /// The post with `body`.
    fn with_body(self, body: impl Into<String>) -> Self {
        Self {
            body: Some(body.into()),
            ..self
        }
    }

    /// A draft without an author and an index image that its token opens.
    fn draft(id: u32, title: &'static str, date: Option<&'static str>) -> Self {
        Self {
            author: None,
            date,
            has_token: true,
            published: false,
            ..Self::new(id, title, "2022-03-16")
        }
    }

    /// The row's `INSERT`.
    fn sql(&self) -> String {
        let text =
            |value: Option<&str>| value.map_or("NULL".to_owned(), |text| format!("'{text}'"));
        format!(
            "INSERT INTO posts_data (id, title, color, description, content, index_image, \
             author_id, images, date, created_at, updated_at, featured, published, previewToken) \
             VALUES ({}, '{}', '#1e88E5', '', {}, {}, {}, '{}', {}, '{created} 10:00:00', \
             '{created} 10:00:00', 0, {}, {}); ",
            self.id,
            self.title,
            text(self.body.as_deref()),
            text(self.index_image),
            self.author.map_or("NULL".to_owned(), |id| id.to_string()),
            self.images,
            text(self.date),
            u8::from(self.published),
            text(self.has_token.then(|| token(self.id.into())).as_deref()),
            created = self.created,
        )
    }
}

/// The posts, by the rows of §17.2 that they are about.
fn legacy_posts() -> Vec<LegacyPost> {
    let video = "https://www.youtube.com/embed/AbCdEfGhIjK";
    vec![
        LegacyPost::new(20, "Betűk", "2022-03-01")
            .with_body("<p>Eredm&eacute;nyek &ouml;sszes&iacute;t&eacute;se: ő és ű</p>"),
        LegacyPost {
            created: "2021-10-01",
            ..LegacyPost::new(21, "Egy nappal korábban", "2021-09-30")
        },
        LegacyPost::new(22, "Középen", "2022-03-05").with_body(format!(
            "<center>\n<p><iframe width=\"789\" height=\"444\" src=\"{video}\" \
             title=\"YouTube video player\" frameborder=\"0\" allowfullscreen></iframe></p>\n\
             </center>"
        )),
        LegacyPost::new(23, "Beágyazva", "2022-03-05").with_body(format!(
            "<p>A felv&eacute;tel:</p><div data-oembed-url=\"https://youtu.be/AbCdEfGhIjK\">\
             <div style=\"max-width:320px;margin:auto;\"><iframe scrolling=\"no\" \
             src=\"{video}?rel=0\" tabindex=\"-1\"></iframe></div></div>"
        )),
        LegacyPost::new(24, "Képpel", "2022-03-06").with_body(format!(
            "<p>Egy k&eacute;p: <img src=\"data:image/png;base64,{}\" alt=\"Négyzet\"></p>",
            base64(SQUARE)
        )),
        LegacyPost::new(25, "Régi címmel", "2022-03-07").with_body(
            "<p><img src=\"https://backend.verseghy-gimnazium.net/storage/uploads/a.jpg\" \
             alt=\"K&eacute;p\"></p>",
        ),
        LegacyPost {
            author: None,
            ..LegacyPost::new(26, "Névvel", "2022-03-08")
        },
        LegacyPost {
            author: None,
            ..LegacyPost::new(27, "Név nélkül", "2022-03-09")
        },
        LegacyPost::new(28, "Pótolt képpel", "2022-03-10"),
        LegacyPost {
            body: None,
            ..LegacyPost::new(29, "Szöveg nélkül", "2022-03-11")
        },
        LegacyPost {
            images: concat!(
                r#"{"10": "cccccccccccccccccccccccccccccccc.jpg", "#,
                r#""2": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.jpg", "#,
                r#""0": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.jpg"}"#,
            ),
            ..LegacyPost::new(30, "Galéria", "2022-03-12")
        },
        LegacyPost {
            images: r#"["dddddddddddddddddddddddddddddddd.png", "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee.pdf"]"#,
            ..LegacyPost::new(31, "Melléklet", "2022-03-13")
        },
        LegacyPost::draft(32, "Vázlat 1970-ből", Some("1970-01-01")),
        LegacyPost::draft(33, "Vázlat dátum nélkül", None),
        LegacyPost {
            created: "2022-06-02",
            ..LegacyPost::new(34, "Dátumot kapott", "1970-01-01")
        },
        LegacyPost::new(35, "Méretek", "2022-03-14").with_body(
            "<p><img alt=\"Csoport\" src=\"/storage/uploads/csoport.jpg\" \
             style=\"float:left; height:200px; margin:5px; width:300px\" />A k&eacute;pen a \
             d&iacute;jazottak.</p><p><img alt=\"Tabl&oacute;\" \
             src=\"/storage/uploads/tablo.jpg\" style=\"height:800px; width:1200px\" /></p>\
             <table style=\"width:1000px\"><tbody><tr><td>Cella</td></tr></tbody></table>",
        ),
        LegacyPost {
            created: "2022-03-15",
            ..LegacyPost::new(36, "Visszadátumozva", "2020-01-10")
        },
        LegacyPost::new(37, "Ötletfal", "2022-03-15").with_body(
            "<p>&Iacute;rjatok:</p><iframe src=\"https://padlet.com/embed/abc123def456\" \
             width=\"100%\" height=\"400\" frameborder=\"0\"></iframe>",
        ),
    ]
}

/// The whole source.
///
/// `menu_items` stores its rows in the order of the inserts, as after a dump:
/// 46 and 44, which have no position, are served in that order.
fn legacy_rows() -> String {
    let posts: String = legacy_posts().iter().map(LegacyPost::sql).collect();
    let extras = r#"{"meta_title": null, "meta_keywords": null, "meta_description": null}"#;
    let mut pages = String::new();
    for (id, slug, body) in [
        (
            3,
            "hazirend",
            "<p>Eredm&eacute;nyek &ouml;sszes&iacute;t&eacute;se: ő és ű</p>",
        ),
        (5, "tovabbi", "<p>Sz&ouml;veg</p>"),
        (14, "regi-oldal", "<p>Sz&ouml;veg</p>"),
    ] {
        // Writing into a `String` cannot fail.
        let _ = write!(
            pages,
            "INSERT INTO pages (id, template, name, title, slug, content, extras, created_at, \
             updated_at) VALUES ({id}, 'page', 'Belső név {id}', 'Oldal {id}', '{slug}', '{body}', \
             '{extras}', '2020-01-08 09:00:00', '2023-05-04 10:20:30'); "
        );
    }
    format!(
        "INSERT INTO posts_authors (id, name, description, image) VALUES \
         (4, 'Próba Író', 'Régi szerző', 'próba író.JPG'), (6, 'Minta Szerző', NULL, NULL); \
         INSERT INTO posts_labels (id, name, color) VALUES (1, 'Hírek', '#111111'), \
         (2, 'HÍREK', '#222222'), (3, 'Sport', '#333333'); {posts}\
         INSERT INTO posts_pivot_labels_data (labels_id, posts_id) VALUES \
         (1, 20), (2, 21), (1, 22), (2, 22), (3, 22); \
         INSERT INTO canteen_menus (id, menu, type, created_at, updated_at) VALUES \
         (1, 'Gulyásleves', 0, '2019-08-29 06:00:00', '2019-08-29 06:00:00'), \
         (2, 'Rántott sajt', 1, '2019-08-29 06:01:00', '2019-08-29 06:01:00'), \
         (3, 'Palacsinta', 2, '2019-08-29 06:02:00', '2019-08-29 06:02:00'); \
         INSERT INTO canteen_data (id, date, created_at, updated_at) VALUES \
         (11, '2019-09-03', '2019-08-30 08:15:00', '2019-08-30 08:15:00'), \
         (12, '2019-09-04', '2019-08-30 08:15:00', '2019-08-30 08:15:00'), \
         (21, '2021-11-24', '2021-11-19 08:15:00', '2021-11-19 08:15:00'), \
         (22, '2021-11-24', '2021-11-19 08:16:00', '2021-11-19 08:16:00'), \
         (23, '2022-04-01', '2022-03-25 08:15:00', '2022-03-25 08:15:00'), \
         (24, '2022-04-01', '2022-03-25 08:16:00', '2022-03-25 08:16:00'), \
         (31, '2020-12-31', '2020-12-18 08:15:00', '2020-12-18 08:15:00'); \
         INSERT INTO canteen_pivot_menus_data (data_id, menu_id) VALUES (11, 2), (21, 1), \
         (21, 2), (22, 2), (22, 1), (23, 1), (23, 2), (24, 3), (24, 2), (24, 1), (31, 1), (31, 3); \
         INSERT INTO events_data (id, date_from, date_to, title, description, color, created_at, \
         updated_at) VALUES \
         (3, '2019-03-15 00:00:52', '2019-03-15 23:59:00', 'Tavasz', NULL, '#43a047', \
         '2019-01-04 08:30:00', '2019-01-04 08:30:00'), \
         (9, '2019-03-31 00:00:00', '2019-03-31 23:59:00', 'Óraátállítás', 'Rövid nap', '#43a047', \
         '2019-01-04 08:30:00', '2019-01-04 08:30:00'), \
         (5, '2019-07-01 23:59:00', '2019-07-02 10:00:00', 'Nyár', NULL, '#43a047', \
         '2019-01-04 08:30:00', '2019-01-04 08:30:00'), \
         (11, '2019-10-27 02:30:07', '2019-10-27 03:15:00', 'Ősz', NULL, '#43a047', \
         '2019-01-04 08:30:00', '2019-01-04 08:30:00'), \
         (8, '2019-12-01 00:01:00', '2019-12-01 23:59:59', 'Tél', NULL, '#43a047', \
         '2019-01-04 08:30:00', '2019-01-04 08:30:00'); \
         INSERT INTO colleagues_data (id, name, jobs, image, category) VALUES \
         (1, 'Dr. Cinege Bálint', 'magyar', 'cinege.png', 1), (2, 'Cukor Dénes', NULL, NULL, 0), \
         (3, 'Ábrahám Éva', '', NULL, 4); {pages}\
         INSERT INTO menu_items (id, name, type, link, page_id, parent_id, lft) VALUES \
         (46, 'Később', 'internal_link', '/kesobb', NULL, 40, NULL), \
         (40, 'Rólunk', 'page_link', NULL, 3, NULL, 1), \
         (44, 'További', 'page_link', NULL, 5, 40, NULL), \
         (43, 'Munkatársak', 'internal_link', '/misc/colleagues', 1, 40, 2), \
         (41, 'Külső', 'external_link', 'https://example.org/', NULL, NULL, 9), \
         (45, 'Harmadik', 'internal_link', '/harmadik', NULL, 40, 7), \
         (42, 'Második', 'internal_link', '/masodik', NULL, 40, 5);"
    )
}

/// Writes every file that the source names below `storage`.
fn write_files(storage: &Path) {
    let uploads = BODY_FILES.map(|name| ("uploads", name));
    for (disk, file) in LEGACY_FILES.into_iter().chain(uploads) {
        let path = storage.join(disk).join(file);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folders");
        fs::write(path, b"a file").expect("a file");
    }
}

/// The application after the import, and what it was asked.
struct Site<'s> {
    server: &'s TestServer,
    /// The served OpenAPI document.
    document: Value,
    /// The run's `storage_root`.
    storage: &'s Path,
    /// The rows of §17.2 that a question named.
    asked: BTreeSet<String>,
    /// The shapes of ADR 0019 §2 without such a row that a question named.
    shapes: BTreeSet<u32>,
    /// Every absolute media address in an answer so far.
    addresses: BTreeSet<String>,
    /// The expected answer of each visible post that was asked for.
    posts: BTreeMap<i64, Value>,
}

impl Site<'_> {
    /// Says that the questions which follow are about the row `title` of §17.2.
    fn row(&mut self, title: &str) {
        assert!(self.asked.insert(title.to_owned()), "{title} is asked once");
    }

    /// Says that the next question is about the shape `number` of ADR 0019 §2,
    /// which is in §17.2's second table only.
    fn shape(&mut self, number: u32) {
        assert!(self.shapes.insert(number), "shape {number} is asked once");
    }

    /// The body of the `200` that `path`, a path of the route `template`, gets.
    /// It matches the route's schema, and every file that it names exists.
    async fn get(&mut self, template: &str, path: &str) -> Value {
        let response = public_get(self.server, path).await;
        assert_eq!(response.status_code(), StatusCode::OK, "{path}");
        let body: Value = response.json();
        assert_matches_operation(&self.document, template, StatusCode::OK, &body, path);
        self.look_at_files(&body, path);
        body
    }

    /// Holds the answer of `path` to `expected`.
    async fn expect(&mut self, template: &str, path: &str, expected: &Value) {
        assert_eq!(self.get(template, path).await, *expected, "{path}");
    }

    /// Asserts that `path` gets the `404` of a record that never existed.
    async fn expect_not_found(&self, path: &str) {
        assert_public_not_found(&public_get(self.server, path).await, path);
    }

    /// Holds the visible post of `expected` to it, whole.
    async fn expect_post(&mut self, expected: Value) {
        let id = expected["id"].as_i64().expect("an id");
        self.expect(POST_ROUTE, &format!("/api/v1/posts/{id}"), &expected)
            .await;
        self.posts.insert(id, expected);
    }

    /// Holds the paged list at `path` to the cards of the posts `ids`, each of
    /// which was asked for before.
    async fn expect_list(&mut self, template: &str, path: &str, ids: &[i64]) {
        let page = self.get(template, path).await;
        assert_eq!(page["items"], self.cards(ids), "{path}");
        assert_eq!(page["pageInfo"]["hasPreviousPage"], false, "{path}");
    }

    /// The posts `ids` as items of a list (public-api.md §6.1): what their
    /// expected answers hold but for the body, the gallery and the author's
    /// introduction.
    fn cards(&self, ids: &[i64]) -> Value {
        ids.iter()
            .map(|id| {
                let mut card = self.posts[id].clone();
                let members = card.as_object_mut().expect("a post");
                members.remove("content");
                members.remove("images");
                members["author"]
                    .as_object_mut()
                    .expect("an author")
                    .remove("description");
                card
            })
            .collect()
    }

    /// Records every media address in `value` and asserts that each names a file
    /// below the media root, a root-relative one in a body included.
    fn look_at_files(&mut self, value: &Value, path: &str) {
        match value {
            Value::Array(values) => {
                for value in values {
                    self.look_at_files(value, path);
                }
            }
            Value::Object(members) => {
                for value in members.values() {
                    self.look_at_files(value, path);
                }
            }
            Value::String(text) => {
                if let Some(file) = text.strip_prefix(MEDIA) {
                    self.assert_file(file, path);
                    self.addresses.insert(text.clone());
                }
                for rest in text.split("=\"/storage").skip(1) {
                    let file = rest.split('"').next().expect("a value");
                    self.assert_file(file, path);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }

    /// Asserts that `file`, the part of an address after `/storage`, is a file.
    fn assert_file(&self, file: &str, path: &str) {
        let file = percent_decode_str(file).decode_utf8().expect("UTF-8");
        let stored = self.storage.join(file.trim_start_matches('/'));
        assert!(
            stored.is_file(),
            "{path}: {file} is not below the media root"
        );
    }
}

/// The answer of a visible post of author 4 with nothing odd in it, but for the
/// members `own`.
fn post(id: i64, title: &str, date: &str, own: Value) -> Value {
    let mut post = json!({
        "id": id,
        "title": title,
        "description": null,
        "color": "#1e88E5",
        "date": date,
        "indexImage": format!("{MEDIA}/posts_images/index/{id:032}.jpg"),
        "author": {
            "id": 4, "name": "Próba Író", "description": "Régi szerző",
            "image": "http://localhost/storage/authors_images/pr%C3%B3ba%20%C3%ADr%C3%B3.JPG",
        },
        "labels": [],
        "content": "<p>Szöveg</p>",
        "images": [],
    });
    let members = post.as_object_mut().expect("an object");
    let Value::Object(own) = own else {
        panic!("the members of post {id}");
    };
    members.extend(own);
    post
}

/// The row about the embeds, of both services.
async fn ask_for_the_embeds(site: &mut Site<'_>) {
    site.row("Legacy embeds and `<center>`");
    let sport = json!({ "id": 3, "name": "Sport", "color": "#333333" });
    let news = json!({ "id": 1, "name": "Hírek", "color": "#111111" });
    // A post with several labels: the one with the greater id comes first.
    site.shape(20);
    site.expect_post(post(
        22,
        "Középen",
        "2022-03-05",
        json!({ "content": YOUTUBE, "labels": [sport, news] }),
    ))
    .await;
    site.expect_post(post(
        23,
        "Beágyazva",
        "2022-03-05",
        json!({ "content": format!("<p>A felvétel:</p>{YOUTUBE}") }),
    ))
    .await;
    site.expect_post(post(
        37,
        "Ötletfal",
        "2022-03-15",
        json!({ "content": format!("<p>Írjatok:</p>{PADLET}") }),
    ))
    .await;
}

/// The other rows about bodies: entities, inline images, the dead host, no body,
/// and the sizes and floats that content-v1 does not keep.
async fn ask_for_the_bodies(site: &mut Site<'_>) {
    site.row("Entity-encoded body");
    let decoded = "<p>Eredmények összesítése: ő és ű</p>";
    let news = json!({ "id": 1, "name": "Hírek", "color": "#111111" });
    site.expect_post(post(
        20,
        "Betűk",
        "2022-03-01",
        json!({ "content": decoded, "labels": [news] }),
    ))
    .await;
    for q in ["eredmenyek", "%C3%B6sszes%C3%ADt%C3%A9s"] {
        site.expect_list(SEARCH_ROUTE, &format!("{SEARCH_ROUTE}?q={q}"), &[20])
            .await;
    }
    site.expect(
        PAGE_ROUTE,
        "/api/v1/pages/hazirend",
        &page(3, "hazirend", decoded),
    )
    .await;

    site.row("Inline `data:` images");
    let file = "/storage/uploads/posts/24/inline-1.png";
    site.expect_post(post(
        24,
        "Képpel",
        "2022-03-06",
        json!({ "content": format!(
            r#"<p>Egy kép:</p><p><img src="{file}" alt="Négyzet" style="{IMAGE_STYLE}"></p>"#
        ) }),
    ))
    .await;
    let written = fs::read(site.storage.join("uploads/posts/24/inline-1.png"));
    assert_eq!(written.expect("the file of the image"), SQUARE);

    site.row("Links to the dead host");
    site.expect_post(post(
        25,
        "Régi címmel",
        "2022-03-07",
        json!({ "content": format!(
            r#"<p><img src="/storage/uploads/a.jpg" alt="Kép" style="{IMAGE_STYLE}"></p>"#
        ) }),
    ))
    .await;

    site.row("Published post with NULL body (D4)");
    site.expect_post(post(
        29,
        "Szöveg nélkül",
        "2022-03-11",
        json!({ "content": "" }),
    ))
    .await;

    for title in [
        "Tables stretched to 1000 px",
        "Floated images",
        "Images wider than 700 px",
    ] {
        site.row(title);
    }
    site.expect_post(post(
        35,
        "Méretek",
        "2022-03-14",
        json!({ "content": format!(
            r#"<p><img src="/storage/uploads/csoport.jpg" alt="Csoport" width="300" height="200" style="{IMAGE_STYLE}; width: 300px"></p><p>A képen a díjazottak.</p><p><img src="/storage/uploads/tablo.jpg" alt="Tabló" width="1200" height="800" style="{IMAGE_STYLE}; width: 1200px"></p><table style="border-collapse: collapse; max-width: fit-content"><tbody style="display: table-row-group"><tr><td>Cella</td></tr></tbody></table>"#
        ) }),
    ))
    .await;
}

/// The rows about the authors, the images and the dates of published posts.
async fn ask_for_the_published_posts(site: &mut Site<'_>) {
    site.row("Published post without author (D2)");
    let named = json!({ "id": 6, "name": "Minta Szerző", "description": null, "image": null });
    // The legacy table gives the id 7 next.
    let generic = json!({ "id": 7, "name": "Szerkesztőség", "description": null, "image": null });
    for (id, title, date, author) in [
        (26, "Névvel", "2022-03-08", named),
        (27, "Név nélkül", "2022-03-09", generic),
    ] {
        site.expect_post(post(id, title, date, json!({ "author": author })))
            .await;
        let path = format!("/api/v1/authors/{}", author["id"]);
        site.expect(AUTHOR_ROUTE, &path, &author).await;
        site.expect_list(AUTHOR_POSTS_ROUTE, &format!("{path}/posts"), &[id])
            .await;
    }

    site.row("Published post without index image (D3)");
    site.expect_post(post(28, "Pótolt képpel", "2022-03-10", json!({})))
        .await;

    site.row("Object-shaped gallery");
    site.row("Upper-case extensions");
    site.expect_post(post(
        30,
        "Galéria",
        "2022-03-12",
        json!({
            "indexImage":
                "http://localhost/storage/posts_images/index/00000000000000000000000000000030.JPG",
            "images": [
                "http://localhost/storage/posts_images/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.jpg",
                "http://localhost/storage/posts_images/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.jpg",
                "http://localhost/storage/posts_images/cccccccccccccccccccccccccccccccc.jpg",
            ],
        }),
    ))
    .await;

    site.row("Non-image gallery entries");
    site.expect_post(post(
        31,
        "Melléklet",
        "2022-03-13",
        json!({ "images": [
            "http://localhost/storage/posts_images/dddddddddddddddddddddddddddddddd.png",
            "http://localhost/storage/posts_images/eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee.pdf",
        ] }),
    ))
    .await;

    site.row("1970 date on a published post (D5)");
    site.expect_post(post(34, "Dátumot kapott", "2022-06-03", json!({})))
        .await;
    let june = site.cards(&[34]);
    site.expect(MONTH_ROUTE, "/api/v1/archive/2022/6", &june)
        .await;

    site.row("Posts dated one day early (D1)");
    let news = json!({ "id": 1, "name": "Hírek", "color": "#111111" });
    site.expect_post(post(
        21,
        "Egy nappal korábban",
        "2021-10-01",
        json!({ "labels": [news] }),
    ))
    .await;
    let october = site.cards(&[21]);
    site.expect(MONTH_ROUTE, "/api/v1/archive/2021/10", &october)
        .await;
    site.expect(MONTH_ROUTE, "/api/v1/archive/2021/9", &json!([]))
        .await;
}

/// The rows about the drafts, which only their preview tokens open: their day is
/// today by the application's clock, and moves with it.
async fn ask_for_the_drafts(site: &mut Site<'_>, clock: &TestClock) {
    for title in [
        "Draft without author",
        "1970 and NULL dates on drafts (D5)",
        "Legacy preview token",
    ] {
        site.row(title);
    }
    for (now, today) in [
        (start(), "2026-10-31"),
        // 00:30 on the next day in Budapest, in winter time.
        (
            "2026-11-01T23:30:00Z".parse().expect("RFC 3339"),
            "2026-11-02",
        ),
    ] {
        clock.set(now);
        for (id, title) in [(32, "Vázlat 1970-ből"), (33, "Vázlat dátum nélkül")] {
            let path = format!("/api/v1/posts/{id}");
            site.expect_not_found(&path).await;
            let expected = post(
                id,
                title,
                today,
                json!({ "indexImage": null, "author": null }),
            );
            site.expect(
                POST_ROUTE,
                &format!("{path}?token={}", token(id)),
                &expected,
            )
            .await;
        }
    }
    // Each token opens its own draft only.
    site.expect_not_found(&format!("/api/v1/posts/32?token={}", token(33)))
        .await;
}

/// The label row, and what holds for all posts together: the archive, and a walk
/// over the whole list, whose order is neither that of the ids nor its reverse.
async fn ask_for_the_lists(site: &mut Site<'_>) {
    site.row("Duplicate label names (D8)");
    let kept = json!({ "id": 1, "name": "Hírek", "color": "#111111" });
    site.expect(LABEL_ROUTE, "/api/v1/labels/1", &kept).await;
    site.expect_list(LABEL_POSTS_ROUTE, "/api/v1/labels/1/posts", &[22, 20, 21])
        .await;
    site.expect_list(LABEL_POSTS_ROUTE, "/api/v1/labels/3/posts", &[22])
        .await;
    for path in ["/api/v1/labels/2", "/api/v1/labels/2/posts"] {
        site.expect_not_found(path).await;
    }

    site.expect_post(post(36, "Visszadátumozva", "2020-01-10", json!({})))
        .await;
    site.expect(
        ARCHIVE_ROUTE,
        ARCHIVE_ROUTE,
        &json!([
            { "year": 2022, "month": 6, "count": 1 },
            { "year": 2022, "month": 3, "count": 13 },
            { "year": 2021, "month": 10, "count": 1 },
            { "year": 2020, "month": 1, "count": 1 },
        ]),
    )
    .await;
    // The dates of the posts are not in the order of their ids.
    site.shape(9);
    let mut walked = Vec::new();
    let mut path = format!("{LIST_ROUTE}?limit=2");
    loop {
        let page = site.get(LIST_ROUTE, &path).await;
        walked.extend(page["items"].as_array().expect("items").iter().cloned());
        if page["pageInfo"]["hasPreviousPage"] == false {
            break;
        }
        let cursor = page["pageInfo"]["endCursor"].as_str().expect("a cursor");
        path = format!("{LIST_ROUTE}?limit=2&before={}", cursor.replace('#', "%23"));
        assert!(walked.len() < 100, "the walk ends");
    }
    assert_eq!(Value::from(walked), site.cards(&NEWEST_FIRST));
}

/// The answer of a page (public-api.md §6.9).
fn page(id: i64, slug: &str, content: &str) -> Value {
    json!({
        "id": id, "template": "page", "name": format!("Oldal {id}"), "title": format!("Oldal {id}"),
        "slug": slug, "content": content, "extras": {}, "seoDescription": null,
    })
}

/// The rows about the pages and their menu.
async fn ask_for_the_pages(site: &mut Site<'_>) {
    site.row("Page `extras`");
    let linked = page(5, "tovabbi", "<p>Szöveg</p>");
    site.expect(PAGE_ROUTE, "/api/v1/pages/tovabbi", &linked)
        .await;
    // The menu below has no item for page 14.
    site.shape(16);
    let unlinked = page(14, "regi-oldal", "<p>Szöveg</p>");
    site.expect(PAGE_ROUTE, "/api/v1/pages/regi-oldal", &unlinked)
        .await;

    site.row("Menu items without a position (D9)");
    site.row("`internal_link` with a dangling `page_id`");
    let link = |id: i64, name: &str, link: &str| {
        json!({
            "id": id, "name": name, "type": "internal_link", "link": link, "slug": null,
            "children": [],
        })
    };
    site.expect(
        MENU_ROUTE,
        MENU_ROUTE,
        &json!([
            {
                "id": 40, "name": "Rólunk", "type": "page_link", "link": null, "slug": "hazirend",
                "children": [
                    link(46, "Később", "/kesobb"),
                    {
                        "id": 44, "name": "További", "type": "page_link", "link": null,
                        "slug": "tovabbi", "children": [],
                    },
                    link(43, "Munkatársak", "/misc/colleagues"),
                    link(42, "Második", "/masodik"),
                    link(45, "Harmadik", "/harmadik"),
                ],
            },
            {
                "id": 41, "name": "Külső", "type": "external_link", "link": "https://example.org/",
                "slug": null, "children": [],
            },
        ]),
    )
    .await;
}

/// The rows about the canteen.
async fn ask_for_the_canteen(site: &mut Site<'_>) {
    let soup = json!({ "id": 1, "menu": "Gulyásleves", "type": 0 });
    let main = json!({ "id": 2, "menu": "Rántott sajt", "type": 1 });
    let dessert = json!({ "id": 3, "menu": "Palacsinta", "type": 2 });
    site.row("Duplicate canteen days (D6)");
    for (path, day) in [
        (
            "/api/v1/canteen/2021/47",
            json!({ "id": 21, "date": "2021-11-24", "menus": [soup, main] }),
        ),
        (
            "/api/v1/canteen/2022/13",
            json!({ "id": 24, "date": "2022-04-01", "menus": [soup, main, dessert] }),
        ),
    ] {
        site.expect(CANTEEN_ROUTE, path, &json!([day])).await;
    }
    site.row("Days breaking the 2-3 dish rule (D7)");
    site.expect(
        CANTEEN_ROUTE,
        "/api/v1/canteen/2019/36",
        &json!([
            { "id": 11, "date": "2019-09-03", "menus": [main] },
            { "id": 12, "date": "2019-09-04", "menus": [] },
        ]),
    )
    .await;

    // The last Thursday of 2020 is in its week 53.
    site.shape(18);
    site.expect(
        CANTEEN_ROUTE,
        "/api/v1/canteen/2020/53",
        &json!([{ "id": 31, "date": "2020-12-31", "menus": [soup, dessert] }]),
    )
    .await;
}

/// The rows about the events and the colleagues.
async fn ask_for_the_events_and_the_colleagues(site: &mut Site<'_>) {
    site.row("Event wall times");
    let event = |id: i64, from: &str, to: &str, title: &str, description: Option<&str>| {
        json!({
            "id": id, "dateFrom": from, "dateTo": to, "title": title, "description": description,
            "color": "#43a047",
        })
    };
    for (path, events) in [
        (
            "/api/v1/events/2019/3",
            json!([
                event(
                    3,
                    "2019-03-15 00:00:52",
                    "2019-03-15 23:59:00",
                    "Tavasz",
                    None
                ),
                event(
                    9,
                    "2019-03-31 00:00:00",
                    "2019-03-31 23:59:00",
                    "Óraátállítás",
                    Some("Rövid nap"),
                ),
            ]),
        ),
        (
            "/api/v1/events/2019/7",
            json!([event(
                5,
                "2019-07-01 23:59:00",
                "2019-07-02 10:00:00",
                "Nyár",
                None
            )]),
        ),
        (
            "/api/v1/events/2019/10",
            json!([event(
                11,
                "2019-10-27 02:30:07",
                "2019-10-27 03:15:00",
                "Ősz",
                None
            )]),
        ),
        (
            "/api/v1/events/2019/12",
            json!([event(
                8,
                "2019-12-01 00:01:00",
                "2019-12-01 23:59:59",
                "Tél",
                None
            )]),
        ),
    ] {
        site.expect(EVENTS_ROUTE, path, &events).await;
    }

    site.row("`Dr. ` prefix");
    let colleague = |id: i64, name: &str, category: i64| {
        json!({
            "id": id, "name": name, "jobs": null, "subjects": null, "roles": null, "awards": null,
            "image": null, "category": category,
        })
    };
    let mut doctor = colleague(1, "Dr. Cinege Bálint", 1);
    doctor["jobs"] = json!("magyar");
    doctor["image"] = json!("http://localhost/storage/colleagues_images/cinege.png");
    site.expect(
        COLLEAGUES_ROUTE,
        COLLEAGUES_ROUTE,
        &json!([
            colleague(3, "Ábrahám Éva", 4),
            doctor,
            colleague(2, "Cukor Dénes", 0)
        ]),
    )
    .await;
}

/// public-api.md §16.4, §17.2; ADR 0019 §2: one import of a source with every
/// legacy shape that it accepts, and what the public API then answers.
#[tokio::test]
async fn one_import_answers_every_legacy_shape_through_the_public_api() {
    with_legacy_rows(&legacy_rows(), |url| async move {
        with_server_at(start(), |server, ctx, clock| async move {
            let paths = Paths::new();
            let storage = paths.storage_root();
            write_files(&storage);
            fs::write(paths.resolutions(), RESOLUTIONS).expect("resolutions.toml");
            // Boxed: a run of the whole task is a large future.
            let run = Box::pin(run_reported(&with_source(&ctx, &url), "apply", &paths)).await;
            assert_eq!(run.error, None);
            assert_eq!(run.summary["checks"], passed_checks());
            // V15 had every address of the source to compare.
            let compared = |table: &str, column: &str, addresses: u32| {
                json!({
                    "table": table, "column": column, "addresses": addresses, "differing": 0,
                    "first": [],
                })
            };
            assert_eq!(
                run.summary["media_addresses"],
                json!([
                    compared("authors", "image", 1),
                    compared("colleagues", "image", 1),
                    compared("posts", "index_image", 16),
                    compared("posts", "images", 5),
                ])
            );

            let mut site = Site {
                server: &server,
                document: served_document(&server).await,
                storage: &storage,
                asked: BTreeSet::new(),
                shapes: BTreeSet::new(),
                addresses: BTreeSet::new(),
                posts: BTreeMap::new(),
            };
            Box::pin(ask_for_the_bodies(&mut site)).await;
            Box::pin(ask_for_the_embeds(&mut site)).await;
            Box::pin(ask_for_the_published_posts(&mut site)).await;
            Box::pin(ask_for_the_drafts(&mut site, &clock)).await;
            Box::pin(ask_for_the_lists(&mut site)).await;
            Box::pin(ask_for_the_pages(&mut site)).await;
            Box::pin(ask_for_the_canteen(&mut site)).await;
            Box::pin(ask_for_the_events_and_the_colleagues(&mut site)).await;

            assert_eq!(site.asked, rows_that_name(THIS_TEST));
            assert_eq!(site.shapes, shapes_that_name(THIS_TEST));
            // §16.4: backend2's address of every legacy value, and no other. The
            // one name with something to encode is the author's.
            let legacy: BTreeSet<String> = LEGACY_FILES
                .iter()
                .map(|(disk, file)| match *file {
                    "próba író.JPG" => format!("{MEDIA}/{disk}/pr%C3%B3ba%20%C3%ADr%C3%B3.JPG"),
                    file => format!("{MEDIA}/{disk}/{file}"),
                })
                .collect();
            assert_eq!(site.addresses, legacy);
        })
        .await;
    })
    .await;
}

/// The files that [`rows_with_files`] names: a post's index image, two entries
/// of a gallery, and the photos of an author and a colleague.
const NAMED_FILES: [(&str, &str); 5] = [
    ("posts_images/index", "0123456789abcdef0123456789abcdef.jpg"),
    ("posts_images", "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1.jpg"),
    ("posts_images", "b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2.jpg"),
    ("authors_images", "titkos-szerzo.jpg"),
    ("colleagues_images", "titkos-tanar.jpg"),
];

/// Rows for each column that names a file: two posts, the second with half of
/// the first one's gallery, an author and a colleague.
fn rows_with_files() -> String {
    let [index, first, second, author, colleague] = NAMED_FILES.map(|(_, name)| name);
    let day = "'2023-01-15', '2023-01-15 09:00:00', '2023-01-15 09:00:00', 0, 1";
    format!(
        "INSERT INTO posts_authors (id, name, image) VALUES (4, 'Próba Író', '{author}'); \
         INSERT INTO colleagues_data (id, name, image, category) VALUES \
         (9, 'Próba Tanár', '{colleague}', 1); \
         INSERT INTO posts_data (id, title, color, index_image, author_id, images, date, \
         created_at, updated_at, featured, published) VALUES \
         (3, 'Hír', '#111111', 'index/{index}', 4, '[\"{first}\", \"{second}\"]', {day}), \
         (5, 'Hír', '#111111', 'index/{index}', 4, '[\"{first}\"]', {day})"
    )
}

/// The trigger that changes stored names once the last table of the import has
/// its activity entry: the folder of post 3's index image, the order of its
/// gallery, and the case of the two photos.
fn trigger_of_other_files() -> String {
    let [index, first, second, _, _] = NAMED_FILES.map(|(_, name)| name);
    format!(
        "CREATE FUNCTION other_files() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
         UPDATE posts SET index_image = '{index}', images = '[\"{second}\", \"{first}\"]' \
         WHERE id = 3; \
         UPDATE authors SET image = upper(image); \
         UPDATE colleagues SET image = upper(image); RETURN NULL; END $$; \
         CREATE TRIGGER other_files AFTER INSERT ON activity_log FOR EACH ROW \
         WHEN (NEW.entity_type = 'menu_items') EXECUTE FUNCTION other_files()"
    )
}

/// data-migration.md §10, V15: a stored value whose address is not the one that
/// backend2 made of the legacy row fails either mode at the end of the run, with
/// the column and the ids and without a file name.
///
/// No step stores such a value, and V4 would find one, so a trigger changes the
/// rows after the last step. V7 and V8 look at other things and pass.
#[tokio::test]
async fn a_changed_media_address_fails_both_modes_and_names_no_file() {
    with_importable_source(&rows_with_files(), |ctx, _url| async move {
        ctx.db
            .execute_unprepared(&trigger_of_other_files())
            .await
            .expect("the trigger");
        for mode in ["dry-run", "apply"] {
            let paths = Paths::new();
            for (folder, name) in NAMED_FILES {
                let folder = paths.storage_root().join(folder);
                fs::create_dir_all(&folder).expect("the folder");
                fs::write(folder.join(name), b"a file").expect("a file");
            }
            let run = run_reported(&ctx, mode, &paths).await;
            let message = run.error.expect("V15 fails");
            assert!(
                message.starts_with(
                    "V15 failed: the public API gives the rows of 4 columns another address"
                ) && message.ends_with(
                    "\n- authors: image: 1 row: id 4\n- colleagues: image: 1 row: id 9\n\
                     - posts: index_image: 1 row: id 3\n- posts: images: 1 row: id 3"
                ),
                "{mode}: {message}"
            );
            for check in run.summary["checks"].as_array().expect("a list") {
                let expected = match check["check"].as_str().expect("an id") {
                    "V15" => "failed",
                    "V12" => "not_run",
                    _ => "passed",
                };
                assert_eq!(check["outcome"], expected, "{mode}: {check}");
            }
            assert_eq!(
                run.summary["media_addresses"][3],
                json!({
                    "table": "posts", "column": "images", "addresses": 3, "differing": 1,
                    "first": [3],
                }),
                "{mode}"
            );
            for text in [&message, &run.markdown, &run.summary.to_string()] {
                let text = text.to_lowercase();
                for (_, name) in NAMED_FILES {
                    assert!(!text.contains(name), "{mode}: {text}");
                }
                assert!(!text.contains(MEDIA), "{mode}: {text}");
            }
            for (table, rows) in target_row_counts(&ctx.db).await {
                assert_eq!(rows, 0, "{mode}: {table}");
            }
        }
    })
    .await;
}
