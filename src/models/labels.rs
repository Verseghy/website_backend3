//! Labels, „címkék” (parity LBL-01, LBL-02), on top of the generated
//! `labels` entity: the live-row finders that every read of labels goes
//! through (ADR 0011 §3), the create and the edit, which write a label under
//! the safety net (ADR 0011 §7), and the three steps of the trash (ADR 0011
//! §6).
//!
//! A label in the trash has `deleted_at` set. [`Model::find_live`] is the one
//! place that leaves such rows out, and every other finder here starts from
//! it, so no read of live labels can forget the filter. Its name, like every
//! finder built on it, has the word `live`: the architecture test lets the
//! public API call only such finders, and fails on a finder of that name
//! that does not filter the trash (`tests/architecture.rs`; recipe 2 step 4
//! of the project skill). The admin list reads live rows too, unless its
//! trash filter asks for the trash ([`Model::list_trashed_page`], ADR 0011
//! §8). [`Model::find_trashed`] is the opposite select, for the restore and
//! the purge.
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked
//! [`crate::domain::labels::LabelInput`], the only value they write, so a
//! save can set the name and the colour and nothing else (parity SHR-10).
//! Each writes the row, then the label's next revision
//! ([`LabelRevision`], built from the stored row) and the `create` or
//! `update` entry (`revert` for an edit that was loaded from an earlier
//! revision) that names it and, for an edit, its changed fields,
//! through `revisions::record_save`, in the caller's transaction (ADR 0011
//! §4, §5, §7): a failure of any part fails the save, and the caller's
//! rollback leaves nothing behind.
//!
//! **The trash** ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
//! [`ActiveModel::purge`]) is the shared convention of `super::trash`: a
//! label is content, so its `delete`, `restore` and `purge` entries carry
//! its name. Labels are tags, so nothing refuses a label's delete (ADR 0011
//! §3), and a label owns no file. A restore takes the name back, so the
//! live-name index below may refuse it like a save.
//!
//! **The label's posts** (parity LBL-04; ADR 0011 §3, §6). The delete and the
//! restore change the label's row only: its links to posts
//! (`super::post_labels`) stay as they are, so a restore brings every one of
//! them back. Only the purge removes them, through the foreign key's `ON
//! DELETE CASCADE` (the migration `m20261207_200000_posts`), in the purge's
//! statement; the posts themselves, their `updated_at` and their revisions
//! stay as they are, because ADR 0011 §6 lists what a label's purge deletes and
//! nothing else. While the label is in the trash, a public read leaves it out
//! of every post's labels: such a read takes a post's labels only through
//! [`Model::find_live_of_posts`]. The question of the admin's delete warns with
//! [`Model::live_post_count`], the number of live posts that carry the label,
//! and that of a delete of several selected labels with
//! [`Model::live_post_count_of_any`], those that carry at least one of them.
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are
//! the actor's user id, NULL for the system; the instants are PostgreSQL's
//! (research: DECISIONS R15, D90): an insert leaves `created_at` and
//! `updated_at` to their `CURRENT_TIMESTAMP` defaults, and an edit sets
//! `updated_at` to `Expr::current_timestamp()`, so the row, its revision and
//! its entry carry one instant, the start of the transaction. The hook below
//! therefore stamps nothing.
//!
//! **A name that a live label already has** is refused by the partial
//! unique index [`LIVE_NAME_INDEX`] on `lower(name)` among live rows
//! (ADR 0009, "Constraints"; ADR 0011 §3), never by a lookup that a
//! concurrent save could race: the write's refusal becomes
//! [`ModelError::EntityAlreadyExists`] (`super::unique_index`), which the
//! handler answers `409 label.name_taken`. A trashed label's name is free,
//! and a label may change the case of its own name.
//!
//! **The seed's labels** come from [`Model::seed_labels`], the one write
//! outside the safety net: the development, test and E2E seed's invented
//! labels (`crate::domain::seed::SEED_LABELS`), which the E2E suite lists.
//! Like the seed account, it writes no revision and no activity entry: only
//! local databases ever hold those rows (ADR 0040).
//!
//! The entity derives no serde (`[package.metadata.db.entity]` in
//! `Cargo.toml`): a label goes out only through
//! `crate::dtos::admin::labels::LabelResponse`.

use std::collections::{BTreeMap, BTreeSet};

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, DbBackend, IntoSimpleExpr, Select, Statement,
    TransactionSession, sea_query::Func,
};

pub use super::_entities::labels::{ActiveModel, Column, Entity, Model};
use super::{
    list_page::{self, Page},
    post_labels,
    revisions::{self, Save},
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
    unique_index,
};
use crate::domain::{
    activity::Actor,
    labels::{LabelInput, LabelRevision},
    list_query::ListQuery,
    revision::Reason,
    seed::SeedLabel,
};

/// The `labels` entity, under the name Loco's generated models use.
pub type Labels = Entity;

/// The partial unique index that keeps the names of live labels apart,
/// compared without regard to case: `lower(name)` among the rows with
/// `deleted_at IS NULL` (the migration `m20261115_090000_labels`). Its
/// refusal of a write is the `409` of a label save or restore.
pub const LIVE_NAME_INDEX: &str = "labels_live_lower_name_key";

/// The number of live posts, drafts included, that carry the label of the row
/// in a select of `labels`: a correlated subquery over `post_labels` that
/// leaves the posts in the trash out (`posts.deleted_at IS NULL`, ADR 0011
/// §3). Zero for a label without such a post, never NULL.
const LIVE_POST_COUNT_SQL: &str = "(SELECT count(*) FROM post_labels \
     JOIN posts ON posts.id = post_labels.post_id \
     WHERE post_labels.label_id = labels.id AND posts.deleted_at IS NULL)";

/// `post_labels.post_id = ANY($1)`: whether a link's post is one of the ids
/// that `$1` lists, as a `bigint[]`. One array parameter, however many posts,
/// so a long list never meets PostgreSQL's limit of 65,535 bind parameters,
/// as an `IN (...)` with one parameter per id would.
const LINK_OF_POSTS_SQL: &str = "post_labels.post_id = ANY($1)";

/// `lower(name) = lower($1)`: whether a label's name equals `name` but for
/// case, the comparison of the live labels' unique index on `lower(name)`
/// ([`LIVE_NAME_INDEX`]).
///
/// - `name`: the name to compare with, bound as a parameter.
///
/// sea-query's `ExprTrait` is imported only inside this function, for the
/// reason `users::lower_email_equals` gives: in a wider scope its `eq`
/// would compete with `ColumnTrait::eq` and `PartialEq::eq`.
fn lower_name_equals(name: &str) -> Expr {
    use sea_orm::sea_query::ExprTrait as _;
    Func::lower(Expr::col(Column::Name)).eq(Func::lower(name))
}

impl Trashable for Entity {
    type Snapshot = LabelRevision;

    /// The label's name: a label is content, not a person (ADR 0011 §5).
    ///
    /// - `record`: the stored label.
    fn entry_label(record: &Model) -> Option<String> {
        Some(record.name.clone())
    }

    fn label_expr() -> Option<Expr> {
        Some(Column::Name.into_simple_expr())
    }
}

/// Why [`ActiveModel::edit`] refused a label before it wrote anything. A
/// programming error of the caller, never of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditLabelError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "edit needs the label's id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
}

/// Every update of a label states the version that it is based on (ADR 0064).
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
    /// set the audit columns themselves (ADR 0011 §2, §7), so the hook only
    /// passes the row on.
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}

impl Model {
    /// The select of every live label, those not in the trash: the
    /// live-row helper of ADR 0011 §3, which every other finder of labels
    /// starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The live label with `id`.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the label's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no label has the id or it is in
    /// the trash, so a trashed label reads like a missing one; a database
    /// error otherwise.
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

    /// The live label whose name equals `name` but for case, if there is
    /// one: the label that keeps a trashed namesake from being restored
    /// ([`LIVE_NAME_INDEX`] lets at most one exist).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `name`: the name to look for, as stored.
    ///
    /// It names the holder for the refusal's message. Whether a name is free
    /// is the index's decision, never this lookup's.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn find_live_by_name<C>(db: &C, name: &str) -> ModelResult<Option<Self>>
    where
        C: ConnectionTrait,
    {
        Ok(Self::find_live()
            .filter(lower_name_equals(name))
            .one(db)
            .await?)
    }

    /// The select of every label in the trash.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// The label with `id` in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the label's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no label has the id or it is
    /// live; a database error otherwise.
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

    /// How many live posts, drafts included, carry the live label `id`: the
    /// number with which the question of the admin's delete warns („Ezt a
    /// címkét N élő bejegyzés használja.”, ADR 0011 §3).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the label's id.
    ///
    /// One statement reads the label and counts its posts, so the number is
    /// that of the label as the statement found it. A post in the trash keeps
    /// its link but does not count; it counts again once it is restored.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no live label has the id, so a
    /// label in the trash reads like a missing one, as for
    /// [`Self::find_live_by_id`]; a database error otherwise.
    pub async fn live_post_count<C>(db: &C, id: i64) -> ModelResult<i64>
    where
        C: ConnectionTrait,
    {
        Self::find_live()
            .select_only()
            .expr_as(Expr::cust(LIVE_POST_COUNT_SQL), "live_posts")
            .filter(Column::Id.eq(id))
            .into_tuple::<i64>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// How many live posts, drafts included, carry at least one of the live
    /// labels `ids`: the number with which the question of a delete of
    /// several selected labels warns („A kijelölt címkéket N élő bejegyzés
    /// használja.”, ADR 0011 §3, ADR 0056 §3).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `ids`: the labels, as `crate::domain::labels::usage_ids` read them.
    ///   An empty set sends no query and counts nothing.
    ///
    /// A post that carries several of the labels counts once, because it is
    /// one post that loses them. An id of a label in the trash, or of none,
    /// adds nothing and is no error: the delete that the question leads to
    /// takes each label on its own and refuses those itself (ADR 0056 §2). A
    /// post in the trash keeps its links but does not count. One statement
    /// reads it all, so the number is that of one moment.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn live_post_count_of_any<C>(db: &C, ids: &BTreeSet<i64>) -> ModelResult<i64>
    where
        C: ConnectionTrait,
    {
        /// The number of live posts, drafts included, that carry at least
        /// one of the live labels whose ids `$1` lists, as a `bigint[]`:
        /// each post counted once, however many of them it carries. Neither
        /// a post nor a label in the trash counts (ADR 0011 §3). The ids are
        /// one array parameter, so their number never meets PostgreSQL's
        /// limit of 65,535 bind parameters. It stays in this body, because
        /// the live-row finder lint of `tests/architecture.rs` looks for the
        /// trash filter in the finder's own body.
        const LIVE_POST_COUNT_OF_ANY_SQL: &str = "SELECT count(*) FROM posts \
             WHERE posts.deleted_at IS NULL AND EXISTS (SELECT 1 FROM post_labels \
             JOIN labels ON labels.id = post_labels.label_id \
             WHERE post_labels.post_id = posts.id AND labels.deleted_at IS NULL \
             AND post_labels.label_id = ANY($1))";

        if ids.is_empty() {
            return Ok(0);
        }
        let ids: Vec<i64> = ids.iter().copied().collect();
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                LIVE_POST_COUNT_OF_ANY_SQL,
                [ids.into()],
            ))
            .await?
            // `count(*)` without `GROUP BY` always answers one row.
            .ok_or(ModelError::EntityNotFound)?;
        Ok(row.try_get_by_index::<i64>(0)?)
    }

    /// The live labels of each of the posts `post_ids`, by post, and each
    /// post's by label id, descending, as the public API orders them
    /// (public-api.md §6.1, parity POS-H17): the read through which a public
    /// answer takes its posts' labels, so that a label in the trash is left
    /// out of every post's labels while its links stay (ADR 0011 §3, parity
    /// LBL-04, LBL-05). One query serves a whole page of posts (public-api.md
    /// §7.1, point 4).
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `post_ids`: the posts, which the caller has read with its own finder
    ///   of the posts it may show, usually a page: this one does not look at
    ///   the posts' state. A repeated id counts once; an empty list sends no
    ///   query. The ids go to the database as one array parameter, so no
    ///   number of them meets PostgreSQL's limit of bind parameters.
    ///
    /// A post without a live label has no entry, so the caller takes an empty
    /// list for it.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn find_live_of_posts<C>(
        db: &C,
        post_ids: &[i64],
    ) -> ModelResult<BTreeMap<i64, Vec<Self>>>
    where
        C: ConnectionTrait,
    {
        let mut labels: BTreeMap<i64, Vec<Self>> = BTreeMap::new();
        if post_ids.is_empty() {
            return Ok(labels);
        }
        let posts: Vec<i64> = post_ids
            .iter()
            .copied()
            .collect::<BTreeSet<i64>>()
            .into_iter()
            .collect();
        // The filter on the link turns the left join into an inner one, so
        // every row has its link.
        let rows = Self::find_live()
            .find_also_related(post_labels::Entity)
            .filter(Expr::cust_with_values(LINK_OF_POSTS_SQL, [posts]))
            .order_by_asc(post_labels::Column::PostId)
            .order_by_desc(Column::Id)
            .all(db)
            .await?;
        for (label, link) in rows {
            if let Some(link) = link {
                labels.entry(link.post_id).or_default().push(label);
            }
        }
        Ok(labels)
    }

    /// One page of the live labels and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::labels::LIST`).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch`]).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_live_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<Self>> {
        list_page::fetch(db, Self::find_live(), query).await
    }

    /// One page of the labels in the trash and their total, each with when
    /// and by whom it was deleted, as a checked list request with the trash
    /// filter asks ([`trash::trashed_page`]).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot.
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_trashed_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<(Self, Deletion)>> {
        trash::trashed_page::<Entity>(db, query).await
    }

    /// Creates the seed's labels that no live label names yet: the invented
    /// labels of the development, test and E2E seed
    /// (`crate::domain::seed::SEED_LABELS`), which `Hooks::seed` passes.
    ///
    /// - `db`: the connection to write with; the labels are written in one
    ///   transaction of their own.
    /// - `labels`: the labels to create, in order, so their ids grow in
    ///   that order.
    ///
    /// A label whose name a live label already has, but for case (the
    /// unique index's comparison), is left out, and the live label is left
    /// exactly as it is, so seeding twice gives the result of seeding once,
    /// as `find_or_create_by` does in a Rails seed. A trashed label with the
    /// name does not count: the index leaves trashed rows out too.
    /// `created_at` and `updated_at` come from PostgreSQL's clock, the
    /// columns' defaults, and `created_by` and `updated_by` stay NULL: the
    /// system created them (research: DECISIONS R15 (D90)). No revision or
    /// activity entry is written: like the seed account
    /// (`users::Model::seed_account`), these rows fill only local databases,
    /// and the caller checks the environment first
    /// (`crate::domain::seed::check_environment`); this method does not see
    /// it.
    ///
    /// Returns how many labels it created.
    ///
    /// # Errors
    ///
    /// [`ModelError::DbErr`] when a query fails, including the unique
    /// violation of a concurrent seed that created one of the names first.
    /// Nothing is written then.
    pub async fn seed_labels<C>(db: &C, labels: &[SeedLabel]) -> ModelResult<u64>
    where
        C: ConnectionTrait + TransactionTrait,
    {
        let txn = db.begin().await?;
        let mut created = 0;
        for label in labels {
            let taken = Self::find_live()
                .filter(lower_name_equals(label.name))
                .one(&txn)
                .await?
                .is_some();
            if taken {
                continue;
            }
            ActiveModel {
                name: ActiveValue::Set(label.name.to_owned()),
                color: ActiveValue::Set(label.color.to_owned()),
                ..Default::default()
            }
            .insert(&txn)
            .await?;
            created += 1;
        }
        txn.commit().await?;
        Ok(created)
    }

    /// Creates a label as `actor`: the row, then its revision 1 and its
    /// `create` entry, in `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who creates it: the signed-in account
    ///   ([`Actor::User`]), whose id becomes `created_by` and `updated_by`,
    ///   or [`Actor::System`], which leaves both NULL (ADR 0011 §2).
    /// - `input`: the checked name and colour.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// `id`, `created_at` and `updated_at` come from the database: the
    /// identity and the `CURRENT_TIMESTAMP` defaults, the start of `txn`. The
    /// entry is labelled with the name, so the log stays readable after a
    /// purge (ADR 0011 §5).
    ///
    /// # Errors
    ///
    /// - [`ModelError::EntityAlreadyExists`] when a live label already has
    ///   the name, compared without regard to case ([`LIVE_NAME_INDEX`]);
    ///   `txn` is aborted then, and only a rollback is left to do.
    /// - every error of `revisions::record_save`, among them a refused
    ///   activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &LabelInput,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        let user_id = actor.user_id();
        let label = ActiveModel {
            name: ActiveValue::Set(input.name().to_owned()),
            color: ActiveValue::Set(input.color().to_owned()),
            created_by: ActiveValue::Set(user_id),
            updated_by: ActiveValue::Set(user_id),
            // `id`, the instants and the trash columns stay unset: the
            // INSERT leaves them out, and the database fills them in.
            ..Default::default()
        }
        .insert(txn)
        .await
        .map_err(|error| unique_index::conflict_or_error(error, LIVE_NAME_INDEX))?;
        record_save(txn, actor, &label, Reason::Create, None, request_id).await?;
        Ok(label)
    }

    /// The label's revision snapshot: its editable fields as stored
    /// (ADR 0011 §4).
    #[must_use]
    pub fn revision_snapshot(&self) -> LabelRevision {
        LabelRevision {
            name: self.name.clone(),
            color: self.color.clone(),
        }
    }
}

impl ActiveModel {
    /// Saves `input` over this live label as `actor`: the row, then its
    /// next revision and the `update` entry (`revert` for a save that was
    /// loaded from an earlier revision) with the names of the fields that
    /// changed since the latest revision, in `txn` (ADR 0011 §7), and returns
    /// the stored row.
    ///
    /// - `self`: the label, from a stored row (`into_active_model`). Only
    ///   its `id` is read: the columns the edit writes come from `input`, so
    ///   a column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are.
    /// - `input`: the checked name and colour.
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// One `UPDATE ... WHERE id = $id AND deleted_at IS NULL RETURNING *`
    /// writes the row, with `updated_at` set to `CURRENT_TIMESTAMP`, the
    /// start of `txn`. A label that was moved to the trash after the caller
    /// read it matches nothing. A save that changes nothing still writes a
    /// revision and an entry that lists no field: ADR 0011 §4 writes one
    /// revision per update.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditLabelError::NoId`] when `self` has
    ///   no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live label has the id;
    /// - [`ModelError::EntityAlreadyExists`] when another live label already
    ///   has the name, compared without regard to case ([`LIVE_NAME_INDEX`]);
    ///   `txn` is aborted then, and only a rollback is left to do;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the label
    ///   (`revisions::unknown_revert_of`) and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &LabelInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(EditLabelError::NoId)),
        };
        // The id addresses the row and is never part of the `SET` list.
        let changes = Self {
            name: ActiveValue::Set(input.name().to_owned()),
            color: ActiveValue::Set(input.color().to_owned()),
            updated_by: ActiveValue::Set(actor.user_id()),
            ..Default::default()
        };
        let label = Entity::update_many()
            .set(changes)
            .col_expr(Column::UpdatedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(id))
            .filter(Column::DeletedAt.is_null())
            .exec_with_returning(txn)
            .await
            .map_err(|error| unique_index::conflict_or_error(error, LIVE_NAME_INDEX))?
            .into_iter()
            .next()
            .ok_or(ModelError::EntityNotFound)?;
        record_save(
            txn,
            actor,
            &label,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(label)
    }

    /// Moves this live label to the trash as `actor`, with a `delete` entry
    /// ([`trash::move_to_trash`]), and returns the stored row. The name is
    /// free for another label from then on. Its links to posts stay, and so
    /// does every post (ADR 0011 §3).
    ///
    /// - `self`: the label, from a stored row; only its `id` is read.
    /// - `txn`: the delete's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no live label has the id, and
    /// every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::move_to_trash::<Entity>(txn, actor, self, request_id).await
    }

    /// Brings this trashed label back as `actor`, with a `restore` entry
    /// ([`trash::restore`]), and returns the stored row.
    ///
    /// - `self`: the label, from a stored row; only its `id` is read.
    /// - `txn`: the restore's transaction; the caller commits it, or rolls
    ///   it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// - [`ModelError::EntityNotFound`] when no trashed label has the id;
    /// - [`ModelError::EntityAlreadyExists`] when a live label has taken the
    ///   name, compared without regard to case ([`LIVE_NAME_INDEX`]); `txn`
    ///   is aborted then, and only a rollback is left to do
    ///   ([`Model::find_live_by_name`] then names that label);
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
                ModelError::DbErr(error) => unique_index::conflict_or_error(error, LIVE_NAME_INDEX),
                error => error,
            })
    }

    /// Deletes this trashed label for good as `actor`, with its revisions
    /// and a `purge` entry that keeps its name ([`trash::purge`]), and
    /// returns the row as it was. Its links to posts go with the row, through
    /// the foreign key's `ON DELETE CASCADE` (ADR 0011 §6); the posts stay as
    /// they are.
    ///
    /// - `self`: the label, from a stored row; only its `id` is read.
    /// - `txn`: the **outermost** transaction of the purge, which becomes a
    ///   permanent-delete transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who purges it.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no trashed label has the id, and
    /// every other error of [`trash::purge`].
    pub async fn purge(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        trash::purge::<Entity>(txn, actor, self, request_id).await
    }
}

/// Writes the revision of a save of `label` and its activity entry, labelled
/// with the name (ADR 0011 §4, §5): the second half of [`Model::create`] and
/// [`ActiveModel::edit`].
///
/// - `txn`: the save's transaction, which wrote `label`.
/// - `actor`: who saved it.
/// - `label`: the stored row after the write; the snapshot is built from
///   it, so the revision is the record as the database holds it.
/// - `reason`: [`Reason::Create`], or an edit's [`Reason::of_edit`].
/// - `revert_of`: the revision that a revert was loaded from.
/// - `request_id`: Loco's request id, if any.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    label: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = label.revision_snapshot();
    revisions::record_save(
        txn,
        actor,
        Save {
            revert_of,
            label: Some(label.name.clone()),
            request_id,
            ..Save::new(label.id, reason, &snapshot)
        },
    )
    .await?;
    Ok(())
}
