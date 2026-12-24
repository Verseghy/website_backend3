//! The pure rules of the home page's notices, „értesítések” (parity NEW-01;
//! ADR 0009, ADR 0010, ADR 0011 §4, ADR 0019 §5, ADR 0020).
//!
//! - The list contract of `GET /api/admin/notices` ([`LIST`]): the fields a
//!   list of notices may be sorted on and the filters it takes.
//! - The fields of a notice save ([`NoticeInput::check`]): a message of 1 to
//!   [`MESSAGE_MAX_CHARS`] characters, plain text; an optional link of at
//!   most [`LINK_MAX_CHARS`], a path of the public site or an absolute
//!   `http` or `https` address ([`check_link`]); one of the three
//!   priorities ([`NoticePriority`]); and an optional end of the time that
//!   the home page shows the notice ([`stored_visible_until`]), each checked
//!   with the shared input rules of `super::input` (SHR-09, SHR-13). Every
//!   rule of the `notices` table is checked here, its priority CHECK through
//!   the closed enum, so a value that the database would refuse is a field
//!   error first, never a server error.
//! - The revision snapshot of a notice ([`NoticeRevision`], version 1), which
//!   every create and update writes (ADR 0011 §4).
//!
//! **The link.** ADR 0019 §5 takes "a site-relative path or an absolute
//! URL", the two shapes that a menu item's link has (ADR 0018 §3.2), so a
//! notice's link is held to the menu's two rules, `super::menu`'s
//! `is_internal_link` and `is_external_link`, never to a third reading: a
//! path starts with a single `/`, an address is an absolute `http://` or
//! `https://` URL with a host, and neither holds white space. Anything else,
//! such as `www.example.org`, `mailto:` or `javascript:`, is refused at the
//! field (`field_invalid_link`), because the public site puts the stored
//! text into an `href` as it is. An empty link is none (SHR-09).
//!
//! **The end of the notice's visibility** is stored as an instant (ADR 0010
//! point 1). The admin API carries it as the Europe/Budapest wall time
//! `YYYY-MM-DD HH:MM:SS` that the editor types and reads, as it carries an
//! event's start and end (`dtos::shared::EventWallTime`; ADR 0097 §3, which
//! amends ADR 0010's "Wire formats" for it; the maintainer's answer of
//! 2026-12-18, research: DECISIONS R62 (D279)), and a save converts it with
//! `super::input::stored_wall_time`, through `super::budapest`, the one
//! conversion module (ADR 0010 points 5 and 6): a wall time that the spring
//! change skips is refused on its field, and one of the repeated autumn hour
//! takes its first instant, summer time. The admin converts nothing. The
//! public API sends the stored instant (public-api.md §6.11). A past end is a
//! notice that the home page no longer shows, which an editor may want, so no
//! rule here compares it with "now"; the public API's read of the visible
//! notices does (`models::notices::Model::live_public_notices`).
//!
//! The list sorts and searches the texts in the Hungarian alphabet (ADR
//! 0020) and comes newest first by default, the order of public-api.md
//! §7.14 within one priority.

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};

use super::{
    input::{self, FieldError, FieldRule},
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    menu,
    revision::RevisionSnapshot,
};

/// The message field of a notice save, as the request DTO and the revision
/// snapshot spell it (`dtos::admin::notices::NoticeRequest`), and the
/// column it is stored in.
pub const MESSAGE_FIELD: &str = "message";

/// The link field of a notice save, as the request DTO and the revision
/// snapshot spell it, and the column it is stored in.
pub const LINK_FIELD: &str = "link";

/// The priority field of a notice save, as the request DTO and the revision
/// snapshot spell it, and the column it is stored in.
pub const PRIORITY_FIELD: &str = "priority";

/// The field of the instant until which the home page shows the notice, as
/// the request DTO and the revision snapshot spell it, and the column it is
/// stored in.
pub const VISIBLE_UNTIL_FIELD: &str = "visible_until";

/// The most characters a notice's message has, once trimmed. ADR 0019 sets
/// no limit, and the notices that the Angular site showed were one or two
/// sentences. This is the limit of the other short plain texts, a post's,
/// an author's and an event's description (parity POS-F01, AUT-02, EVT-02),
/// which leaves room for a paragraph while keeping the home page's strip of
/// notices short (ADR 0009, "Column types": the limit lives in domain
/// validation, not in the schema). The maintainer confirmed it on 2026-12-18
/// (research: DECISIONS R62 (D281)).
pub const MESSAGE_MAX_CHARS: usize = 1024;

/// The most characters a notice's link has, once trimmed: room for an
/// address with a long query, such as a form's, within the 2,048 characters
/// that the sitemap protocol and older browsers keep an address to. It is
/// the limit of a partner banner's link (`super::banners::LINK_MAX_CHARS`):
/// one link limit for both, which the maintainer confirmed for the notices
/// on 2026-12-18 (research: DECISIONS R62 (D282)).
pub const LINK_MAX_CHARS: usize = 2048;

/// How prominently the home page shows a notice (public-api.md §6.11): the
/// values of the Angular `AlertMessagePriority` enum, which the public API
/// sends unchanged and the `priority` column stores.
///
/// The variants are declared, and so compared, from the least prominent to the
/// most: the public API lists the notices by that order, the greatest first
/// (`super::public_notices`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NoticePriority {
    /// A notice in the plain colour.
    Low,
    /// A notice that stands out.
    Medium,
    /// An urgent notice, shown first (public-api.md §7.14).
    High,
}

impl NoticePriority {
    /// Every priority, in the order the notice form offers them, the least
    /// first.
    pub const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    /// The priority as the `priority` column, the revision and both APIs
    /// spell it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// The priority that `text` spells ([`NoticePriority::as_str`]),
    /// exactly.
    ///
    /// - `text`: a stored `priority`.
    ///
    /// `None` for any other text, which the table's CHECK
    /// (`notices_priority_known`) keeps out of the column.
    #[must_use]
    pub fn from_stored(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|priority| priority.as_str() == text)
    }
}

/// Checks the link of a notice save: a path of the public site or an
/// absolute `http` or `https` address, or none.
///
/// - `raw`: the link as the request sent it, or `None` when it sent `null`
///   or left the member out.
///
/// The link is trimmed, and one that is empty once trimmed is none
/// (`super::input::optional_text`, SHR-09). A path takes the menu's rule
/// for an internal link (`super::menu::is_internal_link`: a single leading
/// `/`, no white space and no control character), and an address its rule
/// for an external one (`super::menu::is_external_link`: an absolute
/// `http://` or `https://` URL with a host), both through [`is_link`]. The
/// text is stored as written, since the public site puts it into an `href` as
/// it is.
///
/// # Errors
///
/// The [`FieldError`] on [`LINK_FIELD`] of `super::input::optional_text`
/// ([`LINK_MAX_CHARS`], U+0000), then [`FieldRule::InvalidLink`] for a link
/// of neither shape.
pub fn check_link(raw: Option<&str>) -> Result<Option<String>, FieldError> {
    let Some(link) = input::optional_text(LINK_FIELD, raw, LINK_MAX_CHARS)? else {
        return Ok(None);
    };
    if is_link(&link) {
        Ok(Some(link))
    } else {
        Err(FieldError::new(LINK_FIELD, FieldRule::InvalidLink))
    }
}

/// Whether `text` has one of the two forms of a notice's link: a path of the
/// public site (`super::menu::is_internal_link`) or an absolute `http` or
/// `https` address (`super::menu::is_external_link`).
///
/// - `text`: the link, trimmed and not empty.
///
/// A save checks with it ([`check_link`]), and so does the public API before
/// it sends a stored link (`super::public_notices`), because the table has no
/// CHECK on the form.
#[must_use]
pub fn is_link(text: &str) -> bool {
    menu::is_internal_link(text) || menu::is_external_link(text)
}

/// The instant until which the home page shows a notice, or none: the
/// instant of the Europe/Budapest wall time that the request sent, converted
/// as an event's start and end are (ADR 0010 points 1 and 6).
///
/// - `wall`: the wall time as the request sent it, the
///   `dtos::shared::EventWallTime::wall` of the member; `None` for a notice
///   that never expires.
///
/// A wall time that the autumn change repeats takes the earlier instant,
/// summer time (`+02:00`), as `super::budapest::wall_to_instant` converts
/// it, so the stored instant shows the same wall time again: every instant
/// that this gives reads back as the wall time that was sent, so the record
/// route can send every end that a save stores.
///
/// # Errors
///
/// The [`FieldError`] of `super::input::stored_wall_time` on
/// [`VISIBLE_UNTIL_FIELD`], [`FieldRule::InvalidTime`]: for a wall time that
/// the spring change skips (such as 02:00 to 02:59 on the last Sunday of
/// March), the one refusal that an editor can meet, with the code and the
/// Hungarian message of an event's; and for a fraction of a second, a leap
/// second or a year outside 0001 to 9999, which the wire's form never
/// carries.
pub fn stored_visible_until(
    wall: Option<NaiveDateTime>,
) -> Result<Option<DateTime<Utc>>, FieldError> {
    wall.map(|wall| input::stored_wall_time(VISIBLE_UNTIL_FIELD, wall))
        .transpose()
}

/// The fields of a notice save, checked and trimmed: what a create or an
/// update writes, and nothing else (parity SHR-10).
///
/// The only way to build one is [`NoticeInput::check`], so a value that
/// reaches the model has passed every rule; its fields are private for that
/// reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NoticeInput {
    /// The trimmed message, 1 to [`MESSAGE_MAX_CHARS`] characters, without
    /// U+0000.
    message: String,
    /// The trimmed link ([`check_link`]); `None` for no link, never
    /// `Some("")`.
    link: Option<String>,
    /// The priority.
    priority: NoticePriority,
    /// The instant until which the home page shows the notice, in whole
    /// seconds ([`stored_visible_until`]); `None` for never.
    visible_until: Option<DateTime<Utc>>,
}

impl NoticeInput {
    /// Checks the fields of a notice save, in the order the notice form
    /// shows them (the message, the link, the priority, the end of its
    /// visibility), and returns the values to store.
    ///
    /// - `message`: the message as the request sent it.
    /// - `link`: the link as the request sent it; `None` when it sent `null`
    ///   or left the member out.
    /// - `priority`: the priority as the request sent it, which the request
    ///   DTO has already read as one of the three (a fourth value is its
    ///   `invalid_body`); `None` when it named none (`null`). The admin's
    ///   notice form never sends that, since it starts a new notice as a
    ///   `low` one; a client that does gets the refusal at the priority,
    ///   which tells it what to fix.
    /// - `visible_until`: the end of the time that the home page shows the
    ///   notice, the Europe/Budapest wall time as the request sent it, the
    ///   `dtos::shared::EventWallTime::wall` of the member; `None` for never.
    ///
    /// The texts are trimmed, and the message keeps its inner line breaks.
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule: the message
    /// (`super::input::required_text`, [`MESSAGE_MAX_CHARS`]), the link
    /// ([`check_link`]), the priority, [`FieldRule::Required`] when it is
    /// `None`, then the end of the visibility ([`stored_visible_until`]: a
    /// time that the spring change skips).
    pub fn check(
        message: &str,
        link: Option<&str>,
        priority: Option<NoticePriority>,
        visible_until: Option<NaiveDateTime>,
    ) -> Result<Self, FieldError> {
        let message = input::required_text(MESSAGE_FIELD, message, MESSAGE_MAX_CHARS)?;
        let link = check_link(link)?;
        let priority =
            priority.ok_or_else(|| FieldError::new(PRIORITY_FIELD, FieldRule::Required))?;
        let visible_until = stored_visible_until(visible_until)?;
        Ok(Self {
            message,
            link,
            priority,
            visible_until,
        })
    }

    /// The checked message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The checked link, `None` (stored as NULL) for none.
    #[must_use]
    pub fn link(&self) -> Option<&str> {
        self.link.as_deref()
    }

    /// The priority.
    #[must_use]
    pub const fn priority(&self) -> NoticePriority {
        self.priority
    }

    /// The instant until which the home page shows the notice, as
    /// `notices.visible_until` stores it; `None` for never.
    #[must_use]
    pub const fn visible_until(&self) -> Option<DateTime<Utc>> {
        self.visible_until
    }
}

/// The revision snapshot of a notice (ADR 0011 §4): its editable fields as
/// stored after the save.
///
/// Version 1. A notice has no relation, and its audit columns are the
/// revision's own `created_at` and `created_by`, so they stay out. The
/// priority is the stored code ([`NoticePriority::as_str`]), and the end of
/// the visibility the stored instant, as the column holds it (serde writes it
/// as an RFC 3339 text in UTC), never the wall time of the request: the
/// revision is the record as the database holds it, built from the stored
/// row (`models::notices::Model::revision_snapshot`). The history sends it as
/// the Budapest wall time that the record route sends
/// ([`RevisionSnapshot::WALL_TIME_FIELDS`]), as it sends an event's start and
/// end, so that the history panel shows it as the form does. A revert loads
/// every other field into the notice form, which keeps the end that it holds
/// (ADR 0097, which amends ADR 0092; research: DECISIONS R62 (D280)).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NoticeRevision {
    /// The notice's message.
    pub message: String,
    /// The notice's link, or `None` for none.
    pub link: Option<String>,
    /// The notice's priority, as [`NoticePriority::as_str`] spells it.
    pub priority: String,
    /// The instant until which the home page shows the notice, or `None`
    /// for never.
    pub visible_until: Option<DateTime<Utc>>,
}

impl RevisionSnapshot for NoticeRevision {
    const ENTITY_TYPE: &'static str = "notices";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &[
        MESSAGE_FIELD,
        LINK_FIELD,
        PRIORITY_FIELD,
        VISIBLE_UNTIL_FIELD,
    ];
    const WALL_TIME_FIELDS: &'static [&'static str] = &[VISIBLE_UNTIL_FIELD];
}

/// What the admin list of notices accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: `message` and `link`, text in the Hungarian alphabet (ADR
///   0020 §4); `visible_until`, by the stored instant; and `id`, which
///   ra-core sorts on when a screen sets no sort of its own. A list shows a
///   notice's message, link, priority and end of visibility, and each but
///   the priority has a sortable header (SHR-03): the priority's codes would
///   sort as words, `high` before `low` before `medium`, which is no order an
///   editor means. Notices without a link, or that never expire, come last
///   in an ascending sort on that field and first in a descending one,
///   PostgreSQL's order for NULL.
/// - Default order: newest first, by id descending, the order in which
///   public-api.md §7.14 shows the notices of one priority.
/// - Filters: `id`, for ra-core's `getMany`; the search box, `q`, over the
///   message and the link, the text columns that the list shows (ADR 0020
///   §3; SHR-04); and `trashed`, the notices in the trash instead of the live
///   ones (ADR 0011 §8), with the same sorts and search.
///
/// The field names are those of the notice DTO
/// (`dtos::admin::notices::NoticeResponse`), because ra-core sorts on a
/// record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("message", "message"),
        SortKey::text("link", "link"),
        SortKey::plain("visible_until", "visible_until"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "id",
    default_direction: Direction::Desc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["message", "link"]),
        FilterKey::trash(),
    ],
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use chrono::{Datelike, NaiveDate, NaiveTime};
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        budapest,
        list_query::{Collation, FilterValue, ListQueryError, OrderTerm, TIE_BREAK, parse},
        revision::check_snapshot_type,
    };

    /// Every field of [`LIST`] that a header may sort on.
    const SORTABLE: [&str; 4] = ["message", "link", "visible_until", "id"];

    /// An instant of the tests, written in RFC 3339.
    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect(text)
    }

    /// A Europe/Budapest wall time of the tests, written as the wire writes
    /// it, `YYYY-MM-DD HH:MM:SS`.
    fn wall(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect(text)
    }

    /// The refusal of `field` for `rule`.
    const fn refused(field: &'static str, rule: FieldRule) -> FieldError {
        FieldError::new(field, rule)
    }

    /// Checks a notice that differs from a valid one only in its link.
    fn with_link(link: Option<&str>) -> Result<NoticeInput, FieldError> {
        NoticeInput::check(
            "Holnap tanítás nélküli nap.",
            link,
            Some(NoticePriority::Low),
            None,
        )
    }

    #[test]
    fn a_notice_is_stored_trimmed_with_its_priority_and_the_instant_of_its_end() {
        let input = NoticeInput::check(
            " \u{feff}Az iskola holnap zárva tart.\nA titkárság nyitva. ",
            Some("  /pages/zarva \t"),
            Some(NoticePriority::High),
            Some(wall("2026-10-22 06:00:00")),
        )
        .expect("valid");
        assert_eq!(
            input.message(),
            "Az iskola holnap zárva tart.\nA titkárság nyitva."
        );
        assert_eq!(input.link(), Some("/pages/zarva"));
        assert_eq!(input.priority(), NoticePriority::High);
        // Summer time, +02:00.
        assert_eq!(input.visible_until(), Some(instant("2026-10-22T04:00:00Z")));
        // Winter time converts with its own offset, +01:00.
        let winter = NoticeInput::check(
            "Téli szünet",
            None,
            Some(NoticePriority::Medium),
            Some(wall("2026-12-24 12:00:00")),
        )
        .expect("valid");
        assert_eq!(
            winter.visible_until(),
            Some(instant("2026-12-24T11:00:00Z"))
        );
        // An empty link is none, and so is no expiry.
        for link in [None, Some(""), Some(" \t\n\u{a0}")] {
            let input = with_link(link).expect("valid");
            assert_eq!(input.link(), None, "{link:?}");
            assert_eq!(input.visible_until(), None);
        }
    }

    #[test]
    fn the_priorities_are_the_three_codes_of_the_angular_enum() {
        assert_eq!(
            NoticePriority::ALL.map(NoticePriority::as_str),
            ["low", "medium", "high"]
        );
        for priority in NoticePriority::ALL {
            assert_eq!(
                NoticePriority::from_stored(priority.as_str()),
                Some(priority)
            );
        }
        for text in ["", "Low", "HIGH", " low", "urgent", "magas"] {
            assert_eq!(NoticePriority::from_stored(text), None, "{text:?}");
        }
    }

    #[test]
    fn the_link_is_a_path_of_the_site_or_an_http_address() {
        for link in [
            "/",
            "/pages/zarva",
            "/information/felveteli?ev=2027#hatarido",
            "/storage/uploads/rend.pdf",
            "https://example.org",
            "http://example.org/ürlap?a=1&b=2",
            "HTTPS://EXAMPLE.ORG/A",
        ] {
            assert_eq!(
                with_link(Some(link)).map(|input| input.link().map(str::to_owned)),
                Ok(Some(link.to_owned())),
                "{link}"
            );
        }
        for link in [
            "pages/zarva",
            "//example.org/a",
            "/\\example.org",
            "www.example.org",
            "example.org",
            "mailto:titkarsag@example.org",
            "javascript:alert(1)",
            "ftp://example.org/a",
            "https://",
            "https:///example.org",
            "http:example.org",
            "/két szó",
            "https://example.org/két szó",
            "/a\u{7}b",
        ] {
            assert_eq!(
                with_link(Some(link)),
                Err(refused(LINK_FIELD, FieldRule::InvalidLink)),
                "{link}"
            );
        }
        assert_eq!(
            with_link(Some("/a\0")),
            Err(refused(LINK_FIELD, FieldRule::InvalidCharacter))
        );
        let longest = format!("/{}", "ő".repeat(LINK_MAX_CHARS - 1));
        assert_eq!(check_link(Some(&longest)), Ok(Some(longest.clone())));
        assert_eq!(
            check_link(Some(&format!("{longest}a"))),
            Err(refused(
                LINK_FIELD,
                FieldRule::TooLong {
                    max: LINK_MAX_CHARS
                }
            ))
        );
    }

    #[test]
    fn the_end_of_the_visibility_converts_as_an_event_s_time() {
        for (typed, stored) in [
            // Winter time, +01:00, and summer time, +02:00.
            ("2026-12-24 12:00:00", "2026-12-24T11:00:00Z"),
            ("2026-07-01 08:00:00", "2026-07-01T06:00:00Z"),
            ("2027-01-01 00:30:00", "2026-12-31T23:30:00Z"),
            // Around the spring change: 01:59:59 is followed by 03:00:00.
            ("2026-03-29 01:59:59", "2026-03-29T00:59:59Z"),
            ("2026-03-29 03:00:00", "2026-03-29T01:00:00Z"),
            // The repeated autumn hour takes its first instant, summer time
            // (ADR 0010 point 6); 03:00 is winter time again.
            ("2026-10-25 02:00:00", "2026-10-25T00:00:00Z"),
            ("2026-10-25 02:30:00", "2026-10-25T00:30:00Z"),
            ("2026-10-25 02:59:59", "2026-10-25T00:59:59Z"),
            ("2026-10-25 03:00:00", "2026-10-25T02:00:00Z"),
            // The bounds of the wire's form: the local mean time that
            // Budapest kept before 1890, +01:16:20, and winter time at the
            // end of 9999.
            ("0001-01-01 00:00:00", "0000-12-31T22:43:40Z"),
            ("9999-12-31 23:59:59", "9999-12-31T22:59:59Z"),
        ] {
            let stored = instant(stored);
            assert_eq!(
                stored_visible_until(Some(wall(typed))),
                Ok(Some(stored)),
                "{typed}"
            );
            // The stored end reads back as the time that was typed, which
            // the record route sends.
            assert_eq!(
                budapest::instant_to_wall(stored),
                Ok(wall(typed)),
                "{typed}"
            );
        }
        assert_eq!(stored_visible_until(None), Ok(None));
    }

    #[test]
    fn a_time_that_the_spring_change_skips_is_refused_on_its_field() {
        for typed in [
            "2026-03-29 02:00:00",
            "2026-03-29 02:30:00",
            "2026-03-29 02:59:59",
            "2027-03-28 02:15:00",
        ] {
            assert_eq!(
                stored_visible_until(Some(wall(typed))),
                Err(refused(VISIBLE_UNTIL_FIELD, FieldRule::InvalidTime)),
                "{typed}"
            );
        }
        // A fraction of a second, which the wire's form never carries and
        // only a caller that builds the wall time itself can give, is
        // refused the same way: the stored end has whole seconds.
        let fraction = wall("2026-10-22 06:00:00") + chrono::Duration::milliseconds(500);
        assert_eq!(
            stored_visible_until(Some(fraction)),
            Err(refused(VISIBLE_UNTIL_FIELD, FieldRule::InvalidTime))
        );
    }

    #[test]
    fn a_notice_link_has_the_limit_of_a_partner_banner_s() {
        // One link limit for both (research: DECISIONS R62 (D282)).
        assert_eq!(LINK_MAX_CHARS, crate::domain::banners::LINK_MAX_CHARS);
    }

    #[test]
    fn the_fields_are_checked_in_the_form_s_order_at_their_limits() {
        let message = "é".repeat(MESSAGE_MAX_CHARS);
        let input = NoticeInput::check(&message, None, Some(NoticePriority::Low), None)
            .expect("at the limit");
        assert_eq!(input.message(), message);
        // A time that the spring change skips.
        let skipped = Some(wall("2026-03-29 02:30:00"));
        for (message, link, visible_until, error) in [
            ("", None, None, refused(MESSAGE_FIELD, FieldRule::Required)),
            (
                " \u{3000} ",
                None,
                None,
                refused(MESSAGE_FIELD, FieldRule::Required),
            ),
            (
                &*"é".repeat(MESSAGE_MAX_CHARS + 1),
                None,
                None,
                refused(MESSAGE_FIELD, FieldRule::TooLong { max: 1024 }),
            ),
            (
                "Zár\0va",
                None,
                None,
                refused(MESSAGE_FIELD, FieldRule::InvalidCharacter),
            ),
            (
                "Zárva",
                Some("zarva"),
                skipped,
                refused(LINK_FIELD, FieldRule::InvalidLink),
            ),
            (
                "Zárva",
                Some("/zarva"),
                skipped,
                refused(VISIBLE_UNTIL_FIELD, FieldRule::InvalidTime),
            ),
            // The first refused field in the form's order: the message.
            (
                "",
                Some("zarva"),
                skipped,
                refused(MESSAGE_FIELD, FieldRule::Required),
            ),
        ] {
            assert_eq!(
                NoticeInput::check(message, link, Some(NoticePriority::High), visible_until),
                Err(error),
                "{message:?} {link:?}"
            );
        }
        // A missing priority is refused after the link and before the end of
        // the visibility.
        for (link, error) in [
            (Some("/zarva"), refused(PRIORITY_FIELD, FieldRule::Required)),
            (Some("zarva"), refused(LINK_FIELD, FieldRule::InvalidLink)),
        ] {
            assert_eq!(
                NoticeInput::check("Zárva", link, None, skipped),
                Err(error),
                "{link:?}"
            );
        }
    }

    #[test]
    fn the_revision_lists_every_editable_field_with_the_stored_values() {
        assert_eq!(check_snapshot_type::<NoticeRevision>(), Ok(()));
        let revision = NoticeRevision {
            message: "Az iskola holnap zárva tart.".to_owned(),
            link: None,
            priority: "high".to_owned(),
            visible_until: Some(instant("2026-10-22T04:00:00Z")),
        };
        let json = serde_json::to_value(&revision).expect("serializes");
        assert_eq!(
            json,
            serde_json::json!({
                "message": "Az iskola holnap zárva tart.",
                "link": null,
                "priority": "high",
                "visible_until": "2026-10-22T04:00:00Z",
            })
        );
        let keys: Vec<&str> = json
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut fields = NoticeRevision::FIELDS.to_vec();
        fields.sort_unstable();
        assert_eq!(keys, fields);
        assert_eq!(
            serde_json::from_value::<NoticeRevision>(json).expect("reads back"),
            revision
        );
        // The snapshot holds the stored instant, and the history sends it as
        // the Budapest wall time that the record route sends, as an event's.
        assert_eq!(NoticeRevision::WALL_TIME_FIELDS, [VISIBLE_UNTIL_FIELD]);
        assert_eq!(NoticeRevision::REFERENCES, []);
    }

    #[test]
    fn the_notice_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn notices_are_listed_newest_first() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        // A sort on the id needs no tie-break.
        assert_eq!(
            query.order(),
            [OrderTerm {
                column: "id",
                collation: Collation::Default,
                direction: Direction::Desc,
            }]
        );
    }

    #[test]
    fn the_shown_columns_but_the_priority_and_the_id_are_the_sortable_fields() {
        for (field, collation) in [
            ("message", Collation::Hungarian),
            ("link", Collation::Hungarian),
            ("visible_until", Collation::Default),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}&order=ASC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, collation);
            assert_eq!(query.direction, Direction::Asc);
        }
        for field in [
            "priority",
            "created_at",
            "deleted_at",
            "visibleUntil",
            "Message",
        ] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_list_reads_notices_by_id_searches_them_and_lists_the_trash() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        assert_eq!(
            query.filters[0].value,
            FilterValue::Ids(BTreeSet::from([2, 4]))
        );
        let searched = parse(&LIST, Some("q=zarva")).expect("the search box");
        assert_eq!(searched.filters.len(), 1);
        assert_eq!(searched.filters[0].key.kind.columns(), ["message", "link"]);
        assert!(!query.in_trash() && !searched.in_trash());
        let trashed =
            parse(&LIST, Some("trashed=true&q=zarva&sort=message")).expect("the trash filter");
        assert!(trashed.in_trash());
        assert_eq!(trashed.sort.column, "message");
        for param in ["priority", "message", "visible_until", "deleted"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=x"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    proptest! {
        #[test]
        fn a_link_is_kept_exactly_when_it_has_one_of_the_two_shapes(
            raw in proptest::option::of(any::<String>()),
        ) {
            let outcome = check_link(raw.as_deref());
            match input::optional_text(LINK_FIELD, raw.as_deref(), LINK_MAX_CHARS) {
                Err(error) => prop_assert_eq!(outcome, Err(error)),
                Ok(None) => prop_assert_eq!(outcome, Ok(None)),
                Ok(Some(link)) => {
                    if menu::is_internal_link(&link) || menu::is_external_link(&link) {
                        prop_assert_eq!(outcome, Ok(Some(link)));
                    } else {
                        prop_assert_eq!(
                            outcome,
                            Err(FieldError::new(LINK_FIELD, FieldRule::InvalidLink))
                        );
                    }
                }
            }
        }

        #[test]
        fn a_link_that_starts_with_one_slash_and_has_no_space_is_kept(
            path in "/[a-zA-Z0-9ő_.~?=&#%-][a-zA-Z0-9ő/_.~?=&#%-]{0,40}",
        ) {
            prop_assert_eq!(check_link(Some(&path)), Ok(Some(path.clone())));
        }

        #[test]
        fn an_end_is_stored_exactly_when_budapest_s_clocks_show_it(
            // Any day of the wire's years 0001 to 9999, or one of the days of
            // the 2026 changes, which a draw over the whole range seldom
            // reaches.
            day in prop_oneof![
                1_i32..=3_652_059,
                proptest::sample::select(vec!["2026-03-29", "2026-10-25"]).prop_map(|day| {
                    day.parse::<NaiveDate>().expect(day).num_days_from_ce()
                }),
            ],
            second in 0_u32..86_400,
        ) {
            let typed = NaiveDate::from_num_days_from_ce_opt(day)
                .expect("a day of the years 1 to 9999")
                .and_time(NaiveTime::from_num_seconds_from_midnight_opt(second, 0).expect("a time"));
            let outcome = stored_visible_until(Some(typed));
            match budapest::wall_to_instant(typed) {
                Ok(instant) => {
                    prop_assert_eq!(outcome, Ok(Some(instant)));
                    // The stored end reads back as the time that was typed.
                    prop_assert_eq!(budapest::instant_to_wall(instant), Ok(typed));
                }
                // The spring change skips it: the only refusal of a wall
                // time of these years.
                Err(error) => {
                    prop_assert_eq!(
                        error,
                        budapest::BudapestTimeError::NonexistentWallTime { wall: typed }
                    );
                    prop_assert_eq!(
                        outcome,
                        Err(FieldError::new(VISIBLE_UNTIL_FIELD, FieldRule::InvalidTime))
                    );
                }
            }
        }

        #[test]
        fn a_save_keeps_what_each_field_s_rule_keeps(
            message in any::<String>(),
            link in proptest::option::of("(/[a-z]{0,8}|https://[a-z]{1,8}\\.hu|[a-z /]{0,8})"),
            priority in proptest::option::of(proptest::sample::select(NoticePriority::ALL.to_vec())),
            // Wall times of 1970 to 2099, the spring changes' skipped times
            // among them.
            seconds in proptest::option::of(0_i64..4_102_444_800),
        ) {
            let visible_until = seconds.map(|seconds| {
                DateTime::from_timestamp(seconds, 0).expect("in range").naive_utc()
            });
            let outcome =
                NoticeInput::check(&message, link.as_deref(), priority, visible_until);
            let expected = input::required_text(MESSAGE_FIELD, &message, MESSAGE_MAX_CHARS)
                .and_then(|message| check_link(link.as_deref()).map(|link| (message, link)))
                .and_then(|(message, link)| {
                    priority
                        .map(|priority| (message, link, priority))
                        .ok_or_else(|| FieldError::new(PRIORITY_FIELD, FieldRule::Required))
                })
                .and_then(|(message, link, priority)| {
                    stored_visible_until(visible_until)
                        .map(|visible_until| (message, link, priority, visible_until))
                });
            match (outcome, expected) {
                (Ok(input), Ok((message, link, priority, visible_until))) => {
                    prop_assert_eq!(input.message(), message.as_str());
                    prop_assert_eq!(input.link(), link.as_deref());
                    prop_assert_eq!(input.priority(), priority);
                    prop_assert_eq!(input.visible_until(), visible_until);
                }
                (Err(error), Err(expected)) => prop_assert_eq!(error, expected),
                (outcome, expected) => prop_assert!(
                    false,
                    "check {:?}, the rules {:?}",
                    outcome,
                    expected
                ),
            }
        }

        #[test]
        fn every_sort_of_the_notice_list_ends_on_the_id_descending(
            field in proptest::sample::select(SORTABLE.to_vec()),
            descending in any::<bool>(),
        ) {
            let order = if descending { "DESC" } else { "ASC" };
            let query = parse(&LIST, Some(&format!("sort={field}&order={order}")))
                .expect("accepted");
            let terms = query.order();
            prop_assert_eq!(terms[0].column, field);
            prop_assert_eq!(
                terms[0].direction,
                if descending { Direction::Desc } else { Direction::Asc }
            );
            if field == "id" {
                prop_assert_eq!(terms.len(), 1);
            } else {
                prop_assert_eq!(terms.last(), Some(&TIE_BREAK));
            }
        }

        #[test]
        fn a_sort_on_any_other_field_is_refused(field in "[a-zA-Z_]{1,14}") {
            prop_assume!(!SORTABLE.contains(&field.as_str()));
            prop_assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort)
            );
        }
    }
}
