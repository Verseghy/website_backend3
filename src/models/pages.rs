//! Information pages, „oldalak” (ADR 0018 §2; parity PAGE-01, PAGE-02), on
//! top of the generated `pages` entity: the live-row finders that every read
//! of pages goes through (ADR 0011 §3), the slug of a new page, the create
//! and the edit of a page's properties, and the copy of a page (Clone, ADR
//! 0018 §2.4), which write a page under the safety net (ADR 0011 §7), and the
//! three steps of the trash.
//!
//! A page in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every live finder starts from it.
//! Live is not public: a live page may be hidden, so a public read also asks
//! for `published` (ADR 0018 §2.2). The admin list reads [`PageRow`], which
//! leaves the body out and adds whether a live menu item links the page,
//! „Menüpont” (§2.5): the rows left-join the `page_id`s of those items as
//! [`MENU_LINKS_ALIAS`], whose column the list's „Nincs menüpontja” filter
//! names (`crate::domain::pages::LIST`). The items come from the one query
//! of the menu items that link a page, `super::menu_items::Model::page_links`.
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
//! [`crate::domain::pages::PageInput`], the only value they write, so a save
//! sets the title, the slug, the internal note, the SEO description and the
//! „Közzétéve” switch and nothing else (parity SHR-10); the content comes
//! with its own slice. Each writes the row, then the page's next revision
//! ([`PageRevision`], built from the stored row) and the `create` or `update`
//! entry (`revert` for an edit that was loaded from an earlier revision)
//! that names it and, for an edit, its changed fields, through
//! `revisions::record_save`, in the caller's transaction (ADR 0011 §4, §5,
//! §7). The entries carry the title: a page is content (ADR 0011 §5).
//!
//! **A copy** ([`Model::create_copy`]) writes no input: it reads the live
//! source page and inserts a new one with its title, internal note, content
//! and SEO description, hidden (ADR 0018 §2.4), with the `create` revision
//! and entry of any new page, whose `details` name the source page
//! (`crate::domain::pages::clone_entry_details`, ADR 0011 §5). It is the one
//! write here that sets the content: for now the source's stored bytes,
//! copied as they are. That is interim. Every body is to be written by the
//! content write service (ADR 0013 §5, editor.md §7.7), and once that service
//! writes page bodies, a copy must write its body through it too, in the same
//! transaction, sanitised and tagged for the copy's own id, or each copy
//! would be an out-of-band write (editor.md §8.3). Until then no other write
//! of a page sets a body, so every stored one, and every copy's, is the
//! empty default, and none is tagged ([`RowValues::content`]).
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
//! [`Model::seed_pages`], the invented pages of the development, test and E2E
//! seed, is the one write outside the safety net, without a revision or an
//! activity entry, as for the authors (ADR 0040).

use std::collections::BTreeSet;

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, FromQueryResult, IntoSimpleExpr, IsolationLevel,
    JoinType, PaginatorTrait, QuerySelect, QueryTrait, Select, TransactionSession,
    sea_query::{Alias, LockType},
};
use serde_json::{Map, Value};

pub use super::_entities::pages::{ActiveModel, Column, Entity, Model};
use super::{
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
    revision::Reason,
    rich_text::integrity::{ContentEntity, StoredBody},
    seed::SeedPage,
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

/// Which statement writes the row of a page save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowWrite {
    /// The `INSERT` of a new page.
    Insert,
    /// The `UPDATE` of the live page with this id.
    Update(i64),
}

/// The columns that a page save writes, but the slug: those of a checked
/// input, or, for a copy, those of its source page.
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
    /// `pages.content`; `None` leaves it alone: the column's default, the
    /// empty body, on an insert, and the stored body on an update. Only a
    /// copy writes one, its source's (ADR 0018 §2.4); the page form's saves
    /// come without the content (the module documentation).
    ///
    /// No write here sets `content_policy` or `content_mac`: only the content
    /// write service may (ADR 0013 §6, editor.md §8.1), and a tag binds its
    /// row's id, so the source's would not verify on a copy. Writing the
    /// source's bytes here, untagged, is interim: the content write service
    /// (`super::content`) does not write page bodies yet, it has the posts'
    /// columns only, no other write sets a page body, and none is served
    /// yet. Once that service writes page bodies, a copy must write
    /// its body through it, in the copy's transaction and tagged for the
    /// copy's id; an untagged body written here would then be an out-of-band
    /// write, which the read path counts and the planned monitoring alerts on
    /// (editor.md §8.3).
    content: Option<&'a str>,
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
            content: None,
        }
    }

    /// The columns of a copy of `source` (ADR 0018 §2.4): its title,
    /// internal note, content and SEO description, and hidden, because
    /// copies are archives or scratch work. The content's tag is not copied
    /// ([`RowValues::content`] says why).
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
            content: Some(&source.content),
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
    /// A copy: its source page's slug with the first free number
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
/// - `write`: the statement.
/// - `actor`: who saves it; its user id becomes `updated_by`, and on a create
///   `created_by` too, NULL for [`Actor::System`].
/// - `values`: the columns to write.
/// - `slug`: the slug to store.
///
/// An insert leaves `id`, the instants and the trash columns to the
/// database, and `content`, unless `values` has one, to its default, the
/// empty body. An update is one `UPDATE ... WHERE id = $id AND deleted_at IS
/// NULL RETURNING *` with `updated_at` set to `CURRENT_TIMESTAMP`;
/// `created_at`, `created_by` and, unless `values` has one, the content stay
/// as they are.
///
/// # Errors
///
/// The database's refusal of the statement.
async fn write_row(
    db: &DatabaseTransaction,
    write: RowWrite,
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
        content: values.content.map_or(ActiveValue::NotSet, |content| {
            ActiveValue::Set(content.to_owned())
        }),
        updated_by: ActiveValue::Set(user_id),
        ..Default::default()
    };
    match write {
        RowWrite::Insert => ActiveModel {
            created_by: ActiveValue::Set(user_id),
            ..properties
        }
        .insert(db)
        .await
        .map(Some),
        // The id addresses the row and is never part of the `SET` list.
        RowWrite::Update(id) => Ok(Entity::update_many()
            .set(properties)
            .col_expr(Column::UpdatedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(id))
            .filter(Column::DeletedAt.is_null())
            .exec_with_returning(db)
            .await?
            .into_iter()
            .next()),
    }
}

/// Writes the row of a page save ([`write_row`]) with `input`'s typed slug
/// or, for a create without one, with the one that the title gives, made
/// again after a refusal of the index ([`insert_with_made_slug`]).
///
/// - `txn`: the save's transaction.
/// - `write`: the statement.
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
    write: RowWrite,
    actor: Actor,
    input: &PageInput,
) -> ModelResult<Option<Model>> {
    let values = RowValues::of_input(input);
    if let Some(slug) = input.slug() {
        return write_row(txn, write, actor, &values, slug)
            .await
            .map_err(|error| slug_conflict_or_error(error, slug));
    }
    if write != RowWrite::Insert {
        return Err(ModelError::wrap(EditPageError::NoSlug));
    }
    insert_with_made_slug(txn, actor, &values, MadeSlug::FromTitle(input.title()))
        .await
        .map(Some)
}

/// Inserts a new page with a slug that the server makes, made once more
/// when the index refused the first one ([`SLUG_ATTEMPTS`]), and returns the
/// stored row.
///
/// - `txn`: the save's transaction, begun with [`begin_new_page`].
/// - `actor`: who saves it.
/// - `values`: the columns to write.
/// - `made`: what the slug is made from.
///
/// Each attempt reads the taken slugs again, so the second one sees the
/// slug of the save that took the first, once that save committed: this is
/// the backstop of ADR 0018 §2.4, "the unique constraint is the backstop, and
/// the endpoint retries once on a conflict" (the module documentation). The
/// second read sees that slug only under `READ COMMITTED`, which
/// [`begin_new_page`] sets; in a transaction under a stricter level, the
/// retry makes the same slug again and the save is refused.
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
        match write_row(&savepoint, RowWrite::Insert, actor, values, &slug).await {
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
    /// (editor.md §8.1, §8.2). No write here tags a page's body yet
    /// (`RowValues::content`), so every stored page body is unverified until
    /// the content write service writes page bodies.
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
    /// - `pages`: the pages to create, in order, so their ids grow in that
    ///   order.
    ///
    /// A page whose title a live page already has is left out, as
    /// [`super::authors::Model::seed_authors`] leaves out a name. Each page
    /// gets the slug that its title gives ([`Model::generate_slug`]).
    ///
    /// Returns how many pages it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a query fails. Nothing is written then.
    pub async fn seed_pages<C>(db: &C, pages: &[SeedPage]) -> ModelResult<u64>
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
            ActiveModel {
                title: ActiveValue::Set(page.title.to_owned()),
                slug: ActiveValue::Set(Self::generate_slug(&txn, page.title).await?),
                internal_note: ActiveValue::Set(page.internal_note.map(str::to_owned)),
                published: ActiveValue::Set(page.published),
                ..Default::default()
            }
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
    /// slug that another save took is made again). `id`, `created_at` and `updated_at` come from the database:
    /// the identity and the `CURRENT_TIMESTAMP` defaults, the start of `txn`.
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
        actor: Actor,
        input: &PageInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let page = inserted(save_row(txn, RowWrite::Insert, actor, input).await?)?;
        record_save(txn, actor, &page, Reason::Create, None, None, request_id).await?;
        Ok(page)
    }

    /// Copies the live page `source_id` as `actor` (Clone, ADR 0018 §2.4):
    /// a new page with its title, internal note, content and SEO description,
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
    /// - `source_id`: the id of the page to copy, a published or a hidden
    ///   one.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// The copy's slug is the source's with the first number that no page,
    /// live or trashed, has ([`slug::clone_slug`]); a slug that another save
    /// took meanwhile is made once more, as a create's made slug is (the
    /// module documentation). The source page is read without a lock and is
    /// not written: an edit of it that commits meanwhile leaves the copy with
    /// the version that this read saw, as if the copy came first. The entry
    /// is labelled with the copy's title, which is the source's. The copy's
    /// content is, for now, the source's stored bytes, written as they are
    /// and without a tag: this is interim, until the content write service
    /// writes page bodies, which this copy must then go through
    /// ([`RowValues::content`] says why).
    ///
    /// # Errors
    ///
    /// - [`ModelError::EntityNotFound`] when no live page has `source_id`, a
    ///   trashed one included, before anything is written;
    /// - [`SlugTaken`] ([`slug_taken`]) when the index refused the made slug
    ///   twice; `txn` is aborted then, and only a rollback is left to do;
    /// - every error of `revisions::record_save`, among them a refused
    ///   activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn create_copy(
        txn: &DatabaseTransaction,
        actor: Actor,
        source_id: i64,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let source = Self::find_live_by_id(txn, source_id).await?;
        let copy = insert_with_made_slug(
            txn,
            actor,
            &RowValues::copy_of(&source),
            MadeSlug::CopyOf(&source.slug),
        )
        .await?;
        record_save(
            txn,
            actor,
            &copy,
            Reason::Create,
            None,
            Some(pages::clone_entry_details(source.id)),
            request_id,
        )
        .await?;
        Ok(copy)
    }

    /// The page's revision snapshot: its properties as stored (ADR 0011 §4).
    #[must_use]
    pub fn revision_snapshot(&self) -> PageRevision {
        PageRevision {
            title: self.title.clone(),
            slug: self.slug.clone(),
            internal_note: self.internal_note.clone(),
            seo_description: self.seo_description.clone(),
            published: self.published,
        }
    }
}

impl ActiveModel {
    /// Saves `input` over this live page as `actor`: the row, then its next
    /// revision and the `update` entry (`revert` for a save that was loaded
    /// from an earlier revision) with the names of the fields that changed
    /// since the latest revision, in `txn` (ADR 0011 §7), and returns the
    /// stored row.
    ///
    /// - `self`: the page, from a stored row (`into_active_model`). Only its
    ///   `id` is read: the columns the edit writes come from `input`, so a
    ///   column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are,
    ///   and so does the content.
    /// - `input`: the properties, checked with `PageSave::Edit`, so it states
    ///   the slug, which is stored as it is: an edit never makes one from the
    ///   title (ADR 0018 §2.3), and a changed title keeps the slug.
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
    ///   `id`, and with [`EditPageError::NoSlug`] when `input` has no slug,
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
        input: &PageInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = self.stored_id()?;
        let page = save_row(txn, RowWrite::Update(id), actor, input)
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
