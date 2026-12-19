//! The stale-save guard on the locked row (`models::stale_save`, ADR 0064),
//! for each entity that an admin form edits: the labels, the authors, the
//! posts, the pages, the menu items, the dishes, the colleagues, the accounts,
//! the events, the Diáktoll issues, the partner banners, the canteen days and
//! the notices. The site settings compare on their own row, which may not
//! exist yet, so `tests/models/site_settings.rs` checks theirs.
//!
//! `lock_and_check` lets a save based on the stored version through and
//! refuses one based on any other version, older or not, with the
//! `RecordChanged` that the write contract answers `409 record_changed`;
//! a save that overwrites on purpose goes through whatever is stored; a
//! record that is missing or in the trash is `EntityNotFound` whatever the
//! version. A save that meets another save's uncommitted change of the row
//! waits for its lock, and once the other commits it compares with the
//! version that the other wrote, so it is refused; once the other rolls
//! back, it goes through. Every row is invented and written straight into
//! its table.

use backend3::{
    domain::authz::Role,
    models::{
        authors, banners, canteen_days, colleagues, diaktoll_issues, dishes, events, labels,
        menu_items, notices, pages, posts,
        stale_save::{self, BasedOn, RecordChanged, Versioned, lock_and_check},
        users,
    },
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{app::AppContext, model::ModelError};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, Statement,
    TransactionTrait,
};

use crate::support::{
    admin_probe::account_with,
    concurrent::{commit_once_one_waits, until_one_waits, with_second_pool},
    with_app,
};

/// An entity under the guard, with the table that its rows live in.
#[derive(Debug, Clone, Copy)]
enum Table {
    Labels,
    Authors,
    Posts,
    Pages,
    MenuItems,
    Dishes,
    Colleagues,
    Users,
    Events,
    DiaktollIssues,
    Banners,
    CanteenDays,
    Notices,
}

impl Table {
    const ALL: [Self; 13] = [
        Self::Labels,
        Self::Authors,
        Self::Posts,
        Self::Pages,
        Self::MenuItems,
        Self::Dishes,
        Self::Colleagues,
        Self::Users,
        Self::Events,
        Self::DiaktollIssues,
        Self::Banners,
        Self::CanteenDays,
        Self::Notices,
    ];

    /// The table's name.
    const fn name(self) -> &'static str {
        match self {
            Self::Labels => "labels",
            Self::Authors => "authors",
            Self::Posts => "posts",
            Self::Pages => "pages",
            Self::MenuItems => "menu_items",
            Self::Dishes => "dishes",
            Self::Colleagues => "colleagues",
            Self::Users => "users",
            Self::Events => "events",
            Self::DiaktollIssues => "diaktoll_issues",
            Self::Banners => "banners",
            Self::CanteenDays => "canteen_days",
            Self::Notices => "notices",
        }
    }

    /// Writes a live record and returns its id.
    async fn insert(self, ctx: &AppContext, number: u32) -> i64 {
        let sql = match self {
            Self::Labels => format!(
                "INSERT INTO labels (name, color) VALUES ('Próba {number}', '#1E88E5') RETURNING id"
            ),
            Self::Authors => {
                format!("INSERT INTO authors (name) VALUES ('Próba szakkör {number}') RETURNING id")
            }
            Self::Posts => format!(
                "INSERT INTO posts (title, color, content_text, preview_token, published, \
                 featured) VALUES ('Hír {number}', '#1E88E5', '', 'token-{number}', false, \
                 false) RETURNING id"
            ),
            Self::Pages => format!(
                "INSERT INTO pages (title, slug) VALUES ('Oldal {number}', 'oldal-{number}') \
                 RETURNING id"
            ),
            // A top-level internal link, each at its own position.
            Self::MenuItems => format!(
                "INSERT INTO menu_items (name, kind, link, position) \
                 VALUES ('Menüpont {number}', 'internal_link', '/hirek', {number}) \
                 RETURNING id"
            ),
            Self::Dishes => format!(
                "INSERT INTO dishes (name, course) VALUES ('Étel {number}', 1) RETURNING id"
            ),
            Self::Colleagues => format!(
                "INSERT INTO colleagues (name, category) VALUES ('Próba {number}', 1) RETURNING id"
            ),
            // One hour on a September morning, each on its own day.
            Self::Events => format!(
                "INSERT INTO events (title, color, starts_at, ends_at) \
                 VALUES ('Esemény {number}', '#1E88E5', \
                 TIMESTAMPTZ '2026-09-01 06:00:00+00' + interval '{number} days', \
                 TIMESTAMPTZ '2026-09-01 07:00:00+00' + interval '{number} days') \
                 RETURNING id"
            ),
            // Each on its own Budapest midnight.
            Self::DiaktollIssues => format!(
                "INSERT INTO diaktoll_issues (title, date, pdf) \
                 VALUES ('Szám {number}', \
                 TIMESTAMPTZ '2026-01-01 23:00:00+00' + interval '{number} days', \
                 'uploads/diaktoll/{number}.pdf') RETURNING id"
            ),
            // Each at its own place in the one list of banners.
            Self::Banners => format!(
                "INSERT INTO banners (image, alt, link, position) \
                 VALUES ('uploads/partner-{number}.png', 'Partner {number}', '/', {number}) \
                 RETURNING id"
            ),
            // Each on its own Budapest midnight, without dishes: the guard
            // reads the day's row only.
            Self::CanteenDays => format!(
                "INSERT INTO canteen_days (date) \
                 VALUES (TIMESTAMPTZ '2026-01-01 23:00:00+00' + interval '{number} days') \
                 RETURNING id"
            ),
            Self::Notices => format!(
                "INSERT INTO notices (message, priority) VALUES ('Értesítés {number}', 'low') \
                 RETURNING id"
            ),
            Self::Users => {
                let email = format!("proba{number}@example.test");
                return account_with(ctx, &email, &[Role::Writer], &[], |_| {})
                    .await
                    .id;
            }
        };
        ctx.db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"))
            .expect("one row")
            .try_get_by_index(0)
            .expect("an id")
    }

    /// The stored version of record `id`.
    async fn version(self, db: &impl ConnectionTrait, id: i64) -> DateTime<Utc> {
        let sql = format!("SELECT updated_at FROM {} WHERE id = {id}", self.name());
        let stored: DateTime<Utc> = db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"))
            .expect("the row")
            .try_get_by_index(0)
            .expect("an instant");
        stored
    }

    /// Runs `sql` on record `id`, with `{table}` and `{id}` in it replaced.
    async fn change(self, db: &impl ConnectionTrait, id: i64, sql: &str) {
        let sql = sql
            .replace("{table}", self.name())
            .replace("{id}", &id.to_string());
        db.execute_unprepared(&sql)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
    }

    /// [`lock_and_check`] of this entity in a transaction of its own, which
    /// is rolled back.
    async fn check(
        self,
        db: &DatabaseConnection,
        id: i64,
        based_on: BasedOn,
    ) -> Result<(), ModelError> {
        let txn = db.begin().await.expect("begin");
        let outcome = self.check_in(&txn, id, based_on).await;
        txn.rollback().await.expect("roll back");
        outcome
    }

    /// [`lock_and_check`] of this entity in `txn`.
    async fn check_in(
        self,
        txn: &DatabaseTransaction,
        id: i64,
        based_on: BasedOn,
    ) -> Result<(), ModelError> {
        match self {
            Self::Labels => lock_and_check::<labels::Entity>(txn, id, based_on).await,
            Self::Authors => lock_and_check::<authors::Entity>(txn, id, based_on).await,
            Self::Posts => lock_and_check::<posts::Entity>(txn, id, based_on).await,
            Self::Pages => lock_and_check::<pages::Entity>(txn, id, based_on).await,
            Self::MenuItems => lock_and_check::<menu_items::Entity>(txn, id, based_on).await,
            Self::Dishes => lock_and_check::<dishes::Entity>(txn, id, based_on).await,
            Self::Colleagues => lock_and_check::<colleagues::Entity>(txn, id, based_on).await,
            Self::Users => lock_and_check::<users::Entity>(txn, id, based_on).await,
            Self::Events => lock_and_check::<events::Entity>(txn, id, based_on).await,
            Self::DiaktollIssues => {
                lock_and_check::<diaktoll_issues::Entity>(txn, id, based_on).await
            }
            Self::Banners => lock_and_check::<banners::Entity>(txn, id, based_on).await,
            Self::CanteenDays => lock_and_check::<canteen_days::Entity>(txn, id, based_on).await,
            Self::Notices => lock_and_check::<notices::Entity>(txn, id, based_on).await,
        }
    }
}

/// Moves the record's version on, as another save would.
const NEWER: &str =
    "UPDATE {table} SET updated_at = updated_at + interval '3 seconds' WHERE id = {id}";

#[tokio::test]
async fn the_stored_version_passes_and_any_other_is_refused_unless_on_purpose() {
    with_app(|_router, ctx| async move {
        for (number, table) in (1..).zip(Table::ALL) {
            let id = table.insert(&ctx, number).await;
            let stored = table.version(&ctx.db, id).await;
            for overwrite in [false, true] {
                let outcome = table
                    .check(&ctx.db, id, BasedOn::new(stored, overwrite))
                    .await;
                assert!(outcome.is_ok(), "{table:?}: {outcome:?}");
            }
            for based_on in [
                stored - TimeDelta::microseconds(1),
                stored - TimeDelta::days(400),
                // A version that is not older: transaction starts do not
                // grow with the commits, so only equality counts.
                stored + TimeDelta::microseconds(1),
            ] {
                let error = table
                    .check(&ctx.db, id, BasedOn::new(based_on, false))
                    .await
                    .expect_err("another version");
                assert_eq!(
                    stale_save::record_changed(&error),
                    Some(RecordChanged { based_on, stored }),
                    "{table:?}"
                );
                let outcome = table.check(&ctx.db, id, BasedOn::new(based_on, true)).await;
                assert!(outcome.is_ok(), "{table:?}: on purpose: {outcome:?}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_record_that_is_missing_or_in_the_trash_is_not_found_whatever_its_version() {
    with_app(|_router, ctx| async move {
        for (number, table) in (1..).zip(Table::ALL) {
            let id = table.insert(&ctx, number).await;
            let stored = table.version(&ctx.db, id).await;
            table
                .change(
                    &ctx.db,
                    id,
                    "UPDATE {table} SET deleted_at = CURRENT_TIMESTAMP WHERE id = {id}",
                )
                .await;
            for (id, overwrite) in [(id, false), (id, true), (i64::MAX, false), (i64::MAX, true)] {
                let outcome = table
                    .check(&ctx.db, id, BasedOn::new(stored, overwrite))
                    .await;
                assert!(
                    matches!(outcome, Err(ModelError::EntityNotFound)),
                    "{table:?} {id}: {outcome:?}"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_save_that_waited_for_another_compares_with_what_the_other_left() {
    with_app(|_router, ctx| async move {
        let ctx = &ctx;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let mut number = 0;
            for table in Table::ALL {
                for commits in [true, false] {
                    number += 1;
                    let case = format!("{table:?}, the first save commits: {commits}");
                    let id = table.insert(ctx, number).await;
                    let read = table.version(&ctx.db, id).await;
                    let first = pool.begin().await.expect("begin the first save");
                    table.change(&first, id, NEWER).await;
                    let second = async {
                        let txn = pool.begin().await.expect("begin the second save");
                        let outcome = table.check_in(&txn, id, BasedOn::new(read, false)).await;
                        txn.rollback().await.expect("roll the second save back");
                        outcome
                    };
                    let end_first = async {
                        if commits {
                            commit_once_one_waits(&ctx.db, first).await;
                        } else {
                            until_one_waits(&ctx.db).await;
                            first.rollback().await.expect("roll the first save back");
                        }
                    };
                    let (outcome, ()) = tokio::join!(second, end_first);
                    let stored = table.version(&ctx.db, id).await;
                    if commits {
                        let error = outcome.expect_err(&case);
                        assert_eq!(
                            stale_save::record_changed(&error),
                            Some(RecordChanged {
                                based_on: read,
                                stored
                            }),
                            "{case}"
                        );
                        assert_ne!(stored, read, "{case}");
                    } else {
                        assert!(outcome.is_ok(), "{case}: {outcome:?}");
                        assert_eq!(stored, read, "{case}");
                    }
                }
            }
        })
        .await;
    })
    .await;
}

/// Every entity under the guard names its own `updated_at` and id columns.
#[test]
fn every_entity_names_its_own_columns() {
    use sea_orm::IdenStatic as _;
    let names = [
        (
            labels::Entity::id_column().as_str(),
            labels::Entity::updated_at_column().as_str(),
        ),
        (
            authors::Entity::id_column().as_str(),
            authors::Entity::updated_at_column().as_str(),
        ),
        (
            posts::Entity::id_column().as_str(),
            posts::Entity::updated_at_column().as_str(),
        ),
        (
            pages::Entity::id_column().as_str(),
            pages::Entity::updated_at_column().as_str(),
        ),
        (
            users::Entity::id_column().as_str(),
            users::Entity::updated_at_column().as_str(),
        ),
    ];
    for (id, updated_at) in names {
        assert_eq!((id, updated_at), ("id", "updated_at"));
    }
}
