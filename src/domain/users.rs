//! The pure rules of the admin accounts' screens, „Felhasználók” (parity
//! RBAC-02, NEW-10; ADR 0006 §7, ADR 0007).
//!
//! So far the list contract of `GET /api/admin/users` ([`LIST`]): the fields a
//! list of accounts may be sorted on and the filters it takes. The user
//! editor's field rules join it with their slice.

use super::list_query::{Direction, FilterKey, ListSpec, SortKey};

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
///     sign-in, so it does not match; it has the filter above.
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
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        authz::{Permission, Role},
        list_query::{Collation, FilterValue, ListQueryError, OrderTerm, TIE_BREAK, parse},
    };

    #[test]
    fn the_account_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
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
                 &role=writer&q=anna&id=7",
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
            ]
        );
        assert_eq!(query.filters[2].value, FilterValue::Role(Role::Writer));
        assert_eq!(
            query.filters[3].value,
            FilterValue::ExtraPermission(Permission::ViewLogs)
        );
    }
}
