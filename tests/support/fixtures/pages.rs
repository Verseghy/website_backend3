//! The page fixtures of public-api.md §17.1 that `GET /api/v1/pages/{slug}`
//! (§7.12) reads:
//!
//! | Fixture | Rows |
//! |---|---|
//! | `Visible page` | page [`VISIBLE`], published, with a body, an SEO description and an internal note that differs from its title |
//! | `Hidden page` | page [`HIDDEN`], not published, with an internal note of its own |
//! | `Trashed page` | page [`TRASHED`], published and in the trash |
//! | `Hard-coded slug` | page [`HARD_CODED`] with the slug [`HARD_CODED_SLUG`], one of the seven that the site's templates link to (§3), without a body, a note or a description |
//! | `Unlinked page` | the published page [`UNLINKED`] and the hidden page [`UNLINKED_HIDDEN`] |
//!
//! No fixture here writes a menu item, so none of these pages is linked from
//! the menu. The menu's fixtures link the pages they need, never the two of
//! `Unlinked page`.
//!
//! The rules of `super` hold: the rows are written through the model on the
//! fixtures' transaction, with explicit ids, which each fixture takes from
//! its own range of ten (301 to 309, 311 to 319, ...), so that every fixture
//! loads beside every other one. Every live page gets its soft-deleted twin
//! with **the same slug**: a slug is unique among the live pages only (ADR
//! 0011 §3, the partial index `pages_live_slug_key`), so a page deleted and
//! made again leaves exactly such a pair, and a read by slug that forgot the
//! trash would find two rows. The bodies are stored tagged for their row
//! (`super::bodies`), so the read path serves them verbatim.
//!
//! Every title and text is invented (public-api.md §16.2); the hard-coded
//! slug is the public site's own address.

use backend3::models::pages;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, DbErr};

use super::{FixtureWriter, LoadFuture, bodies::tagged_body, twin_deleted_at};

/// The published page with every field filled (`Visible page`).
pub const VISIBLE: i64 = 301;
/// The slug of [`VISIBLE`].
pub const VISIBLE_SLUG: &str = "nyilt-napok";
/// The title of [`VISIBLE`].
pub const VISIBLE_TITLE: &str = "Nyílt napok";
/// The internal note of [`VISIBLE`], which no public answer may contain.
pub const VISIBLE_NOTE: &str = "archívum: tavalyi szöveg";
/// The body of [`VISIBLE`].
pub const VISIBLE_BODY: &str =
    "<h2>Időpontok</h2><p>Minden évben <strong>két</strong> nyílt nap van.</p>";
/// The SEO description of [`VISIBLE`].
pub const VISIBLE_DESCRIPTION: &str = "Az iskola nyílt napjai & a jelentkezés.";

/// The hidden page (`Hidden page`).
pub const HIDDEN: i64 = 311;
/// The slug of [`HIDDEN`].
pub const HIDDEN_SLUG: &str = "keszulo-oldal";

/// The published page in the trash (`Trashed page`).
pub const TRASHED: i64 = 321;
/// The slug of [`TRASHED`], which no live page has.
pub const TRASHED_SLUG: &str = "regi-hazirend";

/// The published page with a hard-coded slug (`Hard-coded slug`).
pub const HARD_CODED: i64 = 331;
/// The slug of [`HARD_CODED`], one of the seven of public-api.md §3.
pub const HARD_CODED_SLUG: &str = "beiskolazas";
/// The title of [`HARD_CODED`].
pub const HARD_CODED_TITLE: &str = "Beiskolázás";

/// The published page that no menu item links to (`Unlinked page`).
pub const UNLINKED: i64 = 341;
/// The slug of [`UNLINKED`].
pub const UNLINKED_SLUG: &str = "adatkezelesi-tajekoztato";
/// The hidden page that no menu item links to (`Unlinked page`).
pub const UNLINKED_HIDDEN: i64 = 342;
/// The slug of [`UNLINKED_HIDDEN`].
pub const UNLINKED_HIDDEN_SLUG: &str = "regi-palyazat";

/// A page to write; [`Page::new`] fills what most of them share.
struct Page {
    id: i64,
    title: &'static str,
    slug: &'static str,
    note: Option<&'static str>,
    /// The body, stored through [`tagged_body`].
    body: &'static str,
    description: Option<&'static str>,
    published: bool,
    /// Whether the page is in the trash itself; such a page gets no twin.
    trashed: bool,
}

impl Page {
    /// A published live page with a short body, and without a note or a
    /// description.
    ///
    /// - `id`, `title`, `slug`: the page's own.
    const fn new(id: i64, title: &'static str, slug: &'static str) -> Self {
        Self {
            id,
            title,
            slug,
            note: None,
            body: "<p>Szöveg.</p>",
            description: None,
            published: true,
            trashed: false,
        }
    }
}

/// Writes `page`, and its twin unless it is in the trash.
///
/// - `writer`: the fixtures' writer.
/// - `page`: the row.
async fn write_page(writer: &mut FixtureWriter<'_>, page: Page) -> Result<(), DbErr> {
    let mut row = pages::ActiveModel {
        id: Set(page.id),
        title: Set(page.title.to_owned()),
        slug: Set(page.slug.to_owned()),
        internal_note: Set(page.note.map(str::to_owned)),
        seo_description: Set(page.description.map(str::to_owned)),
        published: Set(page.published),
        ..Default::default()
    };
    if page.trashed {
        row.deleted_at = Set(Some(twin_deleted_at().fixed_offset()));
    }
    tagged_body(page.body)?
        .page_columns(page.id, row)
        .insert(writer.db())
        .await?;
    if !page.trashed {
        writer.twin("pages", page.id).await?;
    }
    Ok(())
}

/// `Visible page`: a published page with every field filled, whose internal
/// note is not its title.
///
/// - `writer`: the fixtures' writer.
pub fn load_visible_page<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_page(
            writer,
            Page {
                note: Some(VISIBLE_NOTE),
                body: VISIBLE_BODY,
                description: Some(VISIBLE_DESCRIPTION),
                ..Page::new(VISIBLE, VISIBLE_TITLE, VISIBLE_SLUG)
            },
        )
        .await
    })
}

/// `Hidden page`: a page that is not published.
///
/// - `writer`: the fixtures' writer.
pub fn load_hidden_page<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_page(
            writer,
            Page {
                note: Some("még nincs kész"),
                published: false,
                ..Page::new(HIDDEN, "Készülő oldal", HIDDEN_SLUG)
            },
        )
        .await
    })
}

/// `Trashed page`: a published page in the trash.
///
/// - `writer`: the fixtures' writer.
pub fn load_trashed_page<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_page(
            writer,
            Page {
                trashed: true,
                ..Page::new(TRASHED, "Régi házirend", TRASHED_SLUG)
            },
        )
        .await
    })
}

/// `Hard-coded slug`: a published page at an address that the site's
/// templates link to, with every optional field empty.
///
/// - `writer`: the fixtures' writer.
pub fn load_hard_coded_slug<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_page(
            writer,
            Page {
                body: "",
                ..Page::new(HARD_CODED, HARD_CODED_TITLE, HARD_CODED_SLUG)
            },
        )
        .await
    })
}

/// `Unlinked page`: a published and a hidden page that no menu item links
/// to (ADR 0019 §2, shape 16).
///
/// - `writer`: the fixtures' writer.
pub fn load_unlinked_page<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        write_page(
            writer,
            Page::new(UNLINKED, "Adatkezelési tájékoztató", UNLINKED_SLUG),
        )
        .await?;
        write_page(
            writer,
            Page {
                published: false,
                ..Page::new(UNLINKED_HIDDEN, "Régi pályázat", UNLINKED_HIDDEN_SLUG)
            },
        )
        .await
    })
}
