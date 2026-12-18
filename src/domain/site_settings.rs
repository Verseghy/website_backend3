//! The pure rules of the site settings, „Oldalbeállítások” (parity NEW-03;
//! ADR 0009, ADR 0011 §4, ADR 0019 §5, ADR 0021 §4).
//!
//! The site has one settings record: what the public site's footer shows
//! (public-api.md §6.13). Its fields, each checked here so that a value the
//! database would refuse is a field error first, never a server error
//! (SHR-13):
//!
//! - **the postal address** ([`ADDRESS_FIELD`]): optional text of at most
//!   [`ADDRESS_MAX_CHARS`] characters;
//! - **the phone numbers** ([`PHONES_FIELD`]): at most [`PHONES_MAX`], in
//!   display order ([`Phone`]). Each has a number ([`NUMBER_FIELD`]) of 1 to
//!   [`NUMBER_MAX_CHARS`] characters, of the digits, the space and
//!   `+ ( ) / -` only, at least one of them a digit ([`is_phone_number`]),
//!   as written, for example `56/514-953`; and an optional label
//!   ([`LABEL_FIELD`]) of at most [`LABEL_MAX_CHARS`] characters, for
//!   example „Titkárság”;
//! - **the contact e-mail** of the footer's contact block
//!   ([`CONTACT_EMAIL_FIELD`]) and **the website-feedback e-mail** of its
//!   bottom line ([`FOOTER_EMAIL_FIELD`]): each optional, an address that
//!   the admin's sign-in input would take (`super::input::is_email`), of at
//!   most [`EMAIL_MAX_CHARS`] characters;
//! - **the OM identifier** ([`OM_IDENTIFIER_FIELD`]), the school's number in
//!   the Hungarian education register: optional, exactly
//!   [`OM_IDENTIFIER_DIGITS`] ASCII digits, its leading zeros kept, which
//!   is why it is text (ADR 0019 §5), and the format the table's CHECK
//!   `site_settings_om_identifier_format` holds it to.
//!
//! Text is trimmed and empty text is NULL, as in every admin write
//! (`super::input`; SHR-09): a field nobody filled is `null`, and the
//! phones are then `[]` (public-api.md §7.16).
//!
//! [`SiteSettingsInput::check`] checks the fields in the order the screen
//! shows them and stops at the first refusal, because the envelope of ADR
//! 0021 §4 names one field. A refusal of one phone number's field names that
//! field by its path in the request, `phones.<index>.number` or
//! `phones.<index>.label` ([`SiteSettingsInputError::field`]), so the screen
//! shows the message at that number's own input.
//!
//! [`SiteSettingsRevision`] is the record's revision snapshot (version 1),
//! which every save writes (ADR 0011 §4). The record has no trash: it
//! cannot be deleted (ADR 0007 §4, ADR 0011 §1).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::{
    input::{self, FieldError},
    revision::RevisionSnapshot,
};

/// The address field of a settings save, as the request DTO spells it
/// (`dtos::admin::site_settings::SiteSettingsRequest`), and its column.
pub const ADDRESS_FIELD: &str = "address";

/// The phone list of a settings save, as the request DTO spells it, and its
/// column.
pub const PHONES_FIELD: &str = "phones";

/// A phone's number, as the request DTO and the stored `jsonb` objects
/// spell it.
pub const NUMBER_FIELD: &str = "number";

/// A phone's label, as the request DTO and the stored `jsonb` objects spell
/// it.
pub const LABEL_FIELD: &str = "label";

/// The contact e-mail field of a settings save, as the request DTO spells
/// it, and its column.
pub const CONTACT_EMAIL_FIELD: &str = "contact_email";

/// The website-feedback e-mail field of a settings save, as the request DTO
/// spells it, and its column.
pub const FOOTER_EMAIL_FIELD: &str = "footer_email";

/// The OM identifier field of a settings save, as the request DTO spells
/// it, and its column.
pub const OM_IDENTIFIER_FIELD: &str = "om_identifier";

/// The most characters of the postal address, once trimmed: the limit of the
/// other single-line texts, such as a post's title (ADR 0009, "Column types":
/// the length limit lives in domain validation, not in the schema, and
/// matches what the column takes, parity SHR-13). The address the footer
/// shows has 37.
pub const ADDRESS_MAX_CHARS: usize = 255;

/// The most phone numbers the record holds. The footer shows two today; ten
/// leave room without letting the list grow past what a footer can show.
pub const PHONES_MAX: usize = 10;

/// The most characters of a phone number, once trimmed. An international
/// number with its spaces, `+36 (56) 514-953`, has 16.
pub const NUMBER_MAX_CHARS: usize = 32;

/// The most characters of a phone's label, once trimmed: the limit of a
/// label's name (ADR 0009, "Column types").
pub const LABEL_MAX_CHARS: usize = 64;

/// The most characters of either e-mail address, once trimmed: RFC 5321's
/// 254, the limit of an account's address too (`super::users::
/// EMAIL_MAX_CHARS`).
pub const EMAIL_MAX_CHARS: usize = super::users::EMAIL_MAX_CHARS;

/// How many digits the OM identifier has, exactly.
pub const OM_IDENTIFIER_DIGITS: usize = 6;

/// The id of the one settings record: the only id that the table's CHECK
/// `site_settings_single_row` takes, under which the revisions and the
/// activity entries name the record (ADR 0011 §4, §5), and the id the admin
/// edits it as.
pub const RECORD_ID: i64 = 1;

/// The version of the record before its first save, which the admin API
/// sends with the empty record (ADR 0064 §1: the version is the record's
/// `updated_at`, and a record that was never saved has none).
///
/// The Unix epoch, an instant that no saved row can have: every save stores
/// the start of its own transaction on PostgreSQL's clock (ADR 0011 §2;
/// research: DECISIONS R15, D90). So a first save based on it goes through
/// while the table is still empty, and is refused as `409 record_changed`
/// once another save wrote the record, like any save over a version that
/// changed (`super::stale_save::check`).
///
/// It is built from zero nanoseconds rather than named by an epoch constant:
/// the clock lint of `tests/architecture.rs` refuses that name in `src/`,
/// because the standard library's epoch is how code reads the system time.
pub const NEVER_SAVED_VERSION: DateTime<Utc> = DateTime::from_timestamp_nanos(0);

/// Whether `id` names the settings record, [`RECORD_ID`]: the history
/// routes of any other id answer `404 not_found`.
///
/// - `id`: the id of a request's path, already read as a number.
#[must_use]
pub const fn is_record(id: i64) -> bool {
    id == RECORD_ID
}

/// Whether `text` is a phone number as the record stores it: only the ASCII
/// digits, the space and the characters `+`, `(`, `)`, `/` and `-`, and at
/// least one ASCII digit among them.
///
/// - `text`: the number, already trimmed.
///
/// The length limit is not part of the rule: [`SiteSettingsInput::check`]
/// checks it first, with the shared length rule. A digit outside ASCII (a
/// full-width `１`) and every other white space, a tab or a no-break space,
/// is refused, so the number reads the same on every screen. A text of the
/// punctuation and spaces alone, such as `-` or `( )`, is refused too: the
/// footer would show it as a number that nobody can call (research:
/// DECISIONS R59 (D267)). The digit also makes the text non-empty.
#[must_use]
pub fn is_phone_number(text: &str) -> bool {
    text.bytes().any(|byte| byte.is_ascii_digit())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || b" +()/-".contains(&byte))
}

/// Whether `text` is an OM identifier: exactly [`OM_IDENTIFIER_DIGITS`]
/// ASCII digits, and nothing else.
///
/// - `text`: the identifier, already trimmed.
///
/// It is the CHECK `om_identifier ~ '^[0-9]{6}$'` of the `site_settings`
/// table, so a value it accepts is never refused by the database.
#[must_use]
pub fn is_om_identifier(text: &str) -> bool {
    text.len() == OM_IDENTIFIER_DIGITS && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// One phone number of the record, in the shape the `phones` column, the
/// revisions and the admin API hold it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Phone {
    /// The number as written, trimmed: [`is_phone_number`], at most
    /// [`NUMBER_MAX_CHARS`] characters.
    pub number: String,
    /// The label shown with the number, for example „Titkárság”, or `None`
    /// for a number without one; at most [`LABEL_MAX_CHARS`] characters.
    pub label: Option<String>,
}

/// One phone of a settings save, as the request sent it, before any check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhoneDraft<'a> {
    /// The number as the request sent it.
    pub number: &'a str,
    /// The label as the request sent it, or `None` for `null`.
    pub label: Option<&'a str>,
}

/// Why [`SiteSettingsInput::check`] refused a settings save.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SiteSettingsInputError {
    /// A field of the record broke one of the rules that every resource
    /// shares.
    #[error(transparent)]
    Field(#[from] FieldError),
    /// The save holds more than [`PHONES_MAX`] phone numbers. A code of its
    /// own (`site_settings.too_many_phones`): no other field is a list
    /// with a limit.
    #[error("{PHONES_FIELD} holds more than {PHONES_MAX} phone numbers")]
    TooManyPhones,
    /// A field of one phone broke a shared rule: the number is empty, holds
    /// U+0000 or is too long, or the label holds U+0000 or is too long.
    #[error("{PHONES_FIELD}.{index}.{error}")]
    Phone {
        /// The phone's place in the list, from 0.
        index: usize,
        /// The refusal of its field ([`NUMBER_FIELD`] or [`LABEL_FIELD`]).
        error: FieldError,
    },
    /// A phone's number is not [`is_phone_number`]: it holds a character
    /// other than the digits, the space and `+ ( ) / -`, or no digit. A code
    /// of its own (`site_settings.phone_invalid`), whose message states the
    /// whole format, so that it tells the editor what to type in either
    /// case.
    // One refusal for the whole format, as the OM identifier's covers its
    // length and its characters: the editor needs the one message that
    // says what a number is, not which half of it the typed text missed,
    // and the contract keeps the code that the admin already shows at the
    // number's input (research: DECISIONS R59 (D267)).
    #[error(
        "{PHONES_FIELD}.{index}.{NUMBER_FIELD} must hold at least one digit, and only the \
         digits, spaces and the characters + ( ) / -"
    )]
    PhoneNumberInvalid {
        /// The phone's place in the list, from 0.
        index: usize,
    },
    /// The OM identifier is not [`OM_IDENTIFIER_DIGITS`] digits
    /// ([`is_om_identifier`]). A code of its own
    /// (`site_settings.om_identifier_invalid`).
    #[error("{OM_IDENTIFIER_FIELD} must be exactly {OM_IDENTIFIER_DIGITS} digits")]
    OmIdentifierInvalid,
}

impl SiteSettingsInputError {
    /// The request field that the refusal belongs to, as the envelope's
    /// `field` names it (ADR 0021 §4): the field's own name, or the path of
    /// one phone's field, such as `phones.2.number`, which the admin form
    /// shows the message at.
    #[must_use]
    pub fn field(&self) -> String {
        match self {
            Self::Field(error) => error.field.to_owned(),
            Self::TooManyPhones => PHONES_FIELD.to_owned(),
            Self::Phone { index, error } => format!("{PHONES_FIELD}.{index}.{}", error.field),
            Self::PhoneNumberInvalid { index } => {
                format!("{PHONES_FIELD}.{index}.{NUMBER_FIELD}")
            }
            Self::OmIdentifierInvalid => OM_IDENTIFIER_FIELD.to_owned(),
        }
    }
}

/// The fields of a settings save, checked and trimmed: what a save writes,
/// and nothing else (parity SHR-10).
///
/// The only way to build one is [`SiteSettingsInput::check`], so a value
/// that reaches the model has passed every rule; its fields are private for
/// that reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SiteSettingsInput {
    /// The trimmed address, or `None`.
    address: Option<String>,
    /// The checked phones, in the order sent.
    phones: Vec<Phone>,
    /// The trimmed contact e-mail, or `None`.
    contact_email: Option<String>,
    /// The trimmed website-feedback e-mail, or `None`.
    footer_email: Option<String>,
    /// The trimmed OM identifier, or `None`.
    om_identifier: Option<String>,
}

impl SiteSettingsInput {
    /// Checks the fields of a settings save, in the order the screen shows
    /// them, and returns the values to store.
    ///
    /// - `address`: the address as the request sent it, or `None` for
    ///   `null`.
    /// - `phones`: the phones as the request sent them, in display order.
    /// - `contact_email`: the contact e-mail as sent, or `None`.
    /// - `footer_email`: the website-feedback e-mail as sent, or `None`.
    /// - `om_identifier`: the OM identifier as sent, or `None`.
    ///
    /// Every text is trimmed (SHR-09) and otherwise kept as written; an
    /// empty optional one is `None`. A phone's number is required: a row
    /// of the list without one is refused rather than dropped, so a save
    /// never loses a label that the editor typed.
    ///
    /// # Errors
    ///
    /// The refusal of the first field that breaks a rule:
    ///
    /// 1. the address, `super::input::optional_text` with
    ///    [`ADDRESS_MAX_CHARS`];
    /// 2. the list, [`SiteSettingsInputError::TooManyPhones`] above
    ///    [`PHONES_MAX`] numbers;
    /// 3. each phone in turn, its number, then its label:
    ///    [`SiteSettingsInputError::Phone`] for the shared rules
    ///    (`super::input::required_text` with [`NUMBER_MAX_CHARS`] and
    ///    `super::input::optional_text` with [`LABEL_MAX_CHARS`]), then
    ///    [`SiteSettingsInputError::PhoneNumberInvalid`] for a number that
    ///    is not [`is_phone_number`] (another character, or no digit);
    /// 4. the contact e-mail and the website-feedback e-mail,
    ///    `super::input::optional_email` with [`EMAIL_MAX_CHARS`];
    /// 5. the OM identifier, `super::input::optional_text` with
    ///    [`OM_IDENTIFIER_DIGITS`] characters, then
    ///    [`SiteSettingsInputError::OmIdentifierInvalid`] when it is not
    ///    [`is_om_identifier`].
    pub fn check(
        address: Option<&str>,
        phones: &[PhoneDraft<'_>],
        contact_email: Option<&str>,
        footer_email: Option<&str>,
        om_identifier: Option<&str>,
    ) -> Result<Self, SiteSettingsInputError> {
        let address = input::optional_text(ADDRESS_FIELD, address, ADDRESS_MAX_CHARS)?;
        if phones.len() > PHONES_MAX {
            return Err(SiteSettingsInputError::TooManyPhones);
        }
        let phones = phones
            .iter()
            .enumerate()
            .map(|(index, draft)| check_phone(index, *draft))
            .collect::<Result<Vec<_>, _>>()?;
        let contact_email =
            input::optional_email(CONTACT_EMAIL_FIELD, contact_email, EMAIL_MAX_CHARS)?;
        let footer_email =
            input::optional_email(FOOTER_EMAIL_FIELD, footer_email, EMAIL_MAX_CHARS)?;
        let om_identifier =
            input::optional_text(OM_IDENTIFIER_FIELD, om_identifier, OM_IDENTIFIER_DIGITS)?;
        if om_identifier
            .as_deref()
            .is_some_and(|text| !is_om_identifier(text))
        {
            return Err(SiteSettingsInputError::OmIdentifierInvalid);
        }
        Ok(Self {
            address,
            phones,
            contact_email,
            footer_email,
            om_identifier,
        })
    }

    /// The checked address.
    #[must_use]
    pub fn address(&self) -> Option<&str> {
        self.address.as_deref()
    }

    /// The checked phones, in display order.
    #[must_use]
    pub fn phones(&self) -> &[Phone] {
        &self.phones
    }

    /// The checked contact e-mail.
    #[must_use]
    pub fn contact_email(&self) -> Option<&str> {
        self.contact_email.as_deref()
    }

    /// The checked website-feedback e-mail.
    #[must_use]
    pub fn footer_email(&self) -> Option<&str> {
        self.footer_email.as_deref()
    }

    /// The checked OM identifier.
    #[must_use]
    pub fn om_identifier(&self) -> Option<&str> {
        self.om_identifier.as_deref()
    }
}

/// Checks the phone at `index` of a save: its number, then its label.
fn check_phone(index: usize, draft: PhoneDraft<'_>) -> Result<Phone, SiteSettingsInputError> {
    let refused = |error| SiteSettingsInputError::Phone { index, error };
    let number =
        input::required_text(NUMBER_FIELD, draft.number, NUMBER_MAX_CHARS).map_err(refused)?;
    if !is_phone_number(&number) {
        return Err(SiteSettingsInputError::PhoneNumberInvalid { index });
    }
    let label = input::optional_text(LABEL_FIELD, draft.label, LABEL_MAX_CHARS).map_err(refused)?;
    Ok(Phone { number, label })
}

/// The revision snapshot of the site settings (ADR 0011 §4): the record's
/// five fields as stored after the save.
///
/// Version 1. The record has no relation, and its audit columns are the
/// revision's own `created_at` and `created_by`, so they stay out. The
/// phones are the stored objects, in display order, which the screen's
/// phone list takes as they are, so a revert loads them unchanged. The
/// model builds the snapshot from the stored row
/// (`models::site_settings::Model::revision_snapshot`), never from the
/// request, so a revision is always the record as the database holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SiteSettingsRevision {
    /// The postal address.
    pub address: Option<String>,
    /// The phone numbers, in display order.
    pub phones: Vec<Phone>,
    /// The contact e-mail.
    pub contact_email: Option<String>,
    /// The website-feedback e-mail.
    pub footer_email: Option<String>,
    /// The OM identifier.
    pub om_identifier: Option<String>,
}

impl RevisionSnapshot for SiteSettingsRevision {
    const ENTITY_TYPE: &'static str = "site_settings";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &[
        ADDRESS_FIELD,
        PHONES_FIELD,
        CONTACT_EMAIL_FIELD,
        FOOTER_EMAIL_FIELD,
        OM_IDENTIFIER_FIELD,
    ];
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        input::{FieldRule, char_count, trim},
        revision::{check_snapshot_type, read_snapshot, snapshot_object},
    };

    /// The checked save of `address` alone.
    fn with_address(address: Option<&str>) -> Result<SiteSettingsInput, SiteSettingsInputError> {
        SiteSettingsInput::check(address, &[], None, None, None)
    }

    /// The checked save of `phones` alone.
    fn with_phones(phones: &[PhoneDraft<'_>]) -> Result<SiteSettingsInput, SiteSettingsInputError> {
        SiteSettingsInput::check(None, phones, None, None, None)
    }

    /// The checked save of the two addresses alone.
    fn with_emails(
        contact: Option<&str>,
        footer: Option<&str>,
    ) -> Result<SiteSettingsInput, SiteSettingsInputError> {
        SiteSettingsInput::check(None, &[], contact, footer, None)
    }

    /// The checked save of `om_identifier` alone.
    fn with_om(om_identifier: Option<&str>) -> Result<SiteSettingsInput, SiteSettingsInputError> {
        SiteSettingsInput::check(None, &[], None, None, om_identifier)
    }

    /// A phone draft.
    const fn phone<'a>(number: &'a str, label: Option<&'a str>) -> PhoneDraft<'a> {
        PhoneDraft { number, label }
    }

    /// The refusal of `field` for `rule`, a field of the record.
    fn refused(field: &'static str, rule: FieldRule) -> SiteSettingsInputError {
        SiteSettingsInputError::Field(FieldError::new(field, rule))
    }

    /// The refusal of `field` of the phone at `index` for `rule`.
    fn phone_refused(index: usize, field: &'static str, rule: FieldRule) -> SiteSettingsInputError {
        SiteSettingsInputError::Phone {
            index,
            error: FieldError::new(field, rule),
        }
    }

    #[test]
    fn the_record_is_record_one_and_never_saved_reads_as_the_epoch() {
        assert_eq!(RECORD_ID, 1);
        assert!(is_record(1));
        for id in [0, 2, -1, i64::MAX, i64::MIN] {
            assert!(!is_record(id), "{id}");
        }
        assert_eq!(
            NEVER_SAVED_VERSION.to_rfc3339(),
            "1970-01-01T00:00:00+00:00"
        );
    }

    #[test]
    fn a_filled_record_is_stored_trimmed_and_otherwise_as_written() {
        let input = SiteSettingsInput::check(
            Some(" 6000 Kecskemét, Dózsa György út 3. \n"),
            &[
                phone(" 56/514-953 ", Some(" Titkárság ")),
                phone("+36 (20) 540-4896", None),
            ],
            Some("\u{feff}Iroda@Example.test"),
            Some(" web@example.test"),
            Some(" 035992 "),
        )
        .expect("valid");
        assert_eq!(input.address(), Some("6000 Kecskemét, Dózsa György út 3."));
        assert_eq!(
            input.phones(),
            [
                Phone {
                    number: "56/514-953".to_owned(),
                    label: Some("Titkárság".to_owned()),
                },
                Phone {
                    number: "+36 (20) 540-4896".to_owned(),
                    label: None,
                },
            ]
        );
        assert_eq!(input.contact_email(), Some("Iroda@Example.test"));
        assert_eq!(input.footer_email(), Some("web@example.test"));
        // The leading zero stays: the identifier is text.
        assert_eq!(input.om_identifier(), Some("035992"));
    }

    #[test]
    fn an_empty_record_is_every_field_null_and_no_phone() {
        for blank in [None, Some(""), Some(" \u{a0}\n")] {
            let input = SiteSettingsInput::check(blank, &[], blank, blank, blank).expect("valid");
            assert_eq!(input.address(), None, "{blank:?}");
            assert_eq!(input.phones(), [], "{blank:?}");
            assert_eq!(input.contact_email(), None, "{blank:?}");
            assert_eq!(input.footer_email(), None, "{blank:?}");
            assert_eq!(input.om_identifier(), None, "{blank:?}");
        }
    }

    #[test]
    fn the_address_takes_at_most_255_characters() {
        let longest = "Ő".repeat(ADDRESS_MAX_CHARS);
        assert_eq!(
            with_address(Some(&longest)).map(|input| input.address().map(str::to_owned)),
            Ok(Some(longest.clone()))
        );
        assert_eq!(
            with_address(Some(&format!("{longest}x"))),
            Err(refused(ADDRESS_FIELD, FieldRule::TooLong { max: 255 }))
        );
        assert_eq!(
            with_address(Some("Dózsa\0")),
            Err(refused(ADDRESS_FIELD, FieldRule::InvalidCharacter))
        );
    }

    #[test]
    fn a_phone_number_takes_digits_spaces_and_five_characters() {
        for number in [
            "56/514-953",
            "+36 (56) 514 953",
            "1",
            "-1-",
            "(0)",
            "0123456789 +()/-",
        ] {
            assert!(is_phone_number(number), "{number}");
            assert_eq!(
                with_phones(&[phone(number, None)]).map(|input| input.phones()[0].number.clone()),
                Ok(number.to_owned()),
                "{number}"
            );
        }
        for number in [
            "56.514.953",
            "56\t514",
            "56\u{a0}514",
            "１２３",
            "06-56 mellék 12",
            "+36#1",
            "x",
        ] {
            assert!(!is_phone_number(number), "{number}");
            assert_eq!(
                with_phones(&[phone(number, None)]),
                Err(SiteSettingsInputError::PhoneNumberInvalid { index: 0 }),
                "{number}"
            );
        }
        assert!(!is_phone_number(""));
    }

    #[test]
    fn a_phone_number_needs_at_least_one_digit() {
        // Research: DECISIONS R59 (D267). The allowed punctuation and
        // spaces alone are no number, whatever their order or count.
        for number in ["-", "+", "/", "( )", "()", "+ ( ) / -", "--", "-  -"] {
            assert!(!is_phone_number(number), "{number}");
            assert_eq!(
                with_phones(&[phone(number, Some("Titkárság"))]),
                Err(SiteSettingsInputError::PhoneNumberInvalid { index: 0 }),
                "{number}"
            );
        }
        // A full-width digit is not an allowed character, so it never
        // counts as the digit: the character rule refuses it first.
        assert!(!is_phone_number("-１-"));
        // Spaces alone stay the shared rule's: the trim empties them first.
        assert_eq!(
            with_phones(&[phone("   ", None)]),
            Err(phone_refused(0, NUMBER_FIELD, FieldRule::Required))
        );
        // The refusal names the number by its place, after valid ones.
        assert_eq!(
            with_phones(&[phone("56/514-953", None), phone(" ( ) ", None)]),
            Err(SiteSettingsInputError::PhoneNumberInvalid { index: 1 })
        );
        // One digit anywhere is enough.
        for number in ["9 -", "- 9", "( 9 )", "+/-0"] {
            assert!(is_phone_number(number), "{number}");
        }
    }

    #[test]
    fn a_phone_number_is_required_and_takes_at_most_32_characters() {
        let longest = "1".repeat(NUMBER_MAX_CHARS);
        assert!(with_phones(&[phone(&longest, None)]).is_ok());
        assert_eq!(
            with_phones(&[phone(&format!("{longest}1"), None)]),
            Err(phone_refused(
                0,
                NUMBER_FIELD,
                FieldRule::TooLong { max: 32 }
            ))
        );
        for empty in ["", "  ", "\u{feff}"] {
            assert_eq!(
                with_phones(&[phone(empty, Some("Titkárság"))]),
                Err(phone_refused(0, NUMBER_FIELD, FieldRule::Required)),
                "{empty:?}"
            );
        }
        // The shared rules come first: a NUL is that rule's, not the format's.
        assert_eq!(
            with_phones(&[phone("56\0", None)]),
            Err(phone_refused(0, NUMBER_FIELD, FieldRule::InvalidCharacter))
        );
        // The length too, before the characters.
        assert_eq!(
            with_phones(&[phone(&"x".repeat(33), None)]),
            Err(phone_refused(
                0,
                NUMBER_FIELD,
                FieldRule::TooLong { max: 32 }
            ))
        );
    }

    #[test]
    fn a_phone_label_is_optional_and_takes_at_most_64_characters() {
        for blank in [None, Some(""), Some("  ")] {
            assert_eq!(
                with_phones(&[phone("1", blank)]).map(|input| input.phones()[0].label.clone()),
                Ok(None),
                "{blank:?}"
            );
        }
        let longest = "é".repeat(LABEL_MAX_CHARS);
        assert_eq!(
            with_phones(&[phone("1", Some(&longest))]).map(|input| input.phones()[0].label.clone()),
            Ok(Some(longest.clone()))
        );
        assert_eq!(
            with_phones(&[phone("1", Some(&format!("{longest}é")))]),
            Err(phone_refused(
                0,
                LABEL_FIELD,
                FieldRule::TooLong { max: 64 }
            ))
        );
        assert_eq!(
            with_phones(&[phone("1", Some("Ti\0"))]),
            Err(phone_refused(0, LABEL_FIELD, FieldRule::InvalidCharacter))
        );
    }

    #[test]
    fn at_most_ten_phones_are_taken_and_the_list_is_checked_before_its_phones() {
        let ten = vec![phone("1", None); PHONES_MAX];
        assert_eq!(with_phones(&ten).map(|input| input.phones().len()), Ok(10));
        let eleven = vec![phone("x", None); PHONES_MAX + 1];
        assert_eq!(
            with_phones(&eleven),
            Err(SiteSettingsInputError::TooManyPhones)
        );
    }

    #[test]
    fn the_phones_are_checked_in_order_each_number_before_its_label() {
        let long = "a".repeat(65);
        let phones = [
            phone("1", Some("Titkárság")),
            phone("2", Some(&long)),
            phone("", None),
        ];
        assert_eq!(
            with_phones(&phones),
            Err(phone_refused(
                1,
                LABEL_FIELD,
                FieldRule::TooLong { max: 64 }
            ))
        );
        assert_eq!(
            with_phones(&[phone("x", Some(&long))]),
            Err(SiteSettingsInputError::PhoneNumberInvalid { index: 0 })
        );
        // The order is kept as sent, duplicates included.
        let kept =
            with_phones(&[phone("2", None), phone("1", None), phone("2", None)]).expect("valid");
        let numbers: Vec<&str> = kept.phones().iter().map(|p| p.number.as_str()).collect();
        assert_eq!(numbers, ["2", "1", "2"]);
    }

    #[test]
    fn both_emails_are_optional_addresses_of_at_most_254_characters() {
        let longest = format!("{}@example.test", "a".repeat(EMAIL_MAX_CHARS - 13));
        assert_eq!(char_count(&longest), 254);
        assert!(with_emails(Some(&longest), Some(&longest)).is_ok());
        let longer = format!("a{longest}");
        assert_eq!(
            with_emails(Some(&longer), None),
            Err(refused(
                CONTACT_EMAIL_FIELD,
                FieldRule::TooLong { max: 254 }
            ))
        );
        assert_eq!(
            with_emails(None, Some(&longer)),
            Err(refused(FOOTER_EMAIL_FIELD, FieldRule::TooLong { max: 254 }))
        );
        assert_eq!(
            with_emails(Some("iroda"), None),
            Err(refused(CONTACT_EMAIL_FIELD, FieldRule::InvalidEmail))
        );
        assert_eq!(
            with_emails(None, Some("web@")),
            Err(refused(FOOTER_EMAIL_FIELD, FieldRule::InvalidEmail))
        );
        // The contact e-mail comes first, as on the screen.
        assert_eq!(
            with_emails(Some("iroda"), Some("web")),
            Err(refused(CONTACT_EMAIL_FIELD, FieldRule::InvalidEmail))
        );
    }

    #[test]
    fn the_om_identifier_is_exactly_six_digits_with_its_leading_zeros() {
        for identifier in ["035992", "000000", "999999"] {
            assert!(is_om_identifier(identifier), "{identifier}");
            assert_eq!(
                with_om(Some(identifier)).map(|input| input.om_identifier().map(str::to_owned)),
                Ok(Some(identifier.to_owned()))
            );
        }
        for identifier in [
            "35992",
            "03599a",
            "03 599",
            "０３５９９２",
            "-35992",
            "+35992",
        ] {
            assert!(!is_om_identifier(identifier), "{identifier}");
            assert_eq!(
                with_om(Some(identifier)),
                Err(SiteSettingsInputError::OmIdentifierInvalid),
                "{identifier}"
            );
        }
        // The shared rules come first: the character, then the length.
        assert_eq!(
            with_om(Some("03599\0")),
            Err(refused(OM_IDENTIFIER_FIELD, FieldRule::InvalidCharacter))
        );
        assert_eq!(
            with_om(Some("0359921")),
            Err(refused(OM_IDENTIFIER_FIELD, FieldRule::TooLong { max: 6 }))
        );
    }

    #[test]
    fn the_fields_are_checked_in_the_order_of_the_screen() {
        let long_address = "a".repeat(256);
        let empty_number = [phone("", None)];
        let check = SiteSettingsInput::check;
        assert_eq!(
            check(
                Some(&long_address),
                &empty_number,
                Some("x"),
                Some("y"),
                Some("x")
            ),
            Err(refused(ADDRESS_FIELD, FieldRule::TooLong { max: 255 }))
        );
        assert_eq!(
            check(None, &empty_number, Some("x"), Some("y"), Some("x")),
            Err(phone_refused(0, NUMBER_FIELD, FieldRule::Required))
        );
        assert_eq!(
            check(None, &[], Some("x"), Some("y"), Some("x")),
            Err(refused(CONTACT_EMAIL_FIELD, FieldRule::InvalidEmail))
        );
        assert_eq!(
            check(None, &[], None, Some("y"), Some("x")),
            Err(refused(FOOTER_EMAIL_FIELD, FieldRule::InvalidEmail))
        );
        assert_eq!(
            check(None, &[], None, None, Some("x")),
            Err(SiteSettingsInputError::OmIdentifierInvalid)
        );
    }

    #[test]
    fn a_refusal_names_its_field_by_its_path_in_the_request() {
        for (error, field, description) in [
            (
                refused(ADDRESS_FIELD, FieldRule::TooLong { max: 255 }),
                "address",
                "address is longer than 255 characters once trimmed",
            ),
            (
                SiteSettingsInputError::TooManyPhones,
                "phones",
                "phones holds more than 10 phone numbers",
            ),
            (
                phone_refused(3, NUMBER_FIELD, FieldRule::Required),
                "phones.3.number",
                "phones.3.number is required, but it is empty or only white space",
            ),
            (
                phone_refused(0, LABEL_FIELD, FieldRule::TooLong { max: 64 }),
                "phones.0.label",
                "phones.0.label is longer than 64 characters once trimmed",
            ),
            (
                SiteSettingsInputError::PhoneNumberInvalid { index: 9 },
                "phones.9.number",
                "phones.9.number must hold at least one digit, and only the digits, spaces and \
                 the characters + ( ) / -",
            ),
            (
                SiteSettingsInputError::OmIdentifierInvalid,
                "om_identifier",
                "om_identifier must be exactly 6 digits",
            ),
        ] {
            assert_eq!(error.field(), field);
            assert_eq!(error.to_string(), description);
        }
    }

    /// A revision with every field set.
    fn revision() -> SiteSettingsRevision {
        SiteSettingsRevision {
            address: Some("6000 Kecskemét, Dózsa György út 3.".to_owned()),
            phones: vec![
                Phone {
                    number: "56/514-953".to_owned(),
                    label: Some("Titkárság".to_owned()),
                },
                Phone {
                    number: "20/540-4896".to_owned(),
                    label: None,
                },
            ],
            contact_email: Some("iroda@example.test".to_owned()),
            footer_email: None,
            om_identifier: Some("035992".to_owned()),
        }
    }

    #[test]
    fn the_revision_snapshot_is_version_one_of_the_five_fields() {
        check_snapshot_type::<SiteSettingsRevision>().expect("a valid snapshot type");
        assert_eq!(SiteSettingsRevision::ENTITY_TYPE, "site_settings");
        assert_eq!(SiteSettingsRevision::SCHEMA_VERSION, 1);
        assert!(SiteSettingsRevision::UPCASTS.is_empty());
        assert_eq!(SiteSettingsRevision::REFERENCES, []);
        assert_eq!(SiteSettingsRevision::RICH_TEXT_FIELDS, &[] as &[&str]);
        let stored = snapshot_object(&revision()).expect("the allow-list");
        assert_eq!(
            Value::Object(stored.clone()),
            json!({
                "address": "6000 Kecskemét, Dózsa György út 3.",
                "phones": [
                    {"number": "56/514-953", "label": "Titkárság"},
                    {"number": "20/540-4896", "label": null},
                ],
                "contact_email": "iroda@example.test",
                "footer_email": null,
                "om_identifier": "035992",
            })
        );
        assert_eq!(
            read_snapshot::<SiteSettingsRevision>(1, Value::Object(stored)),
            Ok(revision())
        );
    }

    /// Any phone draft: a number and a label of any text.
    fn draft() -> impl Strategy<Value = (String, Option<String>)> {
        (any::<String>(), proptest::option::of(any::<String>()))
    }

    proptest! {
        #[test]
        fn an_accepted_save_is_trimmed_and_within_every_column_limit(
            address in proptest::option::of(any::<String>()),
            drafts in proptest::collection::vec(draft(), 0..12),
            contact in proptest::option::of("[ a-c@.]{0,8}"),
            om in proptest::option::of("[ 0-9a]{0,8}"),
        ) {
            let phones: Vec<PhoneDraft<'_>> = drafts
                .iter()
                .map(|(number, label)| phone(number, label.as_deref()))
                .collect();
            let checked = SiteSettingsInput::check(
                address.as_deref(),
                &phones,
                contact.as_deref(),
                None,
                om.as_deref(),
            );
            if let Ok(input) = checked {
                if let Some(text) = input.address() {
                    prop_assert_eq!(Some(text), address.as_deref().map(trim));
                    prop_assert!(char_count(text) <= ADDRESS_MAX_CHARS);
                    prop_assert!(!text.is_empty() && !text.contains('\0'));
                }
                prop_assert!(input.phones().len() <= PHONES_MAX);
                prop_assert_eq!(input.phones().len(), drafts.len());
                for (stored, (number, label)) in input.phones().iter().zip(&drafts) {
                    prop_assert_eq!(stored.number.as_str(), trim(number));
                    prop_assert!(is_phone_number(&stored.number));
                    prop_assert!(char_count(&stored.number) <= NUMBER_MAX_CHARS);
                    if let Some(text) = &stored.label {
                        prop_assert_eq!(Some(text.as_str()), label.as_deref().map(trim));
                        prop_assert!(char_count(text) <= LABEL_MAX_CHARS);
                        prop_assert!(!text.is_empty() && !text.contains('\0'));
                    }
                }
                // The CHECK of the `om_identifier` column holds.
                prop_assert!(input.om_identifier().is_none_or(is_om_identifier));
                // A stored record checks again to itself.
                let again: Vec<PhoneDraft<'_>> = input
                    .phones()
                    .iter()
                    .map(|p| phone(&p.number, p.label.as_deref()))
                    .collect();
                prop_assert_eq!(
                    SiteSettingsInput::check(
                        input.address(),
                        &again,
                        input.contact_email(),
                        input.footer_email(),
                        input.om_identifier(),
                    ),
                    Ok(input.clone())
                );
            }
        }

        #[test]
        fn a_number_of_the_allowed_characters_within_the_limit_is_accepted(
            number in "[0-9 +()/-]{0,31}[0-9]",
            other in "[^0-9 +()/\\-]",
        ) {
            let kept = trim(&number).to_owned();
            prop_assert_eq!(
                with_phones(&[phone(&number, None)]).map(|input| input.phones()[0].number.clone()),
                Ok(kept.clone())
            );
            // Unless the shared rules refuse it first, or the trim removes
            // the character again.
            let with_other = format!("{kept}{other}");
            if trim(&with_other) == with_other
                && !with_other.contains('\0')
                && char_count(&with_other) <= NUMBER_MAX_CHARS
            {
                prop_assert_eq!(
                    with_phones(&[phone(&with_other, None)]),
                    Err(SiteSettingsInputError::PhoneNumberInvalid { index: 0 })
                );
            }
        }

        #[test]
        fn is_phone_number_is_the_allowed_characters_with_a_digit(
            // Mostly the allowed characters with one letter, so that most
            // texts are of allowed characters only and the digit decides,
            // wherever it stands; proptest picks a class's range before its
            // character, so each refused neighbour in the class would make
            // such texts rare. Then the neighbours that are not allowed: a
            // tab, a no-break space, a full-width digit, a dot.
            text in prop_oneof![
                3 => "[0-9 +()/\\-a]{0,12}",
                1 => "[0-9 +()/\\-a\t\u{a0}１.]{0,12}",
            ],
        ) {
            let allowed = |c: char| c.is_ascii_digit() || " +()/-".contains(c);
            prop_assert_eq!(
                is_phone_number(&text),
                text.chars().all(allowed) && text.chars().any(|c| c.is_ascii_digit())
            );
        }

        #[test]
        fn every_accepted_number_has_a_digit(number in "[0-9 +()/-]{1,32}") {
            // Within the limit and of the allowed characters only, so the
            // digit alone decides between the stored number and the refusal,
            // once the trim left any text.
            let kept = trim(&number);
            let checked =
                with_phones(&[phone(&number, None)]).map(|input| input.phones()[0].number.clone());
            if kept.is_empty() {
                prop_assert_eq!(
                    checked,
                    Err(phone_refused(0, NUMBER_FIELD, FieldRule::Required))
                );
            } else if kept.bytes().any(|byte| byte.is_ascii_digit()) {
                prop_assert_eq!(checked, Ok(kept.to_owned()));
            } else {
                prop_assert_eq!(
                    checked,
                    Err(SiteSettingsInputError::PhoneNumberInvalid { index: 0 })
                );
            }
        }

        #[test]
        fn a_number_of_the_punctuation_and_spaces_alone_is_refused(
            number in "[ +()/-]{0,31}[+()/-]",
            before in 0..PHONES_MAX,
            label in proptest::option::of("[a-zé ]{0,8}"),
        ) {
            // Valid numbers before it, so the refusal names its place.
            let mut phones = vec![phone("56/514-953", None); before];
            phones.push(phone(&number, label.as_deref()));
            let refusal = with_phones(&phones).expect_err("no digit");
            prop_assert_eq!(&refusal, &SiteSettingsInputError::PhoneNumberInvalid { index: before });
            prop_assert_eq!(refusal.field(), format!("{PHONES_FIELD}.{before}.{NUMBER_FIELD}"));
        }

        #[test]
        fn a_phone_s_refusal_names_its_field_by_the_path_of_its_index(
            index in any::<usize>(),
            on_label in any::<bool>(),
            rule in prop_oneof![
                Just(FieldRule::Required),
                Just(FieldRule::InvalidCharacter),
                any::<usize>().prop_map(|max| FieldRule::TooLong { max }),
            ],
        ) {
            // The admin's write handlers read the path step by step: the
            // list, the item's index, the item's field (ADR 0021 §4).
            let field = if on_label { LABEL_FIELD } else { NUMBER_FIELD };
            // The message starts with the same path, then a space. The
            // prefixes are built first: `prop_assert!` turns its condition
            // into a format string, in which a `format!` capture fails.
            let path = format!("{PHONES_FIELD}.{index}.{field}");
            let path_then_space = format!("{path} ");
            let shared = phone_refused(index, field, rule);
            prop_assert_eq!(shared.field(), path);
            prop_assert!(shared.to_string().starts_with(&path_then_space));
            let number_path = format!("{PHONES_FIELD}.{index}.{NUMBER_FIELD}");
            let number_path_then_space = format!("{number_path} ");
            let invalid = SiteSettingsInputError::PhoneNumberInvalid { index };
            prop_assert_eq!(invalid.field(), number_path);
            prop_assert!(invalid.to_string().starts_with(&number_path_then_space));
        }

        #[test]
        fn a_refused_phone_is_named_by_its_place_in_the_list(
            numbers in proptest::collection::vec("[0-9]{1,8}", 0..PHONES_MAX),
            place in any::<prop::sample::Index>(),
        ) {
            // One number of another character among valid ones: the refusal
            // names the place it was sent at, wherever that is.
            let at = place.index(numbers.len() + 1);
            let mut phones: Vec<PhoneDraft<'_>> =
                numbers.iter().map(|number| phone(number, None)).collect();
            phones.insert(at, phone("56/514-953 x", None));
            let refusal = with_phones(&phones).expect_err("one number is refused");
            prop_assert_eq!(&refusal, &SiteSettingsInputError::PhoneNumberInvalid { index: at });
            prop_assert_eq!(refusal.field(), format!("{PHONES_FIELD}.{at}.{NUMBER_FIELD}"));
        }

        #[test]
        fn only_the_record_id_is_the_record(id in any::<i64>()) {
            prop_assert_eq!(is_record(id), id == 1);
        }

        #[test]
        fn is_om_identifier_is_the_check_of_the_schema(raw in any::<String>()) {
            let chars: Vec<char> = raw.chars().collect();
            prop_assert_eq!(
                is_om_identifier(&raw),
                chars.len() == 6 && chars.iter().all(char::is_ascii_digit)
            );
        }

        #[test]
        fn every_six_digits_are_an_identifier_kept_as_written(
            digits in "[0-9]{6}",
            padding in "[ \t\n]{0,3}",
        ) {
            prop_assert_eq!(
                with_om(Some(&format!("{padding}{digits}{padding}")))
                    .map(|input| input.om_identifier().map(str::to_owned)),
                Ok(Some(digits.clone()))
            );
        }

        #[test]
        fn more_than_ten_phones_are_refused_whatever_they_hold(
            drafts in proptest::collection::vec(draft(), 11..20),
        ) {
            let phones: Vec<PhoneDraft<'_>> = drafts
                .iter()
                .map(|(number, label)| phone(number, label.as_deref()))
                .collect();
            prop_assert_eq!(
                with_phones(&phones),
                Err(SiteSettingsInputError::TooManyPhones)
            );
        }

        #[test]
        fn a_revision_of_any_record_reads_back_as_itself(
            address in proptest::option::of(any::<String>()),
            phones in proptest::collection::vec(
                (any::<String>(), proptest::option::of(any::<String>())),
                0..4,
            ),
            om in proptest::option::of("[0-9]{6}"),
        ) {
            let revision = SiteSettingsRevision {
                address,
                phones: phones
                    .into_iter()
                    .map(|(number, label)| Phone { number, label })
                    .collect(),
                contact_email: None,
                footer_email: Some("web@example.test".to_owned()),
                om_identifier: om,
            };
            let stored = snapshot_object(&revision).expect("the allow-list");
            prop_assert_eq!(
                read_snapshot::<SiteSettingsRevision>(1, Value::Object(stored)),
                Ok(revision)
            );
        }
    }
}
