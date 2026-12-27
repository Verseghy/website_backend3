//! The proof that the safety net of ADR 0011 leaves nothing out (parity
//! NEW-05, NEW-06, NEW-08): every record type, table and public endpoint has
//! its line in `tests/support/record_types.rs`, and every line's record goes
//! through its whole life over the HTTP API (`tests/support/safety_net_run.rs`
//! says what each step is held to).
//!
//! That a type keeps the rules in depth, with every refusal, is in its own
//! tests, which `support::safety_net`, `support::trash` and `support::history`
//! drive. This suite asks the questions that no type's own test can: is a type
//! missing, does a write leave more behind than it should, and does an
//! endpoint show a record of the trash.
//!
//! One test per type, so that they run side by side, each on a database of its
//! own, and a failure names its type. [`proof`] shows that each check finds
//! its fault.

mod proof;

use std::collections::BTreeSet;

use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait as _, DbBackend, Statement};

use super::admin_media_upload::use_volume;
use crate::support::{
    public_samples::suite_now,
    record_types::{Application, RECORD_TYPES, Registry, gaps},
    safety_net_run::Suite,
    with_app, with_app_at,
};

/// Declares the test of each type, and [`TESTED`], which names them.
macro_rules! every_type_keeps_the_safety_net {
    ($($test:ident: $name:literal,)+) => {
        /// The types with a test below.
        const TESTED: &[&str] = &[$($name),+];

        $(
            #[tokio::test]
            async fn $test() {
                let found = life_of($name, &[]).await;
                assert!(
                    found.is_empty(),
                    "ADR 0011 is broken, or the line in tests/support/record_types.rs is wrong:\n{}",
                    found.join("\n")
                );
            }
        )+
    };
}

every_type_keeps_the_safety_net! {
    a_label_keeps_the_safety_net: "labels",
    an_author_keeps_the_safety_net: "authors",
    a_post_keeps_the_safety_net: "posts",
    a_page_keeps_the_safety_net: "pages",
    a_menu_item_keeps_the_safety_net: "menu_items",
    a_dish_keeps_the_safety_net: "dishes",
    a_canteen_day_keeps_the_safety_net: "canteen_days",
    an_event_keeps_the_safety_net: "events",
    a_colleague_keeps_the_safety_net: "colleagues",
    a_notice_keeps_the_safety_net: "notices",
    a_banner_keeps_the_safety_net: "banners",
    a_diaktoll_issue_keeps_the_safety_net: "diaktoll_issues",
    a_user_keeps_the_safety_net: "users",
    the_site_settings_keep_the_safety_net: "site_settings",
    a_media_file_keeps_its_own_safety_net: "media",
}

/// Takes the record type `name` through its life, on a database of its own,
/// and answers what is wrong with it.
///
/// - `faults`: SQL that breaks the database first, for [`proof`].
async fn life_of(name: &str, faults: &[&str]) -> Vec<String> {
    life_by(&Registry::committed(), name, faults).await
}

/// [`life_of`] by the lines of `registry`.
async fn life_by(registry: &Registry, name: &str, faults: &[&str]) -> Vec<String> {
    with_app_at(suite_now(), |_router, ctx, _clock| async move {
        let volume = use_volume(&ctx, 0);
        let suite = Suite::new(&ctx, &volume, registry).await;
        for fault in faults {
            ctx.db.execute_unprepared(fault).await.expect(fault);
        }
        suite.run(name).await
    })
    .await
}

/// What the application lists, with the tables of the test's database.
async fn application(ctx: &AppContext) -> Application {
    let sql = "SELECT table_name::text FROM information_schema.tables \
               WHERE table_schema = 'public' AND table_type = 'BASE TABLE'";
    let statement = Statement::from_string(DbBackend::Postgres, sql);
    let rows = ctx.db.query_all_raw(statement).await.expect(sql);
    let tables: BTreeSet<String> = rows
        .iter()
        .map(|row| row.try_get_by_index(0).expect("a table's name"))
        .collect();
    Application::read(ctx, tables)
}

#[tokio::test]
async fn every_type_table_and_public_endpoint_has_its_line() {
    with_app(|_router, ctx| async move {
        let found = gaps(&Registry::committed(), &application(&ctx).await);
        assert!(
            found.is_empty(),
            "tests/support/record_types.rs and the application differ (ADR 0011 §1; recipe 2 of \
             the project skill):\n{}",
            found.join("\n")
        );
    })
    .await;
}

#[test]
fn every_line_has_its_test() {
    let types: Vec<&str> = RECORD_TYPES.iter().map(|kind| kind.name).collect();
    assert_eq!(TESTED, types, "one test per type, in the list's order");
}
