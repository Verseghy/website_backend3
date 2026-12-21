//! The development, test and E2E seed, `Hooks::seed` (`src/domain/seed.rs`).
//!
//! The seed creates the invented account of `SEED_ACCOUNT` in development,
//! test and e2e, with the `admin` role, signs in through the browser sign-in
//! like any account,
//! leaves an existing account alone, and refuses every other environment
//! before it writes anything: production never holds the account
//! (ADR 0040). `tests/cli/precheck.rs` covers the CLI
//! refusal in production, which stops `db seed` before it connects.
//!
//! The seed also creates the invented labels of `SEED_LABELS` once, which the
//! E2E suite lists, and leaves a live label with one of their names alone.
//! The invented authors of `SEED_AUTHORS`, posts of `SEED_POSTS`, pages of
//! `SEED_PAGES`, colleagues of `SEED_COLLEAGUES`, events of `SEED_EVENTS` and
//! canteen days of `SEED_CANTEEN_DAYS`, with the dishes they name, come the
//! same way; each page with the empty body that a create stores, tagged for
//! it, so that the E2E suite's reads of it are verbatim (editor.md §8.2).
//!
//! The E2E suite types the account into the sign-in screen and checks the
//! label, author, post, page, colleague, event and canteen day lists against
//! the seed's rows, so its files `admin/e2e/seed-account.ts`,
//! `admin/e2e/seed-labels.ts`, `admin/e2e/seed-authors.ts`,
//! `admin/e2e/seed-posts.ts`, `admin/e2e/seed-pages.ts`,
//! `admin/e2e/seed-colleagues.ts`, `admin/e2e/seed-events.ts` and
//! `admin/e2e/seed-canteen-days.ts` must hold the same values; the
//! `the_e2e_suite_holds_*` tests check that.

use std::{collections::BTreeSet, path::Path};

use axum::http::{StatusCode, header::COOKIE};
use backend3::{
    app::App,
    controllers::admin::content_sanitising,
    domain::{
        authz::{AccessAction, AccountGrants, Permission, RESOURCE_ACCESS, Role},
        budapest, date_text,
        password_hash::{self, PasswordHashKind},
        rich_text::integrity::{Verdict, verify},
        seed::{
            SEED_ACCOUNT, SEED_AUTHORS, SEED_CANTEEN_DAYS, SEED_COLLEAGUE_IMAGE, SEED_COLLEAGUES,
            SEED_EVENTS, SEED_LABELS, SEED_PAGES, SEED_POST_COLOR, SEED_POST_IMAGE, SEED_POSTS,
        },
        session_cookie::SESSION_COOKIE_NAME,
        slug,
    },
    dtos::{
        admin::{canteen_days::Weekday, colleagues::ColleagueCategory, dishes::DishCourse},
        shared::{CalendarDate, EventWallTime},
    },
    models::{
        authors,
        canteen_days::{self, CanteenDayRow},
        colleagues, dishes, events, labels, pages, posts,
        users::{Entity, Model},
    },
};
use chrono::Datelike;
use loco_rs::{
    app::{AppContext, Hooks},
    environment::Environment,
};
use sea_orm::{ConnectionTrait, EntityTrait, PaginatorTrait};
use serde_json::{Map, Value, json};

use crate::support::{
    authenticate, repository_root, stale_save::unversioned, with_app, with_server,
};

/// The `--from` directory Loco passes by default; backend3's seed ignores it.
const DEFAULT_FROM: &str = "src/fixtures";

/// Runs `Hooks::seed` on `ctx`, as `cargo loco db seed` does.
async fn seed(ctx: &AppContext) -> loco_rs::Result<()> {
    App::seed(ctx, Path::new(DEFAULT_FROM)).await
}

/// `ctx` with its environment replaced, so the hook sees another
/// environment while it still writes to this test's own local database.
fn in_environment(ctx: &AppContext, environment: Environment) -> AppContext {
    let mut other = ctx.clone();
    other.environment = environment;
    other
}

/// How many accounts the database holds.
async fn account_count(ctx: &AppContext) -> u64 {
    Entity::find().count(&ctx.db).await.expect("count users")
}

/// How many labels the database holds, live or trashed.
async fn label_count(ctx: &AppContext) -> u64 {
    labels::Entity::find()
        .count(&ctx.db)
        .await
        .expect("count labels")
}

/// The live labels as `(id, name, color)`, by id.
async fn live_labels(ctx: &AppContext) -> Vec<(i64, String, String)> {
    let mut rows: Vec<_> = labels::Model::find_live()
        .all(&ctx.db)
        .await
        .expect("live labels")
        .into_iter()
        .map(|label| (label.id, label.name, label.color))
        .collect();
    rows.sort();
    rows
}

/// How many authors the database holds, live or trashed.
async fn author_count(ctx: &AppContext) -> u64 {
    authors::Entity::find()
        .count(&ctx.db)
        .await
        .expect("count authors")
}

/// How many posts the database holds, live or trashed.
async fn post_count(ctx: &AppContext) -> u64 {
    posts::Entity::find()
        .count(&ctx.db)
        .await
        .expect("count posts")
}

/// How many pages the database holds, live or trashed.
async fn page_count(ctx: &AppContext) -> u64 {
    pages::Entity::find()
        .count(&ctx.db)
        .await
        .expect("count pages")
}

/// How many colleagues the database holds, live or trashed.
async fn colleague_count(ctx: &AppContext) -> u64 {
    colleagues::Entity::find()
        .count(&ctx.db)
        .await
        .expect("count colleagues")
}

/// The name of a seed colleague's category on the wire, as the E2E suite
/// writes it.
fn category_name(category: backend3::domain::colleagues::ColleagueCategory) -> Value {
    serde_json::to_value(ColleagueCategory::from(category)).expect("a name")
}

/// How many events the database holds, live or trashed.
async fn event_count(ctx: &AppContext) -> u64 {
    events::Entity::find()
        .count(&ctx.db)
        .await
        .expect("count events")
}

/// How many canteen days the database holds, live or trashed.
async fn canteen_day_count(ctx: &AppContext) -> u64 {
    canteen_days::Entity::find()
        .count(&ctx.db)
        .await
        .expect("count canteen days")
}

/// The name of a seed dish's course on the wire, as the E2E suite writes it.
fn course_name(course: backend3::domain::dishes::DishCourse) -> Value {
    serde_json::to_value(DishCourse::from(course)).expect("a name")
}

/// `SEED_PAGES` as rows, `(title, slug, internal note, published)`: each with
/// the slug that its title gives after the pages before it.
fn seed_page_rows() -> Vec<(String, String, Option<String>, bool)> {
    let mut taken = BTreeSet::new();
    SEED_PAGES
        .iter()
        .map(|page| {
            let slug = slug::generate(page.title, &taken);
            taken.insert(slug.clone());
            (
                page.title.to_owned(),
                slug,
                page.internal_note.map(str::to_owned),
                page.published,
            )
        })
        .collect()
}

/// The seeded account, found as sign-in finds it.
async fn seeded_account(ctx: &AppContext) -> Model {
    Model::find_live_by_email(&ctx.db, SEED_ACCOUNT.email)
        .await
        .expect("the seed account exists")
}

#[tokio::test]
async fn the_seed_creates_the_invented_account_with_a_hash_made_at_seed_time() {
    with_app(|_router, ctx| async move {
        seed(&ctx).await.expect("the test environment seeds");

        assert_eq!(account_count(&ctx).await, 1);
        let user = seeded_account(&ctx).await;
        assert_eq!(user.name, SEED_ACCOUNT.name);
        assert_eq!(user.email.as_deref(), Some(SEED_ACCOUNT.email));
        let hash = user.password_hash.as_deref().expect("a password hash");
        assert_eq!(password_hash::classify(hash), PasswordHashKind::Argon2id);
        assert!(user.verify_password(SEED_ACCOUNT.password));
        // A full admin session from the password alone (ADR 0006 §4).
        assert!(user.active);
        assert!(!user.must_change_password);
        assert!(user.totp_enabled_at.is_none());
        assert!(user.deleted_at.is_none());
        assert!(user.anonymised_at.is_none());
        assert_eq!(user.created_by, None, "the system created it");
        // The admin role and no extra grant (ADR 0007 §3).
        assert_eq!(
            user.grants(&ctx.db).await.expect("grants"),
            AccountGrants {
                roles: [Role::Admin].into(),
                extra: [].into(),
            }
        );
        let (email, password) = (SEED_ACCOUNT.email, SEED_ACCOUNT.password);
        let signed_in = authenticate(&ctx.db, email, password, true, user.created_at).await;
        assert!(signed_in.accepted().is_some());
    })
    .await;
}

#[tokio::test]
async fn seeding_twice_leaves_the_one_account_unchanged() {
    with_app(|_router, ctx| async move {
        seed(&ctx).await.expect("first seed");
        let first = seeded_account(&ctx).await;

        seed(&ctx).await.expect("second seed");

        assert_eq!(account_count(&ctx).await, 1);
        // Not even rehashed: the row is exactly the one the first run wrote.
        assert_eq!(seeded_account(&ctx).await, first);
    })
    .await;
}

#[tokio::test]
async fn the_seed_creates_the_invented_labels_in_order_and_only_once() {
    with_app(|_router, ctx| async move {
        seed(&ctx).await.expect("first seed");

        let first = live_labels(&ctx).await;
        // In the order of SEED_LABELS, so their ids grow down the list.
        assert_eq!(
            first
                .iter()
                .map(|(_, name, color)| (name.as_str(), color.as_str()))
                .collect::<Vec<_>>(),
            SEED_LABELS
                .iter()
                .map(|label| (label.name, label.color))
                .collect::<Vec<_>>()
        );
        let all = labels::Entity::find().all(&ctx.db).await.expect("labels");
        for label in &all {
            // Made by the system, at PostgreSQL's clock (D90), and live.
            assert_eq!(label.created_by, None, "{}", label.name);
            assert_eq!(label.updated_by, None, "{}", label.name);
            assert!(label.deleted_at.is_none(), "{}", label.name);
        }

        seed(&ctx).await.expect("second seed");

        // Not one more row, and the rows are the first run's.
        assert_eq!(label_count(&ctx).await, SEED_LABELS.len() as u64);
        assert_eq!(live_labels(&ctx).await, first);
    })
    .await;
}

#[tokio::test]
async fn the_seed_leaves_a_live_label_of_the_same_name_alone() {
    with_app(|_router, ctx| async move {
        // A live label that one seed label names but for case, and a
        // trashed one with another seed label's name, written in SQL as
        // the importer and the trash will write them. Invented names.
        let taken = SEED_LABELS[0];
        let trashed = SEED_LABELS[1];
        for statement in [
            format!(
                "INSERT INTO labels (id, name, color) VALUES (900, '{}', '#000000')",
                taken.name.to_uppercase()
            ),
            format!(
                "INSERT INTO labels (id, name, color, deleted_at) VALUES \
                 (901, '{}', '#000000', TIMESTAMPTZ '2026-11-15 08:00:00+00')",
                trashed.name
            ),
        ] {
            ctx.db
                .execute_unprepared(&statement)
                .await
                .unwrap_or_else(|error| panic!("{statement}: {error}"));
        }

        seed(&ctx).await.expect("seed");

        let live = live_labels(&ctx).await;
        // The live label stays as it was, and the seed did not add its name.
        assert!(live.contains(&(900, taken.name.to_uppercase(), "#000000".to_owned())));
        assert!(
            !live.iter().any(|(_, name, _)| name.as_str() == taken.name),
            "{live:?}"
        );
        // The trashed label does not hold its name: the seed adds it.
        assert!(
            live.iter()
                .any(|(_, name, _)| name.as_str() == trashed.name),
            "{live:?}"
        );
        assert_eq!(live.len(), SEED_LABELS.len());
        assert_eq!(label_count(&ctx).await, SEED_LABELS.len() as u64 + 1);
    })
    .await;
}

#[tokio::test]
async fn the_seed_creates_the_invented_authors_in_order_and_only_once() {
    with_app(|_router, ctx| async move {
        for run in ["first seed", "second seed"] {
            seed(&ctx).await.expect(run);
            let mut rows = authors::Entity::find().all(&ctx.db).await.expect(run);
            rows.sort_by_key(|author| author.id);
            assert_eq!(
                rows.iter()
                    .map(|author| (
                        author.name.as_str(),
                        author.description.as_deref(),
                        author.image.as_deref()
                    ))
                    .collect::<Vec<_>>(),
                SEED_AUTHORS
                    .iter()
                    .map(|author| (author.name, author.description, author.image))
                    .collect::<Vec<_>>(),
                "{run}"
            );
            assert!(
                rows.iter()
                    .all(|author| author.created_by.is_none() && author.deleted_at.is_none()),
                "{run}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_seed_creates_the_invented_posts_in_order_and_only_once() {
    with_app(|_router, ctx| async move {
        let mut tokens = Vec::new();
        for run in ["first seed", "second seed"] {
            seed(&ctx).await.expect(run);
            let mut rows = posts::Entity::find()
                .find_also_related(authors::Entity)
                .all(&ctx.db)
                .await
                .expect(run);
            rows.sort_by_key(|(post, _)| post.id);
            assert_eq!(rows.len(), SEED_POSTS.len(), "{run}");
            for ((post, author), seeded) in rows.iter().zip(SEED_POSTS) {
                assert_eq!(post.title, seeded.title, "{run}");
                assert_eq!(
                    author.as_ref().map(|author| author.name.as_str()),
                    seeded.author,
                    "{run}: {}",
                    post.title
                );
                let day = post
                    .date
                    .map(|date| budapest::midnight_to_date(date.to_utc()).expect("a midnight"));
                assert_eq!(day, seeded.date, "{run}: {}", post.title);
                assert_eq!(
                    (post.featured, post.published),
                    (seeded.featured, seeded.published)
                );
                assert_eq!(post.color, SEED_POST_COLOR);
                assert_eq!(
                    post.index_image.as_deref(),
                    seeded.published.then_some(SEED_POST_IMAGE)
                );
                assert!(post.created_by.is_none() && post.deleted_at.is_none());
                // ADR 0018 §1.5, POS-H09: 32 letters and digits, made when
                // the seed runs.
                assert_eq!(post.preview_token.len(), 32);
                assert!(
                    post.preview_token
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric())
                );
            }
            tokens.push(
                rows.into_iter()
                    .map(|(post, _)| post.preview_token)
                    .collect::<Vec<_>>(),
            );
        }
        assert_eq!(tokens[0], tokens[1], "the second seed changed a post");
    })
    .await;
}

#[tokio::test]
async fn the_seed_creates_the_invented_pages_in_order_and_only_once() {
    with_app(|_router, ctx| async move {
        for run in ["first seed", "second seed"] {
            seed(&ctx).await.expect(run);
            let mut rows = pages::Entity::find().all(&ctx.db).await.expect(run);
            rows.sort_by_key(|page| page.id);
            assert!(
                rows.iter()
                    .all(|page| page.created_by.is_none() && page.deleted_at.is_none()),
                "{run}"
            );
            let sanitising = content_sanitising(&ctx).expect("App::after_context stores it");
            for page in &rows {
                assert_eq!(page.content, "", "{run}: {}", page.title);
                assert_eq!(
                    verify(&page.stored_body(), sanitising.integrity()),
                    Verdict::Current,
                    "{run}: {}",
                    page.title
                );
            }
            assert_eq!(
                rows.into_iter()
                    .map(|page| (page.title, page.slug, page.internal_note, page.published))
                    .collect::<Vec<_>>(),
                seed_page_rows(),
                "{run}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_seed_creates_the_invented_colleagues_in_order_and_only_once() {
    with_app(|_router, ctx| async move {
        for run in ["first seed", "second seed"] {
            seed(&ctx).await.expect(run);
            let mut rows = colleagues::Entity::find().all(&ctx.db).await.expect(run);
            rows.sort_by_key(|colleague| colleague.id);
            assert_eq!(
                rows.iter()
                    .map(|colleague| (
                        colleague.name.as_str(),
                        colleague.jobs.as_deref(),
                        colleague.image.as_deref(),
                        colleague.category,
                    ))
                    .collect::<Vec<_>>(),
                SEED_COLLEAGUES
                    .iter()
                    .map(|colleague| (
                        colleague.name,
                        colleague.jobs,
                        colleague.image,
                        colleague.category.code(),
                    ))
                    .collect::<Vec<_>>(),
                "{run}"
            );
            assert!(
                rows.iter().all(|colleague| colleague.created_by.is_none()
                    && colleague.deleted_at.is_none()
                    && colleague.subjects.is_none()
                    && colleague.roles.is_none()
                    && colleague.awards.is_none()),
                "{run}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_seed_creates_the_invented_events_in_order_and_only_once() {
    // Each at the instant of its Budapest wall time (ADR 0010 point 5).
    let expected: Vec<_> = SEED_EVENTS
        .iter()
        .map(|event| {
            (
                event.title.to_owned(),
                event.description.map(str::to_owned),
                event.color.to_owned(),
                budapest::wall_to_instant(event.starts_at).expect("a start"),
                budapest::wall_to_instant(event.ends_at).expect("an end"),
            )
        })
        .collect();
    with_app(|_router, ctx| async move {
        for run in ["first seed", "second seed"] {
            seed(&ctx).await.expect(run);
            let mut rows = events::Entity::find().all(&ctx.db).await.expect(run);
            rows.sort_by_key(|event| event.id);
            assert!(
                rows.iter()
                    .all(|event| event.created_by.is_none() && event.deleted_at.is_none()),
                "{run}"
            );
            let rows: Vec<_> = rows
                .into_iter()
                .map(|event| {
                    (
                        event.title,
                        event.description,
                        event.color,
                        event.starts_at.to_utc(),
                        event.ends_at.to_utc(),
                    )
                })
                .collect();
            assert_eq!(rows, expected, "{run}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_seed_creates_the_invented_canteen_days_in_order_and_only_once() {
    // Each at its Budapest midnight (ADR 0010 point 2), with its dishes in
    // the seed's slot order, and each dish of a name and course once.
    let expected: Vec<_> = SEED_CANTEEN_DAYS
        .iter()
        .map(|day| {
            (
                budapest::date_to_stored_midnight(day.date).expect("a midnight"),
                day.dishes
                    .iter()
                    .map(|dish| (dish.name.to_owned(), dish.course.code()))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    let dishes: BTreeSet<_> = SEED_CANTEEN_DAYS
        .iter()
        .flat_map(|day| day.dishes)
        .map(|dish| (dish.name, dish.course))
        .collect();
    with_app(|_router, ctx| async move {
        for run in ["first seed", "second seed"] {
            seed(&ctx).await.expect(run);
            let mut rows = canteen_days::Model::find_live_rows()
                .into_model::<CanteenDayRow>()
                .all(&ctx.db)
                .await
                .expect(run);
            rows.sort_by_key(|day| day.id);
            let rows: Vec<_> = rows
                .into_iter()
                .map(|day| {
                    (
                        day.date.to_utc(),
                        day.dish_names.into_iter().zip(day.dish_courses).collect(),
                    )
                })
                .collect();
            assert_eq!(rows, expected, "{run}");
            assert_eq!(
                canteen_day_count(&ctx).await,
                SEED_CANTEEN_DAYS.len() as u64
            );
            assert!(
                canteen_days::Entity::find()
                    .all(&ctx.db)
                    .await
                    .expect(run)
                    .iter()
                    .all(|day| day.created_by.is_none() && day.deleted_at.is_none()),
                "{run}"
            );
            assert_eq!(
                dishes::Entity::find().count(&ctx.db).await.expect(run),
                dishes.len() as u64,
                "{run}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn the_seed_runs_in_development_test_and_e2e() {
    with_app(|_router, ctx| async move {
        for environment in [
            Environment::Development,
            Environment::Test,
            Environment::Any("e2e".to_owned()),
        ] {
            let name = environment.to_string();
            seed(&in_environment(&ctx, environment))
                .await
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        assert_eq!(account_count(&ctx).await, 1);
        assert_eq!(label_count(&ctx).await, SEED_LABELS.len() as u64);
        assert_eq!(author_count(&ctx).await, SEED_AUTHORS.len() as u64);
        assert_eq!(post_count(&ctx).await, SEED_POSTS.len() as u64);
        assert_eq!(page_count(&ctx).await, SEED_PAGES.len() as u64);
        assert_eq!(colleague_count(&ctx).await, SEED_COLLEAGUES.len() as u64);
        assert_eq!(event_count(&ctx).await, SEED_EVENTS.len() as u64);
        assert_eq!(
            canteen_day_count(&ctx).await,
            SEED_CANTEEN_DAYS.len() as u64
        );
    })
    .await;
}

/// Production, staging (which runs the production configuration, but could
/// also be started under its own name) and every other name are refused
/// before the hook writes anything, with a message that says why and what
/// to do.
#[tokio::test]
async fn the_seed_refuses_every_other_environment_before_writing() {
    with_app(|_router, ctx| async move {
        for environment in [
            Environment::Production,
            Environment::Any("staging".to_owned()),
            Environment::Any("Production".to_owned()),
            Environment::Any("e2e-staging".to_owned()),
        ] {
            let name = environment.to_string();
            let error = seed(&in_environment(&ctx, environment))
                .await
                .expect_err(&name)
                .to_string();
            assert!(
                error.contains(&format!(
                    "Refusing to seed: the environment is {name:?}, and backend3 seeds only \
                     development, test, e2e."
                )),
                "{name}: {error}"
            );
            assert!(error.contains("cut-over import"), "{name}: {error}");
            assert_eq!(account_count(&ctx).await, 0, "{name} wrote an account");
            assert_eq!(label_count(&ctx).await, 0, "{name} wrote a label");
            assert_eq!(author_count(&ctx).await, 0, "{name} wrote an author");
            assert_eq!(post_count(&ctx).await, 0, "{name} wrote a post");
            assert_eq!(page_count(&ctx).await, 0, "{name} wrote a page");
            assert_eq!(colleague_count(&ctx).await, 0, "{name} wrote a colleague");
            assert_eq!(event_count(&ctx).await, 0, "{name} wrote an event");
            assert_eq!(
                canteen_day_count(&ctx).await,
                0,
                "{name} wrote a canteen day"
            );
        }
    })
    .await;
}

/// The seeded account signs in through the browser sign-in, and `/auth/me`
/// answers it: the flow the E2E suite drives through the admin.
#[tokio::test]
async fn the_seed_account_signs_in_through_the_admin_api() {
    with_server(|server, ctx| async move {
        seed(&ctx).await.expect("seed");
        let user = seeded_account(&ctx).await;

        let login = server
            .post("/api/admin/auth/login")
            .json(&json!({ "email": SEED_ACCOUNT.email, "password": SEED_ACCOUNT.password }))
            .await;

        assert_eq!(login.status_code(), StatusCode::OK);
        assert_eq!(login.json::<Value>(), json!({ "step": "done" }));
        let set_cookie = login.header("set-cookie");
        let token = set_cookie
            .to_str()
            .expect("ASCII")
            .split_once(';')
            .and_then(|(pair, _)| pair.strip_prefix(&format!("{SESSION_COOKIE_NAME}=")))
            .expect("the session cookie")
            .to_owned();
        let me = server
            .get("/api/admin/auth/me")
            .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
            .await;
        assert_eq!(me.status_code(), StatusCode::OK);
        assert_eq!(
            unversioned(me.json::<Value>()),
            json!({
                "pid": user.pid.to_string(),
                "name": SEED_ACCOUNT.name,
                "email": SEED_ACCOUNT.email,
                "scope": "admin",
                // The admin role, and with it every permission (ADR 0007
                // §2), so the E2E suite reaches every screen.
                "roles": ["admin"],
                "permissions": Permission::ALL.map(Permission::name),
                "is_admin": true,
                // And so every action of every row of the access table
                // (ADR 0007 §7), in the ADR's order.
                "access": every_action_of_every_resource(),
                // Two-factor sign-in is off until the account turns it on.
                "totp_enabled": false,
            })
        );
    })
    .await;
}

/// `admin/e2e/seed-account.ts` holds the values the E2E suite types into the
/// sign-in screen. They must be the seed's, or every signed-in E2E test would
/// fail with a wrong password instead of naming the cause.
#[test]
fn the_e2e_suite_holds_the_seed_account() {
    let path = repository_root().join("admin/e2e/seed-account.ts");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    for (field, value) in [
        ("name", SEED_ACCOUNT.name),
        ("email", SEED_ACCOUNT.email),
        ("password", SEED_ACCOUNT.password),
    ] {
        let line = format!("  {field}: {value:?},");
        assert!(
            source.lines().any(|candidate| candidate == line),
            "{} must contain the line `{line}`, the {field} of SEED_ACCOUNT in \
             src/domain/seed.rs",
            path.display()
        );
    }
}

/// `admin/e2e/seed-labels.ts` holds the labels the E2E suite expects the
/// label list to show. They must be the seed's, or the list tests would
/// fail on a page size or an order instead of naming the cause.
#[test]
fn the_e2e_suite_holds_the_seed_labels() {
    let path = repository_root().join("admin/e2e/seed-labels.ts");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| line.starts_with("  { name: "))
        .collect();
    let expected: Vec<String> = SEED_LABELS
        .iter()
        .map(|label| format!("  {{ name: {:?}, color: {:?} }},", label.name, label.color))
        .collect();
    assert_eq!(
        lines,
        expected,
        "{} must list the labels of SEED_LABELS in src/domain/seed.rs, one line each, in \
         the same order",
        path.display()
    );
}

/// `admin/e2e/seed-authors.ts` holds the authors the E2E suite expects the
/// author list to show, as `seed-labels.ts` holds the labels.
#[test]
fn the_e2e_suite_holds_the_seed_authors() {
    let path = repository_root().join("admin/e2e/seed-authors.ts");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| line.starts_with("  ["))
        .collect();
    let expected: Vec<String> = SEED_AUTHORS
        .iter()
        .map(|author| {
            // `null` or a quoted string, as JSON and TypeScript both write it.
            format!(
                "  [{:?}, {}, {}],",
                author.name,
                json!(author.description),
                json!(author.image)
            )
        })
        .collect();
    assert_eq!(
        lines,
        expected,
        "{} must list the authors of SEED_AUTHORS in src/domain/seed.rs, one line each, in \
         the same order",
        path.display()
    );
}

/// Every action of every row of the access table, as `/auth/me` sends it to
/// an account with the `admin` role: read from the table itself, not
/// through the access map, so the seed test checks the map independently.
fn every_action_of_every_resource() -> Value {
    RESOURCE_ACCESS
        .iter()
        .map(|row| {
            let mut actions: Vec<_> = row.rules.iter().map(|rule| rule.action).collect();
            actions.sort();
            let names: Vec<&str> = actions.into_iter().map(AccessAction::name).collect();
            (row.resource.to_owned(), json!(names))
        })
        .collect::<Map<String, Value>>()
        .into()
}

/// `admin/e2e/seed-posts.ts` holds the posts and their image as the E2E suite
/// expects the post list to show them.
#[test]
fn the_e2e_suite_holds_the_seed_posts() {
    let path = repository_root().join("admin/e2e/seed-posts.ts");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| line.starts_with("  [") || line.starts_with("export const SEED_POST_IMAGE"))
        .collect();
    let mut expected = vec![format!(
        "export const SEED_POST_IMAGE = {SEED_POST_IMAGE:?}"
    )];
    expected.extend(SEED_POSTS.iter().map(|post| {
        format!(
            "  [{:?}, {}, {}, {}, {}],",
            post.title,
            json!(post.author),
            json!(post.date.map(date_text::format_date)),
            post.featured,
            post.published
        )
    }));
    assert_eq!(
        lines,
        expected,
        "{} must hold SEED_POST_IMAGE and the posts of SEED_POSTS in src/domain/seed.rs, one \
         line each, in the same order",
        path.display()
    );
}

/// `admin/e2e/seed-pages.ts` holds the pages, with their slugs, as the E2E
/// suite expects the page list to show them.
#[test]
fn the_e2e_suite_holds_the_seed_pages() {
    let path = repository_root().join("admin/e2e/seed-pages.ts");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| line.starts_with("  ["))
        .collect();
    let expected: Vec<String> = seed_page_rows()
        .into_iter()
        .map(|(title, slug, internal_note, published)| {
            format!(
                "  [{title:?}, {slug:?}, {}, {published}],",
                json!(internal_note)
            )
        })
        .collect();
    assert_eq!(
        lines,
        expected,
        "{} must hold the pages of SEED_PAGES in src/domain/seed.rs with their slugs, one line \
         each, in the same order",
        path.display()
    );
}

/// `admin/e2e/seed-colleagues.ts` holds the colleagues and their image as the
/// E2E suite expects the colleague list to show them, each category by its
/// name on the wire.
#[test]
fn the_e2e_suite_holds_the_seed_colleagues() {
    let path = repository_root().join("admin/e2e/seed-colleagues.ts");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| {
            line.starts_with("  [") || line.starts_with("export const SEED_COLLEAGUE_IMAGE")
        })
        .collect();
    let mut expected = vec![format!(
        "export const SEED_COLLEAGUE_IMAGE = {SEED_COLLEAGUE_IMAGE:?}"
    )];
    expected.extend(SEED_COLLEAGUES.iter().map(|colleague| {
        // Whether the colleague has the one image, which a line too long
        // for Prettier would otherwise repeat.
        assert!(
            colleague
                .image
                .is_none_or(|image| image == SEED_COLLEAGUE_IMAGE)
        );
        format!(
            "  [{:?}, {}, {}, {}],",
            colleague.name,
            json!(colleague.jobs),
            colleague.image.is_some(),
            category_name(colleague.category)
        )
    }));
    assert_eq!(
        lines,
        expected,
        "{} must hold SEED_COLLEAGUE_IMAGE and the colleagues of SEED_COLLEAGUES in \
         src/domain/seed.rs, one line each, in the same order",
        path.display()
    );
}

/// `admin/e2e/seed-events.ts` holds the events, with their wall times as the
/// admin API sends them, as the E2E suite expects the event list to show them.
#[test]
fn the_e2e_suite_holds_the_seed_events() {
    let path = repository_root().join("admin/e2e/seed-events.ts");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| line.starts_with("  ["))
        .collect();
    let wire = |wall| EventWallTime::new(wall).expect("a wall time").to_string();
    let expected: Vec<String> = SEED_EVENTS
        .iter()
        .map(|event| {
            format!(
                "  [{:?}, {}, {:?}, {:?}, {:?}],",
                event.title,
                json!(event.description),
                event.color,
                wire(event.starts_at),
                wire(event.ends_at)
            )
        })
        .collect();
    assert_eq!(
        lines,
        expected,
        "{} must hold the events of SEED_EVENTS in src/domain/seed.rs, one line each, in the \
         same order",
        path.display()
    );
}

/// `admin/e2e/seed-canteen-days.ts` holds the canteen days, with their dates
/// and days of the week as the admin API sends them, and their dishes in
/// slot order with the courses' wire names, which the E2E suite orders by
/// course as the list shows them.
#[test]
fn the_e2e_suite_holds_the_seed_canteen_days() {
    let path = repository_root().join("admin/e2e/seed-canteen-days.ts");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| line.starts_with("  ["))
        .collect();
    let expected: Vec<String> = SEED_CANTEEN_DAYS
        .iter()
        .map(|day| {
            let date = CalendarDate::new(day.date).expect("a calendar day");
            let dishes: Vec<String> = day
                .dishes
                .iter()
                .map(|dish| format!("[{:?}, {}]", dish.name, course_name(dish.course)))
                .collect();
            format!(
                "  [{}, {}, [{}]],",
                json!(date),
                json!(Weekday::from(day.date.weekday())),
                dishes.join(", ")
            )
        })
        .collect();
    assert_eq!(
        lines,
        expected,
        "{} must hold the canteen days of SEED_CANTEEN_DAYS in src/domain/seed.rs, one line \
         each, in the same order",
        path.display()
    );
}
