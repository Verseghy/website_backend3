//! Information pages, „oldalak” (ADR 0018 §2; parity PAGE-01, PAGE-02), on
//! top of the generated `pages` entity: the live-row finders that every read
//! of pages goes through (ADR 0011 §3), the slug of a new page, the create
//! and the edit of a page's properties and its body, and the copy of a page
//! (Clone, ADR 0018 §2.4), which write a page under the safety net (ADR 0011
//! §7), and the three steps of the trash.
//!
//! A page in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every live finder starts from it.
//! Live is not public: a live page may be hidden, so every public read starts
//! from [`Model::find_live_visible`], which adds the visibility rule of
//! `crate::domain::public_pages` (public-api.md §3, ADR 0018 §2.2) and reads
//! one page's answer as a [`VisiblePageRow`], without the internal note.
//!
//! The admin list reads [`PageRow`], which leaves the body out and adds
//! whether a live menu item links the page, „Menüpont” (§2.5): the rows
//! left-join the `page_id`s of those items as [`MENU_LINKS_ALIAS`], whose
//! column the list's „Nincs menüpontja” filter names
//! (`crate::domain::pages::LIST`). The items come from the one query of the
//! menu items that link a page, `super::menu_items::Model::page_links`.
//!
//! **The trash** ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
//! [`ActiveModel::purge`]) follows `super::trash`, and refuses to take a page
//! away from the menu (parity PAGE-01; ADR 0011 §3, §6, ADR 0018 §2.5): a
//! delete while a live menu item links the page, and a purge while any item
//! does, one in the trash included. The refusal names the items
//! ([`MenuItemsInTheWay`]). A restore whose slug a live page has taken
//! meanwhile is refused by [`LIVE_SLUG_INDEX`], as a save is.
//!
//! - Both refusals lock the page's row first and read the items in the next
//!   statement. A menu item save holds the row of the page that it links
//!   `FOR SHARE` (`super::menu_items`), so the delete waits for it and then
//!   sees its item, and a save that comes later waits for the delete and
//!   then finds no live page. No item row is locked.
//! - The foreign key `menu_items.page_id` is `ON DELETE RESTRICT` (ADR 0009),
//!   so even a purge that forgot the check could not leave an item without
//!   its page.
//! - Hiding a linked page is no step of the trash and is never refused: the
//!   page form warns first, naming the items that [`Model::live_menu_items`]
//!   reads, those that link the page and those under them, and the public
//!   menu then leaves them all out (§3.5).
//! - Every step runs in a transaction from [`begin_trash_step`], under `READ
//!   COMMITTED`: the read after the lock sees what was committed while the
//!   lock waited only under that level.
//! - A restore refused for its slug names the live page by its title,
//!   which [`Model::live_title_by_slug`] reads after the rollback.
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked
//! [`crate::domain::pages::PageInput`], the only properties they write, so a
//! save sets the title, the slug, the internal note, the SEO description and
//! the „Közzétéve” switch and nothing else (parity SHR-10). An edit may also
//! bring the page's body ([`PageEdit::with_content`]), a
//! [`super::content::StoredContent`] that the content write service accepted
//! before the transaction began (ADR 0013 §5, editor.md §7.7), which sets the
//! body, its policy and its integrity tag for the page in the same `UPDATE`
//! (`StoredContent::page_columns`); an edit without one keeps the stored
//! body. A create takes no body, as a post's takes none: it writes the
//! empty body through the same service, tagged for the new page
//! (`ContentSanitising::empty_body`), whose id it reserves first, as a copy
//! does ([`reserve_id`]), so that the new page's first read serves it
//! verbatim and never counts as a fallback (editor.md §8.2).
//! Each writes the row, then the page's next revision
//! ([`PageRevision`], built from the stored row, the body included) and the
//! `create` or `update` entry (`revert` for an edit that was loaded from an
//! earlier revision) that names it and, for an edit, its changed fields,
//! through `revisions::record_save`, in the caller's transaction (ADR 0011
//! §4, §5, §7). The entries carry the title: a page is content (ADR 0011 §5).
//!
//! **A copy** ([`Model::create_copy`]) writes no input: it inserts a new page
//! with its source's title, internal note, content and SEO description,
//! hidden (ADR 0018 §2.4), with the `create` revision and entry of any new
//! page, whose `details` name the source page
//! (`crate::domain::pages::clone_entry_details`, ADR 0011 §5). Its body goes
//! through the content write service too, or it would be an out-of-band
//! write (editor.md §8.3): [`Model::prepare_copy`] reads the live source,
//! reserves the copy's id and has the service make the copy's body for that
//! id, before the copy's transaction, because the sanitiser may take seconds
//! and the tag binds the row's id
//! (`super::content::ContentSanitising::copy_body`): a source body whose
//! tag verifies is copied as it is, any other as the sanitiser writes it.
//! The source's own tag is never copied: it binds the source's id.
//!
//! **The transaction of a new page** comes from [`begin_new_page`]: a made
//! slug's one retry needs `READ COMMITTED`, whatever the database's default.
//!
//! **The slug.** A save stores the typed slug. Only a create may leave it
//! empty: the new page then gets the slug that the title gives
//! ([`slug::generate`], ADR 0018 §2.3), which skips the slugs of every other
//! page, live or trashed. A copy gets its source's slug with the first free
//! number ([`slug::clone_slug`], ADR 0018 §2.4). An edit always states its
//! slug, which the domain checks (`PageSave::Edit` of
//! [`crate::domain::pages`]): §2.3 makes a slug from the title "on create"
//! only, so a title edit never changes a slug (parity PAGE-01), and an edit
//! whose input has none is refused before any query
//! ([`EditPageError::NoSlug`]).
//!
//! **A slug that a live page already has** is refused by the partial unique
//! index [`LIVE_SLUG_INDEX`] among live rows (ADR 0009, "Constraints"), never
//! by a lookup that a concurrent save could race (`super::unique_index`). A
//! typed slug that is taken is [`SlugTaken`], which the handler answers
//! `409 page.slug_taken`; a trashed page's slug is free for it (ADR 0018
//! §2.1). A made slug is free when it is made, but two creates at the same
//! moment can make the same one: the index lets the first in and refuses the
//! second. That second create makes its slug once more, inside a savepoint,
//! so the refusal does not end its transaction, and now sees the first page's
//! slug; only a third save at the same moment can make it fail with
//! [`SlugTaken`]. This is the backstop that ADR 0018 §2.4 sets for a page's
//! Clone ("the unique constraint is the backstop, and the endpoint retries
//! once on a conflict"), which a copy's slug gets, and which the slug that a
//! create makes gets too.
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are the
//! actor's user id, NULL for the system; the instants are PostgreSQL's
//! (research: DECISIONS R15, D90): an insert leaves `created_at` and
//! `updated_at` to their `CURRENT_TIMESTAMP` defaults, and an edit sets
//! `updated_at` to `Expr::current_timestamp()`, so the row, its revision and
//! its entry carry one instant, the start of the transaction.
//!
//! **The sitemap** (ADR 0019 §4). A model cannot queue a job (ADR 0008), so
//! the caller of a write asks what the write did to the sitemap
//! ([`Model::sitemap_entry`]) and commits with
//! `crate::workers::generate_sitemap::commit_then_enqueue`.
//! `tests/architecture/sitemap_writes.rs` fails for a write here, and for a
//! caller of one, that is not on its list with a decision about the sitemap.
//!
//! [`Model::seed_pages`], the invented pages of the development, test and E2E
//! seed, is the one write outside the safety net, without a revision or an
//! activity entry, as for the authors (ADR 0040); its pages get the empty
//! body as a create stores it, tagged.

use std::collections::BTreeSet;

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, DbBackend, FromQueryResult, IntoSimpleExpr,
    IsolationLevel, JoinType, PaginatorTrait, QuerySelect, QueryTrait, Select, Statement,
    TransactionSession,
    sea_query::{Alias, LockType},
};
use serde_json::{Map, Value};

pub use super::_entities::pages::{ActiveModel, Column, Entity, Model};
use super::{
    content::{Busy, ContentSanitising, CopiedContent, SourceBody, StoredContent},
    list_page::{self, Page},
    menu_items::{self, PageLinkScope},
    revisions::{self, Save},
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
    unique_index,
};
use crate::domain::{
    activity::Actor,
    list_query::ListQuery,
    pages::{self, PageInput, PageRevision},
    public_pages::{PageState, VISIBLE},
    revision::Reason,
    rich_text::{
        ContentError,
        integrity::{ContentEntity, StoredBody},
    },
    seed::SeedPage,
    sitemap::PageEntry,
    slug,
    trash::Dependents,
};

/// The `pages` entity, under the name Loco's generated models use.
pub type Pages = Entity;

/// The partial unique index that keeps the slugs of live pages apart: `slug`
/// among the rows with `deleted_at IS NULL` (the migration
/// `m20261207_230000_pages`). Its refusal of a write is the `409` of a page
/// save.
pub const LIVE_SLUG_INDEX: &str = "pages_live_slug_key";

/// The name under which the admin reads of pages left-join the `page_id`s of
/// the live menu items that link a page, one row per page: the list spec's
/// „Nincs menüpontja” filter names its column `menu_links.page_id`
/// (`crate::domain::pages::LIST`).
pub const MENU_LINKS_ALIAS: &str = "menu_links";

/// A page as the admin list and the page form show it (ADR 0018 §2.5): never
/// its body, which may be long and which no list shows.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct PageRow {
    /// `pages.id`.
    pub id: i64,
    /// `pages.title`.
    pub title: String,
    /// `pages.slug`.
    pub slug: String,
    /// `pages.internal_note`; `None` for none.
    pub internal_note: Option<String>,
    /// `pages.seo_description`; `None` for none.
    pub seo_description: Option<String>,
    /// `pages.published`; `false` for a hidden page.
    pub published: bool,
    /// `pages.updated_at`, also the version that an update states (ADR 0064).
    pub updated_at: DateTimeWithTimeZone,
    /// Whether a live menu item links the page, „Menüpont” (ADR 0018 §2.5).
    /// A write reads its answer's row again for it, since no column of the
    /// page holds it: there is no `From<Model>`.
    pub has_menu_item: bool,
}

/// A visible page as the public read API answers it (public-api.md §6.9,
/// §7.12): the columns of `dtos::v1::pages::Page` and the body with its
/// policy and integrity tag, for the read path of stored rich text
/// (`super::content_serve`), and none of the others: above all not the
/// internal note, which never leaves the admin API (ADR 0018 §2.6), nor the
/// flag and the audit columns.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct VisiblePageRow {
    /// `pages.id`.
    pub id: i64,
    /// `pages.title`.
    pub title: String,
    /// `pages.slug`.
    pub slug: String,
    /// `pages.seo_description`; `None` for none.
    pub seo_description: Option<String>,
    /// `pages.content`, never NULL; `""` for a page without a body.
    pub content: String,
    /// `pages.content_policy`.
    pub content_policy: Option<String>,
    /// `pages.content_mac`.
    pub content_mac: Option<String>,
}

impl VisiblePageRow {
    /// The body with what its tag binds, as [`Model::stored_body`] gives it
    /// for the whole row.
    #[must_use]
    pub fn stored_body(&self) -> StoredBody<'_> {
        StoredBody {
            entity: ContentEntity::Pages,
            id: self.id,
            content: Some(&self.content),
            policy: self.content_policy.as_deref(),
            mac: self.content_mac.as_deref(),
        }
    }
}

/// A row of the list of the trash: the [`PageRow`] and who deleted it when.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
struct TrashedPageRow {
    /// The page's columns, read under their own names.
    #[sea_orm(nested)]
    page: PageRow,
    /// `pages.deleted_at`, set for every page in the trash.
    deleted_at: DateTimeWithTimeZone,
    /// `pages.deleted_by`; NULL for the system.
    deleted_by: Option<i64>,
}

/// The refusal of a delete or a purge of a page that menu items still link
/// (ADR 0011 §3, §6, ADR 0018 §2.5). [`menu_items_in_the_way`] reads it from
/// the error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{} menu items link the page", items.total)]
pub struct MenuItemsInTheWay {
    /// The menu items, the newest first: the live ones for a delete, and
    /// those in the trash too for a purge.
    pub items: Dependents,
}

/// The menu items that kept a page from being deleted or purged, for the
/// caller's `409` (`crate::dtos::admin::pages::has_menu_items_envelope`).
///
/// - `error`: the error of [`ActiveModel::move_to_trash`] or
///   [`ActiveModel::purge`].
///
/// `None` for every other error.
#[must_use]
pub fn menu_items_in_the_way(error: &ModelError) -> Option<&Dependents> {
    match error {
        ModelError::Any(source) => source
            .downcast_ref::<MenuItemsInTheWay>()
            .map(|refusal| &refusal.items),
        _ => None,
    }
}

/// The live menu items that leave the public menu while a live page is
/// hidden (ADR 0018 §2.5, §3.5), which the page form's warning names before
/// the editor hides it ([`Model::live_menu_items`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageMenuItems {
    /// The live items that link the page: the same items, by the same
    /// query, that keep it from the trash (`page.has_live_menu_items`).
    pub linking: Dependents,
    /// The live items under those, which do not link the page themselves:
    /// the public menu leaves out an item's subtree with it.
    pub under: Dependents,
}

/// The history and the trash of a page read and write like any other's
/// (`controllers::admin::history`, recipe 14; `super::trash`, recipe 13),
/// and the global trash lists pages under their titles
/// (`controllers::admin::trash::REGISTRY`).
impl Trashable for Entity {
    type Snapshot = PageRevision;

    /// The page's title: a page is content, not a person (ADR 0011 §5).
    ///
    /// - `record`: the stored page.
    fn entry_label(record: &Model) -> Option<String> {
        Some(record.title.clone())
    }

    fn label_expr() -> Option<Expr> {
        Some(Column::Title.into_simple_expr())
    }
}

/// Every update of a page states the version that it is based on (ADR 0064).
impl Versioned for Entity {
    fn live_rows() -> sea_orm::Select<Self> {
        Model::find_live()
    }

    fn id_column() -> Column {
        Column::Id
    }

    fn updated_at_column() -> Column {
        Column::UpdatedAt
    }
}

/// What an edit of a page saves ([`ActiveModel::edit`]): the properties and,
/// when the request sent one, the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageEdit<'a> {
    /// The properties, checked with `PageSave::Edit`.
    pub input: &'a PageInput,
    /// The body that the content write service accepted for this page
    /// (`super::content::ContentSanitising::check_admin_write`), or `None`
    /// to keep the stored one.
    pub content: Option<&'a StoredContent>,
}

impl<'a> PageEdit<'a> {
    /// An edit of the properties that keeps the stored body.
    ///
    /// - `input`: the checked properties.
    #[must_use]
    pub const fn new(input: &'a PageInput) -> Self {
        Self {
            input,
            content: None,
        }
    }

    /// This edit with `content` as the page's new body.
    ///
    /// - `content`: the body that the content write service accepted, with
    ///   its tag made for the page that the edit saves.
    #[must_use]
    pub const fn with_content(self, content: &'a StoredContent) -> Self {
        Self {
            content: Some(content),
            ..self
        }
    }
}

/// A copy of a page made ready before its transaction
/// ([`Model::prepare_copy`]): the source page as read, the id reserved for
/// the copy and the source's body as the content write service stores it
/// for that id. Only [`Model::prepare_copy`] builds one, so the body always
/// is the source's and its tag always binds the copy's id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopySource {
    /// The live source page, as read before the copy's transaction.
    source: Model,
    /// The id reserved for the copy from the table's identity.
    id: i64,
    /// `S(source.content)`, tagged for [`Self::id`].
    body: StoredContent,
}

impl CopySource {
    /// The source page as it was read.
    #[must_use]
    pub const fn source(&self) -> &Model {
        &self.source
    }

    /// The id that the copy will have.
    #[must_use]
    pub const fn id(&self) -> i64 {
        self.id
    }

    /// The copy's body, as it will be stored.
    #[must_use]
    pub fn content(&self) -> &str {
        self.body.html()
    }
}

/// What [`Model::prepare_copy`] made of a live source page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreparedCopy {
    /// The copy can be made ([`Model::create_copy`]). Boxed: it holds the
    /// whole source row and its body (clippy's `large_enum_variant`).
    Ready(Box<CopySource>),
    /// The sanitiser refuses the source's body, which every read of the
    /// source serves empty (editor.md §8.2), so no copy can hold it: the
    /// finding, for the `422` on `content` (ADR 0094). Nothing was written.
    Refused(ContentError),
}

/// Why [`ActiveModel::edit`], or a step of the trash, refused a page before
/// it wrote anything. A programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditPageError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "the write needs the page's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
    /// The input has no slug. Only a create makes one from the title (ADR
    /// 0018 §2.3); an edit stores the slug that its input states, which
    /// `PageInput::check` with `PageSave::Edit` always gives.
    #[error(
        "edit needs the page's slug: check the input with `PageSave::Edit`, \
         which refuses an empty one"
    )]
    NoSlug,
}

/// A page save that [`LIVE_SLUG_INDEX`] refused: a live page already has the
/// slug. Inside [`ModelError::Any`]; [`slug_taken`] finds it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a page that is not in the trash already has the slug {slug:?}")]
pub struct SlugTaken {
    /// The slug that the save would have stored: the typed one, or the one
    /// made from the title.
    pub slug: String,
}

/// The [`SlugTaken`] refusal inside `error`, if it is one.
///
/// - `error`: the error of [`Model::create`] or [`ActiveModel::edit`].
///
/// `None` for every other error.
#[must_use]
pub fn slug_taken(error: &ModelError) -> Option<&SlugTaken> {
    match error {
        ModelError::Any(source) => source.downcast_ref(),
        _ => None,
    }
}

/// Begins the transaction of a new page, a create ([`Model::create`]) or a
/// copy ([`Model::create_copy`]), under `READ COMMITTED`, whatever the
/// `default_transaction_isolation` of the server, the database or the role.
///
/// - `db`: the application's pool.
///
/// The server may make the new page's slug, and when the index refuses the
/// made slug, the save reads the taken slugs again to see the slug of the
/// save that took it ([`insert_with_made_slug`]). Only under `READ
/// COMMITTED` does each statement see what was committed before it began.
/// Under `REPEATABLE READ` or `SERIALIZABLE` the transaction keeps the
/// snapshot of its first statement, so the second read would miss that
/// slug, the same slug would be made again, and every save that met another
/// one would be refused. sea-orm sets the level right after `BEGIN`, before
/// any query, as PostgreSQL requires.
///
/// # Errors
///
/// A database error when the transaction cannot begin.
pub async fn begin_new_page(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    db.begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await
}

/// Begins the transaction of a step of a page's trash
/// ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
/// [`ActiveModel::purge`]) under `READ COMMITTED`, whatever the
/// `default_transaction_isolation` of the server, the database or the role.
///
/// - `db`: the application's pool.
///
/// A delete and a purge lock the page's row and then read the menu items
/// that link it, so that they see the item of a save that the lock waited
/// for. Under `REPEATABLE READ` or `SERIALIZABLE` the transaction keeps the
/// snapshot of its first statement: a save that only holds the page `FOR
/// SHARE` leaves no new row version, so no serialization error comes either,
/// the read misses its item, and the delete would leave a live item linking
/// a page in the trash. A restore and a purge that meet a step committed
/// meanwhile read the row again under `READ COMMITTED`, and find it on the
/// other side of the trash (`404`), where a stricter level fails with a
/// serialization error. sea-orm sets the level right after `BEGIN`, before
/// any query, as PostgreSQL requires.
///
/// # Errors
///
/// A database error when the transaction cannot begin.
pub async fn begin_trash_step(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    db.begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await
}

/// The model error for a failed write of `slug`: [`SlugTaken`] when
/// [`LIVE_SLUG_INDEX`] refused it, and the database error itself otherwise.
///
/// - `error`: what the write returned.
/// - `slug`: the slug that the write stored.
fn slug_conflict_or_error(error: DbErr, slug: &str) -> ModelError {
    if unique_index::refused_by(&error, LIVE_SLUG_INDEX) {
        ModelError::wrap(SlugTaken {
            slug: slug.to_owned(),
        })
    } else {
        ModelError::DbErr(error)
    }
}

/// How often a new page's save makes its slug, from the title or from the
/// source page's, when the index refuses the one it made: twice, the second
/// time inside a savepoint, after the save that took the first one committed
/// (the module documentation says why).
const SLUG_ATTEMPTS: usize = 2;

/// The id and the body of a new page's row, a create's or a copy's: the id
/// reserved from the table's identity before the insert ([`reserve_id`]),
/// so that the body's integrity tag, which binds the row's id, could be made
/// before it, and the body that the content write service stores for that
/// id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NewRow<'a> {
    /// The reserved id.
    id: i64,
    /// The body, tagged for [`Self::id`]: a create's empty one
    /// (`ContentSanitising::empty_body`) or a copy's
    /// ([`Model::prepare_copy`]).
    body: &'a StoredContent,
}

/// Which statement writes the row of a page save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowWrite<'a> {
    /// The `INSERT` of a new page, a create or a copy, with its reserved id
    /// and its body.
    Insert(NewRow<'a>),
    /// The `UPDATE` of the live page with this id, with the body that the
    /// content write service accepted for it, or `None` to keep the stored
    /// one.
    Update(i64, Option<&'a StoredContent>),
}

/// The properties that a page save writes, but the slug: those of a checked
/// input, or, for a copy, those of its source page. The body comes with the
/// statement ([`RowWrite`]), which knows the row's id that its tag binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowValues<'a> {
    /// `pages.title`.
    title: &'a str,
    /// `pages.internal_note`; `None` for NULL.
    internal_note: Option<&'a str>,
    /// `pages.seo_description`; `None` for NULL.
    seo_description: Option<&'a str>,
    /// `pages.published`.
    published: bool,
}

impl<'a> RowValues<'a> {
    /// The columns of a save of the page form.
    ///
    /// - `input`: the checked properties.
    fn of_input(input: &'a PageInput) -> Self {
        Self {
            title: input.title(),
            internal_note: input.internal_note(),
            seo_description: input.seo_description(),
            published: input.published(),
        }
    }

    /// The columns of a copy of `source` (ADR 0018 §2.4): its title,
    /// internal note and SEO description, and hidden, because copies are
    /// archives or scratch work. The body is the [`CopySource`]'s.
    ///
    /// - `source`: the stored page that is copied. Its values are stored
    ///   ones, so they are written as they are, never checked again: an
    ///   imported page may hold one that the form would refuse now (a
    ///   one-letter title), and its copy keeps it, as its revision does.
    fn copy_of(source: &'a Model) -> Self {
        Self {
            title: &source.title,
            internal_note: source.internal_note.as_deref(),
            seo_description: source.seo_description.as_deref(),
            published: false,
        }
    }
}

/// What the server makes a new page's slug from when the save does not
/// state one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MadeSlug<'a> {
    /// A create left the slug empty: the title gives it
    /// ([`slug::generate`], ADR 0018 §2.3).
    FromTitle(&'a str),
    /// A copy: this slug of its source page with the first free number
    /// ([`slug::clone_slug`], ADR 0018 §2.4).
    CopyOf(&'a str),
}

/// The row that an insert of [`write_row`] returned.
///
/// - `row`: what the insert returned; an insert always returns its row.
///
/// # Errors
///
/// [`DbErr::RecordNotInserted`], an internal error, for `None`: never
/// [`ModelError::EntityNotFound`], which the handlers answer `404` for a
/// page that the request names (a copy's source), so a fault here could not
/// pass for a missing page.
fn inserted(row: Option<Model>) -> ModelResult<Model> {
    row.ok_or(ModelError::DbErr(DbErr::RecordNotInserted))
}

/// Writes the row of a page save with `slug` and returns it as stored:
/// `None` for an update that no live page matched.
///
/// - `db`: the save's transaction, or the savepoint of a made slug.
/// - `write`: the statement, with the body that it writes, if any.
/// - `actor`: who saves it; its user id becomes `updated_by`, and on a create
///   `created_by` too, NULL for [`Actor::System`].
/// - `values`: the properties to write.
/// - `slug`: the slug to store.
///
/// An insert leaves the instants and the trash columns to the database, and
/// states the reserved id, with the body, its policy and its tag that
/// `StoredContent::page_columns` sets for that id. An update is one
/// `UPDATE ... WHERE id = $id AND deleted_at IS NULL RETURNING *` with
/// `updated_at` set to `CURRENT_TIMESTAMP`; `created_at`, `created_by` and,
/// unless the write brings a body, which `page_columns` sets in the same
/// statement, the body and its two columns stay as they are.
///
/// # Errors
///
/// The database's refusal of the statement.
async fn write_row(
    db: &DatabaseTransaction,
    write: RowWrite<'_>,
    actor: Actor,
    values: &RowValues<'_>,
    slug: &str,
) -> Result<Option<Model>, DbErr> {
    let user_id = actor.user_id();
    let properties = ActiveModel {
        title: ActiveValue::Set(values.title.to_owned()),
        slug: ActiveValue::Set(slug.to_owned()),
        internal_note: ActiveValue::Set(values.internal_note.map(str::to_owned)),
        seo_description: ActiveValue::Set(values.seo_description.map(str::to_owned)),
        published: ActiveValue::Set(values.published),
        updated_by: ActiveValue::Set(user_id),
        ..Default::default()
    };
    match write {
        RowWrite::Insert(new) => new
            .body
            .page_columns(
                new.id,
                ActiveModel {
                    id: ActiveValue::Set(new.id),
                    created_by: ActiveValue::Set(user_id),
                    ..properties
                },
            )
            .insert(db)
            .await
            .map(Some),
        // The id addresses the row and is never part of the `SET` list.
        RowWrite::Update(id, body) => {
            let properties = match body {
                Some(body) => body.page_columns(id, properties),
                None => properties,
            };
            Ok(Entity::update_many()
                .set(properties)
                .col_expr(Column::UpdatedAt, Expr::current_timestamp())
                .filter(Column::Id.eq(id))
                .filter(Column::DeletedAt.is_null())
                .exec_with_returning(db)
                .await?
                .into_iter()
                .next())
        }
    }
}

/// Writes the row of a page save ([`write_row`]) with `input`'s typed slug
/// or, for a create without one, with the one that the title gives, made
/// again after a refusal of the index ([`insert_with_made_slug`]).
///
/// - `txn`: the save's transaction.
/// - `write`: the statement: [`RowWrite::Insert`] for a create, or
///   [`RowWrite::Update`] for an edit; a copy has its own path
///   ([`Model::create_copy`]).
/// - `actor`: who saves it.
/// - `input`: the checked page. An update's states its slug: only a create
///   makes one from the title (ADR 0018 §2.3).
///
/// # Errors
///
/// [`EditPageError::NoSlug`] for an update whose input has no slug, before
/// any query. [`SlugTaken`] when the index refused the typed slug or the last
/// made one; `txn` is aborted then, and only a rollback is left to do. A
/// database error of another statement.
async fn save_row(
    txn: &DatabaseTransaction,
    write: RowWrite<'_>,
    actor: Actor,
    input: &PageInput,
) -> ModelResult<Option<Model>> {
    let values = RowValues::of_input(input);
    if let Some(slug) = input.slug() {
        return write_row(txn, write, actor, &values, slug)
            .await
            .map_err(|error| slug_conflict_or_error(error, slug));
    }
    match write {
        RowWrite::Insert(new) => {
            insert_with_made_slug(txn, actor, &values, MadeSlug::FromTitle(input.title()), new)
                .await
                .map(Some)
        }
        RowWrite::Update(..) => Err(ModelError::wrap(EditPageError::NoSlug)),
    }
}

/// Inserts a new page with a slug that the server makes, made once more
/// when the index refused the first one ([`SLUG_ATTEMPTS`]), and returns the
/// stored row.
///
/// - `txn`: the save's transaction, begun with [`begin_new_page`].
/// - `actor`: who saves it.
/// - `values`: the properties to write.
/// - `made`: what the slug is made from.
/// - `new`: the reserved id and the body that the insert writes.
///
/// Each attempt reads the taken slugs again, so the second one sees the
/// slug of the save that took the first, once that save committed: this is
/// the backstop of ADR 0018 §2.4, "the unique constraint is the backstop, and
/// the endpoint retries once on a conflict" (the module documentation). The
/// second read sees that slug only under `READ COMMITTED`, which
/// [`begin_new_page`] sets; in a transaction under a stricter level, the
/// retry makes the same slug again and the save is refused. The retry
/// inserts with the same reserved id, which the rolled-back attempt left
/// free.
///
/// # Errors
///
/// [`SlugTaken`] with the last made slug when the index refused it too;
/// `txn` is aborted then, and only a rollback is left to do. A database
/// error of another statement; [`DbErr::RecordNotInserted`] if the insert
/// returned no row, which it always does.
async fn insert_with_made_slug(
    txn: &DatabaseTransaction,
    actor: Actor,
    values: &RowValues<'_>,
    made: MadeSlug<'_>,
    new: NewRow<'_>,
) -> ModelResult<Model> {
    let mut attempt = 1;
    loop {
        let taken = Model::taken_slugs(txn).await?;
        let slug = match made {
            MadeSlug::FromTitle(title) => slug::generate(title, &taken),
            MadeSlug::CopyOf(source) => slug::clone_slug(source, &taken),
        };
        // A transaction begun in a transaction is a savepoint (sea-orm), so
        // the index's refusal rolls back this statement alone, and the save
        // goes on.
        let savepoint = txn.begin().await?;
        match write_row(&savepoint, RowWrite::Insert(new), actor, values, &slug).await {
            Ok(row) => {
                savepoint.commit().await?;
                return inserted(row);
            }
            Err(error)
                if attempt < SLUG_ATTEMPTS && unique_index::refused_by(&error, LIVE_SLUG_INDEX) =>
            {
                savepoint.rollback().await?;
                attempt += 1;
            }
            Err(error) => return Err(slug_conflict_or_error(error, &slug)),
        }
    }
}

/// Writes the revision and the entry of a stored page save
/// (`revisions::record_save`), labelled with the title (ADR 0011 §5).
///
/// - `txn`: the save's transaction.
/// - `actor`: who saves it.
/// - `page`: the page as stored by the save.
/// - `reason`: why it was saved.
/// - `revert_of`: the revision that an edit was loaded from, if any.
/// - `details`: what the entry holds beside the save's own details: a
///   copy's source page ([`pages::clone_entry_details`]); `None` for none.
/// - `request_id`: Loco's request id; `None` outside a request.
///
/// # Errors
///
/// Every error of `revisions::record_save`.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    page: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    details: Option<Map<String, Value>>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = page.revision_snapshot();
    revisions::record_save(
        txn,
        actor,
        Save {
            revert_of,
            label: Some(page.title.clone()),
            details,
            request_id,
            ..Save::new(page.id, reason, &snapshot)
        },
    )
    .await?;
    Ok(())
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    /// Saves the row unchanged.
    ///
    /// - `_db`: unused; the hook needs no query.
    /// - `_insert`: unused.
    ///
    /// Loco's generated hook stamps `updated_at` from the system time on an
    /// update. backend3 takes stored instants from PostgreSQL's clock
    /// (recipe 7 steps 5 and 6 of the project skill), and the write paths
    /// set the audit columns themselves (ADR 0011 §2, §7).
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}

impl Model {
    /// The select of every live page, hidden ones included: the live-row
    /// helper of ADR 0011 §3, which every other live finder of pages starts
    /// from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The page's body as stored, with its policy, its integrity tag and
    /// what the tag binds, for `crate::domain::rich_text::integrity::verify`
    /// (editor.md §8.1, §8.2), and for the admin's read of the body for
    /// editing, which serves it through
    /// `super::content_serve::ContentServing::serve_content`. A page always
    /// has a body, the empty one at least (ADR 0018 §2.1), so `content` is
    /// never `None`.
    #[must_use]
    pub fn stored_body(&self) -> StoredBody<'_> {
        StoredBody {
            entity: ContentEntity::Pages,
            id: self.id,
            content: Some(&self.content),
            policy: self.content_policy.as_deref(),
            mac: self.content_mac.as_deref(),
        }
    }

    /// The page as the sitemap looks at it (`crate::domain::sitemap`). A
    /// caller that writes a page asks `SitemapEffect::of_page` with the row
    /// before the write and the row that the write returned.
    #[must_use]
    pub fn sitemap_entry(&self) -> PageEntry {
        PageEntry {
            slug: self.slug.clone(),
            state: PageState {
                published: self.published,
                in_trash: self.deleted_at.is_some(),
            },
            updated_at: self.updated_at.to_utc(),
        }
    }

    /// The select of every live page as a [`PageRow`].
    fn find_live_rows() -> Select<Entity> {
        Self::rows_of(Self::find_live())
    }

    /// `pages` as [`PageRow`]s: the columns of the row, and whether a live
    /// menu item links each page, from the `page_id`s of those items
    /// left-joined as [`MENU_LINKS_ALIAS`].
    ///
    /// - `pages`: the pages to read, live ones or those in the trash. Both
    ///   get the join, so the list's „Nincs menüpontja” filter, which names
    ///   its column, works beside the trash filter too.
    ///
    /// The joined table holds each `page_id` once (`DISTINCT`), so a page
    /// that several items link stays one row, and the list's total counts it
    /// once.
    fn rows_of(pages: Select<Entity>) -> Select<Entity> {
        // Here only, for `is_not_null` and `equals` on a joined column: in a
        // wider scope, its `eq` would compete with `ColumnTrait::eq`
        // (`super::labels` says the same).
        use sea_orm::sea_query::ExprTrait as _;

        let links = Alias::new(MENU_LINKS_ALIAS);
        let linked = menu_items::Model::page_links(PageLinkScope::Live)
            .select_only()
            .column(menu_items::Column::PageId)
            .distinct()
            .into_query();
        let mut select = pages
            .select_only()
            .columns([
                Column::Id,
                Column::Title,
                Column::Slug,
                Column::InternalNote,
                Column::SeoDescription,
                Column::Published,
                Column::UpdatedAt,
            ])
            .expr_as(
                Expr::col((links.clone(), menu_items::Column::PageId)).is_not_null(),
                "has_menu_item",
            );
        // sea-orm's `Select` joins entities and relations only; a derived
        // table is joined on the statement underneath.
        QueryTrait::query(&mut select).join_subquery(
            JoinType::LeftJoin,
            linked,
            links.clone(),
            Expr::col((links, menu_items::Column::PageId)).equals((Entity, Column::Id)),
        );
        select
    }

    /// One page of the live pages, hidden ones included, and their total, as
    /// a checked list request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::pages::LIST`).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch_rows`]).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_live_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<PageRow>> {
        list_page::fetch_rows(db, Self::find_live_rows(), query).await
    }

    /// The live page with `id`, a published or a hidden one, body included.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the page's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no page has the id or it is in the
    /// trash, so a trashed page reads like a missing one; a database error
    /// otherwise.
    pub async fn find_live_by_id<C>(db: &C, id: i64) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        Self::find_live()
            .filter(Column::Id.eq(id))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The live page with `id`, a published or a hidden one, as the list
    /// shows it.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the page's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no page has the id or it is in the
    /// trash, so a trashed page reads like a missing one; a database error
    /// otherwise.
    pub async fn find_live_row_by_id<C>(db: &C, id: i64) -> ModelResult<PageRow>
    where
        C: ConnectionTrait,
    {
        Self::find_live_rows()
            .filter(Column::Id.eq(id))
            .into_model::<PageRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The select of every page that the public read API shows: the live
    /// pages in the state of `crate::domain::public_pages::VISIBLE`,
    /// published and not in the trash (public-api.md §3). Every public read
    /// of pages starts from it, so the page by slug, the menu's links and the
    /// sitemap show the same pages.
    #[must_use]
    pub fn find_live_visible() -> Select<Entity> {
        // `find_live` leaves the trash out, which the rule asks for; the
        // assertion fails the build if the rule ever changes that.
        const { assert!(!VISIBLE.in_trash) };
        Self::find_live().filter(Column::Published.eq(VISIBLE.published))
    }

    /// Every visible page as the sitemap looks at it
    /// (`crate::domain::sitemap`, ADR 0019 §4), in no order: the slug, the
    /// last change and the state, by which the sitemap's own selection judges
    /// the page once more. Never a body, a title or the internal note.
    ///
    /// - `db`: the connection or transaction to read with.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when the query fails.
    pub async fn find_live_visible_for_sitemap<C>(db: &C) -> ModelResult<Vec<PageEntry>>
    where
        C: ConnectionTrait,
    {
        type Row = (
            String,
            bool,
            Option<DateTimeWithTimeZone>,
            DateTimeWithTimeZone,
        );
        let rows: Vec<Row> = Self::find_live_visible()
            .select_only()
            .columns([
                Column::Slug,
                Column::Published,
                Column::DeletedAt,
                Column::UpdatedAt,
            ])
            .into_tuple()
            .all(db)
            .await?;
        Ok(rows
            .into_iter()
            .map(|(slug, published, deleted_at, updated_at)| PageEntry {
                slug,
                state: PageState {
                    published,
                    in_trash: deleted_at.is_some(),
                },
                updated_at: updated_at.to_utc(),
            })
            .collect())
    }

    /// The visible page whose slug is exactly `slug`, with the columns that
    /// its public answer is made of (public-api.md §6.9, §7.12).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `slug`: the slug to look for, compared byte for byte (DEC-14):
    ///   PostgreSQL's `=` on `text` is byte equality under the database's
    ///   deterministic collation, so no other letter case, accent or trailing
    ///   space finds the page. A text with U+0000 would make PostgreSQL
    ///   refuse the query, so `crate::domain::v1_params::slug` keeps one out.
    ///
    /// At most one live page has a slug ([`LIVE_SLUG_INDEX`], which also
    /// serves the query); pages in the trash may have it too, and are left
    /// out.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no page has the slug, or only a
    /// hidden one or one in the trash does, so that none of them can be told
    /// apart; a database error otherwise.
    pub async fn find_live_visible_by_slug<C>(db: &C, slug: &str) -> ModelResult<VisiblePageRow>
    where
        C: ConnectionTrait,
    {
        Self::find_live_visible()
            .select_only()
            .columns([
                Column::Id,
                Column::Title,
                Column::Slug,
                Column::SeoDescription,
                Column::Content,
                Column::ContentPolicy,
                Column::ContentMac,
            ])
            .filter(Column::Slug.eq(slug))
            .into_model::<VisiblePageRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The select of every page in the trash.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// The page with `id` in the trash, body included.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the page's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no page has the id or it is live;
    /// a database error otherwise.
    pub async fn find_trashed_by_id<C>(db: &C, id: i64) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        Self::find_trashed()
            .filter(Column::Id.eq(id))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The page with `id` in the trash, as the list shows it: the answer of
    /// a delete, read in its transaction.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the page's id.
    ///
    /// # Errors
    ///
    /// As for [`Model::find_trashed_by_id`].
    pub async fn find_trashed_row_by_id<C>(db: &C, id: i64) -> ModelResult<PageRow>
    where
        C: ConnectionTrait,
    {
        Self::rows_of(Self::find_trashed())
            .filter(Column::Id.eq(id))
            .into_model::<PageRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// One page of the pages in the trash and their total, each with when
    /// and by whom it was deleted, as a checked list request with the trash
    /// filter asks: the [`PageRow`] of the live list, so the trash shows the
    /// same columns.
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch_rows`]), the names of the accounts in a second
    ///   read (`trash::with_deletions`).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_trashed_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<(PageRow, Deletion)>> {
        let select = Self::rows_of(Self::find_trashed())
            .column(Column::DeletedAt)
            .column(Column::DeletedBy);
        let page = list_page::fetch_rows::<Entity, TrashedPageRow>(db, select, query).await?;
        let rows = page
            .rows
            .into_iter()
            .map(|row| (row.page, row.deleted_at, row.deleted_by))
            .collect();
        Ok(Page {
            total: page.total,
            rows: trash::with_deletions(db, rows).await?,
        })
    }

    /// The live menu items that leave the public menu while the live page
    /// `id` is hidden (ADR 0018 §2.5, §3.5): those that link it and those
    /// under them, which the page form's warning names before the editor
    /// hides it. It writes nothing.
    ///
    /// - `db`: the connection to read with.
    /// - `id`: the page's id.
    ///
    /// The two reads are two statements: on the pool, an item saved between
    /// them may be in one and not the other. The warning informs and decides
    /// nothing, and the form reads it again at the next switch-off.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no live page has the id, so a
    /// trashed page reads like a missing one; a database error otherwise.
    pub async fn live_menu_items<C>(db: &C, id: i64) -> ModelResult<PageMenuItems>
    where
        C: ConnectionTrait,
    {
        // Only whether it is live: the body may be long.
        if Self::find_live()
            .filter(Column::Id.eq(id))
            .count(db)
            .await?
            == 0
        {
            return Err(ModelError::EntityNotFound);
        }
        Ok(PageMenuItems {
            linking: menu_items::Model::linking_page(db, PageLinkScope::Live, id).await?,
            under: menu_items::Model::under_page_links(db, id).await?,
        })
    }

    /// The title of the live page whose slug is `slug`, if one has it: the
    /// page that a refused restore names (`409 page.restore_slug_taken`, ADR
    /// 0011 §3, ADR 0018 §2.1). It reads the title alone, never the body.
    ///
    /// - `db`: the connection to read with: the pool, because the index's
    ///   refusal has aborted the restore's transaction.
    /// - `slug`: the trashed page's slug, which a live page took.
    ///
    /// `None` when no live page has it any more: renamed or deleted since
    /// the refusal.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn live_title_by_slug<C>(db: &C, slug: &str) -> ModelResult<Option<String>>
    where
        C: ConnectionTrait,
    {
        Ok(Self::find_live()
            .select_only()
            .column(Column::Title)
            .filter(Column::Slug.eq(slug))
            .into_tuple::<String>()
            .one(db)
            .await?)
    }

    /// The slug of a new page: the one that `title` gives, with a number
    /// where a page, live or in the trash, already has it
    /// ([`slug::generate`], ADR 0018 §2.3).
    ///
    /// - `db`: the transaction that will insert the page.
    /// - `title`: the new page's title.
    ///
    /// Two transactions may get the same slug; the unique index then refuses
    /// the second insert, which [`Model::create`] makes again once.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn generate_slug<C>(db: &C, title: &str) -> ModelResult<String>
    where
        C: ConnectionTrait,
    {
        Ok(slug::generate(title, &Self::taken_slugs(db).await?))
    }

    /// The slug of every page, live or in the trash: those that a slug that
    /// the server makes skips (ADR 0018 §2.1).
    ///
    /// - `db`: the connection or transaction to read with.
    ///
    /// Each statement of a transaction sees what was committed when it
    /// began, so a save that makes a slug again reads them again.
    ///
    /// # Errors
    ///
    /// A database error.
    async fn taken_slugs<C>(db: &C) -> ModelResult<BTreeSet<String>>
    where
        C: ConnectionTrait,
    {
        let taken: Vec<String> = Entity::find()
            .select_only()
            .column(Column::Slug)
            .into_tuple()
            .all(db)
            .await?;
        Ok(BTreeSet::from_iter(taken))
    }

    /// Creates the seed's pages that no live page names yet: the invented
    /// pages of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_PAGES`), which `Hooks::seed` passes after
    /// it has checked the environment.
    ///
    /// - `db`: the connection to write with; the pages are written in one
    ///   transaction of their own.
    /// - `sanitising`: the content write service of the process, which tags
    ///   each new page's empty body for its row
    ///   ([`ContentSanitising::empty_body`]).
    /// - `pages`: the pages to create, in order, so their ids grow in that
    ///   order.
    ///
    /// A page whose title a live page already has is left out, as
    /// [`super::authors::Model::seed_authors`] leaves out a name. Each page
    /// gets the slug that its title gives ([`Model::generate_slug`]), and
    /// the empty body as a create stores it, tagged for the page under the
    /// id reserved for it ([`reserve_id`]), so that the E2E suite's reads of
    /// a seed page's body are verbatim, as a created page's are, and never
    /// count as a fallback (editor.md §8.2).
    ///
    /// Returns how many pages it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a query fails. Nothing is written then.
    pub async fn seed_pages<C>(
        db: &C,
        sanitising: &ContentSanitising,
        pages: &[SeedPage],
    ) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for page in pages {
            let same_title = Self::find_live().filter(Column::Title.eq(page.title));
            if same_title.count(&txn).await? > 0 {
                continue;
            }
            let id = reserve_id(&txn).await?;
            sanitising
                .empty_body(ContentEntity::Pages, id)
                .page_columns(
                    id,
                    ActiveModel {
                        id: ActiveValue::Set(id),
                        title: ActiveValue::Set(page.title.to_owned()),
                        slug: ActiveValue::Set(Self::generate_slug(&txn, page.title).await?),
                        internal_note: ActiveValue::Set(page.internal_note.map(str::to_owned)),
                        published: ActiveValue::Set(page.published),
                        ..Default::default()
                    },
                )
                .insert(&txn)
                .await?;
            created += 1;
        }
        txn.commit().await?;
        Ok(created)
    }

    /// Creates a page as `actor`: the row, then its revision 1 and its
    /// `create` entry, in `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `txn`: the save's transaction, begun with [`begin_new_page`], so
    ///   that a made slug's retry sees the save that took the slug; the
    ///   caller commits it, or rolls it back on any error.
    /// - `sanitising`: the content write service of the process, which
    ///   stores the new page's empty body, tagged for its row
    ///   ([`ContentSanitising::empty_body`]).
    /// - `actor`: who creates it: the signed-in account
    ///   ([`Actor::User`]), whose id becomes `created_by` and `updated_by`,
    ///   or [`Actor::System`], which leaves both NULL (ADR 0011 §2).
    /// - `input`: the checked properties. A page that the editor did not
    ///   publish starts hidden (ADR 0018 §2.2).
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// The slug is the typed one or, when `input` has none, the one that the
    /// title gives (ADR 0018 §2.3; the module documentation says how a made
    /// slug that another save took is made again). The id is reserved from
    /// the table's identity first ([`reserve_id`], in `txn`), so that the
    /// body's tag can bind it; `created_at` and `updated_at` come from the
    /// `CURRENT_TIMESTAMP` defaults, the start of `txn`. The body is the
    /// empty one: a create takes none, as a post's does, and the page form's
    /// editor comes with the first save (editor.md §4.5, "As built"). It is
    /// stored as the content write service stores any body, with the
    /// current policy and its tag for this page, so that the page's first
    /// read, the edit form's right after the create, serves it verbatim and
    /// never counts as a fallback (editor.md §8.2); no sanitiser runs, so a
    /// create never waits for a permit. A create that is refused leaves its
    /// reserved id unused, as a rolled-back insert leaves an identity value.
    ///
    /// # Errors
    ///
    /// - [`SlugTaken`] ([`slug_taken`]) when a live page already has the
    ///   slug ([`LIVE_SLUG_INDEX`]); `txn` is aborted then, and only a
    ///   rollback is left to do;
    /// - every error of `revisions::record_save`, among them a refused
    ///   activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        sanitising: &ContentSanitising,
        actor: Actor,
        input: &PageInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let id = reserve_id(txn).await?;
        let body = sanitising.empty_body(ContentEntity::Pages, id);
        let new = NewRow { id, body: &body };
        let page = inserted(save_row(txn, RowWrite::Insert(new), actor, input).await?)?;
        record_save(txn, actor, &page, Reason::Create, None, None, request_id).await?;
        Ok(page)
    }

    /// Reads the live page `source_id` and makes its copy ready (Clone, ADR
    /// 0018 §2.4), before the copy's transaction: reserves the copy's id
    /// from the table's identity, then has the content write service make
    /// the copy's body for that id ([`ContentSanitising::copy_body`]), so
    /// that the copy's body goes in as the service stores it, tagged for the
    /// copy's own row (editor.md §8.1, §8.3): the source's stored bytes when
    /// their tag verifies, as every read of the source serves them, and the
    /// sanitiser's output of any other body.
    ///
    /// - `db`: the pool. Nothing is held across the sanitiser, which may take
    ///   seconds: the source is read and the id reserved first, each on a
    ///   connection of its own that goes back to the pool at once.
    /// - `sanitising`: the content write service of the process.
    /// - `source_id`: the id of the page to copy, a published or a hidden
    ///   one.
    ///
    /// The source is read without a lock and is not written: an edit of it,
    /// or its move to the trash, that commits meanwhile leaves the copy with
    /// the page as this read saw it, as if the copy came first. A reserved id
    /// that no copy takes, for a refused or a busy copy or one whose
    /// transaction rolled back, stays unused, as an identity value of a
    /// rolled-back insert does.
    ///
    /// Answers [`Busy`] when the source's body must go through the sanitiser
    /// and no permit became free in time; nothing was written then, as for
    /// [`PreparedCopy::Refused`]. A source body whose tag verifies is never
    /// either: it needs no sanitiser.
    ///
    /// # Errors
    ///
    /// - [`ModelError::EntityNotFound`] when no live page has `source_id`, a
    ///   trashed one included;
    /// - every error of [`ContentSanitising::copy_body`];
    /// - [`ModelError::DbErr`] when a statement fails.
    pub async fn prepare_copy(
        db: &DatabaseConnection,
        sanitising: &ContentSanitising,
        source_id: i64,
    ) -> ModelResult<Result<PreparedCopy, Busy>> {
        let source = Self::find_live_by_id(db, source_id).await?;
        let id = reserve_id(db).await?;
        let body = SourceBody {
            entity: ContentEntity::Pages,
            id: source.id,
            content: source.content.clone(),
            policy: source.content_policy.clone(),
            mac: source.content_mac.clone(),
        };
        Ok(match sanitising.copy_body(body, id).await? {
            Err(busy) => Err(busy),
            Ok(CopiedContent::Refused(finding)) => Ok(PreparedCopy::Refused(finding)),
            Ok(CopiedContent::Copied(body)) => Ok(PreparedCopy::Ready(Box::new(CopySource {
                source,
                id,
                body,
            }))),
        })
    }

    /// Copies a page as `actor` (Clone, ADR 0018 §2.4) with what
    /// [`Self::prepare_copy`] made ready: a new page with the reserved id
    /// and the source's title, internal note, content and SEO description,
    /// hidden, then its revision 1 and its `create` entry, which names the
    /// source page ([`pages::clone_entry_details`]), in `txn` (ADR 0011 §5,
    /// §7). Returns the stored copy.
    ///
    /// - `txn`: the copy's transaction, begun with [`begin_new_page`], so
    ///   that the made slug's retry sees the save that took the slug; the
    ///   caller commits it, or rolls it back on any error.
    /// - `actor`: who copies it: the signed-in account ([`Actor::User`]),
    ///   whose id becomes the copy's `created_by` and `updated_by`, or
    ///   [`Actor::System`], which leaves both NULL (ADR 0011 §2). The
    ///   source's audit columns are not copied.
    /// - `copy`: the source page as read, the copy's reserved id and its
    ///   body, tagged for that id.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// The copy's slug is the source's with the first number that no page,
    /// live or trashed, has ([`slug::clone_slug`]); a slug that another save
    /// took meanwhile is made once more, as a create's made slug is (the
    /// module documentation). The entry is labelled with the copy's title,
    /// which is the source's. The copy's body is the one that every read of
    /// the source served when it was read, its stored bytes or
    /// `S(source.content)`, with the current policy and its own tag
    /// (`StoredContent::page_columns`), in the insert's one statement.
    ///
    /// # Errors
    ///
    /// - [`SlugTaken`] ([`slug_taken`]) when the index refused the made slug
    ///   twice; `txn` is aborted then, and only a rollback is left to do;
    /// - every error of `revisions::record_save`, among them a refused
    ///   activity entry;
    /// - [`ModelError::DbErr`] when another statement fails, among them the
    ///   primary key's refusal of an id that another copy took, which only a
    ///   [`CopySource`] used twice can cause.
    pub async fn create_copy(
        txn: &DatabaseTransaction,
        actor: Actor,
        copy: &CopySource,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let page = insert_with_made_slug(
            txn,
            actor,
            &RowValues::copy_of(&copy.source),
            MadeSlug::CopyOf(&copy.source.slug),
            NewRow {
                id: copy.id,
                body: &copy.body,
            },
        )
        .await?;
        record_save(
            txn,
            actor,
            &page,
            Reason::Create,
            None,
            Some(pages::clone_entry_details(copy.source.id)),
            request_id,
        )
        .await?;
        Ok(page)
    }

    /// The page's revision snapshot: its properties and its body as stored
    /// (ADR 0011 §4).
    #[must_use]
    pub fn revision_snapshot(&self) -> PageRevision {
        PageRevision {
            title: self.title.clone(),
            slug: self.slug.clone(),
            internal_note: self.internal_note.clone(),
            seo_description: self.seo_description.clone(),
            published: self.published,
            content: self.content.clone(),
        }
    }
}

/// Takes the next value of the identity of `pages.id` for a new page, whose
/// body's tag binds the id before the insert: a copy's ([`Model::prepare_copy`])
/// and a create's ([`Model::create`], [`Model::seed_pages`]).
///
/// - `db`: the pool, for a copy, whose body is made before its transaction,
///   or the transaction of a create. `nextval` is never rolled back, so the
///   value is the caller's whatever its transactions do.
///
/// The insert then states the id, which the column takes (`GENERATED BY
/// DEFAULT AS IDENTITY`, ADR 0009): no other insert gets the same value from
/// the identity.
///
/// # Errors
///
/// The database's error.
async fn reserve_id<C>(db: &C) -> ModelResult<i64>
where
    C: ConnectionTrait,
{
    let sql = "SELECT nextval(pg_get_serial_sequence('pages', 'id'))";
    let id = db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await?
        .ok_or_else(|| DbErr::RecordNotFound(sql.to_owned()))?
        .try_get_by_index(0)?;
    Ok(id)
}

impl ActiveModel {
    /// Saves `edit` over this live page as `actor`: the row, then its next
    /// revision and the `update` entry (`revert` for a save that was loaded
    /// from an earlier revision) with the names of the fields that changed
    /// since the latest revision, the body among them, in `txn` (ADR 0011
    /// §7), and returns the stored row.
    ///
    /// - `self`: the page, from a stored row (`into_active_model`). Only its
    ///   `id` is read: the columns the edit writes come from `edit`, so a
    ///   column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are.
    /// - `edit`: the properties, checked with `PageSave::Edit`, so they
    ///   state the slug, which is stored as it is: an edit never makes one
    ///   from the title (ADR 0018 §2.3), and a changed title keeps the slug;
    ///   and the body that the content write service accepted for this page,
    ///   which sets the body, its policy and its tag in the same `UPDATE`, or
    ///   none, which keeps the stored body and its two columns as they are.
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// A page that was moved to the trash after the caller read it matches
    /// nothing. A save that changes nothing still writes a revision and an
    /// entry that lists no field: ADR 0011 §4 writes one revision per update.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditPageError::NoId`] when `self` has no
    ///   `id`, and with [`EditPageError::NoSlug`] when the input has no slug,
    ///   both before any query;
    /// - [`ModelError::EntityNotFound`] when no live page has the id;
    /// - [`SlugTaken`] ([`slug_taken`]) when another live page already has
    ///   the slug ([`LIVE_SLUG_INDEX`]); `txn` is aborted then, and only a
    ///   rollback is left to do;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the page
    ///   (`revisions::unknown_revert_of`) and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        edit: PageEdit<'_>,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        let page = save_row(txn, RowWrite::Update(id, edit.content), actor, edit.input)
            .await?
            .ok_or(ModelError::EntityNotFound)?;
        record_save(
            txn,
            actor,
            &page,
            Reason::of_edit(revert_of),
            revert_of,
            None,
            request_id,
        )
        .await?;
        Ok(page)
    }

    /// Moves this live page to the trash as `actor`, with a `delete` entry
    /// ([`trash::move_to_trash`]), and returns the stored row.
    ///
    /// - `self`: the page, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction, from [`begin_trash_step`]; the caller
    ///   commits it, or rolls it back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditPageError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live page has the id;
    /// - [`ModelError::Any`] with [`MenuItemsInTheWay`] while a live menu
    ///   item links the page; nothing was written then;
    /// - every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        lock_live(txn, id).await?;
        refuse_with_menu_items(txn, PageLinkScope::Live, id).await?;
        trash::move_to_trash::<Entity>(txn, actor, self, request_id).await
    }

    /// Brings this trashed page back as `actor`, with a `restore` entry
    /// ([`trash::restore`]), and returns the stored row. It stays published
    /// or hidden as it was.
    ///
    /// - `self`: the page, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction, from [`begin_trash_step`]; the
    ///   caller commits it, or rolls it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::EntityNotFound`] when no trashed page has the id;
    /// - [`ModelError::EntityAlreadyExists`] when a live page has taken the
    ///   page's slug meanwhile: [`LIVE_SLUG_INDEX`] refused the restore, and
    ///   `txn` is aborted, so only a rollback is left to do (ADR 0011 §3);
    /// - every other error of [`trash::restore`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::restore::<Entity>(txn, actor, self, request_id)
            .await
            .map_err(|error| match error {
                ModelError::DbErr(error) => unique_index::conflict_or_error(error, LIVE_SLUG_INDEX),
                error => error,
            })
    }

    /// Deletes this trashed page for good as `actor`, with its revisions and
    /// a `purge` entry that keeps its title ([`trash::purge`]), and returns
    /// the row as it was (ADR 0011 §6). A page owns no file.
    ///
    /// - `self`: the page, from a stored row; only its `id` is read.
    /// - `txn`: the **outermost** transaction of the purge, from
    ///   [`begin_trash_step`], which becomes a permanent-delete transaction;
    ///   the caller commits it, or rolls it back on any error.
    /// - `actor`: who purges it.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditPageError::NoId`] when `self` has no
    ///   `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no trashed page has the id;
    /// - [`ModelError::Any`] with [`MenuItemsInTheWay`] while a menu item,
    ///   live or in the trash, links the page; nothing was written then;
    /// - every other error of [`trash::purge`].
    pub async fn purge(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        // The lock that the DELETE takes, from here on: a restore, after
        // which an item could link the page again, waits, and then finds no
        // page; a purge that waited for a restore finds it live, `404`. The
        // id alone: the body may be long.
        Model::find_trashed()
            .select_only()
            .column(Column::Id)
            .filter(Column::Id.eq(id))
            .lock(LockType::Update)
            .into_tuple::<i64>()
            .one(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)?;
        refuse_with_menu_items(txn, PageLinkScope::Any, id).await?;
        trash::purge::<Entity>(txn, actor, self, request_id).await
    }

    /// The id of the stored row that this active model was built from.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] with [`EditPageError::NoId`] when it has none.
    fn stored_id(&self) -> ModelResult<i64> {
        match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => Ok(id),
            ActiveValue::NotSet => Err(ModelError::wrap(EditPageError::NoId)),
        }
    }
}

/// Reads the live page `id` and locks its row until `txn` ends.
///
/// - `txn`: the transaction of the delete.
/// - `id`: the page's id.
///
/// The lock is the one that an `UPDATE` takes, which a menu item save's `FOR
/// SHARE` on the page it links waits for, and which waits for that save: a
/// stronger one would also hold up the foreign key check of an item that
/// links the page.
///
/// # Errors
///
/// [`ModelError::EntityNotFound`] when no live page has the id, and
/// [`ModelError::DbErr`].
async fn lock_live(txn: &DatabaseTransaction, id: i64) -> ModelResult<()> {
    Model::find_live()
        .select_only()
        .column(Column::Id)
        .filter(Column::Id.eq(id))
        .lock(LockType::NoKeyUpdate)
        .into_tuple::<i64>()
        .one(txn)
        .await?
        .map(|_| ())
        .ok_or(ModelError::EntityNotFound)
}

/// Refuses a step of the trash while a menu item within `scope` links the
/// page.
///
/// - `txn`: the step's transaction, which has locked the page's row. This
///   statement comes after the lock, so it sees the item of a save that the
///   lock waited for, under the `READ COMMITTED` of [`begin_trash_step`].
/// - `scope`: the items that stand in the step's way: the live ones for a
///   delete, every one for a purge.
/// - `page_id`: the page's id.
///
/// # Errors
///
/// [`ModelError::Any`] with [`MenuItemsInTheWay`], and [`ModelError::DbErr`].
async fn refuse_with_menu_items(
    txn: &DatabaseTransaction,
    scope: PageLinkScope,
    page_id: i64,
) -> ModelResult<()> {
    let items = menu_items::Model::linking_page(txn, scope, page_id).await?;
    if items.total == 0 {
        return Ok(());
    }
    Err(ModelError::wrap(MenuItemsInTheWay { items }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::list_query::{FilterKind, parse};

    #[test]
    fn the_menu_item_filter_names_the_joined_column() {
        // The spec lives in the pure domain, which cannot name this module's
        // alias, so the two are held together here.
        let query = parse(&pages::LIST, Some("without_menu_item=true")).expect("the filter");
        let FilterKind::IsNull { column } = query.filters[0].key.kind else {
            panic!("not the menu item filter: {query:?}");
        };
        assert_eq!(column, format!("{MENU_LINKS_ALIAS}.page_id"));
    }
}
