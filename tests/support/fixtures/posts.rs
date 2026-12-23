//! The post fixtures of public-api.md §17.1 that `GET /api/v1/posts` (§7.1),
//! `GET /api/v1/posts/{id}` (§7.3), the author routes (§7.4) and the archive
//! (§7.6, §7.7) read, each with the authors and labels its posts name:
//!
//! | Fixture | Rows |
//! |---|---|
//! | `Backdated post` | post [`BACKDATED_NEWER`] and post [`BACKDATED`], whose higher id goes with an older date, in winter time ([`BACKDATED_DATE`]) |
//! | `Same-day posts` | posts [`SAME_DAY_IDS`] on [`SAME_DAY_DATE`] |
//! | `Featured posts` | the featured posts [`FEATURED_IDS`], each on its own day, and the featured draft [`FEATURED_DRAFT`], newer than all three |
//! | `Empty body` | post [`NULL_BODY`], published with a NULL body (the 28 legacy posts, parity POS-H18), and post [`EMPTY_BODY`] with a stored, tagged empty one |
//! | `No description` | post [`NO_DESCRIPTION`] with a NULL description, and post [`EMPTY_DESCRIPTION`] with an empty one, which only a write outside the admin stores |
//! | `Gallery` | post [`GALLERY`] with three files in a set order (an upper-case `.JPG`, a `.pdf`, a name with a space and an accent), a tagged body, and author [`GALLERY_AUTHOR`] with a picture and a two-line introduction |
//! | `Label counts` | post [`NO_LABELS`] without labels, and post [`SIX_LABELS`] with the six labels of [`SIX_LABEL_IDS`], linked out of order, and linked to their twins too |
//! | `Trashed label` | post [`TRASHED_LABEL_POST`] with the live label [`KEPT_LABEL`] and the label [`TRASHED_LABEL`], which is in the trash |
//! | `Trashed posts` | the published post [`TRASHED_PUBLISHED`] and the draft [`TRASHED_DRAFT`], both in the trash, the draft with its preview token |
//! | `Month edges` | posts [`MONTH_EDGE_IDS`] on [`MONTH_EDGE_DATES`], the first and last days of months around a new year; their ids are in neither the order of the dates nor its reverse |
//! | `Trashed author` | the author [`TRASHED_AUTHOR`] and the published post [`TRASHED_AUTHOR_POST`], the author's only one, both in the trash |
//! | `Busy author and label` | posts [`BUSY_IDS`] on [`BUSY_DATES`], all by [`BUSY_AUTHOR`] and with the label [`BUSY_LABEL`], two of them on one day and one backdated; and the author's draft [`BUSY_DRAFT`], newer than all of them, with the label too |
//! | `Author without posts` | the author [`IDLE_AUTHOR`], whom no post names |
//! | `Draft with legacy token` | the draft [`LEGACY_DRAFT`] with an 80-character token of letters and digits ([`legacy_token`]) |
//!
//! The rules of `super` hold: the rows are written through the models on
//! the fixtures' transaction, with explicit ids, which each fixture takes
//! from its own range of ten (101 to 109, 111 to 119, ...), so that every
//! fixture loads beside every other. Every live post, author and label
//! gets its soft-deleted twin; a post's twin gets a preview token of its
//! own ([`twin_token`]), because `posts_preview_token_key` counts the
//! trashed rows too. The rows in the trash that a fixture's shape needs
//! (the trashed label, the trashed posts, the trashed author) are written in
//! the trash below the twin range, which `super::load` allows.
//!
//! **Bodies** are stored as the content write service stores them, tagged
//! for their row, so that the read path serves them verbatim
//! (`super::bodies`). Each body is one that the sanitiser leaves as it is,
//! which [`tagged_body`] checks, so a test compares the answer with the
//! constant.
//!
//! **Dates** are Budapest midnights in summer and in winter time, stored as
//! `CalendarDate::to_midnight` stores them (ADR 0010).
//!
//! Every name, text and file is invented (public-api.md §16.2).

use backend3::{
    dtos::shared::CalendarDate,
    models::{authors, labels, post_labels, posts},
};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, DbErr};
use serde_json::{Value, json};

use super::{FixtureWriter, LoadFuture, bodies::tagged_body, twin_deleted_at, twin_id};

/// The published post with a NULL body (`Empty body`).
pub const NULL_BODY: i64 = 101;
/// The published post whose stored body is empty (`Empty body`).
pub const EMPTY_BODY: i64 = 102;
/// The author of the `Empty body` posts.
pub const EMPTY_BODY_AUTHOR: i64 = 101;

/// The published post with a NULL description (`No description`).
pub const NO_DESCRIPTION: i64 = 111;
/// The published post with an empty description (`No description`).
pub const EMPTY_DESCRIPTION: i64 = 112;
/// The author of the `No description` posts.
pub const NO_DESCRIPTION_AUTHOR: i64 = 111;

/// The published post with a gallery (`Gallery`).
pub const GALLERY: i64 = 121;
/// The author of [`GALLERY`], with a picture and an introduction.
pub const GALLERY_AUTHOR: i64 = 121;
/// The gallery of [`GALLERY`] as stored, in its set order: neither sorted
/// nor in reverse.
pub const GALLERY_FILES: [&str; 3] = [
    "fedcba9876543210fedcba9876543210.JPG",
    "0123456789abcdef0123456789abcdef.jpg",
    "kirándulás menetrend.pdf",
];
/// The gallery of [`GALLERY`] as the public API answers it, below the
/// media base: each segment percent-encoded, the extension's case kept.
pub const GALLERY_PATHS: [&str; 3] = [
    "posts_images/fedcba9876543210fedcba9876543210.JPG",
    "posts_images/0123456789abcdef0123456789abcdef.jpg",
    "posts_images/kir%C3%A1ndul%C3%A1s%20menetrend.pdf",
];
/// The index image of [`GALLERY`] as stored.
pub const GALLERY_INDEX_IMAGE: &str = "index/00112233445566778899aabbccddeeff.jpg";
/// The body of [`GALLERY`], which the sanitiser leaves as it is.
pub const GALLERY_BODY: &str =
    "<h2>Őszi kirándulás</h2><p>Az <strong>osztály</strong> képei &amp; jegyzetei.</p>";
/// The picture of [`GALLERY_AUTHOR`] as stored.
pub const GALLERY_AUTHOR_IMAGE: &str = "diák szerkesztőség.png";
/// The introduction of [`GALLERY_AUTHOR`], in two lines.
pub const GALLERY_AUTHOR_DESCRIPTION: &str = "Diákújságírók.\nHetente jelentkezünk.";

/// The published post without labels (`Label counts`).
pub const NO_LABELS: i64 = 131;
/// The published post with six labels (`Label counts`).
pub const SIX_LABELS: i64 = 132;
/// The author of the `Label counts` posts.
pub const LABEL_COUNTS_AUTHOR: i64 = 131;
/// The six labels of [`SIX_LABELS`], in the order their links are written:
/// neither ascending nor descending.
pub const SIX_LABEL_IDS: [i64; 6] = [133, 131, 136, 132, 135, 134];

/// The published post with a label in the trash (`Trashed label`).
pub const TRASHED_LABEL_POST: i64 = 141;
/// The live label of [`TRASHED_LABEL_POST`].
pub const KEPT_LABEL: i64 = 141;
/// The label of [`TRASHED_LABEL_POST`] that is in the trash.
pub const TRASHED_LABEL: i64 = 142;
/// The author of [`TRASHED_LABEL_POST`].
pub const TRASHED_LABEL_AUTHOR: i64 = 141;

/// The published post in the trash (`Trashed posts`).
pub const TRASHED_PUBLISHED: i64 = 151;
/// The draft in the trash, with a preview token (`Trashed posts`).
pub const TRASHED_DRAFT: i64 = 152;
/// The preview token of [`TRASHED_DRAFT`].
pub const TRASHED_DRAFT_TOKEN: &str = "TrashedDraftToken152abcdefghijklm";
/// The author of the `Trashed posts`, who is live.
pub const TRASHED_POSTS_AUTHOR: i64 = 151;

/// The draft with a legacy token (`Draft with legacy token`).
pub const LEGACY_DRAFT: i64 = 161;
/// The 80-character token of [`LEGACY_DRAFT`], letters and digits only, as
/// the legacy admin made them (public-api.md §7.3): ten characters eight
/// times. It is put together at run time because 80 such characters in one
/// literal read as a base64 key to the scan of committed keys
/// (`tests/boot/published_keys.rs`), and a token protects nothing here.
#[must_use]
pub fn legacy_token() -> String {
    "Lg7Qx2Vb9K".repeat(8)
}
/// The author of [`LEGACY_DRAFT`].
pub const LEGACY_DRAFT_AUTHOR: i64 = 161;

/// The published post that is newer than [`BACKDATED`] and has the lower id
/// (`Backdated post`).
pub const BACKDATED_NEWER: i64 = 171;
/// The published post whose date is older than that of [`BACKDATED_NEWER`],
/// which has a lower id: the post that backend2's deployed keyset
/// `date <= d AND id < i` skips (public-api.md §5.3).
pub const BACKDATED: i64 = 172;
/// The author of the `Backdated post` posts.
pub const BACKDATED_AUTHOR: i64 = 171;
/// The calendar day of [`BACKDATED_NEWER`], in summer time.
pub const BACKDATED_NEWER_DATE: &str = "2026-10-20";
/// The calendar day of [`BACKDATED`], in winter time and older than every
/// other fixture post's but two of the `Month edges`.
pub const BACKDATED_DATE: &str = "2026-01-15";

/// The three published posts on one day (`Same-day posts`), by id.
pub const SAME_DAY_IDS: [i64; 3] = [181, 182, 183];
/// The author of the `Same-day posts`.
pub const SAME_DAY_AUTHOR: i64 = 181;
/// The calendar day of the `Same-day posts`.
pub const SAME_DAY_DATE: &str = "2026-10-05";

/// The three featured published posts (`Featured posts`), the newest
/// first.
pub const FEATURED_IDS: [i64; 3] = [191, 192, 193];
/// The calendar days of [`FEATURED_IDS`], in the same order.
pub const FEATURED_DATES: [&str; 3] = ["2026-09-10", "2026-09-08", "2026-09-06"];
/// The featured draft (`Featured posts`), which no list shows.
pub const FEATURED_DRAFT: i64 = 194;
/// The calendar day of [`FEATURED_DRAFT`], newer than every featured post's,
/// so that a list that let drafts through would show it first.
pub const FEATURED_DRAFT_DATE: &str = "2026-09-12";
/// The author of the `Featured posts`.
pub const FEATURED_AUTHOR: i64 = 191;

/// The four published posts of `Month edges`, in the order of
/// [`MONTH_EDGE_DATES`]: a list ordered by id alone, either way, would not
/// be in the order of the dates.
pub const MONTH_EDGE_IDS: [i64; 4] = [202, 204, 201, 203];
/// The calendar days of [`MONTH_EDGE_IDS`], in the same order: the last day
/// of a year, the first and last days of January, and the first day of
/// February. All are in winter time, when a day starts at 23:00 UTC of the
/// day before.
pub const MONTH_EDGE_DATES: [&str; 4] = ["2025-12-31", "2026-01-01", "2026-01-31", "2026-02-01"];
/// The author of the `Month edges` posts.
pub const MONTH_EDGES_AUTHOR: i64 = 201;

/// The author in the trash (`Trashed author`).
pub const TRASHED_AUTHOR: i64 = 211;
/// The only post of [`TRASHED_AUTHOR`], published and in the trash too.
pub const TRASHED_AUTHOR_POST: i64 = 211;

/// The five published posts of [`BUSY_AUTHOR`] with [`BUSY_LABEL`] (`Busy
/// author and label`), in the order of [`BUSY_DATES`], which is the order of
/// a public list.
pub const BUSY_IDS: [i64; 5] = [222, 225, 221, 223, 224];
/// The calendar days of [`BUSY_IDS`], in the same order. The second and the
/// third post share the day of the `Same-day posts`, whose ids are lower; the
/// last is backdated, with a higher id than the one before it.
pub const BUSY_DATES: [&str; 5] = [
    "2026-10-08",
    SAME_DAY_DATE,
    SAME_DAY_DATE,
    "2026-09-07",
    "2026-03-20",
];
/// The draft of [`BUSY_AUTHOR`], also with [`BUSY_LABEL`].
pub const BUSY_DRAFT: i64 = 226;
/// The calendar day of [`BUSY_DRAFT`], newer than every one of
/// [`BUSY_DATES`], so that a list that let drafts through would show it
/// first.
pub const BUSY_DRAFT_DATE: &str = "2026-10-12";
/// The author of [`BUSY_IDS`] and [`BUSY_DRAFT`].
pub const BUSY_AUTHOR: i64 = 221;
/// The label of [`BUSY_IDS`] and [`BUSY_DRAFT`].
pub const BUSY_LABEL: i64 = 221;

/// The author whom no post names (`Author without posts`).
pub const IDLE_AUTHOR: i64 = 231;

/// The colour of every fixture post.
pub const POST_COLOR: &str = "#1e88e5";

/// The index image that the posts without a set one store.
pub const INDEX_IMAGE: &str = "index/fedcba98765432100123456789abcdef.jpg";

/// The calendar day of the posts without a set one, in summer time.
pub const DATE: &str = "2026-09-01";

/// The calendar day of [`GALLERY`], in winter time.
pub const GALLERY_DATE: &str = "2026-11-16";

/// The preview token of the twin of post `id`: letters and digits, and
/// different from every live post's.
///
/// - `id`: the live post's id.
#[must_use]
pub fn twin_token(id: i64) -> String {
    format!("TwinOfPost{id}")
}

/// The title of post `id`.
///
/// - `id`: the post's id.
#[must_use]
pub fn title(id: i64) -> String {
    format!("Próbabejegyzés {id}")
}

/// The name of label `id`, which no other fixture's live label has.
///
/// - `id`: the label's id.
#[must_use]
pub fn label_name(id: i64) -> String {
    format!("Próbacímke {id}")
}

/// The colour of label `id`: `#0000` and two hex digits of the id.
///
/// - `id`: the label's id, below 256.
#[must_use]
pub fn label_color(id: i64) -> String {
    format!("#0000{id:02x}")
}

/// The name of author `id`.
///
/// - `id`: the author's id.
#[must_use]
pub fn author_name(id: i64) -> String {
    format!("Próbaszerző {id}")
}

/// What a post row of a fixture holds; [`Post::new`] gives the usual
/// published post.
struct Post {
    /// `posts.id`.
    id: i64,
    /// `posts.description`.
    description: Option<&'static str>,
    /// `posts.date`, as a calendar day.
    date: &'static str,
    /// `posts.index_image`.
    index_image: &'static str,
    /// `posts.images`.
    images: Value,
    /// `posts.author_id`.
    author_id: i64,
    /// `posts.published`.
    published: bool,
    /// `posts.featured`.
    featured: bool,
    /// The body, stored through [`tagged_body`]; `None` leaves it NULL.
    body: Option<&'static str>,
    /// The preview token; `None` lets the insert make one.
    token: Option<String>,
    /// Whether the post is in the trash.
    trashed: bool,
}

impl Post {
    /// A published post `id` by `author_id`, not featured, with a one-line
    /// description, [`DATE`], [`INDEX_IMAGE`], no gallery and a short tagged
    /// body.
    fn new(id: i64, author_id: i64) -> Self {
        Self {
            id,
            description: Some("Rövid leírás."),
            date: DATE,
            index_image: INDEX_IMAGE,
            images: json!([]),
            author_id,
            published: true,
            featured: false,
            body: Some("<p>Szöveg.</p>"),
            token: None,
            trashed: false,
        }
    }
}

/// Writes `post`, and its twin unless it is in the trash.
///
/// - `writer`: the fixtures' writer.
/// - `post`: the row.
async fn write_post(writer: &mut FixtureWriter<'_>, post: Post) -> Result<(), DbErr> {
    let midnight = post
        .date
        .parse::<CalendarDate>()
        .map_err(|error| DbErr::Custom(format!("post {}: {error}", post.id)))?
        .to_midnight()
        .map_err(|error| DbErr::Custom(format!("post {}: {error}", post.id)))?;
    let mut row = posts::ActiveModel {
        id: Set(post.id),
        title: Set(title(post.id)),
        color: Set(POST_COLOR.to_owned()),
        description: Set(post.description.map(str::to_owned)),
        index_image: Set(Some(post.index_image.to_owned())),
        author_id: Set(Some(post.author_id)),
        images: Set(post.images),
        date: Set(Some(midnight.fixed_offset())),
        published: Set(post.published),
        featured: Set(post.featured),
        ..Default::default()
    };
    if let Some(token) = post.token {
        row.preview_token = Set(token);
    }
    if post.trashed {
        row.deleted_at = Set(Some(twin_deleted_at().fixed_offset()));
    }
    if let Some(body) = post.body {
        row = tagged_body(body)?.post_columns(post.id, row);
    }
    row.insert(writer.db()).await?;
    if !post.trashed {
        writer
            .twin_with(
                "posts",
                post.id,
                json!({ "preview_token": twin_token(post.id) }),
            )
            .await?;
    }
    Ok(())
}

/// Writes author `id` with its twin.
///
/// - `writer`: the fixtures' writer.
/// - `id`: the author's id.
/// - `description`, `image`: the author's introduction and picture as
///   stored.
async fn write_author(
    writer: &mut FixtureWriter<'_>,
    id: i64,
    description: Option<&str>,
    image: Option<&str>,
) -> Result<(), DbErr> {
    authors::ActiveModel {
        id: Set(id),
        name: Set(author_name(id)),
        description: Set(description.map(str::to_owned)),
        image: Set(image.map(str::to_owned)),
        ..Default::default()
    }
    .insert(writer.db())
    .await?;
    writer.twin("authors", id).await?;
    Ok(())
}

/// Writes author `id` in the trash, without a twin: it is a trashed row
/// itself.
///
/// - `writer`: the fixtures' writer.
/// - `id`: the author's id.
async fn write_trashed_author(writer: &FixtureWriter<'_>, id: i64) -> Result<(), DbErr> {
    authors::ActiveModel {
        id: Set(id),
        name: Set(author_name(id)),
        deleted_at: Set(Some(twin_deleted_at().fixed_offset())),
        ..Default::default()
    }
    .insert(writer.db())
    .await?;
    Ok(())
}

/// Writes label `id`, with its twin when it is live.
///
/// - `writer`: the fixtures' writer.
/// - `id`: the label's id.
/// - `trashed`: whether the label is in the trash itself.
async fn write_label(writer: &mut FixtureWriter<'_>, id: i64, trashed: bool) -> Result<(), DbErr> {
    let mut label = labels::ActiveModel {
        id: Set(id),
        name: Set(label_name(id)),
        color: Set(label_color(id)),
        ..Default::default()
    };
    if trashed {
        label.deleted_at = Set(Some(twin_deleted_at().fixed_offset()));
    }
    label.insert(writer.db()).await?;
    if !trashed {
        writer.twin("labels", id).await?;
    }
    Ok(())
}

/// Links post `post_id` to label `label_id`.
///
/// - `writer`: the fixtures' writer.
/// - `post_id`, `label_id`: the two rows, written already.
async fn link(writer: &FixtureWriter<'_>, post_id: i64, label_id: i64) -> Result<(), DbErr> {
    post_labels::ActiveModel {
        post_id: Set(post_id),
        label_id: Set(label_id),
    }
    .insert(writer.db())
    .await?;
    Ok(())
}

/// `Backdated post`: a published post, and a published post with a higher
/// id whose date is older (public-api.md §5.3).
///
/// - `writer`: the fixtures' writer.
pub fn load_backdated_post<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, BACKDATED_AUTHOR, None, None).await?;
        write_post(
            writer,
            Post {
                date: BACKDATED_NEWER_DATE,
                ..Post::new(BACKDATED_NEWER, BACKDATED_AUTHOR)
            },
        )
        .await?;
        write_post(
            writer,
            Post {
                date: BACKDATED_DATE,
                ..Post::new(BACKDATED, BACKDATED_AUTHOR)
            },
        )
        .await
    })
}

/// `Same-day posts`: three published posts on one date, written in the
/// order of their ids.
///
/// - `writer`: the fixtures' writer.
pub fn load_same_day_posts<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, SAME_DAY_AUTHOR, None, None).await?;
        for id in SAME_DAY_IDS {
            write_post(
                writer,
                Post {
                    date: SAME_DAY_DATE,
                    ..Post::new(id, SAME_DAY_AUTHOR)
                },
            )
            .await?;
        }
        Ok(())
    })
}

/// `Featured posts`: three featured published posts, each on its own day,
/// and a featured draft newer than them. Each twin is featured too, in the
/// trash.
///
/// - `writer`: the fixtures' writer.
pub fn load_featured_posts<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, FEATURED_AUTHOR, None, None).await?;
        for (id, date) in FEATURED_IDS.into_iter().zip(FEATURED_DATES) {
            write_post(
                writer,
                Post {
                    date,
                    featured: true,
                    ..Post::new(id, FEATURED_AUTHOR)
                },
            )
            .await?;
        }
        write_post(
            writer,
            Post {
                date: FEATURED_DRAFT_DATE,
                featured: true,
                published: false,
                ..Post::new(FEATURED_DRAFT, FEATURED_AUTHOR)
            },
        )
        .await
    })
}

/// `Month edges`: a published post on each of [`MONTH_EDGE_DATES`], the days
/// on which an archive month starts or ends.
///
/// - `writer`: the fixtures' writer.
pub fn load_month_edges<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, MONTH_EDGES_AUTHOR, None, None).await?;
        for (id, date) in MONTH_EDGE_IDS.into_iter().zip(MONTH_EDGE_DATES) {
            write_post(
                writer,
                Post {
                    date,
                    ..Post::new(id, MONTH_EDGES_AUTHOR)
                },
            )
            .await?;
        }
        Ok(())
    })
}

/// `Trashed author`: an author in the trash whose only post is in the trash
/// too, as the admin leaves them (ADR 0011 §3: an author is trashed only
/// after its posts).
///
/// - `writer`: the fixtures' writer.
pub fn load_trashed_author<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_trashed_author(writer, TRASHED_AUTHOR).await?;
        write_post(
            writer,
            Post {
                trashed: true,
                ..Post::new(TRASHED_AUTHOR_POST, TRASHED_AUTHOR)
            },
        )
        .await
    })
}

/// `Busy author and label`: an author and a label with five published posts
/// each, the same five, which are more than a page of the tests' `limit=2`,
/// and a newer draft of both.
///
/// - `writer`: the fixtures' writer.
pub fn load_busy_author_and_label<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, BUSY_AUTHOR, None, None).await?;
        write_label(writer, BUSY_LABEL, false).await?;
        for (id, date) in BUSY_IDS.into_iter().zip(BUSY_DATES) {
            write_post(
                writer,
                Post {
                    date,
                    ..Post::new(id, BUSY_AUTHOR)
                },
            )
            .await?;
            link(writer, id, BUSY_LABEL).await?;
        }
        write_post(
            writer,
            Post {
                date: BUSY_DRAFT_DATE,
                published: false,
                ..Post::new(BUSY_DRAFT, BUSY_AUTHOR)
            },
        )
        .await?;
        link(writer, BUSY_DRAFT, BUSY_LABEL).await
    })
}

/// `Author without posts`: a live author whom no post names.
///
/// - `writer`: the fixtures' writer.
pub fn load_author_without_posts<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write_author(writer, IDLE_AUTHOR, None, None))
}

/// `Empty body`: a published post without a body, and one with an empty
/// one.
///
/// - `writer`: the fixtures' writer.
pub fn load_empty_body<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, EMPTY_BODY_AUTHOR, None, None).await?;
        write_post(
            writer,
            Post {
                body: None,
                ..Post::new(NULL_BODY, EMPTY_BODY_AUTHOR)
            },
        )
        .await?;
        write_post(
            writer,
            Post {
                body: Some(""),
                ..Post::new(EMPTY_BODY, EMPTY_BODY_AUTHOR)
            },
        )
        .await
    })
}

/// `No description`: a published post without a description, and one with
/// an empty one.
///
/// - `writer`: the fixtures' writer.
pub fn load_no_description<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, NO_DESCRIPTION_AUTHOR, None, None).await?;
        write_post(
            writer,
            Post {
                description: None,
                ..Post::new(NO_DESCRIPTION, NO_DESCRIPTION_AUTHOR)
            },
        )
        .await?;
        write_post(
            writer,
            Post {
                description: Some(""),
                ..Post::new(EMPTY_DESCRIPTION, NO_DESCRIPTION_AUTHOR)
            },
        )
        .await
    })
}

/// `Gallery`: a published post with three gallery files in a set order, a
/// body with markup, and an author with a picture and an introduction.
///
/// - `writer`: the fixtures' writer.
pub fn load_gallery<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(
            writer,
            GALLERY_AUTHOR,
            Some(GALLERY_AUTHOR_DESCRIPTION),
            Some(GALLERY_AUTHOR_IMAGE),
        )
        .await?;
        write_post(
            writer,
            Post {
                date: GALLERY_DATE,
                index_image: GALLERY_INDEX_IMAGE,
                images: json!(GALLERY_FILES),
                body: Some(GALLERY_BODY),
                ..Post::new(GALLERY, GALLERY_AUTHOR)
            },
        )
        .await
    })
}

/// `Label counts`: a published post without labels, and one with six, each
/// also linked to its label's twin.
///
/// - `writer`: the fixtures' writer.
pub fn load_label_counts<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, LABEL_COUNTS_AUTHOR, None, None).await?;
        write_post(writer, Post::new(NO_LABELS, LABEL_COUNTS_AUTHOR)).await?;
        write_post(writer, Post::new(SIX_LABELS, LABEL_COUNTS_AUTHOR)).await?;
        for label in SIX_LABEL_IDS {
            write_label(writer, label, false).await?;
            link(writer, SIX_LABELS, label).await?;
            // The trashed copy is linked too, so that an answer that let the
            // trash through would show it.
            link(writer, SIX_LABELS, twin_id(label)).await?;
        }
        Ok(())
    })
}

/// `Trashed label`: a published post with a live label and a label in the
/// trash.
///
/// - `writer`: the fixtures' writer.
pub fn load_trashed_label<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, TRASHED_LABEL_AUTHOR, None, None).await?;
        write_post(writer, Post::new(TRASHED_LABEL_POST, TRASHED_LABEL_AUTHOR)).await?;
        write_label(writer, KEPT_LABEL, false).await?;
        write_label(writer, TRASHED_LABEL, true).await?;
        link(writer, TRASHED_LABEL_POST, KEPT_LABEL).await?;
        link(writer, TRASHED_LABEL_POST, TRASHED_LABEL).await
    })
}

/// `Trashed posts`: a published post and a draft with a preview token, both
/// in the trash.
///
/// - `writer`: the fixtures' writer.
pub fn load_trashed_posts<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, TRASHED_POSTS_AUTHOR, None, None).await?;
        write_post(
            writer,
            Post {
                trashed: true,
                ..Post::new(TRASHED_PUBLISHED, TRASHED_POSTS_AUTHOR)
            },
        )
        .await?;
        write_post(
            writer,
            Post {
                published: false,
                token: Some(TRASHED_DRAFT_TOKEN.to_owned()),
                trashed: true,
                ..Post::new(TRASHED_DRAFT, TRASHED_POSTS_AUTHOR)
            },
        )
        .await
    })
}

/// `Draft with legacy token`: an unpublished post whose preview token is 80
/// letters and digits.
///
/// - `writer`: the fixtures' writer.
pub fn load_legacy_draft<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_author(writer, LEGACY_DRAFT_AUTHOR, None, None).await?;
        write_post(
            writer,
            Post {
                published: false,
                token: Some(legacy_token()),
                ..Post::new(LEGACY_DRAFT, LEGACY_DRAFT_AUTHOR)
            },
        )
        .await
    })
}
