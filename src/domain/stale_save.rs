//! The stale-save guard ([ADR 0064]): whether a save of an admin record may
//! replace what is stored, given the version of the record that the save was
//! based on.
//!
//! Why it exists: an edit form holds the values that it read, and a save
//! replaces every field of its DTO (the write contract, recipe 12 of the
//! project skill). Without this check, the second of two people who opened
//! the same record would put back, unnoticed, everything that the first one
//! saved in between, a field that they never touched included, such as a
//! post's „Közzétéve” or an account's roles (research: DECISIONS R49 (D211)).
//!
//! What it decides, and why so:
//!
//! - **The version is the record's `updated_at`** as the form read it (ADR
//!   0064 §1). It is in the row itself, so every answer that holds the record
//!   holds the version of exactly those values, and ADR 0011 §2 sets it on
//!   every write that changes what a form shows (an update, a revert, a
//!   relation, a restore), and on none of the account events of ADR 0011 §4.
//! - **Equality, never order.** `updated_at` is the start of the transaction
//!   that saved the row (research: DECISIONS R15, D90), so a save that waited
//!   for another one's row lock stores an earlier instant than the save that
//!   it waited for: a record's versions do not grow with each save. Only the
//!   same instant says that nothing was saved since.
//! - **A save over a newer version on purpose** (`overwrite`) is not
//!   compared: the editor saw that the record changed and chose to replace
//!   it („Mentés így is”).
//!
//! The comparison is all that is pure. Which row it compares with, and that
//! the row is locked while the save runs, is `crate::models::stale_save`'s.
//!
//! [ADR 0064]: ../../docs/design/adr/0064-saves-refused-when-the-record-changed-meanwhile.md

use chrono::{DateTime, Utc};

/// The member of an update's body, and of the `fields` of an upload or the
/// body of a state step, that holds the version the save is based on: the
/// record's `updated_at`, as the form read it, an RFC 3339 instant.
pub const VERSION_FIELD: &str = "version";

/// The member that asks to save over a newer version on purpose: `true`
/// („Mentés így is”), `false` or left out otherwise.
pub const OVERWRITE_FIELD: &str = "overwrite";

/// What a save is based on: the version of the record that the editor saw,
/// and whether the save is to replace a newer one all the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BasedOn {
    /// The record's `updated_at`, as the form read it.
    version: DateTime<Utc>,
    /// Whether the save replaces whatever is stored, a newer version
    /// included.
    overwrite: bool,
}

impl BasedOn {
    /// A save based on `version`.
    ///
    /// - `version`: the record's `updated_at`, as the form read it.
    /// - `overwrite`: whether the save is to replace a newer version too,
    ///   which the editor chose after a refusal.
    #[must_use]
    pub const fn new(version: DateTime<Utc>, overwrite: bool) -> Self {
        Self { version, overwrite }
    }

    /// The version that the save is based on.
    #[must_use]
    pub const fn version(&self) -> DateTime<Utc> {
        self.version
    }

    /// Whether the save replaces a newer version on purpose.
    #[must_use]
    pub const fn overwrites(&self) -> bool {
        self.overwrite
    }
}

/// The refusal of a save whose record was saved again after the version that
/// the save is based on. The write contract answers it
/// `409 record_changed` (ADR 0021 §4, ADR 0064 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "the record was saved again after the version {based_on} that this save is based on; its \
     version is {stored} now: read it again, or send the save with overwrite to replace it"
)]
pub struct RecordChanged {
    /// The version that the save was based on.
    pub based_on: DateTime<Utc>,
    /// The version that the record has now.
    pub stored: DateTime<Utc>,
}

/// Checks that a save may replace the stored record.
///
/// - `stored`: the record's `updated_at`, read from its locked row.
/// - `based_on`: what the save is based on, from the request.
///
/// # Errors
///
/// Returns [`RecordChanged`] when `stored` is another instant than the
/// version that the save is based on, unless the save overwrites on purpose.
pub fn check(stored: DateTime<Utc>, based_on: BasedOn) -> Result<(), RecordChanged> {
    if based_on.overwrite || stored == based_on.version {
        Ok(())
    } else {
        Err(RecordChanged {
            based_on: based_on.version,
            stored,
        })
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use proptest::prelude::*;

    use super::*;

    /// An instant of PostgreSQL's `timestamptz` resolution, a microsecond,
    /// from 1970 to 2100.
    fn arb_instant() -> impl Strategy<Value = DateTime<Utc>> {
        (0_i64..4_102_444_800_000_000).prop_map(|micros| {
            DateTime::from_timestamp_micros(micros).expect("within chrono's range")
        })
    }

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("an RFC 3339 instant")
    }

    #[test]
    fn a_save_based_on_the_stored_version_may_replace_it() {
        let stored = instant("2026-12-09T08:15:30.123456Z");
        assert_eq!(check(stored, BasedOn::new(stored, false)), Ok(()));
    }

    #[test]
    fn a_save_based_on_another_version_is_refused_with_both() {
        let stored = instant("2026-12-09T08:15:30.123456Z");
        for based_on in [
            // One microsecond apart, either way: a waiting save may store
            // an earlier instant than the one it waited for.
            stored + TimeDelta::microseconds(1),
            stored - TimeDelta::microseconds(1),
            instant("2026-10-24T00:00:00Z"),
        ] {
            assert_eq!(
                check(stored, BasedOn::new(based_on, false)),
                Err(RecordChanged { based_on, stored }),
                "{based_on}"
            );
        }
    }

    #[test]
    fn a_save_that_overwrites_on_purpose_is_never_refused() {
        let stored = instant("2026-12-09T08:15:30.123456Z");
        for based_on in [stored, stored - TimeDelta::days(30)] {
            assert_eq!(check(stored, BasedOn::new(based_on, true)), Ok(()));
        }
    }

    #[test]
    fn the_same_instant_in_another_offset_is_the_same_version() {
        // The wire form is UTC, the stored one has the session's offset; both
        // name one instant.
        let stored = "2026-12-09T09:15:30.5+01:00"
            .parse::<DateTime<chrono::FixedOffset>>()
            .expect("an instant")
            .with_timezone(&Utc);
        let sent = instant("2026-12-09T08:15:30.500Z");
        assert_eq!(check(stored, BasedOn::new(sent, false)), Ok(()));
    }

    #[test]
    fn what_a_save_is_based_on_reads_back() {
        let version = instant("2026-12-09T08:15:30Z");
        let based_on = BasedOn::new(version, true);
        assert_eq!(based_on.version(), version);
        assert!(based_on.overwrites());
        assert!(!BasedOn::new(version, false).overwrites());
    }

    #[test]
    fn the_refusal_names_both_versions_and_the_way_out() {
        let refusal = RecordChanged {
            based_on: instant("2026-12-09T08:00:00Z"),
            stored: instant("2026-12-09T08:05:00Z"),
        };
        let text = refusal.to_string();
        assert!(text.contains("2026-12-09 08:00:00 UTC"), "{text}");
        assert!(text.contains("2026-12-09 08:05:00 UTC"), "{text}");
        assert!(text.contains("overwrite"), "{text}");
    }

    proptest! {
        #[test]
        fn a_save_is_refused_exactly_when_the_versions_differ(
            stored in arb_instant(),
            based_on in arb_instant(),
        ) {
            let checked = check(stored, BasedOn::new(based_on, false));
            prop_assert_eq!(checked.is_ok(), stored == based_on);
            if let Err(refusal) = checked {
                prop_assert_eq!(refusal, RecordChanged { based_on, stored });
            }
        }

        #[test]
        fn the_stored_version_itself_always_passes(stored in arb_instant()) {
            prop_assert_eq!(check(stored, BasedOn::new(stored, false)), Ok(()));
        }

        #[test]
        fn an_overwrite_passes_whatever_is_stored(
            stored in arb_instant(),
            based_on in arb_instant(),
        ) {
            prop_assert_eq!(check(stored, BasedOn::new(based_on, true)), Ok(()));
        }
    }
}
