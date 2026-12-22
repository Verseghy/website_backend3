//! Which records name a file of the media library, or for a folder a file in
//! it: the one place that a rename, a move, a delete into the media trash,
//! a permanent delete and the admin's warning before them ask (ADR 0015 §5,
//! "References", as amended there for D314; ADR 0111 §1, §4; parity FILE-01,
//! NEW-05).
//!
//! **Two kinds of records.** A Diáktoll issue (its PDF or its cover) and a
//! partner banner (its image) hold the file's path in a column, and release 1
//! rewrites none: once the file is gone from that path, the home page shows
//! a missing image and the issue a dead PDF. So they keep the file where it
//! is ([`ReferenceTable::blocks`]; "Refuse for Diáktoll issues and banners;
//! list menu links", research: DECISIONS R68 (D314); "Refuse both, as for a
//! rename", R70 (D332)). A post, a page or a menu item only links to the
//! file, so it is listed for the editor and refuses nothing.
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
//! the file from ever coming back to that path. For a body and a menu link,
//! an address in one of the spellings of `crate::domain::media_references`.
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
//! place in the list; its label is made in [`holders`], beside its row.

use chrono::NaiveDate;
use loco_rs::model::{ModelError, ModelResult};
use rustix::fs::FileType;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter as _,
    QueryOrder as _, QuerySelect as _, sea_query::LikeExpr,
};

use super::{
    Volume, file_head_blocking,
    relocate::{RelocateError, blocking_relocate, open_entry, parent_of},
    trash::{HeldItem, TrashError},
};
use crate::{
    domain::{
        budapest,
        media_paths::UploadsPath,
        media_references::{
            Named, banner_label, below_pattern, issue_label, like_patterns, link_patterns,
            names_path,
        },
        trash::{Dependents, MAX_NAMED_DEPENDENTS},
    },
    models::_entities::{banners, diaktoll_issues, menu_items, pages, posts},
    settings::MediaSettings,
};

/// Which table names an entry of the library, in the order in which
/// [`references_of`] lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReferenceTable {
    /// `diaktoll_issues`, by the PDF or the cover.
    DiaktollIssues,
    /// `banners`, by the image.
    Banners,
    /// `posts`, by the body.
    Posts,
    /// `pages`, by the body.
    Pages,
    /// `menu_items`, by the link.
    MenuItems,
}

impl ReferenceTable {
    /// Whether such a record keeps its file where it is (the module
    /// documentation says why); the others only warn.
    #[must_use]
    pub const fn blocks(self) -> bool {
        match self {
            Self::DiaktollIssues | Self::Banners => true,
            Self::Posts | Self::Pages | Self::MenuItems => false,
        }
    }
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
    /// The table of such a record, one that [`ReferenceTable::blocks`].
    #[must_use]
    pub const fn table(self) -> ReferenceTable {
        match self {
            Self::DiaktollIssue => ReferenceTable::DiaktollIssues,
            Self::Banner => ReferenceTable::Banners,
        }
    }
}

/// A record that names an entry of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// The record's table.
    pub table: ReferenceTable,
    /// Its id.
    pub id: i64,
    /// What the admin calls it: a post's, a page's or an issue's title, a
    /// banner's alternative text, a menu item's name.
    pub title: String,
    /// An issue's calendar day; `None` for every other record.
    pub date: Option<NaiveDate>,
    /// A live banner's place from 1, as the banners' list shows it; `None`
    /// for one in the trash, which has none there, and every other record.
    pub place: Option<i64>,
    /// Whether it is in the trash.
    pub trashed: bool,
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

/// The condition that `column` holds the path of `path` or of a file below
/// it: `media_references::names_path`, in SQL.
///
/// - `column`: a column of a library file's path.
/// - `path`: the entry's path.
fn holds_path<C: ColumnTrait>(column: C, path: &UploadsPath) -> Condition {
    Condition::any()
        .add(column.eq(path.as_str()))
        .add(column.like(LikeExpr::new(below_pattern(path)).escape('\\')))
}

/// The Diáktoll issues, then the partner banners, live and in the trash, that
/// name the entry at `path` or a file below it, each by id: the one read
/// behind every refusal and the admin's list. A step takes it through
/// [`check_unused`], and a permanent delete, which has the volume to ask too,
/// hands it to [`check_item_unneeded`].
///
/// - `db`: the connection or transaction to read with.
/// - `path`: the entry's path; that of a trashed item for its purge.
///
/// # Errors
///
/// [`ModelError::DbErr`] when a query fails, and [`ModelError::Any`] when an
/// issue's stored date is no Budapest midnight, which its CHECK refuses.
pub(super) async fn holders(
    db: &impl ConnectionTrait,
    path: &UploadsPath,
) -> ModelResult<Vec<Holder>> {
    let issues = diaktoll_issues::Entity::find()
        .filter(
            Condition::any()
                .add(holds_path(diaktoll_issues::Column::Pdf, path))
                .add(holds_path(diaktoll_issues::Column::CoverImage, path)),
        )
        .order_by_asc(diaktoll_issues::Column::Id)
        .all(db)
        .await?;
    let shown = banners::Entity::find()
        .filter(holds_path(banners::Column::Image, path))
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
            },
            paths: std::iter::once(issue.pdf)
                .chain(issue.cover_image)
                .filter(|stored| names_path(stored, path))
                .collect(),
        });
    }
    found.extend(shown.into_iter().map(|banner| {
        let trashed = banner.deleted_at.is_some();
        let place = (!trashed).then(|| i64::from(banner.position) + 1);
        let keeper = Keeper::Banner;
        Holder {
            keeper,
            label: banner_label(place, &banner.alt),
            reference: Reference {
                table: keeper.table(),
                id: banner.id,
                title: banner.alt,
                date: None,
                place,
                trashed,
            },
            paths: vec![banner.image],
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

/// The condition that `column` matches one of `patterns`, `LIKE` patterns
/// whose escape character is `\`.
///
/// - `column`: a body's or a link's column.
/// - `patterns`: the patterns of `media_references::like_patterns` or
///   `link_patterns`.
fn names_any<C: ColumnTrait>(column: C, patterns: &[String]) -> Condition {
    patterns
        .iter()
        .fold(Condition::any(), |condition, pattern| {
            condition.add(column.like(LikeExpr::new(pattern.as_str()).escape('\\')))
        })
}

/// The records of `table`, live and in the trash, whose `text` matches one
/// of `patterns`, by id.
///
/// - `db`: the database.
/// - `table`: the table, for the answer.
/// - `columns`: the columns of `E`: the id, the title or name, the text that
///   may name the entry, and `deleted_at`.
/// - `patterns`: as for [`names_any`].
///
/// # Errors
///
/// [`ModelError::DbErr`] when the query fails.
async fn linking<E: EntityTrait>(
    db: &DatabaseConnection,
    table: ReferenceTable,
    [id, title, text, deleted_at]: [E::Column; 4],
    patterns: &[String],
) -> ModelResult<Vec<Reference>> {
    let rows: Vec<(i64, String, bool)> = E::find()
        .select_only()
        .column(id)
        .column(title)
        .expr(deleted_at.is_not_null())
        .filter(names_any(text, patterns))
        .order_by_asc(id)
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(id, title, trashed)| Reference {
            table,
            id,
            title,
            date: None,
            place: None,
            trashed,
        })
        .collect())
}

/// The records, live and in the trash, that name the file or folder at
/// `path` (the module documentation says how): first those that keep it
/// where it is, the Diáktoll issues and the partner banners, then those that
/// only link to it, the posts, the pages and the menu items, each by id.
///
/// Its name is no method's of the standard library, for the architecture
/// test of the public API (`super::trash::find_trashed_path` says why).
///
/// - `db`: the database.
/// - `media`: the media settings; `root` is used.
/// - `path`: the entry, below `uploads/`.
///
/// # Errors
///
/// [`RelocateError::Path`] for `uploads` itself, which the library cannot
/// rename or move, [`RelocateError::Library`] with
/// [`LibraryError::NotFound`](super::LibraryError::NotFound) when there is no
/// such entry, or it is reached through a symbolic link, or with
/// [`LibraryError::Storage`](super::LibraryError::Storage) when the volume
/// fails, and [`RelocateError::Query`] when a query fails.
pub async fn references_of(
    db: &DatabaseConnection,
    media: &MediaSettings,
    path: &UploadsPath,
) -> Result<Vec<Reference>, RelocateError> {
    let root = media.root.clone();
    let entry = path.clone();
    let named = blocking_relocate(move || {
        let volume = Volume { root };
        let dir = volume.open(volume.open_root()?, &parent_of(&entry)?)?;
        let (_, stat) = open_entry(&volume, &dir, &entry)?;
        Ok(match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => Named::Folder,
            _ => Named::File,
        })
    })
    .await?;
    let bodies = like_patterns(path, named);
    let links = link_patterns(path, named);
    let read = async {
        let mut found: Vec<Reference> = holders(db, path)
            .await?
            .into_iter()
            .map(|holder| holder.reference)
            .collect();
        found.extend({
            use posts::Column::{Content, DeletedAt, Id, Title};
            let columns = [Id, Title, Content, DeletedAt];
            linking::<posts::Entity>(db, ReferenceTable::Posts, columns, &bodies).await?
        });
        found.extend({
            use pages::Column::{Content, DeletedAt, Id, Title};
            let columns = [Id, Title, Content, DeletedAt];
            linking::<pages::Entity>(db, ReferenceTable::Pages, columns, &bodies).await?
        });
        found.extend({
            use menu_items::Column::{DeletedAt, Id, Link, Name};
            let columns = [Id, Name, Link, DeletedAt];
            linking::<menu_items::Entity>(db, ReferenceTable::MenuItems, columns, &links).await?
        });
        ModelResult::Ok(found)
    };
    read.await.map_err(RelocateError::Query)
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
            },
            label: format!("„Név {id}”"),
            paths: vec!["uploads/a.pdf".to_owned()],
        }
    }

    #[test]
    fn only_issues_and_banners_keep_a_file_where_it_is() {
        for (table, blocks) in [
            (ReferenceTable::DiaktollIssues, true),
            (ReferenceTable::Banners, true),
            (ReferenceTable::Posts, false),
            (ReferenceTable::Pages, false),
            (ReferenceTable::MenuItems, false),
        ] {
            assert_eq!(table.blocks(), blocks, "{table:?}");
        }
        // Every kind of record in a refusal is one that blocks.
        for keeper in [Keeper::DiaktollIssue, Keeper::Banner] {
            assert!(keeper.table().blocks(), "{keeper:?}");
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
