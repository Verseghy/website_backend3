//! The keyset cursor of the public post lists (public-api.md §5.2, §5.3;
//! DEC-7).
//!
//! Every public post list (`GET /posts`, and the search, author and label
//! lists that follow it) is ordered `date DESC, id DESC`, and a page after
//! the first starts strictly below a position in that order: the calendar day
//! and the id of the last post of the page before. That position travels as
//! the plain text `YYYY-MM-DD#<id>`, backend2's format, so the Angular home
//! page needs no change: it feeds `pageInfo.endCursor` back as `before`.
//!
//! - **Writing** ([`Cursor`]'s `Display`): the day in its one canonical form
//!   (`super::date_text::format_date`), `#`, and the id in decimal, as backend2
//!   writes it.
//! - **Reading** ([`Cursor::decode`], also `FromStr`): split at the first `#`;
//!   the left part must be a calendar day and the right part an id by the rule
//!   of a path `{id}` (`super::v1_params::id`: ASCII digits, 1 to 2^53 − 1,
//!   leading zeros accepted). Each refusal is one of backend2's three texts
//!   ([`CursorError`]), in backend2's order: no `#` first, then the day, then
//!   the id.
//! - **The day is read strictly**, by `super::date_text::parse_date`:
//!   exactly `YYYY-MM-DD`, years 0001 to 9999 (§5.2). That is stricter than
//!   backend2's `%Y-%m-%d`, which chrono also reads with one-digit fields, a
//!   sign or leading spaces (`2026-9-1`, `+2026-09-01`). It still accepts
//!   every cursor that backend2 or backend3 ever wrote, because both write the
//!   canonical form, and clients only feed back what they received (§5.2,
//!   "Opacity"). It gives each day one text, and it is the reading that the
//!   admin API's days already use.
//! - **A stale cursor still works** (§5.2): a cursor is a position, not a
//!   reference to a row, so a cursor whose post has since been unpublished,
//!   trashed or given another date still selects the posts strictly older
//!   than that position.
//!
//! **The keyset condition** (§5.3) is `date < d OR (date = d AND id < i)`.
//! `posts.date` stores the Europe/Budapest midnight of the post's day (ADR
//! 0010 point 2), and ADR 0010 point 5 turns a day into an instant here, in
//! Rust, never in SQL, so [`Cursor::keyset`] gives the instant and the id
//! that the query compares the stored `(date, id)` with ([`Keyset`]). Since
//! every stored day is a Budapest midnight (the table's CHECK) and midnights
//! grow with the days, comparing the instants orders the posts as comparing
//! their days does. A cursor's day may be one of the few days of 1916-1983
//! without a Budapest midnight, on which no post can be; then the position
//! is that of the next day's first possible id, which selects the same posts
//! (the method's documentation says why).
//!
//! The pure parts only: the handler reads `before` through
//! `super::v1_params::before`, and the model compares the [`Keyset`].

use std::{fmt, str::FromStr};

use chrono::{DateTime, NaiveDate, Utc};

use super::{
    budapest::{self, BudapestTimeError},
    date_text,
    v1_params::{self, MAX_ID},
};

/// The separator of a cursor's day and id.
pub const SEPARATOR: char = '#';

/// Why a `before` value is no cursor (public-api.md §5.2). Each `Display`
/// text is backend2's message for the same mistake
/// (`website_backend2@ced400b:src/graphql/types/post_cursor.rs`), which the
/// `400 invalid_cursor` answer carries as its description (§8).
///
/// The variants are declared in the order the checks run, so the derived
/// `Ord` is that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, thiserror::Error)]
pub enum CursorError {
    /// The value has no `#`.
    #[error("Wrong cursor format")]
    WrongFormat,
    /// The part before the first `#` is not a calendar day `YYYY-MM-DD` of
    /// the years 0001 to 9999.
    #[error("Wrong date format in cursor")]
    WrongDate,
    /// The part after the first `#` is not an id: ASCII digits with a value
    /// from 1 to 2^53 − 1. A second `#` is part of it, so it is not digits.
    #[error("Invalid id in cursor")]
    InvalidId,
}

/// A position in the order of the public post lists, `date DESC, id DESC`:
/// the calendar day and the id of a post (public-api.md §5.2).
///
/// Every value can be written and read back: the day is one of the years
/// 0001 to 9999 and the id is from 1 to 2^53 − 1. The derived `Ord` compares
/// the day first and then the id, so a smaller cursor is an older position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cursor {
    /// The post's calendar day, in Europe/Budapest.
    date: NaiveDate,
    /// The post's id.
    id: i64,
}

/// The stored values that the posts strictly older than a cursor are
/// compared with: a post is older exactly when its stored `(date, id)` is
/// smaller than `(date, id)` here, compared as a row, which is public-api.md
/// §5.3's `date < d OR (date = d AND id < i)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Keyset {
    /// The instant that `posts.date` is compared with.
    pub date: DateTime<Utc>,
    /// The id that `posts.id` is compared with among the posts whose date is
    /// [`Self::date`].
    pub id: i64,
}

impl Cursor {
    /// The cursor of the post on `date` with `id`, as the last item of a page
    /// gives it.
    ///
    /// - `date`: the post's calendar day.
    /// - `id`: the post's id.
    ///
    /// # Errors
    ///
    /// [`CursorError::WrongDate`] for a day outside the years 0001 to 9999,
    /// which the four-digit form cannot write, and [`CursorError::InvalidId`]
    /// for an id outside 1 to 2^53 − 1; either cursor could not be read back.
    pub fn new(date: NaiveDate, id: i64) -> Result<Self, CursorError> {
        let date = date_text::check_date(date).map_err(|_| CursorError::WrongDate)?;
        if !(1..=MAX_ID).contains(&id) {
            return Err(CursorError::InvalidId);
        }
        Ok(Self { date, id })
    }

    /// Reads a cursor from its text, `YYYY-MM-DD#<id>` (the module
    /// documentation gives the rules).
    ///
    /// - `text`: the decoded value of `before`.
    ///
    /// # Errors
    ///
    /// [`CursorError::WrongFormat`] without a `#`, then
    /// [`CursorError::WrongDate`] for a left part that is not a calendar day
    /// in the form, then [`CursorError::InvalidId`] for a right part that is
    /// not an id.
    pub fn decode(text: &str) -> Result<Self, CursorError> {
        let (date, id) = text.split_once(SEPARATOR).ok_or(CursorError::WrongFormat)?;
        let date = date_text::parse_date(date).map_err(|_| CursorError::WrongDate)?;
        let id = v1_params::id(id).map_err(|_| CursorError::InvalidId)?;
        Ok(Self { date, id })
    }

    /// The post's calendar day.
    #[must_use]
    pub const fn date(self) -> NaiveDate {
        self.date
    }

    /// The post's id.
    #[must_use]
    pub const fn id(self) -> i64 {
        self.id
    }

    /// The stored values that the posts strictly older than this position
    /// are compared with (public-api.md §5.3).
    ///
    /// For a day with a Budapest midnight, that is its midnight and the
    /// cursor's id. A day of 1916-1983 on which the clocks skipped 00:00 has
    /// none, and no post can be on it (`posts_date_budapest_midnight`); the
    /// posts older than such a position are then those before the next day,
    /// which are exactly the posts older than the next day's midnight with
    /// id 1, the smallest id: no post of the next day has a smaller one. The
    /// clocks never skipped two midnights in a row, so the next day has one.
    ///
    /// # Errors
    ///
    /// The error of `budapest::date_to_midnight` for the next day, should a
    /// day without a midnight ever be followed by another; the tests walk
    /// every day of the years in which the clocks changed at midnight, so
    /// a cursor never gets it.
    pub fn keyset(self) -> Result<Keyset, BudapestTimeError> {
        match budapest::date_to_midnight(self.date) {
            Ok(midnight) => Ok(Keyset {
                date: midnight,
                id: self.id,
            }),
            Err(BudapestTimeError::NoMidnight { date }) => {
                // The years run to 9999, so the next day exists.
                let next = date
                    .succ_opt()
                    .ok_or(BudapestTimeError::NoMidnight { date })?;
                budapest::date_to_midnight(next).map(|midnight| Keyset {
                    date: midnight,
                    id: 1,
                })
            }
            Err(other) => Err(other),
        }
    }
}

/// The cursor's text, `YYYY-MM-DD#<id>`, which [`Cursor::decode`] reads
/// back unchanged.
impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{SEPARATOR}{}",
            date_text::format_date(self.date),
            self.id
        )
    }
}

/// [`Cursor::decode`].
impl FromStr for Cursor {
    type Err = CursorError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::decode(text)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Datelike, Days};
    use proptest::prelude::*;

    use super::*;

    /// The day `text`, `YYYY-MM-DD`.
    fn day(text: &str) -> NaiveDate {
        text.parse().expect("a test day")
    }

    /// The cursor of `text`'s day and `id`.
    fn cursor(text: &str, id: i64) -> Cursor {
        Cursor::new(day(text), id).expect("a cursor")
    }

    /// A day on which the clocks skipped 00:00 (`super::budapest`'s tests).
    const NO_MIDNIGHT: &str = "1981-03-29";

    #[test]
    fn a_cursor_is_written_as_its_day_a_hash_and_its_id() {
        // public-api.md §5.2's example, and backend2's own test.
        assert_eq!(cursor("2026-02-13", 6).to_string(), "2026-02-13#6");
        assert_eq!(cursor("2024-01-15", 42).to_string(), "2024-01-15#42");
        assert_eq!(cursor("0001-01-01", 1).to_string(), "0001-01-01#1");
        assert_eq!(
            cursor("9999-12-31", MAX_ID).to_string(),
            "9999-12-31#9007199254740991"
        );
    }

    #[test]
    fn cursors_are_read_back_with_their_day_and_id() {
        for (text, date, id) in [
            ("2026-02-13#6", "2026-02-13", 6),
            ("2024-01-15#42", "2024-01-15", 42),
            // Leading zeros of the id are accepted, as in a path `{id}`.
            ("2026-09-01#007", "2026-09-01", 7),
            ("0001-01-01#1", "0001-01-01", 1),
            ("9999-12-31#9007199254740991", "9999-12-31", MAX_ID),
            // A day without a Budapest midnight is a day all the same.
            ("1981-03-29#5", NO_MIDNIGHT, 5),
        ] {
            let read = Cursor::decode(text).unwrap_or_else(|error| panic!("{text}: {error}"));
            assert_eq!((read.date(), read.id()), (day(date), id), "{text}");
            assert_eq!(text.parse::<Cursor>(), Ok(read), "{text}");
        }
    }

    #[test]
    fn a_value_without_a_hash_has_the_wrong_format() {
        for text in ["", "2026-02-13", "2026-02-13 6", "2026-02-13%236", "6"] {
            assert_eq!(
                Cursor::decode(text),
                Err(CursorError::WrongFormat),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_left_part_that_is_no_day_in_the_form_is_a_wrong_date() {
        for text in [
            // backend2's own cases.
            "#1",
            "2024-13-01#1",
            "15.01.2024#1",
            // chrono's `%Y-%m-%d` reads these; the strict form does not.
            "2026-9-1#1",
            "+2026-09-01#1",
            " 2026-09-01#1",
            "2026-09-01 #1",
            "02026-09-01#1",
            // No such day, and the years outside 0001 to 9999.
            "2026-02-30#1",
            "0000-01-01#1",
            "10000-01-01#1",
            "2026-09-01T00:00:00#1",
            // The day is checked before the id.
            "x#y",
        ] {
            assert_eq!(
                Cursor::decode(text),
                Err(CursorError::WrongDate),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_right_part_that_is_no_id_is_an_invalid_id() {
        for text in [
            // backend2's own cases, but for its 32-bit limit.
            "2024-01-15#",
            "2024-01-15#abc",
            "2024-01-15#-1",
            "2024-01-15#1#2",
            // The id rule of a path `{id}` (public-api.md §2.5).
            "2024-01-15#0",
            "2024-01-15#+5",
            "2024-01-15# 5",
            "2024-01-15#5 ",
            "2024-01-15#9007199254740992",
            "2024-01-15#99999999999999999999999",
            "2024-01-15#\u{ff15}",
        ] {
            assert_eq!(
                Cursor::decode(text),
                Err(CursorError::InvalidId),
                "{text:?}"
            );
        }
        // backend2's ids were 32-bit; backend3's go to 2^53 − 1.
        assert_eq!(
            Cursor::decode("2024-01-15#4294967296").map(Cursor::id),
            Ok(4_294_967_296)
        );
    }

    #[test]
    fn the_errors_carry_backend2_s_texts_in_check_order() {
        assert_eq!(CursorError::WrongFormat.to_string(), "Wrong cursor format");
        assert_eq!(
            CursorError::WrongDate.to_string(),
            "Wrong date format in cursor"
        );
        assert_eq!(CursorError::InvalidId.to_string(), "Invalid id in cursor");
        assert!(CursorError::WrongFormat < CursorError::WrongDate);
        assert!(CursorError::WrongDate < CursorError::InvalidId);
    }

    #[test]
    fn only_cursors_that_can_be_read_back_are_made() {
        assert_eq!(
            Cursor::new(day("2026-09-01"), 0),
            Err(CursorError::InvalidId)
        );
        assert_eq!(
            Cursor::new(day("2026-09-01"), MAX_ID + 1),
            Err(CursorError::InvalidId)
        );
        assert_eq!(
            Cursor::new(day("2026-09-01"), -3),
            Err(CursorError::InvalidId)
        );
        let year_10000 = NaiveDate::from_ymd_opt(10_000, 1, 1).expect("chrono holds it");
        assert_eq!(Cursor::new(year_10000, 1), Err(CursorError::WrongDate));
        let year_0 = NaiveDate::from_ymd_opt(0, 12, 31).expect("chrono holds it");
        assert_eq!(Cursor::new(year_0, 1), Err(CursorError::WrongDate));
    }

    #[test]
    fn cursors_order_by_day_then_id() {
        assert!(cursor("2026-09-01", 9) < cursor("2026-09-02", 1));
        assert!(cursor("2026-09-01", 1) < cursor("2026-09-01", 2));
    }

    #[test]
    fn a_day_with_a_midnight_compares_at_that_midnight_with_the_cursor_s_id() {
        // Summer and winter time: 22:00 and 23:00 UTC the evening before.
        for (text, utc) in [
            ("2026-09-01", "2026-08-31T22:00:00Z"),
            ("2026-11-16", "2026-11-15T23:00:00Z"),
        ] {
            let keyset = cursor(text, 7).keyset().expect("a keyset");
            assert_eq!(
                keyset,
                Keyset {
                    date: utc.parse().expect("an instant"),
                    id: 7
                },
                "{text}"
            );
        }
    }

    #[test]
    fn a_day_without_a_midnight_compares_at_the_next_day_s_midnight_with_id_1() {
        let next = budapest::date_to_midnight(day("1981-03-30")).expect("a midnight");
        assert_eq!(
            cursor(NO_MIDNIGHT, 5).keyset(),
            Ok(Keyset { date: next, id: 1 })
        );
    }

    #[test]
    fn every_day_of_the_years_with_midnight_changes_has_a_keyset() {
        // The clocks changed at midnight only on some days of 1916-1983
        // (`super::budapest`); every day around those years gets a keyset,
        // so no cursor is answered with an error.
        let mut date = day("1900-01-01");
        let last = day("2100-12-31");
        let mut without_midnight = 0;
        while date <= last {
            let keyset = cursor(&date.to_string(), 3)
                .keyset()
                .unwrap_or_else(|error| panic!("{date}: {error}"));
            if budapest::date_to_midnight(date).is_err() {
                without_midnight += 1;
                assert_eq!(keyset.id, 1, "{date}");
            }
            date = date + Days::new(1);
        }
        assert!(without_midnight > 0, "the walk meets the case it is for");
    }

    /// A day of the years 0001 to 9999, as a cursor carries it.
    fn any_day() -> impl Strategy<Value = NaiveDate> {
        (1_i32..=3_652_059).prop_map(|days| {
            NaiveDate::from_num_days_from_ce_opt(days).expect("day 1 is 0001-01-01")
        })
    }

    /// A day around the years whose midnights the clocks sometimes skipped,
    /// and around [`NO_MIDNIGHT`] most often.
    fn day_near_changes() -> impl Strategy<Value = NaiveDate> {
        prop_oneof![
            (0_u64..=4).prop_map(|offset| day("1981-03-27") + Days::new(offset)),
            (0_u64..=36_525).prop_map(|offset| day("1910-01-01") + Days::new(offset)),
            any_day(),
        ]
    }

    /// An id of a public post, from 1 to 2^53 − 1, small ones most often.
    fn any_id() -> impl Strategy<Value = i64> {
        prop_oneof![1_i64..=20, 1..=MAX_ID]
    }

    /// The reference reading of a cursor: backend2's split with the strict
    /// day and the id rule of a path `{id}`.
    fn reference(text: &str) -> Result<(NaiveDate, i64), CursorError> {
        let Some(at) = text.find('#') else {
            return Err(CursorError::WrongFormat);
        };
        let (date, id) = (&text[..at], &text[at + 1..]);
        let date = date_text::parse_date(date).map_err(|_| CursorError::WrongDate)?;
        let id = v1_params::id(id).map_err(|_| CursorError::InvalidId)?;
        Ok((date, id))
    }

    proptest! {
        #[test]
        fn every_cursor_round_trips_through_its_text(date in any_day(), id in any_id()) {
            let original = Cursor::new(date, id).expect("in range");
            let text = original.to_string();
            prop_assert_eq!(Cursor::decode(&text), Ok(original));
            prop_assert_eq!(text, format!("{}#{id}", date.format("%Y-%m-%d")));
        }

        #[test]
        fn a_text_is_read_exactly_as_the_reference_reads_it(
            text in prop_oneof![
                any::<String>(),
                "[0-9]{4}-[0-9]{2}-[0-9]{2}#[0-9+ #a-z-]{0,20}",
                "[0-9 +-]{0,12}#[0-9]{1,18}",
            ],
        ) {
            let read = Cursor::decode(&text).map(|cursor| (cursor.date(), cursor.id()));
            prop_assert_eq!(read, reference(&text), "{:?}", text);
        }

        #[test]
        fn a_read_cursor_is_written_back_in_its_canonical_form(date in any_day(), id in any_id(), zeros in 0_usize..4) {
            let text = format!("{}#{}{id}", date.format("%Y-%m-%d"), "0".repeat(zeros));
            let read = Cursor::decode(&text).expect("a cursor");
            prop_assert_eq!(read.to_string(), format!("{}#{id}", date.format("%Y-%m-%d")));
        }

        #[test]
        fn a_post_is_older_than_a_cursor_exactly_when_it_is_below_its_keyset(
            post_day in day_near_changes(),
            post_id in any_id(),
            cursor_day in day_near_changes(),
            cursor_id in any_id(),
        ) {
            // Only days with a midnight can be stored (ADR 0010 point 2).
            let Ok(stored) = budapest::date_to_midnight(post_day) else {
                return Ok(());
            };
            let position = Cursor::new(cursor_day, cursor_id).expect("in range");
            let keyset = position.keyset().expect("every cursor has a keyset");
            let older = (post_day, post_id) < (cursor_day, cursor_id);
            prop_assert_eq!(
                (stored, post_id) < (keyset.date, keyset.id),
                older,
                "post {}#{} against cursor {}", post_day, post_id, position
            );
        }

        #[test]
        fn later_cursors_never_have_smaller_keysets(
            first in (day_near_changes(), any_id()),
            second in (day_near_changes(), any_id()),
        ) {
            let first = Cursor::new(first.0, first.1).expect("in range");
            let second = Cursor::new(second.0, second.1).expect("in range");
            let (low, high) = if first <= second { (first, second) } else { (second, first) };
            prop_assert!(
                low.keyset().expect("a keyset") <= high.keyset().expect("a keyset"),
                "{} and {}", low, high
            );
        }

        #[test]
        fn cursors_are_made_exactly_for_the_days_and_ids_of_the_form(
            year in -5_i32..=10_005,
            id in prop_oneof![-5_i64..=5, MAX_ID - 2..=MAX_ID + 2, any::<i64>()],
        ) {
            let Some(date) = NaiveDate::from_ymd_opt(year, 6, 15) else {
                return Ok(());
            };
            let made = Cursor::new(date, id);
            let expected = if !(1..=9999).contains(&date.year()) {
                Err(CursorError::WrongDate)
            } else if !(1..=MAX_ID).contains(&id) {
                Err(CursorError::InvalidId)
            } else {
                Ok((date, id))
            };
            prop_assert_eq!(made.map(|cursor| (cursor.date(), cursor.id())), expected);
        }
    }
}
