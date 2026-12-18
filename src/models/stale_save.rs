//! The stale-save guard of every admin update, on the locked row ([ADR 0064]),
//! a model module without an entity.
//!
//! Every update, image upload and state step of an existing record states the
//! version of the record that it is based on, its `updated_at` as the form
//! read it (`crate::dtos::admin::write::UpdateRequest`, `VersionRequest`).
//! Before it writes, the handler's transaction locks the record's row and
//! compares that version with the stored one
//! (`crate::domain::stale_save::check`): a save over a version that changed
//! meanwhile is refused as [`ModelError::Any`] holding
//! [`RecordChanged`], which the write contract answers
//! `409 record_changed` (`controllers::admin::refusal_envelope`), and
//! nothing is written. A save that overwrites on purpose is not compared.
//!
//! The lock is what makes the comparison hold until the commit: no other save
//! of the row can start between the comparison and the write, because every
//! write of an admin record takes the same row lock first
//! (`super::revisions::record_save` and the models' `lock_live_by_id`). A
//! save that waited for the lock reads the row as the other one committed it
//! (READ COMMITTED reads each statement's own snapshot), so it sees the new
//! version and is refused.
//!
//! Two entry points, one rule:
//!
//! - [`lock_and_check`] locks the live row of a [`Versioned`] entity and
//!   compares, for a write that reads its record without a lock (the labels',
//!   the authors').
//! - [`check_stored`] compares a version that the caller read from a row that
//!   it locked already (`posts::Model::lock_live_by_id`,
//!   `users::Model::lock_live_by_id`), so no second query runs. An image
//!   upload also calls it on the unlocked row before it reads the file, to
//!   spare a file whose save would be refused; only the comparison on the
//!   locked row decides.
//!
//! What is not compared, and why (ADR 0064 §4): the steps of the trash and
//! the bulk steps of a list, which a form does not prepare and whose result
//! does not depend on the values that a form shows, and a post's new preview
//! token, which is no content update and leaves `updated_at` alone (ADR
//! 0068, an exception to ADR 0011 §2 and §4). A single state step is compared
//! also when it would change nothing.
//!
//! [ADR 0064]: ../../docs/design/adr/0064-saves-refused-when-the-record-changed-meanwhile.md

use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QuerySelect, Select,
    prelude::DateTimeWithTimeZone, sea_query::LockType,
};

use crate::domain::stale_save::check;
pub use crate::domain::stale_save::{BasedOn, RecordChanged};

/// An entity whose records an admin form edits, so that each of their saves
/// states the version that it is based on.
///
/// Every admin-editable entity implements it with three one-line items, in
/// its model module.
pub trait Versioned: EntityTrait {
    /// The select of the rows that an update may change, the live ones: a
    /// record in the trash reads like a missing one, as in its
    /// `find_live_by_id`.
    fn live_rows() -> Select<Self>;

    /// The record's id column, an `i64`.
    fn id_column() -> Self::Column;

    /// The record's `updated_at` column, the version (ADR 0011 §2).
    fn updated_at_column() -> Self::Column;
}

/// Locks the live row of record `id` until `txn` ends (`FOR NO KEY UPDATE`,
/// the lock of `super::revisions::record_save`), and checks that a save
/// based on `based_on` may replace it.
///
/// - `E`: the record's entity.
/// - `txn`: the transaction of the save, which keeps the lock until it ends.
/// - `id`: the record's id.
/// - `based_on`: the version that the save is based on, from the request.
///
/// It reads only `updated_at`; the caller reads the record itself after it,
/// under the lock.
///
/// # Errors
///
/// [`ModelError::EntityNotFound`] when no live record has the id;
/// [`ModelError::Any`] holding a [`RecordChanged`] when the record was saved
/// again after `based_on` ([`check_stored`]); a database error otherwise.
pub async fn lock_and_check<E: Versioned>(
    txn: &DatabaseTransaction,
    id: i64,
    based_on: BasedOn,
) -> ModelResult<()> {
    let stored: Option<DateTimeWithTimeZone> = E::live_rows()
        .select_only()
        .column(E::updated_at_column())
        .filter(E::id_column().eq(id))
        .lock(LockType::NoKeyUpdate)
        .into_tuple()
        .one(txn)
        .await?;
    check_stored(stored.ok_or(ModelError::EntityNotFound)?, based_on)
}

/// Checks that a save based on `based_on` may replace a record whose row the
/// caller has locked. On a row read without the lock, the answer holds only
/// for that read: an early refusal, never a permission to write.
///
/// - `stored`: the record's `updated_at`, read from its row.
/// - `based_on`: the version that the save is based on, from the request.
///
/// # Errors
///
/// [`ModelError::Any`] holding a [`RecordChanged`] when `stored` is not the
/// version that the save is based on, unless the save overwrites on purpose
/// (`crate::domain::stale_save::check`).
pub fn check_stored(stored: DateTimeWithTimeZone, based_on: BasedOn) -> ModelResult<()> {
    check(stored.to_utc(), based_on).map_err(ModelError::wrap)
}

/// The refusal of a save whose record was saved again meanwhile, which the
/// write contract answers `409 record_changed`
/// (`crate::dtos::admin::write::record_changed_envelope`).
///
/// - `error`: the error of a write that went through [`lock_and_check`] or
///   [`check_stored`].
///
/// `None` for every other error.
#[must_use]
pub fn record_changed(error: &ModelError) -> Option<RecordChanged> {
    match error {
        ModelError::Any(source) => source.downcast_ref().copied(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, FixedOffset, TimeDelta, Utc};

    use super::*;

    fn stored() -> DateTimeWithTimeZone {
        "2026-12-09T09:15:30.123456+01:00"
            .parse::<DateTime<FixedOffset>>()
            .expect("an instant")
    }

    #[test]
    fn a_locked_row_of_the_same_version_passes_in_any_offset() {
        let based_on = BasedOn::new(stored().to_utc(), false);
        assert!(check_stored(stored(), based_on).is_ok());
    }

    #[test]
    fn a_locked_row_of_another_version_is_a_recognised_refusal() {
        let based_on: DateTime<Utc> = stored().to_utc() - TimeDelta::seconds(5);
        let error =
            check_stored(stored(), BasedOn::new(based_on, false)).expect_err("a newer version");
        assert_eq!(
            record_changed(&error),
            Some(RecordChanged {
                based_on,
                stored: stored().to_utc(),
            })
        );
    }

    #[test]
    fn an_overwrite_passes_a_newer_version() {
        let based_on = stored().to_utc() - TimeDelta::days(1);
        assert!(check_stored(stored(), BasedOn::new(based_on, true)).is_ok());
    }

    #[test]
    fn no_other_error_is_a_changed_record() {
        assert_eq!(record_changed(&ModelError::EntityNotFound), None);
        assert_eq!(
            record_changed(&ModelError::wrap(std::io::Error::other("disk"))),
            None
        );
    }
}
