//! The input rules that every admin write shares (the write contract;
//! parity SHR-09, SHR-13; ADR 0005, ADR 0009 "Column types").
//!
//! An admin create or update reads its request DTO, then hands each field's
//! raw text to the functions here, which give the value to store or say
//! which field broke which rule ([`FieldError`]). The resource's domain
//! module (`super::labels` for labels) names its fields and limits and calls
//! them; the DTO layer turns a [`FieldError`] into the `422` envelope of
//! ADR 0021 §4, with the field and the rule's `params`.
//!
//! The rules, the same for every resource:
//!
//! - **Text is trimmed as the admin trims it** (SHR-09): the code points at
//!   either end that ECMAScript's `String.prototype.trim` removes are never
//!   stored ([`trim`], [`is_trimmed`]). backend1 trimmed every input before
//!   it saved it. The admin checks its fields in TypeScript, where trimming
//!   is that `trim`, as the editor's alt text check already does
//!   (ADR 0013 §2), so the server removes the same code points and the two
//!   never disagree on whether a field is empty. Rust's [`str::trim`]
//!   (Unicode `White_Space`) is not used: it removes U+0085, which the
//!   admin keeps, and keeps U+FEFF, the byte-order mark, which the admin
//!   removes. With it a name pasted with a byte-order mark at an end would
//!   be stored with it, a second label that looks like the first, and the
//!   live-name index, which compares the stored text, would let it in.
//! - **Empty optional text is NULL** (SHR-09): an optional text field that is
//!   absent, empty or only white space is stored as NULL, never as `''`, so
//!   "no value" has one form in the database ([`optional_text`]).
//! - **A field that names another record names a live one** (POS-H11). Only
//!   the database knows which records are live, so the model checks it
//!   (`models::posts` is the first) and refuses with the shared rule
//!   [`FieldRule::UnavailableRecord`].
//! - **A field that names a file of the media library names one by its
//!   path** (ADR 0015 §5, ADR 0019 §5): `super::library_refs` checks the
//!   path's shape and folder ([`FieldRule::InvalidLibraryImage`],
//!   [`FieldRule::InvalidLibraryPdf`], [`FieldRule::OutsideLibraryFolder`]),
//!   and what the file holds where a rule needs it
//!   ([`FieldRule::MissingLibraryFile`], [`FieldRule::NotPdf`]), from the
//!   first bytes that the model reads.
//! - **Every column limit is checked here first** (SHR-13): a value that the
//!   database would refuse is refused with a field error before any
//!   statement runs, so the editor sees a message at the input and never a
//!   server error. The length limits of ADR 0009 live in domain validation,
//!   not in the schema, and are counted in characters (Unicode scalar
//!   values), as PostgreSQL's `length()` counts them; a colour is checked
//!   against the `#rrggbb` form of its CHECK ([`is_color`]); a calendar day
//!   must have a Budapest midnight that can be stored ([`stored_day`]); an
//!   event's Europe/Budapest wall time must name an instant that the clocks
//!   show, in whole seconds ([`stored_wall_time`]); a whole number must lie
//!   in the range of its column's CHECK ([`whole_number`]); and
//!   the one character a PostgreSQL `text` value cannot hold, U+0000, is
//!   refused in every text field, where the database would fail the whole
//!   statement ([`NUL`]).
//!
//! Each function checks one field and returns the first rule it breaks, in a
//! fixed order (required, then the characters, then the length), so the same
//! input always gets the same answer. A resource checks its fields in the
//! order its form shows them and stops at the first refusal: the envelope of
//! ADR 0021 §4 names one field.

use std::fmt;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};

use super::{
    budapest::{self, CHRONO_TZ_LAST_CHANGE_YEAR},
    date_text,
};

/// The one character that a PostgreSQL `text` value cannot hold: a value
/// with it fails the whole statement ("invalid byte sequence for encoding
/// UTF8: 0x00"), so every text field refuses it before the write.
pub const NUL: char = '\0';

/// A rule that a field of an admin write broke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FieldRule {
    /// The field is required, but it is empty or only white space once
    /// trimmed.
    Required,
    /// The trimmed text is longer than `max` characters.
    TooLong {
        /// The most characters the field takes.
        max: usize,
    },
    /// The trimmed text is shorter than `min` characters, though not empty
    /// (an empty one is [`FieldRule::Required`]).
    TooShort {
        /// The fewest characters the field takes.
        min: usize,
    },
    /// The text holds [`NUL`], which the database cannot store.
    InvalidCharacter,
    /// The colour is not `#rrggbb` ([`is_color`]).
    InvalidColor,
    /// The calendar day has no Budapest midnight that can be stored
    /// ([`stored_day`]).
    InvalidDay {
        /// The last year whose days can be stored.
        max_year: i32,
    },
    /// The Europe/Budapest wall time has no instant that can be stored
    /// ([`stored_wall_time`]).
    InvalidTime,
    /// The text is no e-mail address that the sign-in screen takes
    /// ([`is_email`]).
    InvalidEmail,
    /// The image is neither the record's own nor one of its revisions'. Only
    /// the model can tell (`models::owned_files::kept_image`).
    UnknownImage,
    /// The field names a record that does not exist or is in the trash.
    UnavailableRecord,
    /// The whole number is below `min` or above `max` ([`whole_number`]).
    OutOfRange {
        /// The least value the field takes.
        min: i64,
        /// The greatest value the field takes.
        max: i64,
    },
    /// The link is neither a path of the public site nor an absolute `http`
    /// or `https` address: the two shapes of a link that the site follows
    /// (`super::menu::is_internal_link`, `super::menu::is_external_link`).
    /// A partner banner's link is the first to take either (ADR 0019 §5).
    InvalidLink,
    /// The text is no path of an image of the media library: `uploads/`,
    /// then the folders and the file name, whose extension is an image's
    /// (`super::library_refs::library_image`). A Diáktoll issue's cover is
    /// the first such field (ADR 0019 §5); a partner banner's image takes the
    /// same rule.
    InvalidLibraryImage,
    /// The text is no path of a PDF file of the media library: `uploads/`,
    /// then the folders and a file name that ends in `.pdf`
    /// (`super::library_refs::library_pdf`). A Diáktoll issue's PDF is the
    /// first such field (ADR 0019 §5).
    InvalidLibraryPdf,
    /// The path of the media library is not in the folder that the field
    /// takes its files from, `folder` or one below it: a Diáktoll issue's PDF
    /// comes from `uploads/diaktoll` (ADR 0019 §5).
    OutsideLibraryFolder {
        /// The folder's path below `media.root`, such as `uploads/diaktoll`.
        folder: &'static str,
    },
    /// The media library has no regular file at the path, or reaches it
    /// only through a symbolic link. Only the model can tell
    /// (`models::media_library::file_head`).
    MissingLibraryFile,
    /// The file's content is not a PDF, whatever its name says: it does not
    /// start with `%PDF-` (`super::library_types::DocumentExtension::starts`).
    NotPdf,
}

impl fmt::Display for FieldRule {
    /// The rule as the end of an English sentence that starts with the
    /// field's name, for the envelope's `description`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Required => {
                formatter.write_str("is required, but it is empty or only white space")
            }
            Self::TooLong { max } => {
                write!(formatter, "is longer than {max} characters once trimmed")
            }
            Self::TooShort { min } => {
                write!(formatter, "is shorter than {min} characters once trimmed")
            }
            Self::InvalidCharacter => {
                formatter.write_str("holds the character U+0000, which cannot be stored")
            }
            Self::InvalidColor => formatter.write_str("is not a colour of the form #rrggbb"),
            Self::InvalidDay { max_year } => write!(
                formatter,
                "is a day that cannot be stored: one after {max_year}, or one of the few before \
                 1984 without a Budapest midnight"
            ),
            Self::InvalidTime => formatter.write_str(
                "is a Europe/Budapest wall time that cannot be stored: one that the clocks skip \
                 when summer time starts, or one that is not a whole second",
            ),
            Self::InvalidEmail => formatter.write_str("is not an e-mail address"),
            Self::UnknownImage => formatter
                .write_str("is not the address of an image that the record has or once had"),
            Self::UnavailableRecord => {
                formatter.write_str("names a record that does not exist or is in the trash")
            }
            Self::OutOfRange { min, max } => {
                write!(formatter, "is not a whole number from {min} to {max}")
            }
            Self::InvalidLink => formatter.write_str(
                "is neither a path of the public site that starts with a single / nor an \
                 absolute http:// or https:// address, without white space",
            ),
            Self::InvalidLibraryImage => formatter.write_str(
                "is not the path of an image of the media library, uploads/ followed by its \
                 folders and its name",
            ),
            Self::InvalidLibraryPdf => formatter.write_str(
                "is not the path of a PDF file of the media library, uploads/ followed by its \
                 folders and a name that ends in .pdf",
            ),
            Self::OutsideLibraryFolder { folder } => {
                write!(
                    formatter,
                    "is not a file of the media library's {folder} folder"
                )
            }
            Self::MissingLibraryFile => formatter.write_str(
                "names no file of the media library: none is there, or only a symbolic link",
            ),
            Self::NotPdf => formatter.write_str("names a file whose content is not a PDF"),
        }
    }
}

/// A field of an admin write that its validation refused: which field, and
/// which rule it broke.
///
/// `field` is the field's name as the request DTO spells it, because the
/// envelope's `field` is that spelling (ADR 0021 §4): the resource's domain
/// module names it once (`super::labels::NAME_FIELD`), and the DTO's tests
/// check that the DTO reads a member of that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("{field} {rule}")]
pub struct FieldError {
    /// The refused field, as the request DTO spells it.
    pub field: &'static str,
    /// The rule it broke.
    pub rule: FieldRule,
}

impl FieldError {
    /// The refusal of `field` for `rule`.
    ///
    /// - `field`: the field, as the request DTO spells it.
    /// - `rule`: the rule it broke.
    #[must_use]
    pub const fn new(field: &'static str, rule: FieldRule) -> Self {
        Self { field, rule }
    }
}

/// Whether ECMAScript's `String.prototype.trim` removes `c`: its
/// `WhiteSpace` and `LineTerminator` code points (ECMA-262, "White Space"
/// and "Line Terminators"; the `Zs` category as of Unicode 16).
///
/// The admin trims in TypeScript, where trimming is that `trim`: the
/// editor's alt text check (ADR 0013 §2) and the fields of its forms. So
/// the server trims the same code points, in every admin write ([`trim`])
/// and in the rich-text validator's alt text check
/// (`super::rich_text::validate::is_blank`). Rust's `char::is_whitespace`
/// differs by two: U+0085, which it trims and `trim` does not, and U+FEFF,
/// the other way round. With Rust's set, a value the admin accepted could
/// be refused here, or one it blocked accepted.
///
/// - `c`: the character.
#[must_use]
pub const fn is_trimmed(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

/// `text` without the code points at either end that ECMAScript's
/// `String.prototype.trim` removes ([`is_trimmed`]): the trim of every
/// admin input, as the admin trims it.
///
/// - `text`: the text to trim.
#[must_use]
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_trimmed)
}

/// The length of `text` in characters (Unicode scalar values): the unit of
/// every length limit, the one PostgreSQL's `length()` counts in a UTF-8
/// database.
///
/// - `text`: the text to measure.
///
/// The admin counts in the same unit for its own hints; JavaScript's
/// `String.length` counts UTF-16 code units, which differ for characters
/// outside the Basic Multilingual Plane (an emoji is one character here and
/// two code units there), so the server's count is the one that decides.
#[must_use]
pub fn char_count(text: &str) -> usize {
    text.chars().count()
}

/// Whether `text` is a colour `#rrggbb`: a `#` and six hexadecimal digits,
/// upper- or lower-case, and nothing else.
///
/// - `text`: the text to check, already trimmed.
///
/// It is the CHECK `color ~ '^#[0-9A-Fa-f]{6}$'` of ADR 0009 ("Column
/// types"), which every legacy colour meets, so a value it accepts is never
/// refused by the database. A digit outside ASCII (`#１２３４５６`, with
/// full-width digits) is refused, as the CHECK's bracket expression refuses
/// it.
#[must_use]
pub fn is_color(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Whether `text` is an e-mail address as HTML defines a valid one: ASCII
/// letters, digits and some punctuation before one `@`, and after it one or
/// more labels of 1 to 63 ASCII letters, digits and inner hyphens, with a dot
/// between two of them.
///
/// - `text`: the text to check, already trimmed.
///
/// It is the rule of `<input type="email">`, which the sign-in screen uses.
/// Chromium turns an accented domain typed there into its `xn--` form, so an
/// account with another kind of address could not sign in with it.
#[must_use]
pub fn is_email(text: &str) -> bool {
    let is_local =
        |byte: u8| byte.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&byte);
    let is_label = |label: &str| {
        (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    text.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty() && local.bytes().all(is_local) && domain.split('.').all(is_label)
    })
}

/// The value of a required text field: `raw`, trimmed ([`trim`]).
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `raw`: the text as the request sent it.
/// - `max`: the most characters the field takes once trimmed
///   ([`char_count`]).
///
/// # Errors
///
/// A [`FieldError`] on `field`, for the first rule `raw` breaks:
/// [`FieldRule::Required`] when it is empty or only white space,
/// [`FieldRule::InvalidCharacter`] when it holds [`NUL`], and
/// [`FieldRule::TooLong`] when it is longer than `max` characters.
pub fn required_text(field: &'static str, raw: &str, max: usize) -> Result<String, FieldError> {
    let text = trim(raw);
    if text.is_empty() {
        return Err(FieldError::new(field, FieldRule::Required));
    }
    check_text(field, text, max)?;
    Ok(text.to_owned())
}

/// The value of a required text field with a least length: `raw`, trimmed
/// ([`trim`]), of `min` to `max` characters ([`char_count`]).
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `raw`: the text as the request sent it.
/// - `min`: the fewest characters the field takes once trimmed, from 1; a
///   page's title takes 2, as backend1's rule did (ADR 0018 §2.1).
/// - `max`: the most characters the field takes once trimmed, not below
///   `min`.
///
/// The rules come in [`required_text`]'s order, and the least length last:
/// a text that is too short is never also too long.
///
/// # Errors
///
/// The [`FieldError`] of [`required_text`], and [`FieldRule::TooShort`] when
/// the trimmed text has fewer than `min` characters.
pub fn required_text_between(
    field: &'static str,
    raw: &str,
    min: usize,
    max: usize,
) -> Result<String, FieldError> {
    let text = required_text(field, raw, max)?;
    if char_count(&text) < min {
        return Err(FieldError::new(field, FieldRule::TooShort { min }));
    }
    Ok(text)
}

/// The value of an optional text field: `raw`, trimmed ([`trim`]), or
/// `None` (stored as NULL) when it is absent, empty or only white space
/// (SHR-09).
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `raw`: the text as the request sent it, or `None` when the request
///   sent `null` or left the member out.
/// - `max`: the most characters the field takes once trimmed.
///
/// It never returns `Some("")`: an empty text and NULL would otherwise be
/// two forms of "no value" that every reader would have to treat alike.
///
/// # Errors
///
/// A [`FieldError`] on `field`, for the first rule a non-empty `raw`
/// breaks: [`FieldRule::InvalidCharacter`] when it holds [`NUL`], and
/// [`FieldRule::TooLong`] when it is longer than `max` characters.
pub fn optional_text(
    field: &'static str,
    raw: Option<&str>,
    max: usize,
) -> Result<Option<String>, FieldError> {
    let Some(text) = raw.map(trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    check_text(field, text, max)?;
    Ok(Some(text.to_owned()))
}

/// The value of a required colour field: `raw`, trimmed ([`trim`]), kept
/// as written (upper- or lower-case digits alike, as the legacy colours
/// are).
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `raw`: the text as the request sent it.
///
/// # Errors
///
/// A [`FieldError`] on `field`: [`FieldRule::Required`] when `raw` is
/// empty or only white space, and [`FieldRule::InvalidColor`] when the
/// trimmed text is not `#rrggbb` ([`is_color`]).
pub fn color(field: &'static str, raw: &str) -> Result<String, FieldError> {
    let text = trim(raw);
    if text.is_empty() {
        return Err(FieldError::new(field, FieldRule::Required));
    }
    if !is_color(text) {
        return Err(FieldError::new(field, FieldRule::InvalidColor));
    }
    Ok(text.to_owned())
}

/// The value of a calendar-day field: the Europe/Budapest midnight of `day`,
/// the instant that the column stores (ADR 0010 point 2).
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `day`: the day as the request sent it.
///
/// # Errors
///
/// A [`FieldError`] on `field` with [`FieldRule::InvalidDay`] for a day that
/// [`budapest::date_to_stored_midnight`] refuses: one after
/// [`CHRONO_TZ_LAST_CHANGE_YEAR`] (ADR 0041 §2), or one of the few days
/// before 1984 on which the clocks skipped 00:00. One rule for both: an
/// editor meets either only through a mistyped year, and fixes it the same
/// way.
pub fn stored_day(field: &'static str, day: NaiveDate) -> Result<DateTime<Utc>, FieldError> {
    budapest::date_to_stored_midnight(day).map_err(|_| {
        FieldError::new(
            field,
            FieldRule::InvalidDay {
                max_year: CHRONO_TZ_LAST_CHANGE_YEAR,
            },
        )
    })
}

/// The value of a Europe/Budapest wall-time field, such as an event's start:
/// the instant that the column stores (ADR 0010 points 1 and 6).
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `wall`: the wall time as the request sent it, the
///   `dtos::shared::EventWallTime::wall` of the field.
///
/// A wall time that the autumn change repeats takes the earlier instant,
/// summer time (`+02:00`), as [`budapest::wall_to_instant`] converts it, so
/// the stored instant shows the same wall time again.
///
/// The instant has whole seconds, the rule of the stored event times that no
/// CHECK of the schema holds (ADR 0009 lists the constraints, and none of
/// them looks at a fraction): every reader sends them back as a wall time
/// without one (`EventWallTime::from_instant`), which refuses a stored
/// fraction instead of rounding it. The wire's form never carries a fraction,
/// a leap second or a year outside 0001 to 9999, so the check here only
/// keeps a caller that builds the wall time itself to the same rule.
///
/// # Errors
///
/// A [`FieldError`] on `field` with [`FieldRule::InvalidTime`] for a wall
/// time that the spring change skips (such as 02:00 to 02:59 on the last
/// Sunday of March), the one refusal that an editor can meet, and for a wall
/// time that [`date_text::check_wall_time`] refuses: a fraction of a second,
/// a leap second, or a year outside 0001 to 9999. One rule for all, as
/// [`stored_day`] has one for its two cases: none of them names a time that
/// can be stored.
pub fn stored_wall_time(
    field: &'static str,
    wall: NaiveDateTime,
) -> Result<DateTime<Utc>, FieldError> {
    date_text::check_wall_time(wall)
        .ok()
        .and_then(|wall| budapest::wall_to_instant(wall).ok())
        .ok_or(FieldError::new(field, FieldRule::InvalidTime))
}

/// The value of a required e-mail address field: `raw`, trimmed ([`trim`]),
/// with its letters' case as written.
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `raw`: the text as the request sent it.
/// - `max`: the most characters the field takes once trimmed.
///
/// # Errors
///
/// The [`FieldError`] of [`required_text`], and [`FieldRule::InvalidEmail`]
/// when the trimmed text is no address ([`is_email`]).
pub fn email(field: &'static str, raw: &str, max: usize) -> Result<String, FieldError> {
    let text = required_text(field, raw, max)?;
    if !is_email(&text) {
        return Err(FieldError::new(field, FieldRule::InvalidEmail));
    }
    Ok(text)
}

/// Checks a whole number field against its range.
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `value`: the number as the request sent it. A JSON number that is no
///   whole number, or that no `i64` holds, never gets here: the request DTO
///   refuses it whole (`invalid_body`).
/// - `min`, `max`: the least and the greatest value the field takes, both
///   included; the table's CHECK allows the same range (ADR 0009).
///
/// # Errors
///
/// [`FieldRule::OutOfRange`] with `min` and `max` for a value outside them.
pub fn whole_number(
    field: &'static str,
    value: i64,
    min: i64,
    max: i64,
) -> Result<i64, FieldError> {
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(FieldError::new(field, FieldRule::OutOfRange { min, max }))
    }
}

/// The value of an optional e-mail address field: `raw`, trimmed
/// ([`trim`]), with its letters' case as written, or `None` (stored as NULL)
/// when it is absent, empty or only white space (SHR-09).
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `raw`: the text as the request sent it, or `None` when the request
///   sent `null` or left the member out.
/// - `max`: the most characters the field takes once trimmed.
///
/// The address rule is [`email`]'s ([`is_email`]), so an address that one
/// form takes, another takes too.
///
/// # Errors
///
/// The [`FieldError`] of [`optional_text`], and [`FieldRule::InvalidEmail`]
/// when the trimmed text is no address ([`is_email`]).
pub fn optional_email(
    field: &'static str,
    raw: Option<&str>,
    max: usize,
) -> Result<Option<String>, FieldError> {
    let text = optional_text(field, raw, max)?;
    if text.as_deref().is_some_and(|text| !is_email(text)) {
        return Err(FieldError::new(field, FieldRule::InvalidEmail));
    }
    Ok(text)
}

/// The checks that every non-empty, trimmed text gets: no [`NUL`], and at
/// most `max` characters.
fn check_text(field: &'static str, text: &str, max: usize) -> Result<(), FieldError> {
    if text.contains(NUL) {
        return Err(FieldError::new(field, FieldRule::InvalidCharacter));
    }
    if char_count(text) > max {
        return Err(FieldError::new(field, FieldRule::TooLong { max }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::Timelike;
    use proptest::prelude::*;

    use super::*;

    /// A field name for the tests.
    const FIELD: &str = "title";

    fn refused(rule: FieldRule) -> FieldError {
        FieldError::new(FIELD, rule)
    }

    #[test]
    fn a_required_text_is_trimmed_and_otherwise_kept_as_written() {
        assert_eq!(
            required_text(FIELD, "  Ünnepség a tornateremben \t\n", 64),
            Ok("Ünnepség a tornateremben".to_owned())
        );
        // Inner white space, line breaks included, stays: only the ends go.
        assert_eq!(
            required_text(FIELD, "egy\n\nkettő  három", 64),
            Ok("egy\n\nkettő  három".to_owned())
        );
        // A no-break space is trimmed too, as `String.prototype.trim` trims
        // it.
        assert_eq!(
            required_text(FIELD, "\u{a0}Hírek\u{a0}", 64),
            Ok("Hírek".to_owned())
        );
    }

    #[test]
    fn the_trimmed_characters_are_ecmascripts() {
        for c in [
            '\t', '\n', '\u{b}', '\u{c}', '\r', ' ', '\u{a0}', '\u{1680}', '\u{2000}', '\u{200a}',
            '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}', '\u{feff}',
        ] {
            assert!(is_trimmed(c), "{c:?}");
        }
        for c in ['\u{85}', '\u{200b}', '\u{180e}', 'a', '\0'] {
            assert!(!is_trimmed(c), "{c:?}");
        }
        assert_eq!(trim("\u{feff} Hírek \u{3000}\n"), "Hírek");
        assert_eq!(trim("\u{85}Hírek\u{85}"), "\u{85}Hírek\u{85}");
        assert_eq!(trim(" \u{feff} "), "");
        assert_eq!(trim(""), "");
    }

    #[test]
    fn every_rule_trims_as_the_admin_trims() {
        // A byte-order mark pasted at either end is trimmed, so the stored
        // name is the one the live-name index compares with the others.
        assert_eq!(
            required_text(FIELD, "\u{feff}Hírek\u{feff}", 64),
            Ok("Hírek".to_owned())
        );
        // Only a byte-order mark is empty, as the admin sees it.
        assert_eq!(
            required_text(FIELD, "\u{feff}", 64),
            Err(refused(FieldRule::Required))
        );
        assert_eq!(optional_text(FIELD, Some(" \u{feff}"), 64), Ok(None));
        assert_eq!(color(FIELD, "\u{feff}#1E88E5"), Ok("#1E88E5".to_owned()));
        assert_eq!(color(FIELD, "\u{feff}"), Err(refused(FieldRule::Required)));
        // `String.prototype.trim` keeps U+0085 (NEXT LINE), so it stays,
        // and a field of only that character is not empty, in the admin
        // and here alike.
        assert_eq!(
            required_text(FIELD, "\u{85}Hírek", 64),
            Ok("\u{85}Hírek".to_owned())
        );
        assert_eq!(required_text(FIELD, "\u{85}", 64), Ok("\u{85}".to_owned()));
        assert_eq!(
            optional_text(FIELD, Some("\u{85}"), 64),
            Ok(Some("\u{85}".to_owned()))
        );
        assert_eq!(
            color(FIELD, "#1E88E5\u{85}"),
            Err(refused(FieldRule::InvalidColor))
        );
    }

    #[test]
    fn an_empty_required_text_is_refused_as_required() {
        for raw in [
            "",
            " ",
            "\t\r\n",
            "\u{a0}\u{2003}\u{3000}",
            "\u{feff}\u{2028}",
        ] {
            assert_eq!(
                required_text(FIELD, raw, 64),
                Err(refused(FieldRule::Required)),
                "{raw:?}"
            );
        }
    }

    #[test]
    fn the_length_limit_counts_characters_after_trimming() {
        let at_limit = "ő".repeat(64);
        // 128 bytes, 64 characters: accepted.
        assert_eq!(required_text(FIELD, &at_limit, 64), Ok(at_limit.clone()));
        // White space around it does not count.
        assert_eq!(
            required_text(FIELD, &format!("  {at_limit}  "), 64),
            Ok(at_limit.clone())
        );
        assert_eq!(
            required_text(FIELD, &format!("{at_limit}ő"), 64),
            Err(refused(FieldRule::TooLong { max: 64 }))
        );
        // An emoji is one character, as PostgreSQL's `length()` counts it.
        assert_eq!(char_count("🙂"), 1);
        assert_eq!(char_count("ő"), 1);
        assert_eq!(char_count(""), 0);
    }

    #[test]
    fn a_least_length_counts_characters_after_trimming_and_comes_last() {
        // Two two-byte letters inside white space are two characters.
        assert_eq!(
            required_text_between(FIELD, " Ős\n", 2, 255),
            Ok("Ős".to_owned())
        );
        assert_eq!(
            required_text_between(FIELD, "🙂🙂", 2, 255),
            Ok("🙂🙂".to_owned())
        );
        for short in ["Ő", " a ", "\u{feff}x\u{a0}", "🙂"] {
            assert_eq!(
                required_text_between(FIELD, short, 2, 255),
                Err(refused(FieldRule::TooShort { min: 2 })),
                "{short:?}"
            );
        }
        // An empty text is required, not short; a NUL and the most
        // characters come first, as for every required text.
        assert_eq!(
            required_text_between(FIELD, "  ", 2, 255),
            Err(refused(FieldRule::Required))
        );
        assert_eq!(
            required_text_between(FIELD, "\0", 2, 255),
            Err(refused(FieldRule::InvalidCharacter))
        );
        assert_eq!(
            required_text_between(FIELD, "abc", 2, 2),
            Err(refused(FieldRule::TooLong { max: 2 }))
        );
    }

    #[test]
    fn a_nul_character_is_refused_before_the_length() {
        assert_eq!(
            required_text(FIELD, "Hír\0ek", 64),
            Err(refused(FieldRule::InvalidCharacter))
        );
        // A NUL is not white space, so it is never trimmed away.
        assert_eq!(
            required_text(FIELD, "\0", 64),
            Err(refused(FieldRule::InvalidCharacter))
        );
        assert_eq!(
            required_text(FIELD, &format!("{}\0", "a".repeat(80)), 64),
            Err(refused(FieldRule::InvalidCharacter))
        );
        assert_eq!(
            optional_text(FIELD, Some(" \0 "), 64),
            Err(refused(FieldRule::InvalidCharacter))
        );
    }

    #[test]
    fn an_empty_optional_text_is_none() {
        // SHR-09: absent, empty and white space only are all NULL.
        for raw in [None, Some(""), Some("   "), Some("\n\t"), Some("\u{a0}")] {
            assert_eq!(optional_text(FIELD, raw, 10), Ok(None), "{raw:?}");
        }
        assert_eq!(
            optional_text(FIELD, Some("  Leírás  "), 10),
            Ok(Some("Leírás".to_owned()))
        );
        assert_eq!(
            optional_text(FIELD, Some("tizenegy betű"), 10),
            Err(refused(FieldRule::TooLong { max: 10 }))
        );
    }

    #[test]
    fn a_colour_is_hash_and_six_hex_digits_in_either_case() {
        for raw in ["#1E88E5", "#1e88e5", "#aBcDeF", "#000000", " #FFFFFF\n"] {
            assert_eq!(color(FIELD, raw), Ok(trim(raw).to_owned()), "{raw:?}");
        }
        for raw in [
            "1E88E5",
            "#1E88E",
            "#1E88E55",
            "#1E88G5",
            "##1E88E5",
            "#1E 88E5",
            "rgb(0,0,0)",
            "#１２３４５６",
            "#ő1234",
        ] {
            assert_eq!(
                color(FIELD, raw),
                Err(refused(FieldRule::InvalidColor)),
                "{raw:?}"
            );
            assert!(!is_color(trim(raw)), "{raw:?}");
        }
        for raw in ["", "  "] {
            assert_eq!(color(FIELD, raw), Err(refused(FieldRule::Required)));
        }
    }

    #[test]
    fn a_day_is_stored_as_its_budapest_midnight() {
        let day = |text: &str| text.parse::<NaiveDate>().expect(text);
        // Summer time, winter time, and the last day that can be stored.
        for (text, midnight) in [
            ("2026-10-24", "2026-10-23T22:00:00Z"),
            ("2026-12-01", "2026-11-30T23:00:00Z"),
            ("2099-12-31", "2099-12-30T23:00:00Z"),
        ] {
            assert_eq!(
                stored_day(FIELD, day(text)),
                Ok(midnight.parse().expect(midnight)),
                "{text}"
            );
        }
        // After chrono-tz's table, in summer and in winter, and a day whose
        // midnight the clocks skipped.
        for text in ["2100-01-01", "2100-07-01", "9999-12-31", "1981-03-29"] {
            assert_eq!(
                stored_day(FIELD, day(text)),
                Err(refused(FieldRule::InvalidDay { max_year: 2099 })),
                "{text}"
            );
        }
    }

    /// A wall time of the tests, written `YYYY-MM-DD HH:MM:SS`.
    fn wall(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect(text)
    }

    #[test]
    fn a_wall_time_is_stored_as_its_budapest_instant() {
        for (text, instant) in [
            // Summer time and winter time.
            ("2026-07-01 08:00:00", "2026-07-01T06:00:00Z"),
            ("2026-12-01 08:00:00", "2026-12-01T07:00:00Z"),
            // The last second before the spring change and the first after.
            ("2026-03-29 01:59:59", "2026-03-29T00:59:59Z"),
            ("2026-03-29 03:00:00", "2026-03-29T01:00:00Z"),
            // The repeated autumn hour takes its first instant, summer time.
            ("2026-10-25 02:00:00", "2026-10-25T00:00:00Z"),
            ("2026-10-25 02:30:00", "2026-10-25T00:30:00Z"),
            ("2026-10-25 02:59:59", "2026-10-25T00:59:59Z"),
            ("2026-10-25 03:00:00", "2026-10-25T02:00:00Z"),
            // A whole-day event's end at the year's boundary, and the form's
            // last second.
            ("2026-12-31 23:59:00", "2026-12-31T22:59:00Z"),
            ("9999-12-31 23:59:59", "9999-12-31T22:59:59Z"),
        ] {
            assert_eq!(
                stored_wall_time(FIELD, wall(text)),
                Ok(instant.parse().expect(instant)),
                "{text}"
            );
        }
    }

    #[test]
    fn a_wall_time_that_the_clocks_skip_or_that_has_no_whole_second_is_refused() {
        let invalid = Err(refused(FieldRule::InvalidTime));
        // The spring change, its first and its last second.
        for text in [
            "2026-03-29 02:00:00",
            "2026-03-29 02:30:00",
            "2026-03-29 02:59:59",
            "2027-03-28 02:15:00",
        ] {
            assert_eq!(stored_wall_time(FIELD, wall(text)), invalid, "{text}");
        }
        // What the wire's form never carries: a fraction, a leap second and
        // a year that the form cannot write.
        let noon = wall("2026-09-01 12:00:00");
        let fraction = noon.with_nanosecond(1).expect("a fraction");
        let leap = noon.with_nanosecond(1_000_000_000).expect("a leap second");
        let year_zero = wall("0001-01-01 00:00:00") - chrono::Duration::seconds(1);
        let year_ten_thousand = wall("9999-12-31 23:59:59") + chrono::Duration::seconds(1);
        for refused_wall in [fraction, leap, year_zero, year_ten_thousand] {
            assert_eq!(
                stored_wall_time(FIELD, refused_wall),
                invalid,
                "{refused_wall}"
            );
        }
    }

    #[test]
    fn a_field_error_describes_its_field_and_rule() {
        assert_eq!(
            FieldError::new("name", FieldRule::TooLong { max: 64 }).to_string(),
            "name is longer than 64 characters once trimmed"
        );
        assert_eq!(
            FieldError::new("name", FieldRule::Required).to_string(),
            "name is required, but it is empty or only white space"
        );
        assert_eq!(
            FieldError::new("title", FieldRule::TooShort { min: 2 }).to_string(),
            "title is shorter than 2 characters once trimmed"
        );
        assert_eq!(
            FieldError::new("color", FieldRule::InvalidColor).to_string(),
            "color is not a colour of the form #rrggbb"
        );
        assert_eq!(
            FieldError::new("image", FieldRule::UnknownImage).to_string(),
            "image is not the address of an image that the record has or once had"
        );
        assert_eq!(
            FieldError::new("name", FieldRule::InvalidCharacter).to_string(),
            "name holds the character U+0000, which cannot be stored"
        );
        assert_eq!(
            FieldError::new("date", FieldRule::InvalidDay { max_year: 2099 }).to_string(),
            "date is a day that cannot be stored: one after 2099, or one of the few before 1984 \
             without a Budapest midnight"
        );
        assert_eq!(
            FieldError::new("email", FieldRule::InvalidEmail).to_string(),
            "email is not an e-mail address"
        );
        assert_eq!(
            FieldError::new("author_id", FieldRule::UnavailableRecord).to_string(),
            "author_id names a record that does not exist or is in the trash"
        );
        assert_eq!(
            FieldError::new("cover_image", FieldRule::InvalidLibraryImage).to_string(),
            "cover_image is not the path of an image of the media library, uploads/ followed by \
             its folders and its name"
        );
        assert_eq!(
            FieldError::new("pdf", FieldRule::InvalidLibraryPdf).to_string(),
            "pdf is not the path of a PDF file of the media library, uploads/ followed by its \
             folders and a name that ends in .pdf"
        );
        assert_eq!(
            FieldError::new(
                "pdf",
                FieldRule::OutsideLibraryFolder {
                    folder: "uploads/diaktoll"
                }
            )
            .to_string(),
            "pdf is not a file of the media library's uploads/diaktoll folder"
        );
        assert_eq!(
            FieldError::new("pdf", FieldRule::MissingLibraryFile).to_string(),
            "pdf names no file of the media library: none is there, or only a symbolic link"
        );
        assert_eq!(
            FieldError::new("pdf", FieldRule::NotPdf).to_string(),
            "pdf names a file whose content is not a PDF"
        );
        assert_eq!(
            FieldError::new("starts_at", FieldRule::InvalidTime).to_string(),
            "starts_at is a Europe/Budapest wall time that cannot be stored: one that the clocks \
             skip when summer time starts, or one that is not a whole second"
        );
        assert_eq!(
            FieldError::new("height", FieldRule::OutOfRange { min: 1, max: 1000 }).to_string(),
            "height is not a whole number from 1 to 1000"
        );
        assert_eq!(
            FieldError::new("link", FieldRule::InvalidLink).to_string(),
            "link is neither a path of the public site that starts with a single / nor an \
             absolute http:// or https:// address, without white space"
        );
        assert_eq!(
            FieldError::new("image", FieldRule::InvalidLibraryImage).to_string(),
            "image is not the path of an image of the media library, uploads/ followed by its \
             folders and its name"
        );
    }

    #[test]
    fn a_whole_number_is_kept_within_its_range_both_ends_included() {
        for value in [1, 2, 999, 1000] {
            assert_eq!(whole_number(FIELD, value, 1, 1000), Ok(value), "{value}");
        }
        for value in [i64::MIN, -1, 0, 1001, i64::MAX] {
            assert_eq!(
                whole_number(FIELD, value, 1, 1000),
                Err(FieldError::new(
                    FIELD,
                    FieldRule::OutOfRange { min: 1, max: 1000 }
                )),
                "{value}"
            );
        }
    }

    #[test]
    fn an_email_address_is_what_the_sign_in_input_takes() {
        let longest_label = "a".repeat(63);
        for address in [
            "szerkeszto@example.test",
            "Anna.Proba+admin@mail.example.test",
            "a@b",
            "o'neil_{x}@a-b.example",
            &format!("a@{longest_label}.test"),
        ] {
            assert!(is_email(address), "{address}");
            let padded = format!("\u{feff} {address}\n");
            assert_eq!(email(FIELD, &padded, 254), Ok(address.to_owned()));
        }
        for text in [
            "szerkeszto",
            "@example.test",
            "a@",
            "a@b@c",
            "a b@example.test",
            "a@example..test",
            "a@.test",
            "a@example.test.",
            "a@-example.test",
            "a@example-.test",
            "a@exa_mple.test",
            "ő@example.test",
            "a@példa.test",
            "a\u{200b}@example.test",
            "Anna <a@example.test>",
            &format!("a@{longest_label}a.test"),
        ] {
            assert!(!is_email(text), "{text}");
            assert_eq!(
                email(FIELD, text, 254),
                Err(refused(FieldRule::InvalidEmail)),
                "{text}"
            );
        }
        assert_eq!(email(FIELD, " ", 254), Err(refused(FieldRule::Required)));
        assert_eq!(
            email(FIELD, "a@b\0", 254),
            Err(refused(FieldRule::InvalidCharacter))
        );
        assert_eq!(
            email(FIELD, "ab@example.test", 14),
            Err(refused(FieldRule::TooLong { max: 14 }))
        );
    }

    #[test]
    fn an_optional_email_address_is_none_when_empty_and_else_an_address() {
        for raw in [None, Some(""), Some(" \u{feff}\n")] {
            assert_eq!(optional_email(FIELD, raw, 254), Ok(None), "{raw:?}");
        }
        assert_eq!(
            optional_email(FIELD, Some(" Iroda@Example.test "), 254),
            Ok(Some("Iroda@Example.test".to_owned()))
        );
        assert_eq!(
            optional_email(FIELD, Some("iroda"), 254),
            Err(refused(FieldRule::InvalidEmail))
        );
        // The shared rules come first: the character, then the length.
        assert_eq!(
            optional_email(FIELD, Some("iroda\0"), 254),
            Err(refused(FieldRule::InvalidCharacter))
        );
        assert_eq!(
            optional_email(FIELD, Some("ab@example.test"), 14),
            Err(refused(FieldRule::TooLong { max: 14 }))
        );
    }

    /// The colour rule written out character by character, as the CHECK's
    /// regular expression reads, to compare [`is_color`] with.
    fn matches_color_check(text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        chars.len() == 7 && chars[0] == '#' && chars[1..].iter().all(char::is_ascii_hexdigit)
    }

    proptest! {
        #[test]
        fn a_required_text_is_the_trimmed_input_within_the_limit(
            raw in any::<String>(),
            max in 1usize..80,
        ) {
            let trimmed = trim(&raw);
            match required_text(FIELD, &raw, max) {
                Ok(text) => {
                    prop_assert_eq!(text.as_str(), trimmed);
                    prop_assert!(!text.is_empty());
                    prop_assert!(!text.contains(NUL));
                    prop_assert!(char_count(&text) <= max);
                    // Checking the stored value again changes nothing.
                    prop_assert_eq!(required_text(FIELD, &text, max), Ok(text.clone()));
                }
                Err(error) => {
                    prop_assert_eq!(error.field, FIELD);
                    let expected = if trimmed.is_empty() {
                        FieldRule::Required
                    } else if trimmed.contains(NUL) {
                        FieldRule::InvalidCharacter
                    } else {
                        prop_assert!(char_count(trimmed) > max);
                        FieldRule::TooLong { max }
                    };
                    prop_assert_eq!(error.rule, expected);
                }
            }
        }

        #[test]
        fn a_text_between_two_lengths_is_the_required_text_of_at_least_the_least(
            raw in any::<String>(),
            min in 1usize..6,
            extra in 0usize..80,
        ) {
            let max = min + extra;
            let outcome = required_text_between(FIELD, &raw, min, max);
            match required_text(FIELD, &raw, max) {
                // Every refusal of the plain rule is the same refusal here.
                Err(error) => prop_assert_eq!(outcome, Err(error)),
                Ok(text) if char_count(&text) < min => prop_assert_eq!(
                    outcome,
                    Err(FieldError::new(FIELD, FieldRule::TooShort { min }))
                ),
                Ok(text) => {
                    prop_assert!((min..=max).contains(&char_count(&text)));
                    prop_assert_eq!(outcome, Ok(text));
                }
            }
        }

        #[test]
        fn an_optional_text_is_none_or_a_trimmed_non_empty_text(
            raw in proptest::option::of(any::<String>()),
            max in 1usize..80,
        ) {
            match optional_text(FIELD, raw.as_deref(), max) {
                Ok(None) => prop_assert!(raw.as_deref().is_none_or(|raw| trim(raw).is_empty())),
                Ok(Some(text)) => {
                    prop_assert!(!text.is_empty());
                    prop_assert_eq!(Some(text.as_str()), raw.as_deref().map(trim));
                    prop_assert!(char_count(&text) <= max);
                }
                Err(error) => {
                    // Only a non-empty text can break a rule, and never the
                    // required one.
                    prop_assert!(raw.as_deref().is_some_and(|raw| !trim(raw).is_empty()));
                    prop_assert_ne!(error.rule, FieldRule::Required);
                }
            }
        }

        #[test]
        fn short_text_without_nul_is_always_accepted(
            raw in "[a-zA-ZáéíóöőúüűÁÉÍÓÖŐÚÜŰ0-9]([a-zA-ZáéíóöőúüűÁÉÍÓÖŐÚÜŰ0-9 .,!?-]{0,62}[a-zA-ZáéíóöőúüűÁÉÍÓÖŐÚÜŰ0-9])?",
        ) {
            prop_assert_eq!(required_text(FIELD, &raw, 64), Ok(raw.clone()));
            prop_assert_eq!(optional_text(FIELD, Some(&raw), 64), Ok(Some(raw.clone())));
        }

        // ECMAScript's trim set is Rust's white space without U+0085, plus
        // U+FEFF.
        #[test]
        fn the_trim_set_differs_from_rusts_by_two(c in any::<char>()) {
            let expected = (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}';
            prop_assert_eq!(is_trimmed(c), expected, "{:?}", c);
        }

        #[test]
        fn trim_removes_the_trimmed_ends_and_nothing_else(
            before in "[ \t\n\u{a0}\u{feff}\u{2028}\u{3000}]{0,4}",
            text in "[a-zé0-9\u{85}]([a-zé0-9 \u{85}\u{feff}]{0,10}[a-zé0-9\u{85}])?",
            after in "[ \t\n\u{a0}\u{feff}\u{2028}\u{3000}]{0,4}",
        ) {
            let padded = format!("{before}{text}{after}");
            prop_assert_eq!(trim(&padded), text.as_str());
            let padding = format!("{before}{after}");
            prop_assert_eq!(trim(&padding), "");
        }

        #[test]
        fn a_trimmed_text_is_a_part_that_trims_to_itself(raw in any::<String>()) {
            let trimmed = trim(&raw);
            prop_assert!(raw.contains(trimmed));
            prop_assert_eq!(trim(trimmed), trimmed);
            prop_assert!(trimmed.chars().next().is_none_or(|c| !is_trimmed(c)));
            prop_assert!(trimmed.chars().next_back().is_none_or(|c| !is_trimmed(c)));
            prop_assert_eq!(trimmed.is_empty(), raw.chars().all(is_trimmed));
        }

        #[test]
        fn char_count_counts_unicode_scalar_values(a in any::<String>(), b in any::<String>()) {
            // It adds up over a concatenation, as a count of characters does.
            prop_assert_eq!(char_count(&format!("{a}{b}")), char_count(&a) + char_count(&b));
            // A character takes one to four bytes in UTF-8.
            prop_assert!(char_count(&a) <= a.len());
            prop_assert!(char_count(&a) * 4 >= a.len());
            // Inside the Basic Multilingual Plane it is JavaScript's
            // `String.length`; outside it, each character is one here and
            // two UTF-16 code units there.
            let plane_0: String = a.chars().filter(|c| c.len_utf16() == 1).collect();
            prop_assert_eq!(char_count(&plane_0), plane_0.encode_utf16().count());
            let astral = a.chars().filter(|c| c.len_utf16() == 2).count();
            prop_assert_eq!(char_count(&a), a.encode_utf16().count() - astral);
        }

        #[test]
        fn a_too_long_refusal_names_its_limit(max in any::<usize>()) {
            prop_assert_eq!(
                FieldError::new(FIELD, FieldRule::TooLong { max }).to_string(),
                format!("{FIELD} is longer than {max} characters once trimmed")
            );
        }

        #[test]
        fn is_color_is_the_check_of_the_schema(raw in any::<String>()) {
            prop_assert_eq!(is_color(&raw), matches_color_check(&raw));
        }

        #[test]
        fn every_colour_of_the_form_is_accepted_as_written(
            raw in "#[0-9A-Fa-f]{6}",
            padding in "[ \t\n]{0,3}",
        ) {
            prop_assert_eq!(color(FIELD, &format!("{padding}{raw}{padding}")), Ok(raw.clone()));
        }

        #[test]
        fn an_address_of_the_form_is_accepted_and_nothing_with_another_character(
            local in "[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]{1,20}",
            domain in "[a-z0-9]([a-z0-9-]{0,20}[a-z0-9])?([.][a-z0-9]{1,10}){0,3}",
            other in "[^A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]",
        ) {
            let address = format!("{local}@{domain}");
            prop_assert!(is_email(&address));
            prop_assert_eq!(email(FIELD, &address, 254), Ok(address.clone()));
            let with_local = format!("{local}{other}@{domain}");
            let with_domain = format!("{address}{other}");
            prop_assert!(!is_email(&with_local));
            prop_assert!(!is_email(&with_domain));
        }

        #[test]
        fn an_accepted_email_is_the_trimmed_input_within_the_limit(
            raw in "[ a-c@.-]{0,12}",
            max in 1usize..12,
        ) {
            if let Ok(text) = email(FIELD, &raw, max) {
                prop_assert_eq!(text.as_str(), trim(&raw));
                prop_assert!(is_email(&text));
                prop_assert!(char_count(&text) <= max);
            }
        }

        #[test]
        fn a_wall_time_is_stored_exactly_when_the_clocks_show_it_and_comes_back_unchanged(
            days in 0i64..3_652_059,
            seconds in 0u32..86_400,
        ) {
            // Every whole-second wall time of the form's years 0001 to 9999.
            let date = NaiveDate::from_ymd_opt(1, 1, 1).expect("the first day")
                + chrono::Duration::days(days);
            let time = chrono::NaiveTime::from_num_seconds_from_midnight_opt(seconds, 0)
                .expect("a time of day");
            let wall = date.and_time(time);
            match stored_wall_time(FIELD, wall) {
                Ok(instant) => {
                    prop_assert_eq!(instant.nanosecond(), 0);
                    prop_assert_eq!(budapest::instant_to_wall(instant), Ok(wall));
                }
                Err(error) => {
                    prop_assert_eq!(error, FieldError::new(FIELD, FieldRule::InvalidTime));
                    // Only a time that the spring change skips is refused.
                    prop_assert_eq!(
                        budapest::wall_to_instant(wall),
                        Err(budapest::BudapestTimeError::NonexistentWallTime { wall })
                    );
                }
            }
        }

        #[test]
        fn a_whole_number_is_accepted_exactly_within_its_range(
            value in any::<i64>(),
            (min, max) in (any::<i64>(), any::<i64>())
                .prop_map(|(a, b)| (a.min(b), a.max(b))),
        ) {
            let checked = whole_number(FIELD, value, min, max);
            if min <= value && value <= max {
                prop_assert_eq!(checked, Ok(value));
            } else {
                prop_assert_eq!(
                    checked,
                    Err(FieldError::new(FIELD, FieldRule::OutOfRange { min, max }))
                );
            }
        }

        #[test]
        fn an_optional_email_is_none_for_blank_text_and_else_the_required_one(
            raw in "[ a-c@.\t-]{0,12}",
            max in 1usize..12,
        ) {
            let optional = optional_email(FIELD, Some(&raw), max);
            if trim(&raw).is_empty() {
                prop_assert_eq!(optional, Ok(None));
            } else {
                prop_assert_eq!(optional, email(FIELD, &raw, max).map(Some));
            }
        }

        #[test]
        fn a_colour_is_accepted_exactly_when_its_trimmed_text_is_one(raw in any::<String>()) {
            match color(FIELD, &raw) {
                Ok(text) => {
                    prop_assert!(is_color(&text));
                    prop_assert_eq!(text.as_str(), trim(&raw));
                }
                Err(error) => {
                    let expected = if trim(&raw).is_empty() {
                        FieldRule::Required
                    } else {
                        FieldRule::InvalidColor
                    };
                    prop_assert_eq!(error, FieldError::new(FIELD, expected));
                }
            }
        }
    }
}
