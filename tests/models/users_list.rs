//! The reads of the „Felhasználók” screens (parity RBAC-02, NEW-10; ADR 0006
//! §7, ADR 0011 §3): the list holds live accounts, deactivated ones included,
//! in the order and with the filters of `domain::users::LIST`; the record
//! finder also answers an account in the trash and never an anonymised one;
//! and the roles and extra grants of a page come back by account. Rows are
//! written in SQL with explicit ids. Every account is invented.

use backend3::{
    domain::{
        authz::{AccountGrants, Permission, Role},
        list_query,
        users::LIST,
    },
    models::users::Model,
};
use loco_rs::{app::AppContext, model::ModelError};
use sea_orm::ConnectionTrait;

use crate::support::with_app;

/// Runs one SQL statement.
async fn sql(ctx: &AppContext, statement: &str) {
    ctx.db
        .execute_unprepared(statement)
        .await
        .unwrap_or_else(|error| panic!("{statement}: {error}"));
}

/// Inserts a live, active account with an explicit id and the last sign-in
/// `last_login_at`, RFC 3339 text or `None` for never.
async fn account(ctx: &AppContext, id: i64, name: &str, email: &str, last_login_at: Option<&str>) {
    let last_login_at = last_login_at.map_or("NULL".to_owned(), |at| format!("'{at}'"));
    sql(
        ctx,
        &format!(
            "INSERT INTO users (id, pid, name, email, last_login_at) VALUES \
             ({id}, gen_random_uuid(), '{name}', '{email}', {last_login_at})"
        ),
    )
    .await;
}

/// The ids of a page of the accounts' list for `raw`, after checking that the
/// total counts them all.
async fn listed(ctx: &AppContext, raw: &str) -> Vec<i64> {
    let query =
        list_query::parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
    let page = Model::list_live_page(&ctx.db, &query)
        .await
        .unwrap_or_else(|error| panic!("{raw}: {error}"));
    assert_eq!(page.total, page.rows.len() as u64, "{raw}");
    page.rows.iter().map(|row| row.id).collect()
}

/// Six accounts: 1 to 4 live and active, 5 in the trash, 6 anonymised.
async fn accounts(ctx: &AppContext) {
    account(
        ctx,
        1,
        "Zsiga Próba",
        "elso@example.test",
        Some("2026-08-31T21:59:59Z"),
    )
    .await;
    // The first instant of 1 September in Budapest.
    account(
        ctx,
        2,
        "Csilla Próba",
        "masodik@example.test",
        Some("2026-08-31T22:00:00Z"),
    )
    .await;
    account(ctx, 3, "Cukor Próba", "harmadik@example.test", None).await;
    account(ctx, 4, "Cukor Próba", "negyedik@peldak.test", None).await;
    account(ctx, 5, "Lomtár Próba", "lomtar@example.test", None).await;
    account(ctx, 6, "Törölt felhasználó", "torolt@example.test", None).await;
    for statement in [
        "UPDATE users SET deleted_at = '2026-11-15T08:00:00Z' WHERE id IN (5, 6)",
        "UPDATE users SET anonymised_at = '2026-11-16T08:00:00Z', email = NULL, active = false \
         WHERE id = 6",
        "INSERT INTO user_roles (user_id, role_id) VALUES (1, 1), (1, 3), (2, 1), (3, 4), (5, 1)",
        "INSERT INTO user_permissions (user_id, permission) VALUES \
         (2, 'view logs'), (3, 'edit users'), (3, 'edit posts'), (5, 'view logs')",
    ] {
        sql(ctx, statement).await;
    }
}

#[tokio::test]
async fn the_list_is_the_live_accounts_in_the_hungarian_alphabet() {
    with_app(|_router, ctx| async move {
        accounts(&ctx).await;
        // „cs” follows every „c…”, „zs” comes last, and of two equal names
        // the higher id comes first. Neither 5 nor 6 is listed.
        assert_eq!(listed(&ctx, "").await, [4, 3, 2, 1]);
        assert_eq!(listed(&ctx, "sort=name&order=DESC").await, [1, 2, 4, 3]);
        assert_eq!(listed(&ctx, "sort=email&order=ASC").await, [1, 3, 2, 4]);
        assert_eq!(listed(&ctx, "id=1&id=5&id=6").await, [1]);

        // A deactivated account is live.
        sql(&ctx, "UPDATE users SET active = false WHERE id = 2").await;
        assert_eq!(listed(&ctx, "sort=active&order=ASC").await, [2, 4, 3, 1]);
    })
    .await;
}

#[tokio::test]
async fn the_ten_words_come_in_hungarian_order() {
    // ADR 0020's ten words, inserted in neither the Hungarian nor the byte
    // order, so their ids give another order.
    with_app(|_router, ctx| async move {
        let inserted = [
            "zsák", "alma", "óra", "csiga", "őz", "cukor", "zúgó", "olló", "ábra", "öröm",
        ];
        for (id, name) in (1..).zip(inserted) {
            account(&ctx, id, name, &format!("{id}@example.test"), None).await;
        }
        // ábra, alma, cukor, csiga, olló, óra, öröm, őz, zúgó, zsák.
        assert_eq!(listed(&ctx, "").await, [9, 2, 6, 4, 8, 3, 10, 5, 7, 1]);
    })
    .await;
}

#[tokio::test]
async fn the_id_filter_reads_more_than_a_default_page() {
    with_app(|_router, ctx| async move {
        sql(
            &ctx,
            "INSERT INTO users (id, pid, name, email) SELECT n, gen_random_uuid(), 'Próba', \
             n || '@example.test' FROM generate_series(1, 40) n",
        )
        .await;
        let ids: Vec<String> = (1..=30).map(|id| format!("id={id}")).collect();
        let found = listed(&ctx, &format!("perPage=100&{}", ids.join("&"))).await;
        assert_eq!(found, (1..=30).rev().collect::<Vec<i64>>());
    })
    .await;
}

#[tokio::test]
async fn never_signed_in_sorts_before_the_oldest_sign_in() {
    with_app(|_router, ctx| async move {
        accounts(&ctx).await;
        assert_eq!(
            listed(&ctx, "sort=last_login_at&order=ASC").await,
            [4, 3, 1, 2]
        );
        assert_eq!(
            listed(&ctx, "sort=last_login_at&order=DESC").await,
            [2, 1, 4, 3]
        );
    })
    .await;
}

#[tokio::test]
async fn each_filter_narrows_the_list() {
    with_app(|_router, ctx| async move {
        accounts(&ctx).await;
        for (raw, expected) in [
            // The name or the address, whatever the case and accents.
            ("q=CSILLA", &[2][..]),
            ("q=proba", &[4, 3, 2, 1]),
            ("q=peldak.test", &[4]),
            // Account 1 holds two roles and is listed once.
            ("role=writer", &[2, 1]),
            ("role=supervisor", &[1]),
            ("role=admin", &[3]),
            ("role=secretary", &[]),
            // The extra grants only: account 3 holds every permission
            // through the admin role, but `view logs` was not given to it.
            ("extra_permission=view+logs", &[2]),
            ("extra_permission=edit+posts", &[3]),
            ("extra_permission=manage+media", &[]),
            ("never_signed_in=true", &[4, 3]),
            // Before the start of the day in Budapest, not in UTC; an
            // account that never signed in is not before any day.
            ("last_login_before=2026-08-31", &[]),
            ("last_login_before=2026-09-01", &[1]),
            ("last_login_before=2026-09-02", &[2, 1]),
            // Together they narrow.
            ("role=writer&last_login_before=2026-09-01", &[1]),
            ("never_signed_in=true&extra_permission=edit+users", &[3]),
            ("never_signed_in=true&last_login_before=2026-09-02", &[]),
        ] {
            assert_eq!(listed(&ctx, raw).await, expected, "{raw}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_record_finder_answers_the_trash_but_no_anonymised_account() {
    with_app(|_router, ctx| async move {
        accounts(&ctx).await;
        for id in [1, 5] {
            let found = Model::find_not_anonymised_by_id(&ctx.db, id)
                .await
                .unwrap_or_else(|error| panic!("{id}: {error}"));
            assert_eq!(found.id, id);
            assert_eq!(found.deleted_at.is_some(), id == 5);
        }
        for id in [6, 7, 0, -1] {
            assert!(
                matches!(
                    Model::find_not_anonymised_by_id(&ctx.db, id).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{id}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_grants_of_a_page_are_each_account_s_own() {
    with_app(|_router, ctx| async move {
        accounts(&ctx).await;
        let rows = Model::find_live().all(&ctx.db).await.expect("accounts");
        let grants = Model::grants_of(&ctx.db, &rows).await.expect("grants");
        assert_eq!(grants.keys().copied().collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(
            grants[&1],
            AccountGrants {
                roles: [Role::Writer, Role::Supervisor].into(),
                extra: [].into(),
            }
        );
        assert_eq!(
            grants[&3],
            AccountGrants {
                roles: [Role::Admin].into(),
                extra: [Permission::EditPosts, Permission::EditUsers].into(),
            }
        );
        assert_eq!(grants[&4], AccountGrants::default());
        // What the one-account read answers.
        for row in &rows {
            assert_eq!(grants[&row.id], row.grants(&ctx.db).await.expect("grants"));
        }
        assert!(
            Model::grants_of(&ctx.db, &[])
                .await
                .expect("no accounts")
                .is_empty()
        );
        // The accounts that a page does not hold are not read.
        let one = Model::grants_of(&ctx.db, &rows[..1]).await.expect("one");
        assert_eq!(one.len(), 1);
    })
    .await;
}
