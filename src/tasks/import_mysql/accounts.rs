//! The accounts step (docs/design/data-migration.md §6.12-§6.15): `users`
//! from the legacy `users`, `user_roles` from `model_has_roles` and
//! `user_permissions` from `model_has_permissions`, then V10 and V3 of the
//! sequence of `roles` (§10), which the import reads and does not write. V11
//! compares the accounts' two instants with the legacy ones.
//!
//! An account keeps its id, name, address and bcrypt hash, which its first
//! sign-in replaces with Argon2id (ADR 0006 §4). It starts active, without a
//! sign-in and without two-factor authentication. `remember_token` is not
//! read, and `password_resets` is not on the source allow-list (parity
//! AUTH-02).
//!
//! The rules are pure (`domain::import_mysql::accounts`), and those that the
//! legacy accounts, roles and permissions must meet as a whole stop the run
//! before the first row is written. The writing is the shared
//! [`TableWriter`]'s.

use chrono::{DateTime, Utc};
use loco_rs::{Error, Result, prelude::Uuid};
use sea_orm::{ActiveValue::Set, DatabaseTransaction, EntityTrait, PaginatorTrait, QuerySelect};
use sqlx::mysql::MySqlRow;

use super::{
    row::{LegacyRow, Unread, decoded, source_rows},
    session::SourceRead,
    writer::{
        Decoded, EntityRow, EntityTable, JoinRow, JoinTable, TableWriter, TimesPlan,
        next_sequence_id,
    },
};
use crate::{
    domain::{
        authz::Role,
        import_mysql::{
            accounts::{
                AccountCounts, CheckedAccounts, LEGACY_PERMISSIONS, LEGACY_ROLE_LINKS,
                LEGACY_ROLES, LEGACY_USER_PERMISSIONS, LEGACY_USER_ROLES, LEGACY_USERS,
                LegacyAccounts, LegacyName, LegacyRoleLink, LegacyUser, LegacyUserLink,
                RolesSequence, RolesSequenceFailure, USER_DIGESTS, USER_PERMISSION_DIGESTS,
                USER_ROLE_DIGESTS, USER_TIME_COLUMNS, is_legacy_hash, per_role, verify_accounts,
                verify_roles_sequence,
            },
            digests::sealed_digest,
            report::ReportParts,
            source_tables::SourceTable,
            tables::{RowRefusal, SourceRows, TargetRule},
            times::ExpectedTimes,
        },
        users::UserRevision,
    },
    models::{user_permissions, user_roles, users},
};

/// The columns of `users` that the step reads: all but `remember_token`.
pub const USER_COLUMNS: [&str; 6] = [
    "id",
    "name",
    "email",
    "password",
    "created_at",
    "updated_at",
];

/// The columns of `roles` and of `permissions` that the step reads: all but
/// the timestamps.
pub const NAME_COLUMNS: [&str; 3] = ["id", "name", "guard_name"];

/// The columns of `role_has_permissions`, which are its primary key.
pub const ROLE_LINK_COLUMNS: [&str; 2] = ["permission_id", "role_id"];

/// The columns of `model_has_roles`, which are its primary key.
pub const USER_ROLE_COLUMNS: [&str; 3] = ["role_id", "model_id", "model_type"];

/// The columns of `model_has_permissions`, which are its primary key.
pub const USER_PERMISSION_COLUMNS: [&str; 3] = ["permission_id", "model_id", "model_type"];

/// Decodes the rows that the accounts step reads, with what the session read
/// of `users`, which V1 and V2 compare the target `users` with. The join
/// tables' V1 counts their decoded rows, one for each row read.
///
/// - `read`: what the source session read.
///
/// # Errors
///
/// Every row of the six tables with a value that breaks a global rule
/// (data-migration.md §5.3), naming the row and its first such column
/// ([`decoded`]).
pub fn decode(read: &SourceRead) -> Result<Decoded<LegacyAccounts>, Unread> {
    // No `?` between the tables: a bad account must not hide a bad role link.
    let mut unread = Unread::default();
    let decoded = (
        unread.keep(decode_rows(LEGACY_USERS, &["id"], &read.users, |row| {
            Ok(LegacyUser {
                id: row.id("id")?,
                name: row.text("name")?,
                email: row.text("email")?,
                password: row.text("password")?,
                created_at: row.optional_instant("created_at")?,
                updated_at: row.optional_instant("updated_at")?,
            })
        })),
        unread.keep(decode_names(LEGACY_ROLES, &read.roles)),
        unread.keep(decode_names(LEGACY_PERMISSIONS, &read.permissions)),
        unread.keep(decode_rows(
            LEGACY_ROLE_LINKS,
            &ROLE_LINK_COLUMNS,
            &read.role_links,
            |row| {
                Ok(LegacyRoleLink {
                    permission_id: row.reference("permission_id")?,
                    role_id: row.reference("role_id")?,
                })
            },
        )),
        unread.keep(decode_user_links(
            LEGACY_USER_ROLES,
            "role_id",
            &read.user_roles,
        )),
        unread.keep(decode_user_links(
            LEGACY_USER_PERMISSIONS,
            "permission_id",
            &read.user_permissions,
        )),
    );
    let (
        Some(users),
        Some(roles),
        Some(permissions),
        Some(role_links),
        Some(user_roles),
        Some(user_permissions),
    ) = decoded
    else {
        return Err(unread);
    };
    let table = SourceTable::from_name(LEGACY_USERS).map_err(Error::msg)?;
    Ok(Decoded {
        read: source_rows(table, &read.users)?,
        rows: LegacyAccounts {
            users,
            roles,
            permissions,
            role_links,
            user_roles,
            user_permissions,
        },
    })
}

/// Decodes each of `rows` of the legacy table `table`, whose id columns are
/// `key`, with `decode`.
fn decode_rows<T>(
    table: &str,
    key: &[&'static str],
    rows: &[MySqlRow],
    decode: impl Fn(&LegacyRow<'_>) -> Result<T>,
) -> Result<Vec<T>, Unread> {
    let table = SourceTable::from_name(table).map_err(Error::msg)?;
    decoded(
        rows.iter()
            .map(|row| decode(&LegacyRow::new(table, row, key)?)),
    )
}

/// Decodes the rows of `roles` or `permissions`.
fn decode_names(table: &str, rows: &[MySqlRow]) -> Result<Vec<LegacyName>, Unread> {
    decode_rows(table, &["id"], rows, |row| {
        Ok(LegacyName {
            id: row.id("id")?,
            name: row.text("name")?,
            guard_name: row.text("guard_name")?,
        })
    })
}

/// Decodes the rows of `model_has_roles` or `model_has_permissions`, whose
/// role or permission is in `given`.
fn decode_user_links(
    table: &str,
    given: &'static str,
    rows: &[MySqlRow],
) -> Result<Vec<LegacyUserLink>, Unread> {
    decode_rows(table, &[given, "model_id"], rows, |row| {
        Ok(LegacyUserLink {
            given_id: row.reference(given)?,
            model_id: row.reference("model_id")?,
            model_type: row.text("model_type")?,
        })
    })
}

/// Checks the legacy accounts, writes `users`, `user_roles` and
/// `user_permissions`, and runs V10 and V3 of `roles`.
///
/// - `writer`: the run's table writer.
/// - `source`: the decoded source rows, with what the session read of `users`
///   ([`decode`]).
/// - `new_pid`: gives each account its public id, a random UUID in a run
///   (ADR 0006). V4 compares them with what is stored, and no digest covers
///   them, so two runs of one dump report the same (data-migration.md §11.2).
/// - `parts`: the run's report, which gains the three table reports, also
///   when the step fails, and the Accounts part.
///
/// # Errors
///
/// In both modes, a rule that the legacy accounts, roles or permissions break
/// as a whole (`LegacyAccounts::check`), before anything is written, a failed
/// V10 and a failed V3 of `roles`; and every error of [`TableWriter::write`] and
/// [`TableWriter::write_links`].
pub async fn import(
    writer: &TableWriter<'_>,
    source: &Decoded<LegacyAccounts>,
    new_pid: impl Fn() -> Uuid,
    parts: &mut ReportParts,
) -> Result<()> {
    let Decoded { read, rows: source } = source;
    let checked = source.check().map_err(Error::msg)?;
    let first = parts.tables.len();
    let (users, times) = users_table(writer, read, source, &checked, new_pid)?;
    writer.write(users, Some(times), &mut parts.tables).await?;

    let table = SourceTable::from_name(LEGACY_USER_ROLES).map_err(Error::msg)?;
    let mut roles = JoinTable::new(table, source.user_roles.len(), &USER_ROLE_DIGESTS);
    roles.leave_out(checked.orphans.len());
    for row in &checked.roles {
        roles.add(JoinRow {
            key: row.key.clone(),
            row: user_roles::ActiveModel {
                user_id: Set(row.user_id),
                // By name: `check` matched the legacy row with this role.
                role_id: Set(row.given.id()),
            },
            expected: row.role_cells().into(),
        });
    }
    writer.write_links(roles, &mut parts.tables).await?;

    let table = SourceTable::from_name(LEGACY_USER_PERMISSIONS).map_err(Error::msg)?;
    let mut permissions = JoinTable::new(
        table,
        source.user_permissions.len(),
        &USER_PERMISSION_DIGESTS,
    );
    for row in &checked.permissions {
        permissions.add(JoinRow {
            key: row.key.clone(),
            row: user_permissions::ActiveModel {
                user_id: Set(row.user_id),
                permission: Set(row.given.name().to_owned()),
            },
            expected: row.permission_cells().into(),
        });
    }
    writer.write_links(permissions, &mut parts.tables).await?;

    let target = count_accounts(writer.txn).await?;
    let refused: Vec<&RowRefusal> = parts.tables[first..]
        .iter()
        .flat_map(|table| &table.refused)
        .collect();
    let (mut part, v10) = verify_accounts(source, &checked, &refused, target);
    let (roles_sequence, v3) = check_roles_sequence(writer, source).await?;
    part.roles_sequence = roles_sequence;
    // `users` first: its password hashes are what keeps anybody from trying
    // values against the digest.
    let digests: Vec<_> = parts.tables[first..]
        .iter()
        .map(|table| &table.digests)
        .collect();
    part.digest = sealed_digest(&digests);
    parts.accounts = Some(part);
    v10.map_err(Error::msg)?;
    v3.map_err(Error::msg)
}

/// V3 of the identity sequence of `roles`, which the import reads and never
/// writes: no table step sees it.
async fn check_roles_sequence(
    writer: &TableWriter<'_>,
    source: &LegacyAccounts,
) -> Result<(RolesSequence, Result<(), RolesSequenceFailure>)> {
    let table = SourceTable::from_name(LEGACY_ROLES).map_err(Error::msg)?;
    let auto_increment = writer.source.auto_increment_of(table).ok_or_else(|| {
        Error::string(
            "refusing to import: the source reports no AUTO_INCREMENT for `roles`, so V3 cannot \
             tell whether a role id would be issued again (data-migration.md §10)",
        )
    })?;
    let next_id = next_sequence_id(writer.txn, "roles").await?;
    Ok(verify_roles_sequence(source, auto_increment, next_id))
}

/// The rows of `users`, each with its revision snapshot, and what the session
/// read of the legacy `users` (`read`), with the legacy instants of each row
/// for V11.
fn users_table(
    writer: &TableWriter<'_>,
    read: &SourceRows,
    source: &LegacyAccounts,
    checked: &CheckedAccounts,
    new_pid: impl Fn() -> Uuid,
) -> Result<(
    EntityTable<users::ActiveModel, UserRevision>,
    TimesPlan<users::Model>,
)> {
    let mut table = EntityTable::new(read.clone(), &USER_DIGESTS);
    let mut expected = ExpectedTimes::new(&USER_TIME_COLUMNS);
    for user in &source.users {
        if let Err(refused) = user.check() {
            table.refuse(user.id, TargetRule::Field(refused));
            continue;
        }
        let id = user.id.get().into();
        expected
            .insert(id, user.expected_times(writer.snapshot_at))
            .map_err(Error::msg)?;
        let pid = new_pid();
        table.add(EntityRow {
            id: user.id,
            row: users::ActiveModel {
                id: Set(id),
                pid: Set(pid),
                email: Set(Some(user.email.clone())),
                name: Set(user.name.clone()),
                password_hash: Set(Some(user.password.clone())),
                must_change_password: Set(false),
                temp_password_expires_at: Set(None),
                temp_password_issued_by: Set(None),
                token_version: Set(0),
                active: Set(true),
                last_login_at: Set(None),
                totp_secret_encrypted: Set(None),
                totp_enabled_at: Set(None),
                totp_last_step: Set(None),
                anonymised_at: Set(None),
                created_at: Set(user.created_at.unwrap_or(writer.snapshot_at).into()),
                updated_at: Set(user.updated_at.unwrap_or(writer.snapshot_at).into()),
                created_by: Set(None),
                updated_by: Set(None),
                deleted_at: Set(None),
                deleted_by: Set(None),
            },
            snapshot: user.revision_snapshot(&checked.grants_of(id)),
            expected: user
                .expected_cells(&pid.to_string(), writer.snapshot_at)
                .into(),
        });
    }
    let times = TimesPlan {
        expected,
        found: stored_times,
    };
    Ok((table, times))
}

/// The id of a row read back from `users`, and its instants in the order of
/// `USER_TIME_COLUMNS`, for V11.
fn stored_times(row: &users::Model) -> (i64, Vec<Option<DateTime<Utc>>>) {
    (
        row.id,
        vec![Some(row.created_at.to_utc()), Some(row.updated_at.to_utc())],
    )
}

/// Counts what V10 compares, in the rows read back from the target.
async fn count_accounts(txn: &DatabaseTransaction) -> Result<AccountCounts> {
    let hashes: Vec<Option<String>> = users::Entity::find()
        .select_only()
        .column(users::Column::PasswordHash)
        .into_tuple()
        .all(txn)
        .await?;
    let roles: Vec<i64> = user_roles::Entity::find()
        .select_only()
        .column(user_roles::Column::RoleId)
        .into_tuple()
        .all(txn)
        .await?;
    let grants = user_permissions::Entity::find().count(txn).await?;
    Ok(AccountCounts {
        users: hashes.len(),
        other_hashes: hashes
            .iter()
            .filter(|hash| !hash.as_deref().is_some_and(is_legacy_hash))
            .count(),
        // The foreign key admits only the ids of `roles`, which the run
        // compared with the code before it began.
        roles: per_role(roles.into_iter().filter_map(Role::from_id)),
        grants: usize::try_from(grants).map_err(Error::wrap)?,
    })
}
