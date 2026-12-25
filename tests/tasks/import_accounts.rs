//! The accounts step of the `import_mysql` task (data-migration.md
//! §6.12-§6.15, §10 V10), run as Loco runs the task, from a legacy MySQL
//! database with synthetic rows into the test's own database: the imported
//! accounts with their roles, grants, revisions and activity entries, every
//! rule that stops both modes, the refused rows, and the first sign-in of an
//! imported account (parity AUTH-01, AUTH-02).
//!
//! Every account is invented, and every hash is generated here from an
//! invented password; none is a credential.

use std::{collections::BTreeSet, sync::Arc};

use axum::http::{StatusCode, header::COOKIE};
use backend3::{
    app::set_clock,
    domain::users::UserRevision,
    models::{
        activity_log, revisions, user_permissions, user_roles,
        users::{self, PasswordCheck, check_stored_password},
    },
};
use bcrypt::Version;
use chrono::TimeDelta;
use loco_rs::{app::AppContext, prelude::Uuid};
use sea_orm::{EntityTrait, QueryOrder};
use serde_json::{Value, json};

use super::{
    import_mysql::{
        Paths, Run, run_reported, target_row_counts, with_importable_source, with_source,
    },
    legacy_rows::with_legacy_rows,
};
use crate::support::{
    TestClock,
    session_refresh::{at, cookie_header, renewed_cookie, token_times},
    with_server,
};

/// The invented password of the legacy accounts: 18 characters.
const PASSWORD: &str = "helyes jelszó 2026";

/// A Laravel hash of [`PASSWORD`], at the cost 10 of every legacy hash: the
/// import refuses any other (data-migration.md §6.12).
fn legacy_hash() -> String {
    bcrypt::hash_with_result(PASSWORD, 10)
        .expect("bcrypt hash")
        .format_for_version(Version::TwoY)
}

/// The insert of the account `id`, with two NULL timestamps.
fn account(id: u32, email: &str, hash: &str) -> String {
    format!(
        "INSERT INTO users (id, name, email, password) VALUES ({id}, 'Próba Elek', '{email}', \
         '{hash}'); "
    )
}

/// Runs the task in `mode`.
async fn import(ctx: &AppContext, mode: &str) -> Run {
    run_reported(ctx, mode, &Paths::new()).await
}

/// Runs the import of `rows` in both modes, which must fail, and returns the
/// two runs, the dry run first. Neither leaves a row.
async fn failed_runs(rows: &str) -> [Run; 2] {
    with_importable_source(rows, |ctx, _url| async move {
        let runs = [import(&ctx, "dry-run").await, import(&ctx, "apply").await];
        for run in &runs {
            assert!(run.error.is_some(), "{}", run.markdown);
        }
        for (table, rows) in target_row_counts(&ctx.db).await {
            assert_eq!(rows, 0, "{table}");
        }
        runs
    })
    .await
}

/// Everything that a run wrote for people or programs to read.
fn texts(run: &Run) -> [String; 4] {
    [
        run.error.clone().unwrap_or_default(),
        run.summary.to_string(),
        run.markdown.clone(),
        run.sheet.clone(),
    ]
}

#[tokio::test]
async fn apply_imports_the_accounts_with_their_roles_and_grants() {
    let hash = legacy_hash();
    // Account 5 has two roles, 12 has none and two NULL timestamps, 30 has a
    // role, two direct grants and one NULL; the account 9 was deleted, and
    // its assignment is left. An AUTO_INCREMENT above every row.
    let rows = format!(
        "INSERT INTO users (id, name, email, password, remember_token, created_at, updated_at) \
         VALUES (30, 'Harmadik Elek', 'harom@example.test', '{hash}', NULL, \
         '2021-07-01 10:00:00', NULL), \
         (5, ' Próba  Éva ', 'Eva.Proba@Example.test', '{hash}', 'titkos-token', \
         '2019-03-31 02:30:00', '2024-10-27 02:30:15'), \
         (12, 'Második Elek', 'ketto@example.test', '{hash}', NULL, NULL, NULL); \
         ALTER TABLE users AUTO_INCREMENT = 51; \
         INSERT INTO model_has_roles (role_id, model_type, model_id) VALUES \
         (1, 'App\\\\User', 5), (3, 'App\\\\User', 5), (2, 'App\\\\User', 30), \
         (4, 'App\\\\User', 9); \
         INSERT INTO model_has_permissions (permission_id, model_type, model_id) VALUES \
         (2, 'App\\\\User', 30), (3, 'App\\\\User', 30); \
         INSERT INTO password_resets (email, token, created_at) VALUES \
         ('visszaallitas@example.test', 'titkos-reset', '2020-01-01');"
    );
    with_importable_source(&rows, |ctx, _url| async move {
        let dry_run = import(&ctx, "dry-run").await;
        assert_eq!(dry_run.error, None);
        for (table, rows) in target_row_counts(&ctx.db).await {
            assert_eq!(rows, 0, "the dry run left a row in {table}");
        }
        let run = import(&ctx, "apply").await;
        assert_eq!(run.error, None);

        assert_accounts(&ctx, &hash).await;
        assert_roles_and_grants(&ctx).await;
        assert_history(&ctx, &hash).await;
        // Both runs report the same (data-migration.md §11.2): the random
        // public ids are in no report.
        for part in ["tables", "accounts"] {
            assert_eq!(run.summary[part], dry_run.summary[part], "{part}");
        }
        assert_report(&run);
        for text in texts(&run).iter().chain(&texts(&dry_run)) {
            for value in ["example.test", "Elek", "Éva", "titkos", "$2y$", &hash[7..]] {
                assert!(!text.contains(value), "{value} in {text}");
            }
        }

        let again = import(&ctx, "apply").await;
        let message = again.error.expect("a second run");
        assert!(
            message
                .starts_with("refusing to import: the target table `users` already holds a row."),
            "{message}"
        );
    })
    .await;
}

/// The whole imported rows, but for the random `pid`, which is a v4 UUID of
/// its own per account.
async fn assert_accounts(ctx: &AppContext, hash: &str) {
    let imported = users::Entity::find()
        .order_by_asc(users::Column::Id)
        .all(&ctx.db)
        .await
        .expect("the accounts");
    let pids: BTreeSet<Uuid> = imported.iter().map(|user| user.pid).collect();
    assert_eq!(pids.len(), 3);
    assert!(pids.iter().all(|pid| pid.get_version_num() == 4));
    let account = |index: usize, id, name: &str, email: &str, created: &str, updated: &str| {
        let instant = |text: &str| text.parse().expect("RFC 3339");
        users::Model {
            id,
            pid: imported[index].pid,
            name: name.to_owned(),
            email: Some(email.to_owned()),
            password_hash: Some(hash.to_owned()),
            must_change_password: false,
            temp_password_expires_at: None,
            temp_password_issued_by: None,
            token_version: 0,
            active: true,
            last_login_at: None,
            totp_secret_encrypted: None,
            totp_enabled_at: None,
            totp_last_step: None,
            anonymised_at: None,
            created_at: instant(created),
            updated_at: instant(updated),
            created_by: None,
            updated_by: None,
            deleted_at: None,
            deleted_by: None,
        }
    };
    // UTC instants (§5.2), also for the texts that a Budapest clock never
    // shows (02:30 on 2019-03-31, the spring gap) or shows twice (02:30:15 on
    // 2024-10-27, the autumn overlap): read as Budapest wall time, the first
    // has no instant and the second two. A NULL is `snapshot_at`.
    let snapshot_at = "2026-10-23T17:01:02Z";
    assert_eq!(
        imported,
        [
            account(
                0,
                5,
                " Próba  Éva ",
                "Eva.Proba@Example.test",
                "2019-03-31T02:30:00Z",
                "2024-10-27T02:30:15Z"
            ),
            account(
                1,
                12,
                "Második Elek",
                "ketto@example.test",
                snapshot_at,
                snapshot_at
            ),
            account(
                2,
                30,
                "Harmadik Elek",
                "harom@example.test",
                "2021-07-01T10:00:00Z",
                snapshot_at
            ),
        ]
    );
}

/// Both roles of account 5, none of account 12, and no row of account 9.
async fn assert_roles_and_grants(ctx: &AppContext) {
    let roles: Vec<(i64, i64)> = user_roles::Entity::find()
        .order_by_asc(user_roles::Column::UserId)
        .order_by_asc(user_roles::Column::RoleId)
        .all(&ctx.db)
        .await
        .expect("the roles")
        .into_iter()
        .map(|row| (row.user_id, row.role_id))
        .collect();
    assert_eq!(roles, [(5, 1), (5, 3), (30, 2)]);
    let grants: Vec<(i64, String)> = user_permissions::Entity::find()
        .order_by_asc(user_permissions::Column::Permission)
        .all(&ctx.db)
        .await
        .expect("the grants")
        .into_iter()
        .map(|row| (row.user_id, row.permission))
        .collect();
    assert_eq!(
        grants,
        [
            (30, "edit canteens".to_owned()),
            (30, "edit events".to_owned())
        ]
    );
}

/// One `import` revision per account, with the allow-list of ADR 0011 §4 and
/// the stored state, and one activity entry per table. No hash and no token
/// is in either.
async fn assert_history(ctx: &AppContext, hash: &str) {
    let revisions = revisions::Entity::find()
        .order_by_asc(revisions::Column::EntityId)
        .all(&ctx.db)
        .await
        .expect("revisions");
    let ids: Vec<(&str, i64, &str)> = revisions
        .iter()
        .map(|row| (row.entity_type.as_str(), row.entity_id, row.reason.as_str()))
        .collect();
    assert_eq!(
        ids,
        [5, 12, 30].map(|id| ("users", id, "import")),
        "one revision per account"
    );
    assert_eq!(
        revisions[2].snapshot,
        json!({
            "name": "Harmadik Elek",
            "email": "harom@example.test",
            "active": true,
            "roles": ["secretary"],
            "extra_permissions": ["edit canteens", "edit events"],
        })
    );
    for revision in &revisions {
        let user = users::Entity::find_by_id(revision.entity_id)
            .one(&ctx.db)
            .await
            .expect("the account")
            .expect("imported");
        let grants = user.grants(&ctx.db).await.expect("the grants");
        assert_eq!(
            revision.read_snapshot::<UserRevision>(),
            Ok(user.revision_snapshot(&grants))
        );
    }

    let entries = activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("entries");
    let counts: Vec<Value> = entries[..3]
        .iter()
        .map(|entry| {
            let details = entry.details.as_ref().expect("details");
            json!([
                entry.entity_type,
                details["source_table"],
                details["source_rows"],
                details["rows"]
            ])
        })
        .collect();
    assert_eq!(
        counts,
        [
            json!(["users", "users", 3, 3]),
            json!(["user_roles", "model_has_roles", 4, 3]),
            json!(["user_permissions", "model_has_permissions", 2, 2]),
        ]
    );
    let history = format!("{revisions:?}{entries:?}");
    for value in ["$2y$", &hash[7..], "titkos"] {
        assert!(!history.contains(value), "{value} in {history}");
    }
}

/// The three table reports and the Accounts part, which hold counts.
fn assert_report(run: &Run) {
    assert_eq!(
        run.table_without_digests("users"),
        json!({
            "table": "users", "source_table": "users", "source_rows": 3, "rows": 3,
            "dropped": [], "dropped_rows": 0, "merged": [], "refused": [], "exempted": [],
            "next_id": 51,
            "checks": {
                "V1": "passed", "V2": "passed", "V3": "passed", "V4": "passed", "V11": "passed",
            },
            "files": null,
        })
    );
    assert_eq!(
        run.table_without_digests("user_roles"),
        json!({
            "table": "user_roles", "source_table": "model_has_roles", "source_rows": 4, "rows": 3,
            "dropped": [], "dropped_rows": 1, "merged": [], "refused": [], "exempted": [],
            "next_id": null, "checks": { "V1": "passed", "V4": "passed" }, "files": null,
        })
    );
    assert_eq!(run.table_without_digests("user_permissions")["rows"], 2);
    let role = |role: &str, source: usize, dropped: usize| {
        json!({
            "role": role, "source": source, "dropped_orphans": dropped,
            "imported": source - dropped,
        })
    };
    // The digest over every account: the salt of each hash is in it, so it
    // differs from run to run of this test, and the caller compares it.
    let mut accounts = run.summary["accounts"].clone();
    let digest = accounts
        .as_object_mut()
        .and_then(|accounts| accounts.remove("digest"));
    assert_eq!(
        digest.as_ref().and_then(Value::as_str).map(str::len),
        Some(64)
    );
    assert_eq!(
        accounts,
        json!({
            "source_users": 3, "users": 3, "users_without_role": 1, "null_timestamps": 3,
            "roles": [
                role("writer", 1, 0), role("secretary", 1, 0), role("supervisor", 1, 0),
                role("admin", 1, 1),
            ],
            "source_grants": 2, "grants": 2,
            "skipped_role_permissions": [
                { "role": "secretary", "permission": "edit newsletter" },
                { "role": "admin", "permission": "edit newsletter" },
            ],
            "v10": "passed",
            // The four roles, and the fixture's AUTO_INCREMENT after them.
            "roles_sequence": { "next_id": 5, "v3": "passed" },
        })
    );
}

/// Runs both modes over `rows`, which break one rule that the legacy
/// accounts, roles and permissions must meet as a whole, and checks that
/// each mode stops alike before a table is written, with the one line
/// `problem`, which names rows and no one's data.
///
/// - `rows`: the legacy rows, beside the roles and permissions.
/// - `hash`: the hash in `rows`, which no text may show.
/// - `problem`: the refusal's one line.
///
/// One test per rule, so that nextest runs them side by side and a failure
/// names its rule.
async fn assert_stops_both_modes(rows: &str, hash: &str, problem: &str) {
    for run in failed_runs(rows).await {
        let message = run.error.clone().expect("a failed run");
        assert!(
            message.starts_with(
                "refusing to import: the legacy accounts, roles or permissions are not what the \
                 import expects (data-migration.md §6.12-§6.15)."
            ),
            "{message}"
        );
        // The one problem.
        assert!(
            message.ends_with(&format!("(ADR 0017 §4):\n- {problem}")),
            "{problem}: {message}"
        );
        assert_eq!(run.summary["tables"], json!([]), "{problem}");
        assert_eq!(run.summary["accounts"], Value::Null, "{problem}");
        for text in texts(&run) {
            for value in ["itkos", "ITKOS", &hash[7..]] {
                assert!(!text.contains(value), "{value} in {text}");
            }
        }
    }
}

/// The account 1, whose address the rows of a test must not show.
fn secret_account(hash: &str) -> String {
    account(1, "titkos@example.test", hash)
}

#[tokio::test]
async fn two_addresses_equal_but_for_case_stop_both_modes() {
    let hash = legacy_hash();
    // A source restored without its unique key: under the legacy collation it
    // would have refused the second address.
    let rows = format!(
        "ALTER TABLE users DROP INDEX users_email_unique; {}{}",
        secret_account(&hash),
        account(2, "TITKOS@example.test", &hash)
    );
    assert_stops_both_modes(
        &rows,
        &hash,
        "`users` ids 1, 2 have the same e-mail address, apart from its case",
    )
    .await;
}

#[tokio::test]
async fn a_bcrypt_string_of_another_variant_stops_both_modes() {
    let hash = legacy_hash();
    let rows = account(3, "titkos@example.test", &hash.replacen("$2y$", "$2a$", 1));
    assert_stops_both_modes(
        &rows,
        &hash,
        "`users` id 3: the password is not a 60-character $2y$10$ bcrypt hash",
    )
    .await;
}

/// A cost that bcrypt takes, but at another price than the sign-in's dummy
/// hash (data-migration.md §6.12).
#[tokio::test]
async fn a_bcrypt_string_of_another_cost_stops_both_modes() {
    let hash = legacy_hash();
    let rows = account(
        4,
        "titkos@example.test",
        &hash.replacen("$2y$10$", "$2y$12$", 1),
    );
    assert_stops_both_modes(
        &rows,
        &hash,
        "`users` id 4: the password is not a 60-character $2y$10$ bcrypt hash",
    )
    .await;
}

#[tokio::test]
async fn a_role_assignment_of_another_model_stops_both_modes() {
    let hash = legacy_hash();
    let rows = format!(
        "{}INSERT INTO model_has_roles (role_id, model_type, model_id) VALUES \
         (1, 'App\\\\Titkos', 1);",
        secret_account(&hash)
    );
    assert_stops_both_modes(
        &rows,
        &hash,
        "`model_has_roles` role_id 1, model_id 1: its model_type is not App\\User",
    )
    .await;
}

#[tokio::test]
async fn a_direct_grant_of_another_model_stops_both_modes() {
    let hash = legacy_hash();
    let rows = format!(
        "{}INSERT INTO model_has_permissions (permission_id, model_type, model_id) VALUES \
         (2, 'App\\\\Titkos', 1);",
        secret_account(&hash)
    );
    assert_stops_both_modes(
        &rows,
        &hash,
        "`model_has_permissions` permission_id 2, model_id 1: its model_type is not App\\User",
    )
    .await;
}

#[tokio::test]
async fn a_direct_grant_of_the_retired_permission_stops_both_modes() {
    let hash = legacy_hash();
    let rows = format!(
        "{}INSERT INTO model_has_permissions (permission_id, model_type, model_id) VALUES \
         (5, 'App\\\\User', 1);",
        secret_account(&hash)
    );
    assert_stops_both_modes(
        &rows,
        &hash,
        "`model_has_permissions` permission_id 5, model_id 1: its permission is none of the 8 \
         legacy permissions that ADR 0007 keeps",
    )
    .await;
}

#[tokio::test]
async fn another_role_stops_both_modes() {
    assert_stops_both_modes(
        "INSERT INTO roles (id, name, guard_name) VALUES (5, 'titkos', 'web');",
        &legacy_hash(),
        "`roles` id 5 is none of the 4 legacy roles, with their ids and the guard `web`",
    )
    .await;
}

#[tokio::test]
async fn another_permission_stops_both_modes() {
    assert_stops_both_modes(
        "INSERT INTO permissions (id, name, guard_name) VALUES (10, 'titkos', 'web');",
        &legacy_hash(),
        "`permissions` id 10 is none of the 9 legacy permissions, once each and with the guard \
         `web`",
    )
    .await;
}

#[tokio::test]
async fn another_role_link_stops_both_modes() {
    assert_stops_both_modes(
        "INSERT INTO role_has_permissions (permission_id, role_id) VALUES (2, 1);",
        &legacy_hash(),
        "`role_has_permissions` permission_id 2, role_id 1 is none of the 20 legacy links",
    )
    .await;
}

/// A legacy database without the roles and permissions, such as the compose
/// source's own, is refused with every one that is missing.
#[tokio::test]
async fn a_source_without_roles_and_permissions_is_refused() {
    let rows = "TRUNCATE TABLE roles; TRUNCATE TABLE permissions; \
                TRUNCATE TABLE role_has_permissions;";
    for run in failed_runs(rows).await {
        let message = run.error.expect("a failed run");
        for problem in [
            "\n- `roles` has no role `writer` with the id 1 and the guard `web`",
            "\n- `permissions` has no permission `edit authors` with the guard `web`",
            "\n- `role_has_permissions` does not give the role `admin` the permission `edit users`",
        ] {
            assert!(message.contains(problem), "{problem} in {message}");
        }
    }
}

/// A row that a rule of the target refuses is collected by a dry run and
/// stops `apply`: an account without a name and one whose address no sign-in
/// takes, with their roles, which the foreign key then refuses, and a direct
/// grant of a deleted account. V10 describes what the dry run wrote.
#[tokio::test]
async fn a_dry_run_lists_every_refused_row_and_apply_stops_at_the_first() {
    let hash = legacy_hash();
    let rows = format!(
        "{}{}INSERT INTO users (id, name, email, password) VALUES (3, '  ', 'titkos@example.test', \
         '{hash}'); \
         INSERT INTO model_has_roles (role_id, model_type, model_id) VALUES \
         (1, 'App\\\\User', 1), (1, 'App\\\\User', 3); \
         INSERT INTO model_has_permissions (permission_id, model_type, model_id) VALUES \
         (2, 'App\\\\User', 1), (2, 'App\\\\User', 44);",
        account(1, "egy@example.test", &hash),
        account(2, "titkos", &hash),
    );
    let [dry_run, apply] = failed_runs(&rows).await;
    let message = dry_run.error.clone().expect("a failed dry run");
    assert!(
        message.starts_with("a rule of the target refuses 4 rows"),
        "{message}"
    );
    for problem in [
        "\n- `users` id 2 is refused by field rule: email",
        "\n- `users` id 3 is refused by field rule: name",
        "\n- `user_roles` role_id 1, model_id 3 is refused by FOREIGN KEY ",
        "\n- `user_permissions` permission_id 2, model_id 44 is refused by FOREIGN KEY ",
    ] {
        assert!(message.contains(problem), "{problem} in {message}");
    }
    let accounts = &dry_run.summary["accounts"];
    assert_eq!(
        (&accounts["users"], &accounts["grants"], &accounts["v10"]),
        (&json!(1), &json!(1), &json!("passed"))
    );

    let message = apply.error.clone().expect("apply stops");
    assert!(
        message.starts_with("refusing to import: `users` id 2 is refused by field rule: email"),
        "{message}"
    );
    for text in texts(&dry_run).iter().chain(&texts(&apply)) {
        assert!(!text.contains("titkos"), "{text}");
    }
}

/// `snapshot_at` may not precede an account's timestamp, as any other of the
/// source (data-migration.md §4.1).
#[tokio::test]
async fn an_account_changed_after_snapshot_at_stops_the_run() {
    let rows = format!(
        "INSERT INTO users (id, name, email, password, updated_at) VALUES (1, 'Próba Elek', \
         'egy@example.test', '{}', '2026-10-23 17:01:03');",
        legacy_hash()
    );
    for run in failed_runs(&rows).await {
        let message = run.error.expect("a failed run");
        assert!(message.contains("`users`.`updated_at`"), "{message}");
        assert!(message.contains("2026-10-23T17:01:03Z"), "{message}");
    }
}

/// ADR 0006 §1, §4: an imported account signs in with its old password,
/// which stores an Argon2id hash in place of the bcrypt one, and its session
/// is renewed while it is used.
#[tokio::test]
async fn an_imported_account_signs_in_is_rehashed_and_gets_the_sliding_session() {
    let rows = format!(
        "{}INSERT INTO model_has_roles (role_id, model_type, model_id) VALUES \
         (3, 'App\\\\User', 7);",
        account(7, "Regi.Szerkeszto@example.test", &legacy_hash())
    );
    with_legacy_rows(&rows, |url| async move {
        // At the system clock, which Loco's token expiry uses too.
        with_server(|server, ctx| async move {
            let run = import(&with_source(&ctx, &url), "apply").await;
            assert_eq!(run.error, None);

            let signed_in = server
                .post("/api/admin/auth/login")
                .json(&json!({ "email": "regi.szerkeszto@example.test", "password": PASSWORD }))
                .await;
            assert_eq!(signed_in.status_code(), StatusCode::OK);
            assert_eq!(signed_in.text(), r#"{"step":"done"}"#);
            let user = users::Entity::find_by_id(7)
                .one(&ctx.db)
                .await
                .expect("the account")
                .expect("imported");
            let hash = user.password_hash.as_deref().expect("a hash");
            assert!(hash.starts_with("$argon2id$"), "{hash}");
            assert_eq!(
                check_stored_password(Some(hash), PASSWORD),
                PasswordCheck::Matches
            );
            assert!(user.last_login_at.is_some());

            // Half an hour before the session ends, a request renews it.
            let session = renewed_cookie(&signed_in).expect("a session cookie");
            let ends = at(token_times(&ctx, &session.token).expires_at);
            let later = TestClock::new(ends - TimeDelta::minutes(30));
            set_clock(&ctx, Arc::new(later));
            let me = server
                .get("/api/admin/auth/me")
                .add_header(COOKIE, cookie_header(&session.token))
                .await;
            assert_eq!(me.status_code(), StatusCode::OK);
            let me_body = me.json::<Value>();
            assert_eq!(me_body["scope"], "admin");
            assert_eq!(me_body["roles"], json!(["supervisor"]));
            let renewed = renewed_cookie(&me).expect("a renewed session");
            // The full lifetime again. Not compared by token: Loco signs the new
            // `exp` from the system clock, which may still show the same second.
            assert_eq!((session.max_age, renewed.max_age), (7200, 7200));
        })
        .await;
    })
    .await;
}

/// data-migration.md §10 V3, of the identity sequence of `roles`, which the
/// import does not write: a target whose sequence would give a role id again
/// that MySQL issued fails both modes, naming the table, and the report says
/// so. The legacy `roles` had a role 7 once, so its `AUTO_INCREMENT` is 8.
#[tokio::test]
async fn a_roles_sequence_behind_the_legacy_one_fails_the_run() {
    let hash = legacy_hash();
    let rows = format!(
        "{}ALTER TABLE roles AUTO_INCREMENT = 8;",
        account(5, "egy@example.test", &hash)
    );
    let runs = failed_runs(&rows).await;
    for run in &runs {
        assert_eq!(
            run.error.as_deref(),
            Some(
                "refusing to import: V3 failed for `roles`: its sequence gives 5 next, but the \
                 greatest id is 4 and the legacy AUTO_INCREMENT is 8 (data-migration.md §10). The \
                 import does not write `roles`: the migration that seeds it sets its sequence \
                 (ADR 0007 §3)"
            )
        );
        let accounts = &run.summary["accounts"];
        assert_eq!(
            accounts["roles_sequence"],
            json!({ "next_id": 5, "v3": "failed" })
        );
        assert_eq!(accounts["v10"], "passed");
        assert!(
            run.markdown
                .contains("The id that the sequence of roles gives next: 5 (V3: failed)."),
            "{}",
            run.markdown
        );
    }
}

/// data-migration.md §11.3: the report has no digest of a row or a column of
/// the three tables, and one digest over all of them, which is then the only
/// member that shows a change of theirs. So each of the three has its case
/// here: another name, a role that another account has, and another direct
/// permission, each with the counts as they were.
#[tokio::test]
async fn the_report_seals_the_accounts_under_one_digest() {
    let hash = legacy_hash();
    let source = |name: &str, with_role: u32, permission: u32| {
        format!(
            "{}{}INSERT INTO model_has_roles (role_id, model_type, model_id) VALUES \
             (1, 'App\\\\User', {with_role}); \
             INSERT INTO model_has_permissions (permission_id, model_type, model_id) VALUES \
             ({permission}, 'App\\\\User', 5);",
            account(5, "egy@example.test", &hash).replace("Próba Elek", name),
            account(6, "ketto@example.test", &hash)
        )
    };
    let report = async |rows: String| {
        let run = with_importable_source(
            &rows,
            |ctx, _url| async move { import(&ctx, "apply").await },
        )
        .await;
        assert_eq!(run.error, None);
        for table in ["users", "user_roles", "user_permissions"] {
            let table = run.table(table);
            assert_eq!(table["sealed"], true, "{table}");
            assert_eq!(table["row_digests"], Value::Null, "{table}");
        }
        let mut accounts = run.summary["accounts"].clone();
        let digest = accounts["digest"].take();
        (digest, accounts, run.summary["tables"].clone())
    };

    // Permission 2 is `edit events` and 3 `edit canteens`, two grants that
    // the import keeps.
    let (digest, counts, tables) = report(source("Próba Elek", 5, 2)).await;
    assert_eq!(digest.as_str().map(str::len), Some(64), "{digest}");
    let again = report(source("Próba Elek", 5, 2)).await;
    assert_eq!(
        (&again.0, &again.1, &again.2),
        (&digest, &counts, &tables),
        "the same source gives the same report"
    );
    for (changed, rows) in [
        ("a name", source("Próba Éva", 5, 2)),
        ("the account that has the role", source("Próba Elek", 6, 2)),
        ("a direct permission", source("Próba Elek", 5, 3)),
    ] {
        let other = report(rows).await;
        assert_ne!(other.0, digest, "{changed}: the digest does not show it");
        assert_eq!(
            (&other.1, &other.2),
            (&counts, &tables),
            "{changed}: another member shows it too"
        );
    }
}
