//! Tests of the `staging_seed` task (ADR 0113; ADR 0011 §2, §4, §5, ADR 0016
//! §4, ADR 0040).
//!
//! The task writes invented content into a database, so what these tests hold
//! first is when it does not. Every guard is tested alone, with the other
//! three open, on the task as the CLI runs it (`loco_rs::boot::run_task` with
//! the app's own registry), and after each refusal the database and the media
//! volume are as empty as before. `tests/cli/staging_seed.rs` runs the binary
//! in production's configuration.
//!
//! Then what a run leaves: the content as the public API and the admin show
//! it, field by field, the revisions and the activity entries of an editor's save by the
//! system, no account, and a second run refused. And what a run that fails
//! half way leaves: nothing, neither a row nor a file.
//!
//! Every database is the test's own, and so is every media volume.

use std::{
    collections::BTreeSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use axum::http::{StatusCode, header::COOKIE};
use axum_test::TestServer;
use backend3::{
    app::App,
    domain::{
        authz::Role,
        owned_files::FILE_OWNERS,
        rich_text::integrity::{Verdict, verify},
        schema_snapshot::FRAMEWORK_TABLES,
        session::SessionScope,
        staging_seed::{
            Addresses, Clearance, SeedOptions, TASK_NAME,
            content::{
                AUTHORS, COLLEAGUES, Counts, DISHES, LABELS, MENU, NOTICES, PAGES, POSTS,
                SampleMenuItem, SampleTarget, WEEK,
            },
            guarded_tables,
        },
    },
    models::{
        activity_log, authors, canteen_days, colleagues, content::ContentSanitising, dishes,
        labels, menu_items, notices, pages, posts, revisions, users,
    },
    settings::Settings,
    tasks::staging_seed::{SeedRun, fill},
    workers::delete_owned_files::{OwnedFiles, owned_files},
};
use chrono::{DateTime, NaiveDate, Utc};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, PaginatorTrait,
    QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::{Value, json};

use crate::support::{
    LockRequest, TempMedia,
    admin_probe::{account_with, session_token},
    hold_task_lock, public_get,
    session_refresh::cookie_header,
    wait_for_lock_request, with_app_at, with_server_at,
};

/// The host name of `server.host` in `config/test.yaml`, which confirms a
/// run there.
const HOST: &str = "localhost";

/// The app clock's start: a Wednesday, 23 December 2026, early in the
/// Budapest day and still the day before in UTC, so a task that took the day
/// from UTC would date the content a day early.
fn instant() -> DateTime<Utc> {
    "2026-12-22T23:30:00Z".parse().expect("RFC 3339")
}

/// The Budapest day of [`instant`].
fn today() -> NaiveDate {
    day(2026, 12, 23)
}

/// The calendar day of plain numbers.
fn day(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).expect("a day")
}

/// A staging of the test's own: a copy of `ctx` whose switch is on, with a
/// media volume of the test's own in the shared store, which the copy and the
/// test's server share. The addresses of `config/test.yaml` are local, so
/// every guard lets a run with `confirm:localhost` pass.
fn staging(ctx: &AppContext) -> (AppContext, TempMedia) {
    let volume = TempMedia::new();
    let files = OwnedFiles::with_owners(volume.settings().clone(), FILE_OWNERS).expect("owners");
    ctx.shared_store.insert(files);
    let mut staging = ctx.clone();
    settings_of(&mut staging)["staging_seed"]["enabled"] = json!(true);
    (staging, volume)
}

/// The `settings:` section of `ctx`, to change it.
fn settings_of(ctx: &mut AppContext) -> &mut Value {
    ctx.config
        .settings
        .as_mut()
        .expect("config/test.yaml has a settings section")
}

/// Runs the task through the app's registry with `key:value` arguments.
async fn run(ctx: &AppContext, arguments: &[(&str, &str)]) -> Result<()> {
    let arguments = arguments
        .iter()
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    let vars = Vars::from_cli_args(arguments);
    run_task::<App>(ctx, Some(&TASK_NAME.to_owned()), &vars).await
}

/// Runs the task's work with `out` in the place of stdout, as the task runs
/// it under its lock.
async fn run_with_output(ctx: &AppContext, out: &mut (dyn Write + Send)) -> Result<Counts> {
    let settings = Settings::from_section(ctx.config.settings.as_ref()).expect("settings");
    let addresses = Addresses {
        host: &ctx.config.server.host,
        admin_origin: settings.admin_auth.origin.as_str(),
        public_site_url: settings.public_site_url.as_str(),
        media_public_base_url: settings.media.public_base_url.as_str(),
    };
    let options = SeedOptions {
        confirm: HOST.to_owned(),
    };
    let clearance =
        Clearance::check(settings.staging_seed.enabled, &addresses, &options).expect("cleared");
    let sanitising = ctx
        .shared_store
        .get::<ContentSanitising>()
        .expect("registered");
    let run = SeedRun {
        clearance: &clearance,
        today: today(),
        sanitising: &sanitising,
        files: &owned_files(ctx).expect("registered"),
        images: &settings.image_optimisation,
    };
    // Boxed, because the futures of the tests that hold it are large.
    Box::pin(fill(&ctx.db, &run, out)).await
}

/// Whether `table` holds a row.
async fn has_rows(db: &DatabaseConnection, table: &str) -> bool {
    db.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        format!("SELECT EXISTS (SELECT 1 FROM \"{table}\")"),
    ))
    .await
    .unwrap_or_else(|error| panic!("{table}: {error}"))
    .expect("one row")
    .try_get_by_index(0)
    .expect("a boolean")
}

/// Asserts that a run left nothing: no row in a guarded table, no file on the
/// volume, neither stored nor staged.
async fn assert_nothing_left(db: &DatabaseConnection, volume: &TempMedia, context: &str) {
    for table in guarded_tables() {
        assert!(!has_rows(db, table).await, "{context}: {table} holds a row");
    }
    assert_eq!(
        TempMedia::files(volume.base()),
        Vec::<PathBuf>::new(),
        "{context}"
    );
}

/// Asserts that `outcome` is an error whose message holds every one of
/// `words`.
fn assert_refused<T: std::fmt::Debug>(outcome: Result<T>, words: &[&str], context: &str) {
    let message = outcome.expect_err(context).to_string();
    for word in words {
        assert!(message.contains(word), "{context}: {word:?} in {message}");
    }
}

/// A change of one address of a context.
type SetAddress = fn(&mut AppContext, &str);

#[tokio::test]
async fn each_guard_that_needs_no_row_refuses_alone_and_writes_nothing() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (staging, volume) = staging(&ctx);
        let confirmed = [("confirm", HOST)];

        // 1. The switch: `ctx` is config/test.yaml as committed, with it
        // off, and everything else as in a run that passes.
        assert_refused(
            run(&ctx, &confirmed).await,
            &[
                "settings.staging_seed.enabled is off",
                "Nothing was written.",
            ],
            "the switch is off",
        );
        assert_nothing_left(&ctx.db, &volume, "the switch is off").await;

        // 2. Production's addresses, with the switch on, each alone.
        let set: [(&str, &str, SetAddress); 4] = [
            (
                "server.host",
                "https://backend3.microshift.verseghy-gimnazium.net",
                |ctx, url| url.clone_into(&mut ctx.config.server.host),
            ),
            (
                "settings.admin_auth.origin",
                "https://backend3.microshift.verseghy-gimnazium.net",
                |ctx, url| settings_of(ctx)["admin_auth"]["origin"] = json!(url),
            ),
            (
                "settings.public_site_url",
                "https://verseghy-gimnazium.net",
                |ctx, url| settings_of(ctx)["public_site_url"] = json!(url),
            ),
            (
                "settings.media.public_base_url",
                "https://backend.microshift.verseghy-gimnazium.net/storage",
                |ctx, url| settings_of(ctx)["media"]["public_base_url"] = json!(url),
            ),
        ];
        for (key, url, set) in set {
            let mut production = staging.clone();
            set(&mut production, url);
            // The operator confirms the very host that is configured, so
            // nothing but the address refuses.
            let host = url::Url::parse(&production.config.server.host).expect("a URL");
            let confirm = host.host_str().expect("a host").to_owned();
            assert_refused(
                run(&production, &[("confirm", &confirm)]).await,
                &[
                    key,
                    "one of production's public names",
                    "Nothing was written.",
                ],
                key,
            );
            assert_nothing_left(&ctx.db, &volume, key).await;
        }
        // An address that cannot be told from production's is refused too.
        let mut unknown = staging.clone();
        "https://203.0.113.7".clone_into(&mut unknown.config.server.host);
        assert_refused(
            run(&unknown, &[("confirm", "203.0.113.7")]).await,
            &["server.host", "names an IP address", "Nothing was written."],
            "an IP address",
        );

        // 3. The confirmation: missing, given twice under another spelling,
        // or another host's.
        for (arguments, words) in [
            (&[][..], &["needs the argument `confirm`"][..]),
            (&[("confirm", "yes")][..], &["does not name the host"][..]),
            (
                &[("confirm", "backend3.staging.example")][..],
                &["does not name the host"][..],
            ),
            (
                &[("confirm", HOST), ("Confirm", HOST)][..],
                &["does not take the argument `Confirm`"][..],
            ),
        ] {
            let context = format!("{arguments:?}");
            assert_refused(run(&staging, arguments).await, words, &context);
            assert_nothing_left(&ctx.db, &volume, &context).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_row_in_any_guarded_table_or_a_missing_table_refuses() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (staging, volume) = staging(&ctx);
        for table in guarded_tables() {
            // The table's stand-in has one row and no rule of its own, so
            // that a row of every table can be tried without the records it
            // would refer to.
            let sql = |sql: String| {
                let db = &ctx.db;
                async move {
                    db.execute_unprepared(&sql)
                        .await
                        .expect("change the schema")
                }
            };
            sql(format!("ALTER TABLE \"{table}\" RENAME TO the_real_table")).await;
            assert_refused(
                run(&staging, &[("confirm", HOST)]).await,
                &[
                    &format!("the database has no table `{table}`"),
                    "db migrate",
                    "Nothing was written.",
                ],
                table,
            );
            sql(format!("CREATE TABLE \"{table}\" AS SELECT 1 AS one")).await;
            assert_refused(
                run(&staging, &[("confirm", HOST)]).await,
                &[
                    &format!("the table `{table}` already holds a row"),
                    "Nothing was written.",
                ],
                table,
            );
            sql(format!("DROP TABLE \"{table}\"")).await;
            sql(format!("ALTER TABLE the_real_table RENAME TO \"{table}\"")).await;
            assert_nothing_left(&ctx.db, &volume, table).await;
        }
        // The refusals were the stand-ins' alone: the tables as migrated let
        // a run pass.
        run(&staging, &[("confirm", HOST)]).await.expect("a run");
    })
    .await;
}

/// The tables of the migrated schema that the task does not ask to be empty,
/// each with the reason. A migration that adds a table that content lives in
/// puts it into `RELEASE_1_TABLES` (or the import's list), any other here.
const NOT_GUARDED: &[(&str, &str)] = &[
    ("roles", "its own migration fills it with the four roles"),
    (
        "login_throttle_accounts",
        "the sign-in throttle's counters, which any visitor's attempt writes",
    ),
    (
        "login_throttle_addresses",
        "the sign-in throttle's failures per client address, written by the same attempts",
    ),
    (
        "media_storage_folders",
        "what the daily scan of the uploads volume measured, with or without content",
    ),
    (
        "media_storage_scans",
        "when that scan last succeeded and last failed",
    ),
    (
        "password_reset_tokens",
        "each row belongs to an account, and `users` is guarded",
    ),
    (
        "public_read_counts",
        "the public API's read counts, which any visitor's request adds to",
    ),
    (
        "user_recovery_codes",
        "each row belongs to an account, and `users` is guarded",
    ),
];

#[tokio::test]
async fn every_table_of_the_migrated_schema_is_guarded_or_listed_with_a_reason() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let rows = ctx
            .db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT c.relname::text FROM pg_class c WHERE c.relnamespace = \
                 'public'::regnamespace AND c.relkind IN ('r', 'p') ORDER BY 1",
            ))
            .await
            .expect("the tables of the schema");
        let tables: BTreeSet<String> = rows
            .iter()
            .map(|row| row.try_get_by_index(0).expect("a name"))
            .collect();
        let guarded: BTreeSet<&str> = guarded_tables().collect();
        for table in &tables {
            let lists = [
                guarded.contains(table.as_str()),
                FRAMEWORK_TABLES.contains(&table.as_str()),
                NOT_GUARDED.iter().any(|(name, _)| name == table),
            ];
            assert_eq!(
                lists.iter().filter(|on| **on).count(),
                1,
                "the migrated table `{table}` must be on exactly one list: one that content lives \
                 in on RELEASE_1_TABLES (src/domain/staging_seed.rs), so that the staging seed \
                 refuses a database that holds a row of it, any other on NOT_GUARDED of this test \
                 with the reason"
            );
        }
        for table in guarded {
            assert!(tables.contains(table), "{table} is no table of the schema");
        }
    })
    .await;
}

#[tokio::test]
async fn a_row_that_is_committed_while_the_run_waits_for_its_lock_refuses() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (staging, volume) = staging(&ctx);
        // An editor's save that is under way when the run starts.
        let save = ctx.db.begin().await.expect("begin");
        save.execute_unprepared("INSERT INTO labels (name, color) VALUES ('Próba', '#000000')")
            .await
            .expect("insert a label");
        let mut out = Vec::new();
        // The pool has two connections, which the save and the run hold, so
        // the wait looks through the save's own.
        let observer = sea_orm::Database::connect(ctx.config.database.uri.clone())
            .await
            .expect("connect");
        let (outcome, ()) = tokio::join!(run_with_output(&staging, &mut out), async {
            let request = LockRequest::Table {
                table: "labels",
                mode: "ShareRowExclusiveLock",
            };
            wait_for_lock_request(&observer, request).await;
            save.commit().await.expect("commit the save");
        });
        observer.close().await.expect("close");
        assert_refused(
            outcome,
            &["the table `labels` already holds a row"],
            "a row committed meanwhile",
        );
        assert_eq!(out, b"", "a refused run announces nothing");
        assert_eq!(
            labels::Entity::find().count(&ctx.db).await.expect("count"),
            1
        );
        assert!(!has_rows(&ctx.db, "authors").await);
        assert_eq!(TempMedia::files(volume.base()), Vec::<PathBuf>::new());
    })
    .await;
}

#[tokio::test]
async fn a_table_that_another_session_keeps_locked_refuses() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (staging, volume) = staging(&ctx);
        let migration = ctx.db.begin().await.expect("begin");
        migration
            .execute_unprepared("LOCK TABLE pages IN ACCESS EXCLUSIVE MODE")
            .await
            .expect("lock");
        assert_refused(
            run_with_output(&staging, &mut Vec::new()).await,
            &["could not be locked", "Nothing was written."],
            "a locked table",
        );
        migration.rollback().await.expect("roll back");
        assert_nothing_left(&ctx.db, &volume, "a locked table").await;
    })
    .await;
}

#[tokio::test]
async fn a_run_that_finds_the_lock_held_does_nothing() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (staging, volume) = staging(&ctx);
        let holder = hold_task_lock(&ctx.db, TASK_NAME).await;
        run(&staging, &[("confirm", HOST)]).await.expect("skipped");
        holder.rollback().await.expect("release");
        assert_nothing_left(&ctx.db, &volume, "the lock is held").await;
    })
    .await;
}

#[tokio::test]
async fn a_run_that_fails_half_way_leaves_neither_a_row_nor_a_file() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (staging, volume) = staging(&ctx);
        // The last post's insert fails, after every other record and every
        // picture, its own included.
        let last = POSTS.last().expect("a post").title;
        ctx.db
            .execute_unprepared(&format!(
                "CREATE FUNCTION refuse_last() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
                 IF NEW.title = '{last}' THEN RAISE EXCEPTION 'the last post is refused'; END IF; \
                 RETURN NEW; END $$; \
                 CREATE TRIGGER refuse_last BEFORE INSERT ON posts FOR EACH ROW \
                 EXECUTE FUNCTION refuse_last()"
            ))
            .await
            .expect("create the trigger");
        assert_refused(
            run(&staging, &[("confirm", HOST)]).await,
            &["nothing was written", "the last post is refused"],
            "the last post fails",
        );
        assert_nothing_left(&ctx.db, &volume, "the last post fails").await;

        // An output that takes nothing stops the run before its first record.
        ctx.db
            .execute_unprepared("DROP TRIGGER refuse_last ON posts")
            .await
            .expect("drop the trigger");
        assert_refused(
            run_with_output(&staging, &mut ClosedAfter(0)).await,
            &["nothing was written", "could not be written to stdout"],
            "a closed stdout",
        );
        assert_nothing_left(&ctx.db, &volume, "a closed stdout").await;

        // A volume that is not mounted fails at the first picture.
        let root = volume.settings().root.clone();
        let aside = root.with_extension("aside");
        fs::rename(&root, &aside).expect("unmount");
        assert_refused(
            run(&staging, &[("confirm", HOST)]).await,
            &["nothing was written", "settings.media.root"],
            "no volume",
        );
        fs::rename(&aside, &root).expect("mount");
        assert_nothing_left(&ctx.db, &volume, "no volume").await;

        // The failed runs left nothing that stands in the way of the next
        // one, and an output that closes after the commit says that the
        // content is there.
        assert_refused(
            run_with_output(&staging, &mut ClosedAfter(1)).await,
            &["could not be written to stdout", "written and committed"],
            "an output that closes after the plan",
        );
        assert_eq!(count(&ctx.db).await, Counts::planned());
    })
    .await;
}

/// An output that takes the given number of writes and then fails, as a closed
/// terminal does.
struct ClosedAfter(usize);

impl Write for ClosedAfter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.0.checked_sub(1) {
            Some(left) => {
                self.0 = left;
                Ok(bytes.len())
            }
            None => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// How many live records of each kind the database holds.
async fn count(db: &DatabaseConnection) -> Counts {
    let total = |count: std::result::Result<u64, sea_orm::DbErr>| {
        usize::try_from(count.expect("count")).expect("small")
    };
    let published = posts::Entity::find().filter(posts::Column::Published.eq(true));
    let drafts = posts::Entity::find().filter(posts::Column::Published.eq(false));
    Counts {
        authors: total(authors::Entity::find().count(db).await),
        labels: total(labels::Entity::find().count(db).await),
        published_posts: total(published.count(db).await),
        drafts: total(drafts.count(db).await),
        pages: total(pages::Entity::find().count(db).await),
        menu_items: total(menu_items::Entity::find().count(db).await),
        colleagues: total(colleagues::Entity::find().count(db).await),
        notices: total(notices::Entity::find().count(db).await),
        dishes: total(dishes::Entity::find().count(db).await),
        canteen_days: total(canteen_days::Entity::find().count(db).await),
    }
}

#[tokio::test]
async fn a_run_says_what_it_does_and_a_second_one_is_refused() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (staging, volume) = staging(&ctx);
        let mut out = Vec::new();
        let counts = run_with_output(&staging, &mut out).await.expect("a run");
        assert_eq!(counts, Counts::planned());
        assert_eq!(count(&ctx.db).await, counts);

        let out = String::from_utf8(out).expect("UTF-8");
        let database = ctx.config.database.uri.rsplit('/').next().expect("a name");
        let database = database.split('?').next().expect("a name");
        for words in [
            "about to write made-up content",
            &format!("backend3:  {HOST}\n"),
            &format!("database:  {database}\n"),
            "canteen:   2026-12-21 to 2026-12-25\n",
            &format!("staging_seed wrote {counts}."),
            "before_import:yes",
        ] {
            assert!(out.contains(words), "{words:?} in {out}");
        }
        let plan = out.find("is about to write").expect("the plan");
        assert!(plan < out.find("staging_seed wrote").expect("the result"));

        // No account and no trace of one.
        assert_eq!(
            users::Entity::find().count(&ctx.db).await.expect("count"),
            0
        );

        let before = (
            revisions::Entity::find()
                .count(&ctx.db)
                .await
                .expect("count"),
            activity_log::Entity::find()
                .count(&ctx.db)
                .await
                .expect("count"),
            TempMedia::files(volume.base()),
        );
        assert_refused(
            run(&staging, &[("confirm", HOST)]).await,
            &["already holds a row", "a second run of its own included"],
            "a second run",
        );
        let after = (
            revisions::Entity::find()
                .count(&ctx.db)
                .await
                .expect("count"),
            activity_log::Entity::find()
                .count(&ctx.db)
                .await
                .expect("count"),
            TempMedia::files(volume.base()),
        );
        assert_eq!(after, before);
        assert_eq!(count(&ctx.db).await, counts);
    })
    .await;
}

/// The legacy import refuses a database that the task has filled, so a
/// staging that is still in rehearsal has to be recreated first (ADR 0113
/// §6).
#[cfg(feature = "import-mysql")]
#[tokio::test]
async fn the_legacy_import_refuses_a_filled_database() {
    use backend3::tasks::import_mysql::target::refuse_non_empty;

    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (staging, _volume) = staging(&ctx);
        run(&staging, &[("confirm", HOST)]).await.expect("a run");
        let txn = ctx.db.begin().await.expect("begin");
        assert_refused(
            refuse_non_empty(&txn).await,
            &["refusing to import", "already holds a row"],
            "an import after the seed",
        );
        txn.rollback().await.expect("roll back");
    })
    .await;
}

/// Asserts that the integrity tag of every body verifies for its own row under
/// the current key and policy (ADR 0013 §6). The APIs do not show a wrong tag:
/// they would sanitise such a body again on every read, which changes nothing
/// in these.
async fn assert_every_body_verifies(ctx: &AppContext) {
    let sanitising = ctx
        .shared_store
        .get::<ContentSanitising>()
        .expect("registered");
    let ring = sanitising.integrity();
    for post in posts::Entity::find().all(&ctx.db).await.expect("the posts") {
        let verdict = verify(&post.stored_body(), ring);
        assert_eq!(verdict, Verdict::Current, "{}", post.title);
    }
    for page in pages::Entity::find().all(&ctx.db).await.expect("the pages") {
        let verdict = verify(&page.stored_body(), ring);
        assert_eq!(verdict, Verdict::Current, "{}", page.title);
    }
}

/// Asserts that every record is the system's, with the revisions and the
/// entries that an editor's save leaves: a create, and for a post or a page
/// the edit that brought its body.
async fn assert_saved_as_by_an_editor(db: &DatabaseConnection) {
    let saves = revisions::Entity::find()
        .order_by_asc(revisions::Column::Id)
        .all(db)
        .await
        .expect("the revisions");
    assert!(saves.iter().all(|save| save.created_by.is_none()));
    let entries = activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(db)
        .await
        .expect("the entries");
    // A page has no entry for its publishing: its `update` entry says it.
    let published = POSTS.iter().filter(|post| post.published).count();
    let twice = POSTS.len() + PAGES.len();
    let once = AUTHORS.len()
        + LABELS.len()
        + COLLEAGUES.len()
        + NOTICES.len()
        + DISHES.len()
        + WEEK.len()
        + MENU
            .iter()
            .map(|item| 1 + item.children.len())
            .sum::<usize>();
    assert_eq!(saves.len(), once + 2 * twice);
    let of = |reason: &str| saves.iter().filter(|save| save.reason == reason).count();
    assert_eq!((of("create"), of("update")), (once + twice, twice));

    let mut actions = std::collections::BTreeMap::<&str, usize>::new();
    for entry in &entries {
        // „Rendszer”: the system, without an account, a request or an
        // address (ADR 0011 §2, §5).
        assert_eq!(
            entry.actor().expect("known"),
            backend3::domain::activity::Actor::System
        );
        assert!(entry.request_id.is_none() && entry.client_address().is_none());
        *actions
            .entry(entry.action().expect("known").as_str())
            .or_default() += 1;
    }
    assert_eq!(
        actions,
        [
            ("create", once + twice),
            ("publish", published),
            ("update", twice)
        ]
        .into()
    );
}

/// The `GET` of an admin route as the account behind `cookie`, which must
/// answer 200.
async fn admin_get(server: &TestServer, cookie: &str, path: &str) -> Value {
    let response = server.get(path).add_header(COOKIE, cookie).await;
    assert_eq!(
        response.status_code(),
        StatusCode::OK,
        "{path}: {}",
        response.text()
    );
    response.json()
}

/// Asserts that the picture at the absolute URL `url` is a file of the volume
/// at `root` and a PNG.
fn assert_picture(url: &Value, root: &Path) {
    let url = url.as_str().expect("a URL");
    let path = url
        .strip_prefix("http://localhost/storage/")
        .unwrap_or_else(|| panic!("{url}"));
    assert!(path.starts_with("posts_images/index/"), "{path}");
    let file = fs::read(root.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"));
    assert!(file.starts_with(b"\x89PNG\r\n\x1a\n"), "{path}");
}

/// Asserts that the public API shows the published posts, the latest first,
/// with their stored bodies and their pictures, and none of the drafts.
///
/// - `root`: the served tree of the media volume.
async fn assert_public_posts(server: &TestServer, root: &Path) {
    let list = public_get(server, "/api/v1/posts").await.json::<Value>();
    let items = list["items"].as_array().expect("items");
    let mut published: Vec<_> = POSTS.iter().filter(|post| post.published).collect();
    published.sort_by_key(|post| post.days_ago);
    let titles: Vec<&str> = items
        .iter()
        .map(|item| item["title"].as_str().expect("a title"))
        .collect();
    let expected: Vec<&str> = published.iter().map(|post| post.title).collect();
    assert_eq!(titles, expected);
    // Dated from the Budapest day of the run, not from the UTC day.
    let latest = published.first().expect("a published post");
    let date = today() - chrono::Days::new(latest.days_ago);
    assert_eq!(items[0]["date"], json!(date.to_string()));
    let featured = public_get(server, "/api/v1/posts?featured=true").await;
    assert_eq!(
        featured.json::<Value>()["items"]
            .as_array()
            .expect("items")
            .len(),
        published.iter().filter(|post| post.featured).count()
    );
    for (item, post) in items.iter().zip(published) {
        assert_picture(&item["indexImage"], root);
        assert_eq!(item["author"]["name"], json!(post.author));
        assert_eq!(
            item["labels"].as_array().expect("labels").len(),
            post.labels.len()
        );
        let path = format!("/api/v1/posts/{}", item["id"]);
        let detail = public_get(server, &path).await.json::<Value>();
        // Byte for byte as the content states it.
        assert_eq!(detail["content"], json!(post.body), "{}", post.title);
        assert_eq!(detail["images"], json!([]));
    }
}

/// Asserts that the public API shows the pages, with a 404 for the hidden
/// one, and the canteen's week of the run.
async fn assert_public_pages_and_canteen(server: &TestServer) {
    for page in PAGES {
        let response = public_get(server, &format!("/api/v1/pages/{}", page.slug)).await;
        if page.published {
            let body = response.json::<Value>();
            assert_eq!(body["title"], json!(page.title));
            assert_eq!(body["content"], json!(page.body));
            assert_eq!(body["seoDescription"], json!(page.seo_description));
        } else {
            assert_eq!(
                response.status_code(),
                StatusCode::NOT_FOUND,
                "{}",
                page.slug
            );
        }
    }

    // 2026-W52, Monday to Friday.
    let week = public_get(server, "/api/v1/canteen/2026/52").await;
    let week = week.json::<Value>();
    let days = week.as_array().expect("the week's days");
    let dates: Vec<&str> = days
        .iter()
        .map(|day| day["date"].as_str().expect("a date"))
        .collect();
    assert_eq!(
        dates,
        [
            "2026-12-21",
            "2026-12-22",
            "2026-12-23",
            "2026-12-24",
            "2026-12-25"
        ]
    );
    for (day, names) in days.iter().zip(WEEK) {
        let on_the_menu: Vec<&str> = day["menus"]
            .as_array()
            .expect("menus")
            .iter()
            .map(|menu| menu["menu"].as_str().expect("a dish"))
            .collect();
        assert_eq!(on_the_menu, names);
    }
}

#[tokio::test]
async fn the_public_api_shows_the_content() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let (staging, volume) = staging(&ctx);
        run(&staging, &[("confirm", HOST)]).await.expect("a run");
        let root = &volume.settings().root;
        assert_eq!(
            TempMedia::files(root).len(),
            POSTS.len(),
            "one picture each"
        );
        assert_eq!(
            TempMedia::files(&volume.settings().tmp_dir),
            Vec::<PathBuf>::new()
        );
        assert_public_posts(&server, root).await;
        assert_public_pages_and_canteen(&server).await;
    })
    .await;
}

/// Asserts that the admin list `list` holds one record for each of `expected`,
/// in that order.
///
/// - `list`: the answer, `{data, total}`.
/// - `expected`: of each record, the members that the content states. The
///   others, such as an id and a version, are not compared.
/// - `context`: what the list is, for the message.
fn assert_records(list: &Value, expected: &[Value], context: &str) {
    assert_eq!(list["total"], json!(expected.len()), "{context}");
    let records = list["data"].as_array().expect("data is a list");
    assert_eq!(records.len(), expected.len(), "{context}");
    for (record, expected) in records.iter().zip(expected) {
        for (member, value) in expected.as_object().expect("an object") {
            assert_eq!(
                record.get(member),
                Some(value),
                "{context}: `{member}` of {record}"
            );
        }
    }
}

/// The whole list of the admin route `path`, the oldest record first: the
/// order in which the task wrote them.
async fn admin_list(server: &TestServer, cookie: &str, path: &str) -> Value {
    let path = format!("{path}?sort=id&order=ASC&perPage=100");
    admin_get(server, cookie, &path).await
}

/// The name of the label `id`, from the admin list of the labels, `list`.
fn name_of<'a>(list: &'a Value, id: &Value) -> &'a str {
    let records = list["data"].as_array().expect("data is a list");
    let record = records.iter().find(|record| &record["id"] == id);
    record.expect("a record")["name"].as_str().expect("a name")
}

/// Asserts that the admin shows the authors, the labels and the posts as the
/// content states them, the drafts among them, and every body as it was
/// written.
async fn assert_admin_posts(server: &TestServer, cookie: &str) {
    let authors = admin_list(server, cookie, "/api/admin/authors").await;
    let expected: Vec<Value> = AUTHORS
        .iter()
        .map(|author| {
            json!({ "name": author.name, "description": author.description, "image": null })
        })
        .collect();
    assert_records(&authors, &expected, "the authors");

    let labels = admin_list(server, cookie, "/api/admin/labels").await;
    let expected: Vec<Value> = LABELS
        .iter()
        .map(|label| json!({ "name": label.name, "color": label.color }))
        .collect();
    assert_records(&labels, &expected, "the labels");

    let posts = admin_list(server, cookie, "/api/admin/posts").await;
    let expected: Vec<Value> = POSTS
        .iter()
        .map(|post| {
            let date = today() - chrono::Days::new(post.days_ago);
            json!({
                "title": post.title,
                "description": post.description,
                "color": post.color,
                "author_name": post.author,
                "featured": post.featured,
                "date": date.to_string(),
                "published": post.published,
                "images": [],
            })
        })
        .collect();
    assert_records(&posts, &expected, "the posts");
    let records = posts["data"].as_array().expect("data is a list");
    for (record, post) in records.iter().zip(POSTS) {
        let of_the_post: BTreeSet<&str> = record["label_ids"]
            .as_array()
            .expect("the labels' ids")
            .iter()
            .map(|id| name_of(&labels, id))
            .collect();
        assert_eq!(
            of_the_post,
            post.labels.iter().copied().collect(),
            "{}",
            post.title
        );
        let path = format!("/api/admin/posts/{}/content", record["id"]);
        // The body alone, without a `refusal` of the sanitiser beside it.
        assert_eq!(
            admin_get(server, cookie, &path).await,
            json!({ "content": post.body }),
            "{}",
            post.title
        );
    }
}

/// Asserts that the admin shows the pages as the content states them, the
/// hidden one among them, and the menu with its submenu.
async fn assert_admin_pages_and_menu(server: &TestServer, cookie: &str) {
    let pages = admin_list(server, cookie, "/api/admin/pages").await;
    let expected: Vec<Value> = PAGES
        .iter()
        .map(|page| {
            json!({
                "title": page.title,
                "slug": page.slug,
                "internal_note": page.internal_note,
                "seo_description": page.seo_description,
                "published": page.published,
            })
        })
        .collect();
    assert_records(&pages, &expected, "the pages");
    let records = pages["data"].as_array().expect("data is a list");
    for (record, page) in records.iter().zip(PAGES) {
        let path = format!("/api/admin/pages/{}/content", record["id"]);
        assert_eq!(
            admin_get(server, cookie, &path).await,
            json!({ "content": page.body }),
            "{}",
            page.title
        );
    }

    // The tree answers the top level first, then the items below each of its
    // items, each list in the menu's order.
    let item = |item: &SampleMenuItem, parent: Option<&str>| {
        let (kind, page, link) = match item.target {
            SampleTarget::Page(slug) => ("page_link", Some(slug), None),
            SampleTarget::Internal(path) => ("internal_link", None, Some(path)),
            SampleTarget::External(url) => ("external_link", None, Some(url)),
        };
        let page = page.map(|slug| {
            let page = PAGES.iter().find(|page| page.slug == slug);
            page.expect("a page of the content").title
        });
        json!({
            "name": item.name,
            "kind": kind,
            "page_title": page,
            "link": link,
            "parent_name": parent,
        })
    };
    let top = MENU.iter().map(|parent| item(parent, None));
    let below = MENU.iter().flat_map(|parent| {
        let children = parent.children.iter();
        children.map(|child| item(child, Some(parent.name)))
    });
    let expected: Vec<Value> = top.chain(below).collect();
    let tree = admin_get(server, cookie, "/api/admin/menu-items/tree").await;
    assert_records(&tree, &expected, "the menu");
}

/// Asserts that the admin shows the notices, each with its end counted from
/// the Budapest day of the run, the colleagues and the dishes as the content
/// states them. The public API has no route for the first two yet.
async fn assert_admin_notices_colleagues_and_dishes(server: &TestServer, cookie: &str) {
    let notices = admin_list(server, cookie, "/api/admin/notices").await;
    let expected: Vec<Value> = NOTICES
        .iter()
        .map(|notice| {
            // Counted here again and not with the task's own function, so
            // that a wrong end there is seen.
            let end = notice.visible_for_days.map(|days| {
                let last = today() + chrono::Days::new(days);
                format!("{last} 23:59:00")
            });
            json!({
                "message": notice.message,
                "link": notice.link,
                "priority": notice.priority.as_str(),
                "visible_until": end,
            })
        })
        .collect();
    assert_records(&notices, &expected, "the notices");

    let colleagues = admin_list(server, cookie, "/api/admin/colleagues").await;
    let expected: Vec<Value> = COLLEAGUES
        .iter()
        .map(|colleague| {
            json!({
                "name": colleague.name,
                "jobs": colleague.jobs,
                "subjects": colleague.subjects,
                "roles": colleague.roles,
                "category": colleague.category,
                "awards": colleague.awards,
                "image": null,
            })
        })
        .collect();
    assert_records(&colleagues, &expected, "the colleagues");

    let dishes = admin_list(server, cookie, "/api/admin/dishes").await;
    let expected: Vec<Value> = DISHES
        .iter()
        .map(|dish| json!({ "name": dish.name, "course": dish.course.as_str() }))
        .collect();
    assert_records(&dishes, &expected, "the dishes");
}

#[tokio::test]
async fn the_admin_shows_the_content_and_its_history() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let (staging, _volume) = staging(&ctx);
        run(&staging, &[("confirm", HOST)]).await.expect("a run");
        assert_saved_as_by_an_editor(&ctx.db).await;
        assert_every_body_verifies(&ctx).await;

        // Once the first account is there, every screen shows the whole
        // content as `content.rs` states it, the drafts and the hidden page
        // among it.
        let email = "proba-admin@example.test";
        let admin = account_with(&ctx, email, &[Role::Admin], &[], |_| {}).await;
        let cookie = cookie_header(&session_token(&ctx, &admin, SessionScope::Admin));
        assert_admin_posts(&server, &cookie).await;
        assert_admin_pages_and_menu(&server, &cookie).await;
        assert_admin_notices_colleagues_and_dishes(&server, &cookie).await;
        // The dishes of each day are the public API's test's.
        let days = admin_get(&server, &cookie, "/api/admin/canteen-days").await;
        assert_eq!(days["total"], json!(WEEK.len()));
        // An editor opens a draft and its history as any other post's.
        let draft = posts::Entity::find()
            .filter(posts::Column::Published.eq(false))
            .one(&ctx.db)
            .await
            .expect("read")
            .expect("a draft");
        let path = format!("/api/admin/posts/{}", draft.id);
        let shown = admin_get(&server, &cookie, &path).await;
        assert_eq!(shown["title"], json!(draft.title));
        let history = admin_get(&server, &cookie, &format!("{path}/revisions")).await;
        assert_eq!(history["total"], json!(2), "{history}");
        let log = admin_get(&server, &cookie, "/api/admin/activity").await;
        let entries = log["total"].as_u64().expect("a total");
        assert!(entries > 0, "{log}");
    })
    .await;
}
