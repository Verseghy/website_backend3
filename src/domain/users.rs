//! The pure rules of the admin accounts' screens, „Felhasználók” (parity
//! RBAC-02, NEW-10; ADR 0006 §7, ADR 0007) and „Fiókom” (AUTH-07).
//!
//! - The list contract of `GET /api/admin/users` ([`LIST`]): the fields a
//!   list of accounts may be sorted on and the filters it takes.
//! - The fields of the user editor ([`UserInput`]) and of the own account's
//!   save ([`OwnAccountInput`]): the name and the e-mail address, with the
//!   same limits.
//! - Who may change an address: an account's own changes only in „Fiókom”,
//!   with its current password ([`changes_own_email`]).
//! - The revision snapshot of an account ([`UserRevision`], version 2), which
//!   every content change of an account writes (ADR 0011 §4).
//! - What the permanent delete of an account, its anonymisation, writes and
//!   clears that is no column of a request (ADR 0011 §6): the name it gives
//!   the account ([`anonymised_name`]), and the entries written by the system
//!   whose client address it clears ([`ADDRESS_CLEARED_SYSTEM_ACTIONS`]).
//!
//! Who may change an account's roles and extra grants is
//! `super::authz::check_grant_change`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{
    activity::Action,
    authz::AccountGrants,
    input::{self, FieldError, FieldRule},
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    revision::{RevisionSnapshot, SnapshotObject, UpcastStep, UpcastStepError},
};

/// The name field of an account, as the request DTOs spell it, and its
/// column.
pub const NAME_FIELD: &str = "name";

/// The e-mail address field of an account, as the request DTOs spell it, and
/// its column.
pub const EMAIL_FIELD: &str = "email";

/// The roles of an account, as the request DTO of an edit and the revision
/// snapshot spell them.
pub const ROLES_FIELD: &str = "roles";

/// The extra grants of an account, „Egyéni jogosultságok”, as the request DTO
/// of an edit and the revision snapshot spell them.
pub const EXTRA_PERMISSIONS_FIELD: &str = "extra_permissions";

/// The current password that a new e-mail address needs, as
/// `dtos::admin::account::AccountRequest` spells it.
pub const CURRENT_PASSWORD_FIELD: &str = "current_password";

/// The most characters an account's name has, once trimmed: what the legacy
/// column holds (`varchar(191)`), so every imported name can be saved again.
pub const NAME_MAX_CHARS: usize = 191;

/// The most characters of an e-mail address that an account may be given:
/// RFC 5321's 254 bytes, which are characters here, because an address is
/// ASCII ([`input::is_email`]). It is within
/// `super::email_address::MAX_CHARS`, so the sign-in finds every one.
pub const EMAIL_MAX_CHARS: usize = 254;

/// The text that the name of an anonymised account starts with, before its
/// id: „Törölt felhasználó #” (ADR 0011 §6).
pub const ANONYMISED_NAME_PREFIX: &str = "Törölt felhasználó #";

/// The name that the permanent delete gives account `id`, „Törölt felhasználó
/// #<id>” (ADR 0011 §6), in place of the person's name, which the account's
/// revisions held too and lose with them.
///
/// - `id`: the account's id, which the row keeps, so every reference to it
///   stays valid and the log names the account by it.
///
/// The name is stored data, not a message of the admin UI: every screen that
/// shows the account, the history's and the activity log's actor among them,
/// reads it from the row as it reads every other name, so ADR 0021's message
/// file has no part in it. It fits [`NAME_MAX_CHARS`] for every id.
#[must_use]
pub fn anonymised_name(id: i64) -> String {
    format!("{ANONYMISED_NAME_PREFIX}{id}")
}

/// The actions of the entries that are about an account (their record is
/// `users/<id>`) but whose actor is the system, and whose client address the
/// account's anonymisation clears: `login_failed` (ADR 0011 §6) and
/// `account_locked`, which ADR 0050 §4 adds to that rule.
///
/// The anonymisation also clears the address of every entry whose actor is
/// the account itself (its sign-ins, its own password change, its two-factor
/// steps). An entry about the account that another account wrote, such as
/// the `reset_link_issued` of the admin who issued a link, keeps its address:
/// it is the address of that other person, which ADR 0011 §6 keeps "unchanged"
/// with the rest of their entries.
pub const ADDRESS_CLEARED_SYSTEM_ACTIONS: [Action; 2] =
    [Action::LoginFailed, Action::AccountLocked];

/// Whether `email` is another address than the stored one: it differs from it
/// at all once trimmed, in case only too.
///
/// - `stored_email`: the account's e-mail address.
/// - `email`: the address as the request sent it.
///
/// A save that sends the stored address back does not check it: an imported
/// one that breaks today's rule must not block a change of the name.
fn is_new_email(stored_email: &str, email: &str) -> bool {
    input::trim(email) != stored_email
}

/// Whether a save of the user editor changes the e-mail address of the
/// account that makes it, which the editor refuses: one's own address changes
/// only in „Fiókom”, where it takes the current password (ADR 0006 §7).
///
/// - `actor_id`: the signed-in account.
/// - `account_id`: the account that is saved.
/// - `stored_email`: the saved account's e-mail address.
/// - `email`: the address as the request sent it.
///
/// No address of another account is refused here: `edit users` gives them all
/// (ADR 0007 §6 has no guard for a name or an address).
#[must_use]
pub fn changes_own_email(actor_id: i64, account_id: i64, stored_email: &str, email: &str) -> bool {
    actor_id == account_id && is_new_email(stored_email, email)
}

/// The fields of the user editor, checked and trimmed (parity RBAC-02,
/// SHR-10). The only ways to build one are [`UserInput::check`], for a new
/// account, and [`UserInput::check_edit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserInput {
    /// The trimmed name, 1 to [`NAME_MAX_CHARS`] characters.
    name: String,
    /// The trimmed e-mail address: one of at most [`EMAIL_MAX_CHARS`]
    /// characters, or the stored one of an edit.
    email: String,
}

impl UserInput {
    /// Checks the fields of a new account in the order the form shows them,
    /// and returns the values to store.
    ///
    /// - `name`: the name as the request sent it.
    /// - `email`: the e-mail address as the request sent it.
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule: the name
    /// ([`input::required_text`]), then the address ([`input::email`]).
    pub fn check(name: &str, email: &str) -> Result<Self, FieldError> {
        Ok(Self {
            name: input::required_text(NAME_FIELD, name, NAME_MAX_CHARS)?,
            email: input::email(EMAIL_FIELD, email, EMAIL_MAX_CHARS)?,
        })
    }

    /// [`UserInput::check`] for an edit, which keeps the stored address
    /// unchecked when the request sends it back.
    ///
    /// - `stored_email`: the account's e-mail address.
    /// - `name`: the name as the request sent it.
    /// - `email`: the e-mail address as the request sent it.
    ///
    /// # Errors
    ///
    /// As [`UserInput::check`].
    pub fn check_edit(stored_email: &str, name: &str, email: &str) -> Result<Self, FieldError> {
        if is_new_email(stored_email, email) {
            return Self::check(name, email);
        }
        Ok(Self {
            name: input::required_text(NAME_FIELD, name, NAME_MAX_CHARS)?,
            email: stored_email.to_owned(),
        })
    }

    /// The checked name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The e-mail address to store.
    #[must_use]
    pub fn email(&self) -> &str {
        &self.email
    }
}

/// The fields of the own account's save, checked and trimmed (parity
/// AUTH-07, SHR-10). The only way to build one is
/// [`OwnAccountInput::check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnAccountInput {
    /// The trimmed name, 1 to [`NAME_MAX_CHARS`] characters.
    name: String,
    /// The new e-mail address, or `None` when it stays.
    new_email: Option<String>,
}

impl OwnAccountInput {
    /// Checks the fields of the own account's save in the order the form
    /// shows them, and returns the values to store.
    ///
    /// - `stored_email`: the account's e-mail address.
    /// - `name`: the name as the request sent it.
    /// - `email`: the e-mail address as the request sent it.
    /// - `current_password`: the current password as the request sent it, if
    ///   it did. Only whether there is one is looked at here.
    ///
    /// A new address ([`is_new_email`]) needs the current password (ADR 0006
    /// §7). The stored address sent back is not checked.
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule: the name
    /// ([`input::required_text`]), a new address ([`input::email`]), and
    /// [`FieldRule::Required`] on the current password when a new address
    /// comes without one.
    pub fn check(
        stored_email: &str,
        name: &str,
        email: &str,
        current_password: Option<&str>,
    ) -> Result<Self, FieldError> {
        let name = input::required_text(NAME_FIELD, name, NAME_MAX_CHARS)?;
        if !is_new_email(stored_email, email) {
            return Ok(Self {
                name,
                new_email: None,
            });
        }
        let new_email = input::email(EMAIL_FIELD, email, EMAIL_MAX_CHARS)?;
        // Never trimmed: white space is part of a password.
        if current_password.is_none_or(str::is_empty) {
            return Err(FieldError::new(CURRENT_PASSWORD_FIELD, FieldRule::Required));
        }
        Ok(Self {
            name,
            new_email: Some(new_email),
        })
    }

    /// The checked name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The checked new e-mail address, or `None` when the address stays. The
    /// caller checks the current password before it stores a new one.
    #[must_use]
    pub fn new_email(&self) -> Option<&str> {
        self.new_email.as_deref()
    }
}

/// The revision snapshot of an account (ADR 0011 §4): an explicit allow-list
/// of what the account screens edit, and never a password hash, a two-factor
/// value, a code or `token_version`.
///
/// Version 2, which names the extra grants as the account DTOs do: a revert
/// loads each field into the input of the same name. Version 1 called them
/// `grants`. The model builds the snapshot from the stored row and the stored
/// roles and grants (`models::users::Model::revision_snapshot`). Permanent
/// delete anonymises an account and removes its revisions, because they hold
/// the name and the address (§6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserRevision {
    /// The account's name.
    pub name: String,
    /// The account's e-mail address; `null` only on an anonymised row.
    pub email: Option<String>,
    /// Whether the account may sign in.
    pub active: bool,
    /// The names of the account's roles (`super::authz::Role::name`). A set,
    /// so the same roles always give the same snapshot.
    pub roles: BTreeSet<String>,
    /// The names of the account's extra grants
    /// (`super::authz::Permission::name`), without what its roles give.
    pub extra_permissions: BTreeSet<String>,
}

impl UserRevision {
    /// The snapshot of an account: of a stored row
    /// (`models::users::Model::revision_snapshot`) or of an imported one
    /// (`super::import_mysql::accounts`), so that both keep to one allow-list.
    ///
    /// - `name`: the account's name.
    /// - `email`: its e-mail address; `None` only for an anonymised row.
    /// - `active`: whether it may sign in.
    /// - `grants`: its roles and extra grants.
    #[must_use]
    pub fn of(name: &str, email: Option<&str>, active: bool, grants: &AccountGrants) -> Self {
        let roles = grants.roles.iter().map(|role| role.name().to_owned());
        let extra = grants.extra.iter().map(|grant| grant.name().to_owned());
        Self {
            name: name.to_owned(),
            email: email.map(ToOwned::to_owned),
            active,
            roles: roles.collect(),
            extra_permissions: extra.collect(),
        }
    }
}

/// The name of the extra grants in version 1 of [`UserRevision`].
const GRANTS_FIELD_V1: &str = "grants";

/// Upcasts version 1 of [`UserRevision`]: `grants` becomes
/// [`EXTRA_PERMISSIONS_FIELD`].
///
/// - `v1`: the members of the stored snapshot.
fn rename_grants(mut v1: SnapshotObject) -> Result<SnapshotObject, UpcastStepError> {
    let grants = v1
        .remove(GRANTS_FIELD_V1)
        .ok_or_else(|| UpcastStepError::MissingField {
            field: GRANTS_FIELD_V1.to_owned(),
        })?;
    v1.insert(EXTRA_PERMISSIONS_FIELD.to_owned(), grants);
    Ok(v1)
}

impl RevisionSnapshot for UserRevision {
    const ENTITY_TYPE: &'static str = "users";
    const SCHEMA_VERSION: i32 = 2;
    const FIELDS: &'static [&'static str] = &[
        NAME_FIELD,
        EMAIL_FIELD,
        "active",
        ROLES_FIELD,
        EXTRA_PERMISSIONS_FIELD,
    ];
    const UPCASTS: &'static [UpcastStep] = &[UpcastStep {
        from: 1,
        apply: rename_grants,
    }];
}

/// What the admin list of accounts accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: `name` and `email`, text in the Hungarian alphabet
///   (ADR 0020 §4); `active`; `last_login_at`, the last sign-in to backend3,
///   NULL for an account that never signed in, which counts as earlier than
///   every sign-in (ADR 0006 §7, "sortable"); and `id`, which ra-core sorts
///   on when a screen sets no sort of its own. Roles and extra grants are
///   lists, so they are not sortable.
/// - Default order: by name, A to Zs, then by id descending (SHR-03).
/// - Filters, which all narrow the list together:
///   - `id`, ra-core's `getMany`;
///   - `q`, the search box, over the name and the e-mail address;
///   - `role`, the accounts that hold a role: the same accounts that the
///     roles list counts (RBAC-03);
///   - `extra_permission`, the accounts that were given a permission of
///     their own, beside their roles: the same accounts that the permissions
///     list counts (RBAC-04), and what backend1's own "extra permissions"
///     filter matched (RBAC-02). What an account can do through its roles is
///     the role filter's question;
///   - `never_signed_in=true`, the accounts without a sign-in;
///   - `last_login_before`, the accounts whose last sign-in was before a day
///     (Europe/Budapest). An account that never signed in has no last
///     sign-in, so it does not match; it has the filter above;
///   - `trashed=true`, the „Lomtár” filter (ADR 0011 §8): the accounts in the
///     trash instead of the live ones, which the other filters narrow as
///     well. An anonymised account is in neither (ADR 0006 §7).
///
/// The field names are those of the account DTO
/// (`dtos::admin::users::UserResponse`), and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("name", "name"),
        SortKey::text("email", "email"),
        SortKey::plain("active", "active"),
        SortKey::null_smallest("last_login_at", "last_login_at"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "name",
    default_direction: Direction::Asc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["name", "email"]),
        FilterKey::role("role", "id"),
        FilterKey::extra_permission("extra_permission", "id"),
        FilterKey::is_null("never_signed_in", "last_login_at"),
        FilterKey::before_day("last_login_before", "last_login_at"),
        FilterKey::trash(),
    ],
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        authz::{Permission, Role},
        email_address::can_be_an_accounts,
        input::{char_count, is_email, trim},
        list_query::{Collation, FilterValue, ListQueryError, OrderTerm, TIE_BREAK, parse},
        revision::{check_snapshot_type, read_snapshot, snapshot_object},
    };

    #[test]
    fn the_account_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn an_anonymised_account_is_named_by_its_id_as_adr_0011_writes_it() {
        assert_eq!(anonymised_name(7), "Törölt felhasználó #7");
        assert_eq!(anonymised_name(1), "Törölt felhasználó #1");
        // The longest id still fits the column's limit.
        let longest = anonymised_name(i64::MAX);
        assert_eq!(longest, "Törölt felhasználó #9223372036854775807");
        assert!(char_count(&longest) <= NAME_MAX_CHARS);
        // An account name, as the editor would keep it.
        assert_eq!(trim(&longest), longest);
    }

    #[test]
    fn the_cleared_system_entries_are_the_failed_sign_ins_and_the_locks() {
        assert_eq!(
            ADDRESS_CLEARED_SYSTEM_ACTIONS,
            [Action::LoginFailed, Action::AccountLocked]
        );
        // Only an account action holds an address (ADR 0011 §5), so each one
        // that is cleared is one.
        for action in ADDRESS_CLEARED_SYSTEM_ACTIONS {
            assert_eq!(
                action.group(),
                crate::domain::activity::ActionGroup::Account,
                "{action}"
            );
        }
    }

    #[test]
    fn accounts_are_listed_by_name_in_the_hungarian_alphabet_then_by_id_descending() {
        assert_eq!(
            parse(&LIST, None).expect("the default").order(),
            [
                OrderTerm {
                    column: "name",
                    collation: Collation::Hungarian,
                    direction: Direction::Asc,
                },
                TIE_BREAK,
            ]
        );
    }

    #[test]
    fn the_shown_columns_are_sortable_and_no_secret_column_is() {
        for (field, collation) in [
            ("name", Collation::Hungarian),
            ("email", Collation::Hungarian),
            ("active", Collation::Default),
            ("last_login_at", Collation::NullSmallest),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}&order=DESC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, collation);
        }
        // Sorting on a secret would leak its order.
        for field in [
            "password_hash",
            "totp_secret_encrypted",
            "token_version",
            "pid",
            "roles",
            "deleted_at",
        ] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn every_filter_reads_its_own_column() {
        let query = parse(
            &LIST,
            Some(
                "last_login_before=2026-09-01&never_signed_in=true&extra_permission=view+logs\
                 &role=writer&q=anna&id=7&trashed=true",
            ),
        )
        .expect("every filter");
        let read: Vec<_> = query
            .filters
            .iter()
            .map(|filter| (filter.key.param, filter.key.kind.columns()))
            .collect();
        assert_eq!(
            read,
            [
                ("id", &["id"][..]),
                ("q", &["name", "email"][..]),
                ("role", &["id"][..]),
                ("extra_permission", &["id"][..]),
                ("never_signed_in", &["last_login_at"][..]),
                ("last_login_before", &["last_login_at"][..]),
                ("trashed", &["deleted_at"][..]),
            ]
        );
        assert_eq!(query.filters[2].value, FilterValue::Role(Role::Writer));
        assert_eq!(
            query.filters[3].value,
            FilterValue::ExtraPermission(Permission::ViewLogs)
        );
    }

    /// An invented stored address.
    const STORED: &str = "Anna@example.test";

    /// The checked save as its name and new address.
    fn checked(
        name: &str,
        email: &str,
        current_password: Option<&str>,
    ) -> Result<(String, Option<String>), FieldError> {
        let input = OwnAccountInput::check(STORED, name, email, current_password)?;
        Ok((
            input.name().to_owned(),
            input.new_email().map(str::to_owned),
        ))
    }

    /// The fields of the user editor's input, or its refusal.
    fn fields(input: Result<UserInput, FieldError>) -> Result<(String, String), FieldError> {
        input.map(|input| (input.name().to_owned(), input.email().to_owned()))
    }

    #[test]
    fn the_editor_s_fields_are_trimmed_and_checked_in_the_order_of_the_form() {
        let (name_max, email_max) = (NAME_MAX_CHARS, EMAIL_MAX_CHARS);
        let long_email = format!("{}@{}.test", "a".repeat(186), "b".repeat(63));
        assert_eq!(long_email.len(), email_max + 1);
        let trimmed = Ok(("Próba Anna".to_owned(), "uj@example.test".to_owned()));
        for check in [UserInput::check as fn(&str, &str) -> _, |name, email| {
            UserInput::check_edit(STORED, name, email)
        }] {
            assert_eq!(fields(check(" Próba Anna\n", " uj@example.test ")), trimmed);
            assert!(check(&"ő".repeat(name_max), &long_email[1..]).is_ok());
            for (name, email, field, rule) in [
                (" ", "anna", NAME_FIELD, FieldRule::Required),
                ("An\0na", "", NAME_FIELD, FieldRule::InvalidCharacter),
                (
                    &"ő".repeat(name_max + 1),
                    STORED,
                    NAME_FIELD,
                    FieldRule::TooLong { max: name_max },
                ),
                ("Anna", "\u{feff}", EMAIL_FIELD, FieldRule::Required),
                ("Anna", "anna", EMAIL_FIELD, FieldRule::InvalidEmail),
                (
                    "Anna",
                    "a\0@example.test",
                    EMAIL_FIELD,
                    FieldRule::InvalidCharacter,
                ),
                (
                    "Anna",
                    &long_email,
                    EMAIL_FIELD,
                    FieldRule::TooLong { max: email_max },
                ),
            ] {
                assert_eq!(
                    check(name, email),
                    Err(FieldError::new(field, rule)),
                    "{name:?} {email:?}"
                );
            }
        }
    }

    #[test]
    fn an_edit_keeps_an_imported_address_that_a_new_account_may_not_have() {
        let kept = fields(UserInput::check_edit("régi cím", "Anna", " régi cím "));
        assert_eq!(kept, Ok(("Anna".to_owned(), "régi cím".to_owned())));
        let invalid = Err(FieldError::new(EMAIL_FIELD, FieldRule::InvalidEmail));
        assert_eq!(UserInput::check("Anna", "régi cím"), invalid);
        // Another one like it is checked, and the name always is.
        let other = UserInput::check_edit("régi cím", "Anna", "Régi cím");
        assert_eq!(other, invalid);
        assert_eq!(
            UserInput::check_edit("régi cím", "", "régi cím"),
            Err(FieldError::new(NAME_FIELD, FieldRule::Required))
        );
    }

    #[test]
    fn only_another_address_on_the_own_account_is_a_change_of_one_s_own() {
        for email in [STORED, "\u{feff}Anna@example.test\n"] {
            assert!(!changes_own_email(7, 7, STORED, email), "{email:?}");
        }
        // In case only too, and whatever the field's own check would say.
        for email in ["anna@example.test", "uj@example.test", "", "anna"] {
            assert!(changes_own_email(7, 7, STORED, email), "{email:?}");
            assert!(!changes_own_email(7, 8, STORED, email), "{email:?}");
        }
    }

    #[test]
    fn a_save_with_the_stored_address_needs_no_password() {
        for email in [STORED, " Anna@example.test\n"] {
            for password in [None, Some(""), Some("x")] {
                assert_eq!(
                    checked(" Próba Anna ", email, password),
                    Ok(("Próba Anna".to_owned(), None))
                );
            }
        }
        // An imported address that today's rule refuses stays as it is.
        let kept = OwnAccountInput::check("régi cím", "Anna", "régi cím", None).expect("kept");
        assert_eq!(kept.new_email(), None);
    }

    #[test]
    fn a_new_address_needs_the_form_of_one_and_the_current_password() {
        for email in ["uj@example.test", "anna@example.test"] {
            assert_eq!(
                checked("Anna", email, Some(" ")),
                Ok(("Anna".to_owned(), Some(email.to_owned())))
            );
            for missing in [None, Some("")] {
                assert_eq!(
                    checked("Anna", email, missing),
                    Err(FieldError::new(CURRENT_PASSWORD_FIELD, FieldRule::Required))
                );
            }
        }
        let longest = format!("{}@{}.test", "a".repeat(185), "b".repeat(63));
        assert_eq!(longest.len(), EMAIL_MAX_CHARS);
        assert!(checked("Anna", &longest, Some("x")).is_ok());
        let max = EMAIL_MAX_CHARS;
        for (email, rule) in [
            ("", FieldRule::Required),
            ("anna", FieldRule::InvalidEmail),
            ("a\0@example.test", FieldRule::InvalidCharacter),
            (&format!("a{longest}"), FieldRule::TooLong { max }),
        ] {
            assert_eq!(
                checked("Anna", email, None),
                Err(FieldError::new(EMAIL_FIELD, rule)),
                "{email:?}"
            );
        }
    }

    #[test]
    fn the_name_is_checked_first() {
        let max = NAME_MAX_CHARS;
        assert!(checked(&"ő".repeat(max), STORED, None).is_ok());
        for (name, rule) in [
            (" ", FieldRule::Required),
            ("An\0na", FieldRule::InvalidCharacter),
            (&"ő".repeat(max + 1), FieldRule::TooLong { max }),
        ] {
            assert_eq!(
                checked(name, "anna", None),
                Err(FieldError::new(NAME_FIELD, rule)),
                "{name:?}"
            );
        }
    }

    #[test]
    fn the_revision_snapshot_is_version_two_of_the_allow_list() {
        check_snapshot_type::<UserRevision>().expect("a valid snapshot type");
        assert_eq!(UserRevision::ENTITY_TYPE, "users");
        assert_eq!(UserRevision::SCHEMA_VERSION, 2);
        let stored = snapshot_object(&UserRevision {
            name: "Próba Anna".to_owned(),
            email: Some(STORED.to_owned()),
            active: true,
            roles: ["writer", "secretary"].map(str::to_owned).into(),
            extra_permissions: ["view logs"].map(str::to_owned).into(),
        })
        .expect("the allow-list");
        assert_eq!(
            Value::Object(stored),
            json!({
                "name": "Próba Anna",
                "email": "Anna@example.test",
                "active": true,
                "roles": ["secretary", "writer"],
                "extra_permissions": ["view logs"],
            })
        );
    }

    #[test]
    fn a_version_one_snapshot_is_read_with_its_grants_under_the_new_name() {
        let v1 = json!({
            "name": "Próba Anna",
            "email": null,
            "active": false,
            "roles": ["writer"],
            "grants": ["view logs"],
        });
        assert_eq!(
            read_snapshot::<UserRevision>(1, v1),
            Ok(UserRevision {
                name: "Próba Anna".to_owned(),
                email: None,
                active: false,
                roles: ["writer".to_owned()].into(),
                extra_permissions: ["view logs".to_owned()].into(),
            })
        );
        assert_eq!(
            rename_grants(SnapshotObject::new()),
            Err(UpcastStepError::MissingField {
                field: "grants".to_owned()
            })
        );
    }

    #[test]
    fn a_snapshot_of_an_account_names_its_roles_and_extra_grants() {
        let grants = AccountGrants {
            roles: BTreeSet::from([Role::Supervisor, Role::Writer]),
            extra: BTreeSet::from([Permission::EditEvents]),
        };
        assert_eq!(
            UserRevision::of("Próba Elek", Some("egy@example.test"), false, &grants),
            UserRevision {
                name: "Próba Elek".to_owned(),
                email: Some("egy@example.test".to_owned()),
                active: false,
                roles: ["supervisor".to_owned(), "writer".to_owned()].into(),
                extra_permissions: ["edit events".to_owned()].into(),
            }
        );
        // An anonymised account has no address, and an account may have no
        // role and no grant.
        assert_eq!(
            UserRevision::of("Törölt", None, false, &AccountGrants::default()),
            UserRevision {
                name: "Törölt".to_owned(),
                email: None,
                active: false,
                roles: BTreeSet::new(),
                extra_permissions: BTreeSet::new(),
            }
        );
    }

    proptest! {
        /// Every id gives a name that starts with the prefix, ends with the
        /// id, which reads back from it, fits the column, and is no other
        /// id's.
        #[test]
        fn every_id_gives_a_name_of_its_own_that_fits_the_column(
            id in any::<i64>(),
            other in any::<i64>(),
        ) {
            let name = anonymised_name(id);
            let rest = name.strip_prefix(ANONYMISED_NAME_PREFIX);
            prop_assert_eq!(rest.map(str::parse::<i64>), Some(Ok(id)));
            prop_assert!(char_count(&name) <= NAME_MAX_CHARS);
            prop_assert_eq!(trim(&name), name.as_str());
            prop_assert_eq!(anonymised_name(other) == name, other == id);
        }

        /// A snapshot keeps the account's fields as they are, and the names
        /// of exactly its roles and extra grants, which read back as them.
        #[test]
        fn a_snapshot_of_any_account_keeps_its_fields_and_names_its_grants(
            name in any::<String>(),
            email in proptest::option::of(any::<String>()),
            active in any::<bool>(),
            roles in proptest::sample::subsequence(Role::ALL.to_vec(), 0..=Role::ALL.len()),
            extra in proptest::sample::subsequence(
                Permission::ALL.to_vec(),
                0..=Permission::ALL.len(),
            ),
        ) {
            let grants = AccountGrants {
                roles: roles.into_iter().collect(),
                extra: extra.into_iter().collect(),
            };
            let snapshot = UserRevision::of(&name, email.as_deref(), active, &grants);
            prop_assert_eq!(&snapshot.name, &name);
            prop_assert_eq!(&snapshot.email, &email);
            prop_assert_eq!(snapshot.active, active);
            let roles: Option<BTreeSet<Role>> =
                snapshot.roles.iter().map(|role| Role::from_name(role)).collect();
            prop_assert_eq!(roles, Some(grants.roles));
            let extra: Option<BTreeSet<Permission>> = snapshot
                .extra_permissions
                .iter()
                .map(|grant| Permission::from_name(grant))
                .collect();
            prop_assert_eq!(extra, Some(grants.extra));
        }

        #[test]
        fn an_accepted_save_is_trimmed_and_storable(
            name in any::<String>(),
            email in prop_oneof![
                any::<String>(),
                "[ a-c]{1,3}@[a-c.]{1,4} ?",
                Just(STORED.to_owned()),
            ],
            password in proptest::option::of(any::<String>()),
        ) {
            if let Ok((stored_name, new_email)) = checked(&name, &email, password.as_deref()) {
                prop_assert_eq!(stored_name.as_str(), trim(&name));
                prop_assert!(!stored_name.is_empty() && !stored_name.contains('\0'));
                prop_assert!(char_count(&stored_name) <= NAME_MAX_CHARS);
                if let Some(new_email) = new_email {
                    prop_assert_eq!(new_email.as_str(), trim(&email));
                    prop_assert_ne!(new_email.as_str(), STORED);
                    prop_assert!(is_email(&new_email) && can_be_an_accounts(&new_email));
                    prop_assert!(password.is_some_and(|password| !password.is_empty()));
                } else {
                    prop_assert_eq!(trim(&email), STORED);
                }
            }
        }

        #[test]
        fn an_accepted_edit_is_storable_and_changes_an_own_address_only_where_the_rule_says_so(
            name in any::<String>(),
            email in prop_oneof![
                any::<String>(),
                "[ a-c]{1,3}@[a-c.]{1,4} ?",
                Just(format!(" {STORED}")),
            ],
        ) {
            if let Ok(input) = UserInput::check_edit(STORED, &name, &email) {
                prop_assert_eq!(input.name(), trim(&name));
                prop_assert!(!input.name().is_empty() && !input.name().contains('\0'));
                prop_assert!(char_count(input.name()) <= NAME_MAX_CHARS);
                prop_assert_eq!(input.email(), trim(&email));
                prop_assert!(is_email(input.email()) && can_be_an_accounts(input.email()));
                prop_assert_eq!(
                    changes_own_email(7, 7, STORED, &email),
                    input.email() != STORED
                );
                prop_assert_eq!(UserInput::check(&name, &email), Ok(input));
            }
        }

        #[test]
        fn a_revision_of_any_account_reads_back_as_itself(
            name in any::<String>(),
            email in proptest::option::of(any::<String>()),
            active in any::<bool>(),
            roles in proptest::collection::btree_set("[a-z]{1,8}", 0..4),
            extra_permissions in proptest::collection::btree_set("[a-z ]{1,8}", 0..4),
        ) {
            let revision = UserRevision { name, email, active, roles, extra_permissions };
            let stored = snapshot_object(&revision).expect("the allow-list");
            prop_assert_eq!(
                read_snapshot::<UserRevision>(2, Value::Object(stored)),
                Ok(revision)
            );
        }
    }
}
