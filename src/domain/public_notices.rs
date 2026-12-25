//! The home page's notices as the public read API lists them (public-api.md
//! §6.11, §7.14; ADR 0019 §5; parity NEW-01).
//!
//! `models::notices::Model::live_public_notices` reads the notices that are
//! visible at an instant, and is the one place that says which those are: not
//! in the trash, and without an end of the visibility or with one that is
//! still to come (§3). [`public_notices`] makes the answer of them:
//!
//! - **The order** is the priority, `high` before `medium` before `low`, and
//!   within one priority the newest first, by id. It is the order of
//!   [`NoticePriority`]'s variants and never that of the stored codes, which
//!   as words would put `low` between the other two.
//! - **A link must have one of the two forms that a save accepts**
//!   ([`super::notices::is_link`], the save's own check of the form, so the
//!   two cannot drift). The table has no CHECK on the form of `link`, so a row
//!   written by hand could hold a `javascript:` address, which the site would
//!   put into an `href`. Such a notice is left out and reported, as the public
//!   menu leaves out an item with such a link (`super::public_menu`). An empty
//!   link is none, as it is for a save (SHR-09), so it goes out as `null`
//!   (§2.1).
//! - **An end that has no text of the wire's form** ([`has_wire_form`]), one
//!   after the year 9999, which no save takes either, is left out and reported
//!   the same way. That needs an end that chrono can hold. PostgreSQL's
//!   `infinity` and a year beyond chrono's range, which only SQL by hand can
//!   write, fail the read itself, before any row can be left out, so the
//!   answer is a `500` (§7.14).
//! - **Everything else goes out as it is stored**: the message is plain text
//!   (§6.11), so nothing here escapes or strips a `<` or a `&`; the site shows
//!   it as text. The lengths that a save limits
//!   (`super::notices::MESSAGE_MAX_CHARS`, `super::notices::LINK_MAX_CHARS`)
//!   are not checked again: a longer text of a row written by hand is no
//!   danger to the site.
//!
//! What is left out because the stored row is wrong, not because an editor
//! chose it, is in [`PublicNotices::left_out`], for the caller to log. A row
//! with an unknown priority is a [`BrokenNotice`]: the table's CHECK refuses
//! one, so the table is not the one that the migrations made, and the caller
//! answers an error instead of a guess.

use std::cmp::Reverse;

use chrono::{DateTime, Utc};

use super::{
    date_text,
    notices::{NoticePriority, is_link},
};

/// A visible notice as the table holds it, without the audit columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredNotice {
    /// `notices.id`.
    pub id: i64,
    /// `notices.message`.
    pub message: String,
    /// `notices.link`; `None` for no link.
    pub link: Option<String>,
    /// `notices.priority`, as stored.
    pub priority: String,
    /// `notices.visible_until`; `None` for a notice that never expires.
    pub visible_until: Option<DateTime<Utc>>,
}

/// A notice that the public API lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicNotice {
    /// The notice's id.
    pub id: i64,
    /// The message, plain text, as stored.
    pub message: String,
    /// The link, as stored, a path of the public site or an absolute `http`
    /// or `https` address; `None` for none, never `Some("")`.
    pub link: Option<String>,
    /// How prominently the site shows the notice.
    pub priority: NoticePriority,
    /// When the site stops showing the notice; `None` for never.
    pub visible_until: Option<DateTime<Utc>>,
}

/// Why a visible notice is not listed although no editor hid it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeftOutReason {
    /// The stored link has neither of the two forms that a save accepts.
    UnusableLink,
    /// The stored end of the visibility has no text of the wire's form.
    UnusableEnd,
}

impl LeftOutReason {
    /// The reason's fixed name, for the log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnusableLink => "unusable_link",
            Self::UnusableEnd => "unusable_end",
        }
    }
}

/// A visible notice that is not listed because its row is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeftOut {
    /// The notice's id.
    pub id: i64,
    /// What is wrong with it.
    pub reason: LeftOutReason,
}

/// The public notices ([`public_notices`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublicNotices {
    /// The notices in the order to show them.
    pub notices: Vec<PublicNotice>,
    /// The notices that are not listed because their rows are wrong.
    pub left_out: Vec<LeftOut>,
}

/// A stored notice whose priority the `notices_priority_known` CHECK of the
/// table refuses. The message names the row, never the notice's text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "notice {id} has the priority {priority:?}, which the notices_priority_known CHECK refuses"
)]
pub struct BrokenNotice {
    /// The notice's id.
    pub id: i64,
    /// The stored priority.
    pub priority: String,
}

/// The notices that the public API lists, in their order (the module
/// documentation has the rules).
///
/// - `stored`: the visible notices, in any order.
///
/// # Errors
///
/// The [`BrokenNotice`] of the first notice of `stored` whose priority is
/// none of the three.
pub fn public_notices(stored: Vec<StoredNotice>) -> Result<PublicNotices, BrokenNotice> {
    let mut public = PublicNotices::default();
    for StoredNotice {
        id,
        message,
        link,
        priority,
        visible_until,
    } in stored
    {
        let Some(priority) = NoticePriority::from_stored(&priority) else {
            return Err(BrokenNotice { id, priority });
        };
        let link = link.filter(|link| !link.is_empty());
        let reason = if link.as_deref().is_some_and(|link| !is_link(link)) {
            Some(LeftOutReason::UnusableLink)
        } else if visible_until.is_some_and(|end| !has_wire_form(end)) {
            Some(LeftOutReason::UnusableEnd)
        } else {
            None
        };
        match reason {
            Some(reason) => public.left_out.push(LeftOut { id, reason }),
            None => public.notices.push(PublicNotice {
                id,
                message,
                link,
                priority,
                visible_until,
            }),
        }
    }
    // The one expression of the order (public-api.md §7.14).
    public
        .notices
        .sort_by_key(|notice| Reverse((notice.priority, notice.id)));
    Ok(public)
}

/// Whether the public API can write `end`, RFC 3339 in UTC (public-api.md
/// §2.2), whose year has four digits: a year of 0001 to 9999, as every other
/// date of the two APIs has (`super::date_text`).
///
/// - `end`: the stored end of a notice's visibility.
///
/// The form also has room for a fraction of a second, which no save stores,
/// so an end that has one is sent exactly and never rounded.
#[must_use]
pub fn has_wire_form(end: DateTime<Utc>) -> bool {
    date_text::check_date(end.date_naive()).is_ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::notices::{LINK_MAX_CHARS, MESSAGE_MAX_CHARS, check_link};

    /// The instant `text`, RFC 3339.
    fn utc(text: &str) -> DateTime<Utc> {
        text.parse().expect(text)
    }

    /// A stored notice of `priority` without a link or an end.
    fn stored(id: i64, priority: &str) -> StoredNotice {
        StoredNotice {
            id,
            message: format!("Értesítés {id}"),
            link: None,
            priority: priority.to_owned(),
            visible_until: None,
        }
    }

    /// The answer of `rows`, none of which is broken.
    fn public(rows: Vec<StoredNotice>) -> PublicNotices {
        public_notices(rows).expect("no broken notice")
    }

    /// The ids of the listed notices, in order.
    fn ids(public: &PublicNotices) -> Vec<i64> {
        public.notices.iter().map(|notice| notice.id).collect()
    }

    #[test]
    fn high_comes_before_medium_before_low_and_the_newest_first_within_one() {
        // Every order that a mistake would give is another one: by id either
        // way (1 to 6), and by the priority's text either way (`high`, `low`,
        // `medium`).
        let rows = vec![
            stored(1, "high"),
            stored(2, "medium"),
            stored(3, "low"),
            stored(4, "medium"),
            stored(5, "low"),
            stored(6, "high"),
        ];
        assert_eq!(ids(&public(rows)), [6, 1, 4, 2, 5, 3]);
    }

    #[test]
    fn a_notice_is_listed_with_every_value_as_it_is_stored() {
        // Plain text: neither the markup nor the white space is touched, and
        // the end keeps a fraction of a second that no save stores.
        let row = StoredNotice {
            id: 7,
            message: " <b>Fizika</b> & kémia\n\"szakkör\" &amp; ".to_owned(),
            link: Some("HTTPS://example.org/a?b=1&c=<2>".to_owned()),
            priority: "medium".to_owned(),
            visible_until: Some(utc("2026-10-22T04:00:00.5Z")),
        };
        assert_eq!(
            public(vec![row.clone()]),
            PublicNotices {
                notices: vec![PublicNotice {
                    id: 7,
                    message: row.message,
                    link: row.link,
                    priority: NoticePriority::Medium,
                    visible_until: row.visible_until,
                }],
                left_out: vec![],
            }
        );
        assert_eq!(public(vec![]), PublicNotices::default());
    }

    #[test]
    fn a_link_that_no_save_accepts_leaves_the_notice_out_and_an_empty_one_is_none() {
        let with_link = |link: Option<&str>| {
            public(vec![StoredNotice {
                link: link.map(str::to_owned),
                ..stored(3, "high")
            }])
        };
        for link in ["/", "/pages/zarva#ma", "http://example.org"] {
            let answer = with_link(Some(link));
            assert_eq!(answer.notices[0].link.as_deref(), Some(link));
            assert_eq!(answer.left_out, []);
        }
        for link in [None, Some("")] {
            let answer = with_link(link);
            assert_eq!(answer.notices[0].link, None, "{link:?}");
            assert_eq!(answer.left_out, [], "{link:?}");
        }
        for link in [
            "javascript:alert(1)",
            "www.example.org",
            "mailto:iroda@example.test",
            "//example.org/a",
            "/\\example.org",
            "/két szó",
            " ",
            " /a",
        ] {
            assert_eq!(
                with_link(Some(link)),
                PublicNotices {
                    notices: vec![],
                    left_out: vec![LeftOut {
                        id: 3,
                        reason: LeftOutReason::UnusableLink,
                    }],
                },
                "{link:?}"
            );
        }
        assert_eq!(LeftOutReason::UnusableLink.as_str(), "unusable_link");
    }

    #[test]
    fn a_message_or_a_link_longer_than_a_save_takes_goes_out_as_stored() {
        let row = StoredNotice {
            message: "é".repeat(MESSAGE_MAX_CHARS + 1),
            link: Some(format!("/{}", "a".repeat(LINK_MAX_CHARS))),
            ..stored(3, "high")
        };
        assert!(
            check_link(row.link.as_deref()).is_err(),
            "a save refuses the length"
        );
        let answer = public(vec![row.clone()]);
        assert_eq!(answer.left_out, []);
        assert_eq!(answer.notices[0].message, row.message);
        assert_eq!(answer.notices[0].link, row.link);
    }

    #[test]
    fn an_end_after_the_year_9999_leaves_the_notice_out() {
        let with_end = |end: &str| {
            public(vec![StoredNotice {
                visible_until: Some(utc(end)),
                ..stored(4, "low")
            }])
        };
        let last = "9999-12-31T23:59:59Z";
        assert_eq!(with_end(last).notices[0].visible_until, Some(utc(last)));
        assert_eq!(
            with_end("+10000-01-01T00:00:00Z"),
            PublicNotices {
                notices: vec![],
                left_out: vec![LeftOut {
                    id: 4,
                    reason: LeftOutReason::UnusableEnd,
                }],
            }
        );
        assert_eq!(LeftOutReason::UnusableEnd.as_str(), "unusable_end");
    }

    #[test]
    fn an_unknown_priority_is_an_error_that_names_the_row_and_not_its_message() {
        let error = public_notices(vec![stored(1, "high"), stored(2, "urgent")])
            .expect_err("a broken notice");
        assert_eq!(
            error,
            BrokenNotice {
                id: 2,
                priority: "urgent".to_owned(),
            }
        );
        assert_eq!(
            error.to_string(),
            "notice 2 has the priority \"urgent\", which the notices_priority_known CHECK refuses"
        );
    }

    proptest! {
        /// Whatever the rows and their order, each is listed or reported, the
        /// listed ones are in the one order of §7.14, and what is listed can
        /// be sent.
        #[test]
        fn every_notice_is_listed_in_the_order_or_reported(
            rows in proptest::collection::btree_map(
                1_i64..500,
                (
                    prop::sample::select(NoticePriority::ALL.to_vec()),
                    proptest::option::of(prop_oneof!["/[a-z]{0,5}", ".{0,8}", "https://[a-z]{1,5}"]),
                    // The years 1970 to about 11000.
                    proptest::option::of(0_i64..285_000_000_000),
                ),
                0..30,
            ).prop_map(|rows| rows.into_iter().collect::<Vec<_>>()).prop_shuffle(),
        ) {
            let input: Vec<StoredNotice> = rows
                .into_iter()
                .map(|(id, (priority, link, end))| StoredNotice {
                    link,
                    visible_until: end.and_then(|end| DateTime::from_timestamp(end, 0)),
                    ..stored(id, priority.as_str())
                })
                .collect();
            let answer = public(input.clone());

            let mut seen: Vec<i64> = ids(&answer);
            seen.extend(answer.left_out.iter().map(|left| left.id));
            seen.sort_unstable();
            let mut all: Vec<i64> = input.iter().map(|row| row.id).collect();
            all.sort_unstable();
            prop_assert_eq!(seen, all);

            for pair in answer.notices.windows(2) {
                let rank = |notice: &PublicNotice| match notice.priority {
                    NoticePriority::High => 0,
                    NoticePriority::Medium => 1,
                    NoticePriority::Low => 2,
                };
                prop_assert!(
                    (rank(&pair[0]), -pair[0].id) < (rank(&pair[1]), -pair[1].id),
                    "{:?}", pair
                );
            }
            for notice in &answer.notices {
                prop_assert!(notice.link.as_deref().is_none_or(is_link), "{:?}", notice);
                prop_assert!(notice.visible_until.is_none_or(has_wire_form), "{:?}", notice);
            }
        }

        /// An end is sent exactly when chrono writes it in the 20 characters
        /// of `YYYY-MM-DDTHH:MM:SSZ`, without the sign that it gives a longer
        /// year.
        #[test]
        fn an_end_has_the_wire_s_form_exactly_with_a_year_of_four_digits(
            seconds in -62_135_596_800_i64..500_000_000_000,
        ) {
            let end = DateTime::from_timestamp(seconds, 0).expect("in chrono's range");
            let text = end.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true);
            prop_assert_eq!(has_wire_form(end), text.len() == 20, "{}", text);
        }
    }
}
