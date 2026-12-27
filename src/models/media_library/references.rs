//! Which records name a file of the media library, or for a folder a file in
//! it: the one place that a rename, a move, a delete into the media trash,
//! a permanent delete and the admin's warning before them ask (ADR 0015 §5,
//! "References", as amended there for D314; ADR 0111 §1, §4; parity FILE-01,
//! NEW-05).
//!
//! **Two kinds of references.** A Diáktoll issue (its PDF or its cover) and
//! a partner banner (its image) hold the file's path in a column, and release
//! 1 rewrites none: once the file is gone from that path, the home page shows
//! a missing image and the issue a dead PDF. So they keep the file where it
//! is ([`Reference::blocks`]; "Refuse for Diáktoll issues and banners; list
//! menu links", research: DECISIONS R68 (D314); "Refuse both, as for a
//! rename", R70 (D332)). A post, a page or a menu item only links to the
//! file, and so does a home-page notice, a partner banner by the link behind
//! it, or an event by its description: it is listed for the editor and
//! refuses nothing ("List them as a warning, block nothing", R81 (D366)).
//! One banner can do both, by its image and by its link: it is then listed
//! twice, once for each.
//!
//! **Only the first kind is read for a step.** [`holders`] is all that a
//! rename, a move, a delete, a permanent delete and the 30-day clean-up ask,
//! so no link can refuse, delay or change one. [`references_of`], the admin's
//! list, alone reads the links.
//!
//! **A record in the trash counts too**, in both kinds, as a trashed canteen
//! day keeps a dish from its permanent delete: its restore would bring back a
//! path that leads nowhere, and nobody would be told. An editor who wants the
//! file gone chooses another file in the record, or deletes the record for
//! good.
//!
//! **What names an entry.** For the two columns, a stored path that is the
//! entry's or lies below it (`media_references::names_path`), whether or not
//! the file is there: a record may be saved with an image that is missing
//! (`controllers::admin::banners`), and moving its folder away would keep
//! the file from ever coming back to that path. For a body, a link and an
//! event's description, an address in one of the spellings of
//! `crate::domain::media_references`.
//!
//! **A permanent delete** asks for the former path of the item, and counts
//! only a record that still needs a file of the item ([`check_item_unneeded`]):
//! the item holds the file that the record names, and the library has none at
//! that path now. After „Csere” (ADR 0109), or an upload under the old name,
//! the record shows the live file and needs none of the item, and neither
//! does a record whose file a trashed folder never held. The maintainer
//! confirmed this reading of D332 ("As built: only while the record still
//! needs it", research: DECISIONS R81 (D365)). The 30-day clean-up
//! (`super::trash::clean_up`) deletes an item by the same rule and keeps one
//! that a record still needs until none does (D367).
//!
//! **The check and a save at the same time.** The check is the last one
//! before the rename, and no lock joins it with a record's save. For an image
//! a lock would close no gap: a save never looks whether the image is there
//! (`crate::domain::library_refs`), so one from a form that was loaded before
//! the rename names the old path a moment later all the same. An issue's
//! save does read its PDF, and a rename between that read and the save's
//! commit leaves the issue with a path that is gone, for as long as nobody
//! picks the PDF again. That moment is accepted: two people would have to act
//! on one file within it, and a lock would hold a database transaction open
//! over the volume's calls in every step here and in every save of an issue.
//!
//! „Csere” is not asked: the new file takes the old one's path.
//!
//! **Another column that holds a library path** joins [`holders`], with a
//! [`Keeper`] of its own. The matches on [`Keeper`] and [`ReferenceTable`]
//! name every variant, so the code does not compile until the new one has its
//! error code (`controllers::admin::media_library::in_use_envelope`) and its
//! resource in the list; its label is made in [`holders`], beside its row.
//! Another column that only links to library files joins [`naming_each`].
//!
//! **What the list costs.** One question reads each text once, on one
//! connection at a time, whether it is about one entry or about the hundred
//! that a delete takes at most (ADR 0110): one query for each table, and two
//! for the banners, by their image and by their link. [`references_of_each`]
//! is that read, and [`references_of`] asks it for a single entry. PostgreSQL
//! gives only the texts that hold an address of the library at all
//! (`media_references::library_pattern`), and
//! `media_references::EntryFinder` compares the addresses in each with those
//! of all entries. The posts' bodies are nearly all of that cost, so the rows
//! arrive one by one and no more than one body is held at a time. The SQL
//! could compare the addresses too, with a `LIKE` for each spelling and end,
//! but PostgreSQL reads a long body back from its compressed storage for
//! every one of them, which took longer for one accented name than this read
//! takes for a hundred.
//!
//! **No bound of its own.** The home page's figures and the public searches
//! hold back what runs of them at a time (`crate::models::dashboard`,
//! ADR 0130), because each opening of a page and each search asks again. This
//! question is asked once, when somebody opens a dialog, by an account with
//! `manage media`, and it holds one connection of the pool for the time of one
//! read. sqlx sends PostgreSQL no cancel request, so the statement of a
//! question that is given up goes on and keeps its connection until it has
//! ended, which is at most the rest of that one read, whatever the number of
//! entries.

use std::slice;

use chrono::NaiveDate;
use futures_util::TryStreamExt as _;
use loco_rs::model::{ModelError, ModelResult};
use rustix::fs::FileType;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter as _,
    QueryOrder as _, QuerySelect as _, sea_query::LikeExpr,
};

use super::{
    LibraryError, Volume, file_head_blocking,
    relocate::{RelocateError, blocking_relocate, open_entry, parent_of},
    trash::{HeldItem, TrashError},
};
use crate::{
    domain::{
        budapest,
        media_paths::UploadsPath,
        media_references::{
            EntryFinder, Held, Named, banner_label, below_pattern, issue_label, library_pattern,
            names_path,
        },
        trash::{Dependents, MAX_NAMED_DEPENDENTS},
    },
    models::_entities::{banners, diaktoll_issues, events, menu_items, notices, pages, posts},
    settings::MediaSettings,
};

/// Which table names an entry of the library, in the order in which
/// [`references_of`] lists them; the banners that only link to it come after
/// the notices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReferenceTable {
    /// `diaktoll_issues`, by the PDF or the cover.
    DiaktollIssues,
    /// `banners`, by the image or by the link behind it.
    Banners,
    /// `posts`, by the body.
    Posts,
    /// `pages`, by the body.
    Pages,
    /// `menu_items`, by the link.
    MenuItems,
    /// `notices`, by the link.
    Notices,
    /// `events`, by the description.
    Events,
}

/// The kind of a record that keeps its file where it is, in the order in
/// which a refusal names them. Apart from [`ReferenceTable`], so that a
/// refusal is never about a record that only links to the file, and so that
/// what answers one ([`InUse::keeper`]) must know every kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Keeper {
    /// A Diáktoll issue, by the PDF or the cover.
    DiaktollIssue,
    /// A partner banner, by the image.
    Banner,
}

impl Keeper {
    /// The table of such a record.
    #[must_use]
    pub const fn table(self) -> ReferenceTable {
        match self {
            Self::DiaktollIssue => ReferenceTable::DiaktollIssues,
            Self::Banner => ReferenceTable::Banners,
        }
    }
}

/// A record that names an entry of the library, once for each kind of
/// reference that it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// The record's table.
    pub table: ReferenceTable,
    /// Its id.
    pub id: i64,
    /// What the admin calls it: a post's, a page's, an event's or an issue's
    /// title, a banner's alternative text, a menu item's name, a notice's
    /// message.
    pub title: String,
    /// An issue's calendar day; `None` for every other record.
    pub date: Option<NaiveDate>,
    /// A live banner's place from 1, as the banners' list shows it; `None`
    /// for one in the trash, which has none there, and every other record.
    pub place: Option<i64>,
    /// Whether it is in the trash.
    pub trashed: bool,
    /// Whether it keeps the file where it is, as a [`Holder`]; otherwise it
    /// only links to it (the module documentation says why).
    pub blocks: bool,
}

/// The records of one kind that keep an entry where it is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "{} record(s) of {:?} name the media library entry or a file in it, so it stays: {}",
    .records.total,
    .keeper.table(),
    .records.names.join("; ")
)]
pub struct InUse {
    /// What kind of records they are.
    pub keeper: Keeper,
    /// The ids of the named records, in the order of the names.
    pub ids: Vec<i64>,
    /// How many there are, those in the trash included, and the first ones as
    /// the refusal names them (`media_references::issue_label` and
    /// `banner_label`), at most `domain::trash::MAX_NAMED_DEPENDENTS`.
    pub records: Dependents,
}

/// Why [`check_unused`] did not let a step go on.
#[derive(Debug, thiserror::Error)]
pub enum UseError {
    /// Records are in the way.
    #[error(transparent)]
    InUse(#[from] InUse),
    /// A query failed.
    #[error("the records that name a media library entry could not be read: {0}")]
    Query(ModelError),
}

/// A record that keeps an entry where it is, and which of its files are the
/// entry or lie below it.
#[derive(Debug, Clone)]
pub(super) struct Holder {
    /// Its kind.
    keeper: Keeper,
    /// The record, whose table is the kind's.
    reference: Reference,
    /// What a refusal calls it (`media_references::issue_label` or
    /// `banner_label`).
    label: String,
    /// The stored paths, at least one.
    paths: Vec<String>,
}

/// A banner as a reference to an entry.
///
/// - `banner`: the stored banner, live or in the trash.
/// - `blocks`: `true` for its image, `false` for the link behind it.
fn banner_reference(banner: banners::Model, blocks: bool) -> Reference {
    let trashed = banner.deleted_at.is_some();
    Reference {
        table: ReferenceTable::Banners,
        id: banner.id,
        title: banner.alt,
        date: None,
        place: (!trashed).then(|| i64::from(banner.position) + 1),
        trashed,
        blocks,
    }
}

/// The condition that `column` holds one of `paths` or the path of a file
/// below one: `media_references::names_path`, in SQL.
///
/// - `column`: a column of a library file's path.
/// - `paths`: the entries' paths.
fn holds_path<C: ColumnTrait>(column: C, paths: &[UploadsPath]) -> Condition {
    paths.iter().fold(Condition::any(), |condition, path| {
        condition
            .add(column.eq(path.as_str()))
            .add(column.like(LikeExpr::new(below_pattern(path)).escape('\\')))
    })
}

/// The Diáktoll issues, then the partner banners, live and in the trash, that
/// name the entry at `path` or a file below it, each by id. A step takes them
/// through [`check_unused`], and a permanent delete, which has the volume to
/// ask too, hands them to [`check_item_unneeded`].
///
/// - `db`: the connection or transaction to read with.
/// - `path`: the entry's path; that of a trashed item for its purge.
///
/// # Errors
///
/// As for [`holders_of_any`].
pub(super) async fn holders(
    db: &impl ConnectionTrait,
    path: &UploadsPath,
) -> ModelResult<Vec<Holder>> {
    holders_of_any(db, slice::from_ref(path)).await
}

/// The Diáktoll issues, then the partner banners, live and in the trash, that
/// name one of the entries at `paths` or a file below one, each by id: the
/// one read behind every refusal, which asks about one entry ([`holders`]),
/// and the admin's list, which may ask about several.
///
/// - `db`: the connection or transaction to read with.
/// - `paths`: the entries' paths, at least one ([`naming_each`] reads nothing
///   for none).
///
/// # Errors
///
/// [`ModelError::DbErr`] when a query fails, and [`ModelError::Any`] when an
/// issue's stored date is no Budapest midnight, which its CHECK refuses.
async fn holders_of_any(
    db: &impl ConnectionTrait,
    paths: &[UploadsPath],
) -> ModelResult<Vec<Holder>> {
    let issues = diaktoll_issues::Entity::find()
        .filter(
            Condition::any()
                .add(holds_path(diaktoll_issues::Column::Pdf, paths))
                .add(holds_path(diaktoll_issues::Column::CoverImage, paths)),
        )
        .order_by_asc(diaktoll_issues::Column::Id)
        .all(db)
        .await?;
    let shown = banners::Entity::find()
        .filter(holds_path(banners::Column::Image, paths))
        .order_by_asc(banners::Column::Id)
        .all(db)
        .await?;
    let mut found = Vec::with_capacity(issues.len() + shown.len());
    for issue in issues {
        let date = budapest::midnight_to_date(issue.date.to_utc()).map_err(ModelError::wrap)?;
        let keeper = Keeper::DiaktollIssue;
        found.push(Holder {
            keeper,
            label: issue_label(date, &issue.title),
            reference: Reference {
                table: keeper.table(),
                id: issue.id,
                title: issue.title,
                date: Some(date),
                place: None,
                trashed: issue.deleted_at.is_some(),
                blocks: true,
            },
            paths: std::iter::once(issue.pdf)
                .chain(issue.cover_image)
                .filter(|stored| paths.iter().any(|path| names_path(stored, path)))
                .collect(),
        });
    }
    found.extend(shown.into_iter().map(|banner| {
        let paths = vec![banner.image.clone()];
        let reference = banner_reference(banner, true);
        Holder {
            keeper: Keeper::Banner,
            label: banner_label(reference.place, &reference.title),
            reference,
            paths,
        }
    }));
    Ok(found)
}

/// The refusal that `holders` give, or `Ok` for none: the issues' before
/// the banners', so that a message is about one kind of record. The admin's
/// dialog lists both kinds before the step.
///
/// - `holders`: the records in the way.
///
/// # Errors
///
/// [`InUse`] for at least one record.
fn check_free<'a>(holders: impl IntoIterator<Item = &'a Holder>) -> Result<(), InUse> {
    let mut found: Vec<&Holder> = holders.into_iter().collect();
    let Some(keeper) = found.iter().map(|holder| holder.keeper).min() else {
        return Ok(());
    };
    found.retain(|holder| holder.keeper == keeper);
    let limit = usize::try_from(MAX_NAMED_DEPENDENTS).unwrap_or(usize::MAX);
    let (ids, names) = found
        .iter()
        .take(limit)
        .map(|holder| (holder.reference.id, holder.label.clone()))
        .unzip();
    Err(InUse {
        keeper,
        ids,
        records: Dependents {
            total: i64::try_from(found.len()).unwrap_or(i64::MAX),
            names,
        },
    })
}

/// Refuses a rename, a move or a delete of the entry at `path` while a
/// Diáktoll issue or a partner banner names it or a file in it.
///
/// - `db`: the database.
/// - `path`: the entry's path.
///
/// # Errors
///
/// [`UseError::InUse`] with the records, and [`UseError::Query`] when a query
/// fails.
pub(super) async fn check_unused(
    db: &DatabaseConnection,
    path: &UploadsPath,
) -> Result<(), UseError> {
    let holders = holders(db, path).await.map_err(UseError::Query)?;
    Ok(check_free(&holders)?)
}

/// Refuses the permanent delete of an item of the media trash while a
/// Diáktoll issue or a partner banner still needs a file of it: the item
/// holds the file that the record names, and the library has none at that
/// path now. File-system calls only, for the purge's blocking half, so that
/// nothing waits between them and the rename.
///
/// - `volume`: the media root.
/// - `item`: the item, held open.
/// - `path`: the item's former path.
/// - `named_by`: what [`holders`] answered for `path`.
///
/// # Errors
///
/// [`TrashError::InUse`] with the records, [`TrashError::Library`] when the
/// media root cannot be read, and [`TrashError::Storage`] when the item
/// cannot; neither is read when no record names the path.
pub(super) fn check_item_unneeded(
    volume: &Volume,
    item: &HeldItem,
    path: &UploadsPath,
    named_by: &[Holder],
) -> Result<(), TrashError> {
    let mut in_the_way = Vec::new();
    for holder in named_by {
        for stored in &holder.paths {
            if needs_item(volume, item, path, stored)? {
                in_the_way.push(holder);
                // One record, however many of its files the item holds.
                break;
            }
        }
    }
    Ok(check_free(in_the_way)?)
}

/// Whether a record that names `stored` needs the item for it
/// ([`check_item_unneeded`]).
///
/// - `volume`, `item`, `path`: as for [`check_item_unneeded`].
/// - `stored`: the record's stored path, `path` or one below it
///   (`media_references::names_path`).
///
/// # Errors
///
/// As for [`check_item_unneeded`], without the refusal.
fn needs_item(
    volume: &Volume,
    item: &HeldItem,
    path: &UploadsPath,
    stored: &str,
) -> Result<bool, TrashError> {
    // A path that the library cannot address, which no save stores, can be
    // looked up on neither side: the record keeps the item.
    let Ok(stored) = UploadsPath::parse(stored) else {
        return Ok(true);
    };
    let depth = path.segments().count();
    Ok(item.holds_file(stored.segments().skip(depth))?
        && file_head_blocking(volume, &stored, 0)?.is_none())
}

/// Adds the records of a table, live and in the trash, to the list of each
/// entry that their text names, by id.
///
/// The rows are read one by one, and each is dropped before the next: the
/// text may be a post's whole body.
///
/// - `db`: the database.
/// - `table`: the table, for the answer.
/// - `columns`: the columns of `E`: the id, the title or name, the text that
///   may name an entry, and `deleted_at`.
/// - `finder`: finds the entries in such a text.
/// - `found`: the lists, one for each entry of `finder`, in its order.
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails.
async fn add_linking<E: EntityTrait>(
    db: &DatabaseConnection,
    table: ReferenceTable,
    [id, title, text, deleted_at]: [E::Column; 4],
    finder: &EntryFinder,
    found: &mut [Vec<Reference>],
) -> ModelResult<()> {
    let mut rows = E::find()
        .select_only()
        .column(id)
        .column(title)
        .column(text)
        .expr(deleted_at.is_not_null())
        .filter(text.like(library_pattern()))
        .order_by_asc(id)
        .into_tuple::<(i64, String, String, bool)>()
        .stream(db)
        .await?;
    while let Some((id, title, text, trashed)) = rows.try_next().await? {
        for entry in finder.named_in(&text) {
            found[entry].push(Reference {
                table,
                id,
                title: title.clone(),
                date: None,
                place: None,
                trashed,
                blocks: false,
            });
        }
    }
    Ok(())
}

/// The records that name each of `entries`, in the order of
/// [`references_of`]; one list for each entry, in their order.
///
/// - `db`: the database, asked with one query after the other.
/// - `entries`: the entries, each below `uploads/`, and what each is. Nothing
///   is read for none.
///
/// # Errors
///
/// As for [`holders_of_any`].
async fn naming_each(
    db: &DatabaseConnection,
    entries: &[(UploadsPath, Named)],
) -> ModelResult<Vec<Vec<Reference>>> {
    let mut found = vec![Vec::new(); entries.len()];
    if entries.is_empty() {
        return Ok(found);
    }
    let paths: Vec<UploadsPath> = entries.iter().map(|(path, _)| path.clone()).collect();
    for holder in holders_of_any(db, &paths).await? {
        for (path, list) in paths.iter().zip(&mut found) {
            if holder.paths.iter().any(|stored| names_path(stored, path)) {
                list.push(holder.reference.clone());
            }
        }
    }
    let bodies = EntryFinder::new(Held::Body, entries);
    {
        use posts::Column::{Content, DeletedAt, Id, Title};
        let columns = [Id, Title, Content, DeletedAt];
        add_linking::<posts::Entity>(db, ReferenceTable::Posts, columns, &bodies, &mut found)
            .await?;
    }
    {
        use pages::Column::{Content, DeletedAt, Id, Title};
        let columns = [Id, Title, Content, DeletedAt];
        add_linking::<pages::Entity>(db, ReferenceTable::Pages, columns, &bodies, &mut found)
            .await?;
    }
    let links = EntryFinder::new(Held::Link, entries);
    {
        use menu_items::Column::{DeletedAt, Id, Link, Name};
        let table = ReferenceTable::MenuItems;
        let columns = [Id, Name, Link, DeletedAt];
        add_linking::<menu_items::Entity>(db, table, columns, &links, &mut found).await?;
    }
    {
        use notices::Column::{DeletedAt, Id, Link, Message};
        let columns = [Id, Message, Link, DeletedAt];
        add_linking::<notices::Entity>(db, ReferenceTable::Notices, columns, &links, &mut found)
            .await?;
    }
    // Whole rows, for the place that names a banner in its list.
    let linked = banners::Entity::find()
        .filter(banners::Column::Link.like(library_pattern()))
        .order_by_asc(banners::Column::Id)
        .all(db)
        .await?;
    for banner in linked {
        let named = links.named_in(&banner.link);
        let reference = banner_reference(banner, false);
        for entry in named {
            found[entry].push(reference.clone());
        }
    }
    let texts = EntryFinder::new(Held::Text, entries);
    {
        use events::Column::{DeletedAt, Description, Id, Title};
        let columns = [Id, Title, Description, DeletedAt];
        add_linking::<events::Entity>(db, ReferenceTable::Events, columns, &texts, &mut found)
            .await?;
    }
    Ok(found)
}

/// What the entry at `path` is.
///
/// - `volume`: the media root.
/// - `path`: the entry.
///
/// # Errors
///
/// As for [`references_of`], without the query's.
fn kind_blocking(volume: &Volume, path: &UploadsPath) -> Result<Named, RelocateError> {
    let dir = volume.open(volume.open_root()?, &parent_of(path)?)?;
    let (_, stat) = open_entry(volume, &dir, path)?;
    Ok(match FileType::from_raw_mode(stat.st_mode) {
        FileType::Directory => Named::Folder,
        _ => Named::File,
    })
}

/// For each of `paths` what [`references_of`] answers for it, in their
/// order, from one read for all of them (the module documentation says what
/// it costs).
///
/// A path that has no answer of its own, because it is `uploads` itself or
/// because nothing is there any more, does not take the others theirs.
///
/// - `db`: the database.
/// - `media`: the media settings; `root` is used.
/// - `paths`: the entries, each below `uploads/`; one may be there twice. The
///   caller bounds how many (ADR 0110 §2). The database is not asked when
///   none of them has an answer.
///
/// # Errors
///
/// For one path, [`RelocateError::Path`] or [`RelocateError::Library`] with
/// [`LibraryError::NotFound`], as for [`references_of`]; for the whole
/// question, its other errors, since a volume or a database that fails
/// answers for no entry.
pub async fn references_of_each(
    db: &DatabaseConnection,
    media: &MediaSettings,
    paths: &[UploadsPath],
) -> Result<Vec<Result<Vec<Reference>, RelocateError>>, RelocateError> {
    let root = media.root.clone();
    let asked = paths.to_vec();
    let kinds = blocking_relocate(move || {
        let volume = Volume { root };
        asked
            .iter()
            .map(|path| match kind_blocking(&volume, path) {
                Ok(named) => Ok(Ok(named)),
                Err(
                    refused @ (RelocateError::Path(_)
                    | RelocateError::Library(LibraryError::NotFound)),
                ) => Ok(Err(refused)),
                Err(failed) => Err(failed),
            })
            .collect::<Result<Vec<_>, _>>()
    })
    .await?;
    let entries: Vec<(UploadsPath, Named)> = paths
        .iter()
        .zip(&kinds)
        .filter_map(|(path, kind)| kind.as_ref().ok().map(|named| (path.clone(), *named)))
        .collect();
    let mut found = naming_each(db, &entries)
        .await
        .map_err(RelocateError::Query)?
        .into_iter();
    Ok(kinds
        .into_iter()
        .map(|kind| kind.map(|_| found.next().unwrap_or_default()))
        .collect())
}

/// The records, live and in the trash, that name the file or folder at
/// `path` (the module documentation says how): first those that keep it
/// where it is, the Diáktoll issues and the partner banners, then those that
/// only link to it, the posts, the pages, the menu items, the notices, the
/// partner banners by the link behind them and the events, each by id. A
/// banner whose image and link both name it is there twice.
///
/// It is [`references_of_each`] for a single entry. Its name is no method's
/// of the standard library, for the architecture test of the public API
/// (`super::trash::find_trashed_path` says why).
///
/// - `db`: the database.
/// - `media`: the media settings; `root` is used.
/// - `path`: the entry, below `uploads/`.
///
/// # Errors
///
/// [`RelocateError::Path`] for `uploads` itself, which the library cannot
/// rename or move, [`RelocateError::Library`] with
/// [`LibraryError::NotFound`] when there is no such entry, or it is reached
/// through a symbolic link, or with [`LibraryError::Storage`] when the volume
/// fails, and [`RelocateError::Query`] when a query fails.
pub async fn references_of(
    db: &DatabaseConnection,
    media: &MediaSettings,
    path: &UploadsPath,
) -> Result<Vec<Reference>, RelocateError> {
    let mut each = references_of_each(db, media, slice::from_ref(path)).await?;
    // One answer for the one path.
    each.swap_remove(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record in the way.
    fn holder(keeper: Keeper, id: i64) -> Holder {
        Holder {
            keeper,
            reference: Reference {
                table: keeper.table(),
                id,
                title: format!("Név {id}"),
                date: None,
                place: None,
                trashed: false,
                blocks: true,
            },
            label: format!("„Név {id}”"),
            paths: vec!["uploads/a.pdf".to_owned()],
        }
    }

    /// An invented banner at the 0-based position 1.
    fn stored_banner(trashed: bool) -> banners::Model {
        let at = chrono::DateTime::parse_from_rfc3339("2026-12-14T08:00:00+01:00").expect("valid");
        banners::Model {
            created_at: at,
            updated_at: at,
            id: 7,
            image: "uploads/a.png".to_owned(),
            alt: "Példa Kft.".to_owned(),
            link: "/storage/uploads/a.png".to_owned(),
            height: None,
            position: 1,
            visible: true,
            created_by: None,
            updated_by: None,
            deleted_at: trashed.then_some(at),
            deleted_by: None,
        }
    }

    #[test]
    fn a_banner_is_named_alike_by_its_image_and_by_its_link() {
        for blocks in [true, false] {
            let live = banner_reference(stored_banner(false), blocks);
            assert_eq!(
                live,
                Reference {
                    table: ReferenceTable::Banners,
                    id: 7,
                    title: "Példa Kft.".to_owned(),
                    date: None,
                    place: Some(2),
                    trashed: false,
                    blocks,
                }
            );
            // One in the trash has no place in the list.
            let trashed = banner_reference(stored_banner(true), blocks);
            assert_eq!((trashed.place, trashed.trashed), (None, true));
            assert_eq!(trashed.blocks, blocks);
        }
    }

    #[test]
    fn a_refusal_is_about_the_issues_first_and_names_five_records() {
        assert_eq!(check_free([]), Ok(()));
        let banners: Vec<Holder> = (1..=7).map(|id| holder(Keeper::Banner, id)).collect();
        let refused = check_free(&banners).expect_err("in use");
        assert_eq!(refused.keeper, Keeper::Banner);
        assert_eq!(refused.ids, [1, 2, 3, 4, 5]);
        assert_eq!(refused.records.total, 7);
        assert_eq!(refused.records.names[..2], ["„Név 1”", "„Név 2”"]);
        let issue = holder(Keeper::DiaktollIssue, 9);
        let refused = check_free(banners.iter().chain([&issue])).expect_err("in use");
        assert_eq!(refused.keeper, Keeper::DiaktollIssue);
        assert_eq!(refused.ids, [9]);
        assert_eq!(
            refused.to_string(),
            "1 record(s) of DiaktollIssues name the media library entry or a file in it, so it \
             stays: „Név 9”"
        );
    }
}
