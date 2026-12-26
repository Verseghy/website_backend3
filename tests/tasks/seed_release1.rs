//! Tests of the `seed_release1` task (ADR 0019 §5, ADR 0142; data-migration.md
//! §13 item 7) with the committed seed of `data/seed/release1/`.
//!
//! What a run leaves is read as the public site will read it, from `/api/v1`,
//! and compared with what the site has in its code today. Then what a run must
//! not do: come before the import, write twice, write over anybody's work, or
//! leave half of the seed behind. After every refusal the whole database and
//! every file, with its size and its time, are as they were.
//!
//! The import's `import` entries are written by hand, but for the one test that
//! runs the import itself. Every database and every media volume is the test's
//! own.

use std::{
    fs,
    os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use axum::http::StatusCode;
use backend3::{
    app::App,
    controllers::v1::media::PublicMedia,
    domain::{
        activity::{Action, Actor},
        banners::BannerInput,
        base_url::BaseUrl,
        import_mysql::resolutions::FileDigest,
        notices::{NoticeInput, NoticePriority},
        release1_seed::{NOTICES, REPORT_FILE, SEEDED_TABLES, TASK_NAME, import_tables},
        site_settings::{NEVER_SAVED_VERSION, SiteSettingsInput},
        sitemap::LISTED_TABLES,
        stale_save::BasedOn,
    },
    models::{
        activity_log::{self, EntityRef, Entry, has_import_entry, imported_tables},
        banners, diaktoll_issues, notices, revisions, site_settings,
    },
};
use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, boot::run_task, task::Vars};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::support::{
    CLI_MEDIA_PUBLIC_BASE_URL, LockRequest, ScratchDir, TempMedia, hold_task_lock, public_get,
    repository_root, time_limit, wait_for_lock_request, with_app_at, with_server_at,
};

/// The committed seed, whose copy in the image is the task's default.
const SEED: &str = "data/seed/release1";

/// The issue's PDF in the media library.
const PDF: &str = "uploads/diaktoll/ujsag_final_2021osz.pdf";

/// The banners' pictures, in the order of the home page.
const PICTURES: [&str; 3] = ["hatartalanul.jpg", "ntp.png", "bazisintezmeny_logo.png"];

/// The folder of the media library that gets them.
const FOLDER: &str = "uploads/partnerbannerek";

/// The members of the import's `summary.json` that the task reads, of an
/// `apply` run that ended well.
const IMPORT_SUMMARY: &str = r#"{
  "report_format": 1,
  "task": "import_mysql",
  "outcome": "completed",
  "arguments": { "mode": "apply" }
}
"#;

/// An instant after the cut-over.
fn instant() -> DateTime<Utc> {
    "2026-12-23T19:00:00Z".parse().expect("RFC 3339")
}

/// Where a test's runs write: a media volume that has the old site's PDF, and
/// the import's report directory with a report in it.
struct Place {
    volume: TempMedia,
    reports: ScratchDir,
}

impl Place {
    /// The place, and a copy of `ctx` whose media settings are its volume.
    fn new(ctx: &AppContext) -> (Self, AppContext) {
        let place = Self {
            volume: TempMedia::new(),
            reports: ScratchDir::new("seed-release1"),
        };
        place.write(PDF, b"%PDF-1.5 an invented issue");
        fs::write(place.reports.path().join("summary.json"), IMPORT_SUMMARY).expect("a report");
        let mut ctx = ctx.clone();
        let media = &mut ctx.config.settings.as_mut().expect("settings")["media"];
        let settings = place.volume.settings();
        media["root"] = json!(settings.root);
        media["tmp_dir"] = json!(settings.tmp_dir);
        media["trash_dir"] = json!(settings.trash_dir);
        media["min_free_bytes"] = json!(0);
        (place, ctx)
    }

    /// The file or folder at `path` below the media root.
    fn at(&self, path: &str) -> PathBuf {
        self.volume.settings().root.join(path)
    }

    /// The picture `name` in the media library.
    fn picture(&self, name: &str) -> PathBuf {
        self.at(FOLDER).join(name)
    }

    /// Writes `bytes` to `path` below the media root.
    fn write(&self, path: &str, bytes: &[u8]) {
        let file = self.at(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
        fs::write(file, bytes).expect("the file");
    }

    /// The report of the seed.
    fn report(&self) -> PathBuf {
        self.reports.path().join(REPORT_FILE)
    }

    /// Every file of the volume and of the report directory, with its size,
    /// its content's digest and the time of its last change.
    fn files(&self) -> Vec<(PathBuf, u64, String, SystemTime)> {
        [self.volume.base(), self.reports.path()]
            .into_iter()
            .flat_map(|dir| {
                TempMedia::files(dir).into_iter().map(|file| {
                    let path = dir.join(&file);
                    let metadata = fs::symlink_metadata(&path).expect("a file");
                    let digest = fs::read(&path).map(|bytes| FileDigest::of(&bytes).to_string());
                    (
                        path,
                        metadata.len(),
                        digest.unwrap_or_default(),
                        metadata.modified().expect("a time"),
                    )
                })
            })
            .collect()
    }
}

/// The rows of every table of the database, as text.
async fn dump(db: &DatabaseConnection) -> Vec<(String, String)> {
    let text = |sql: String| async move {
        db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .expect("a query")
            .iter()
            .map(|row| row.try_get_by_index::<String>(0).expect("a text"))
            .collect::<Vec<_>>()
    };
    let tables = text(
        "SELECT relname::text FROM pg_class WHERE relnamespace = 'public'::regnamespace AND \
         relkind = 'r' ORDER BY 1"
            .to_owned(),
    )
    .await;
    let mut dump = Vec::new();
    for table in tables {
        let rows = text(format!("SELECT t::text FROM \"{table}\" t ORDER BY 1")).await;
        dump.push((table, rows.join("\n")));
    }
    dump
}

/// Writes the entry that the import writes for each of `tables`.
async fn import_wrote(db: &DatabaseConnection, tables: impl IntoIterator<Item = &'static str>) {
    for table in tables {
        let entry = Entry {
            entity: Some(EntityRef::table(table)),
            ..Entry::new(Action::Import)
        };
        activity_log::record(db, Actor::Import, entry)
            .await
            .expect("the import entry");
    }
}

/// Runs the task through the app's registry with these arguments.
async fn run_with(ctx: &AppContext, arguments: &[(&str, &Path)]) -> Result<(), String> {
    let arguments = arguments
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.display().to_string()))
        .collect();
    let vars = Vars::from_cli_args(arguments);
    // Boxed, because the futures of the tests that hold it are large.
    Box::pin(run_task::<App>(ctx, Some(&TASK_NAME.to_owned()), &vars))
        .await
        .map_err(|error| error.to_string())
}

/// Runs the task with the committed seed and `place`'s report directory.
async fn run(ctx: &AppContext, place: &Place) -> Result<(), String> {
    let seed = repository_root().join(SEED);
    run_with(ctx, &[("report", place.reports.path()), ("seed", &seed)]).await
}

/// Runs the task, which has to refuse with every one of `words` and leave the
/// database and the files as they were.
async fn assert_refused(ctx: &AppContext, place: &Place, words: &[&str], context: &str) {
    let before = (dump(&ctx.db).await, place.files());
    let message = run(ctx, place).await.expect_err(context);
    for word in words.iter().chain(&["Nothing was written."]) {
        assert!(message.contains(word), "{context}: {word:?} in {message}");
    }
    assert_eq!((dump(&ctx.db).await, place.files()), before, "{context}");
}

/// An editor's new banner in a save that is not committed yet, on a connection
/// of its own.
async fn open_save(ctx: &AppContext) -> (DatabaseConnection, DatabaseTransaction) {
    let editor = sea_orm::Database::connect(ctx.config.database.uri.clone())
        .await
        .expect("connect");
    let save = editor.begin().await.expect("begin");
    let input = BannerInput::check("uploads/a.png", "Egy", "/", None, true);
    banners::Model::create(&save, Actor::System, &input.expect("a banner"), None)
        .await
        .expect("saved");
    (editor, save)
}

/// The table that a refusal names.
fn names(table: &str) -> String {
    format!("the table `{table}` holds something else than the seed's own rows")
}

/// How many entries the log holds about each of the seed's tables.
async fn entries(db: &DatabaseConnection) -> Vec<u64> {
    let mut entries = Vec::new();
    for table in SEEDED_TABLES.into_iter().chain([NOTICES]) {
        entries.push(activity_log::count_about(db, table).await.expect("a count"));
    }
    entries
}

/// Every place of the site that today's values of the seed come from, as
/// `/api/v1` has to answer it. The values are those of
/// `Verseghy/website_frontend@33bcfab4a28f2a7043fa4232def2d3a882770e20`, with
/// the media server's addresses, and written out here a second time, so that a
/// slip in the seed file shows.
#[tokio::test]
async fn the_first_run_gives_the_public_api_exactly_today_s_content() {
    with_server_at(instant(), |server, ctx, _clock| async move {
        let (place, ctx) = Place::new(&ctx);
        import_wrote(&ctx.db, import_tables()).await;
        let base = BaseUrl::parse(CLI_MEDIA_PUBLIC_BASE_URL).expect("a base");
        ctx.shared_store.insert(PublicMedia { base });
        run(&ctx, &place).await.expect("a run");

        let get = |path: &'static str| {
            let server = &server;
            async move {
                let response = public_get(server, path).await;
                assert_eq!(response.status_code(), StatusCode::OK, "{path}");
                let text = response.text();
                let value: Value = serde_json::from_str(&text).expect("JSON");
                (value, text)
            }
        };
        let (banners, _) = get("/api/v1/banners").await;
        let image = |name: &str| {
            format!(
                "https://backend.microshift.verseghy-gimnazium.net/storage/uploads/\
                 partnerbannerek/{name}"
            )
        };
        assert_eq!(
            banners,
            json!([
                {
                    "id": 1,
                    "image": image("hatartalanul.jpg"),
                    "alt": "Határtalanul",
                    "link": "/pages/hatartalanul",
                    "height": null
                },
                {
                    "id": 2,
                    "image": image("ntp.png"),
                    "alt": "Nemzeti Tehetség Program",
                    "link": "/pages/nemzeti-tehetseg-program",
                    "height": 160
                },
                {
                    "id": 3,
                    "image": image("bazisintezmeny_logo.png"),
                    "alt": "Oktatási Hivatal Bázisintézménye",
                    "link": "/pages/bazisintezmeny",
                    "height": 136
                }
            ])
        );
        let (settings, _) = get("/api/v1/settings").await;
        assert_eq!(
            settings,
            json!({
                "address": "5000 Szolnok, Tisza park 1.",
                "phones": [
                    { "label": null, "number": "56/514-953" },
                    { "label": null, "number": "20/540-4896" }
                ],
                "contactEmail": "verseghygimnazium@verseghy.net",
                "footerEmail": "contact@zoltanszepesi.com",
                "omIdentifier": "035992"
            })
        );
        // The address in the site's viewer, byte for byte.
        let viewer = "https://backend.microshift.verseghy-gimnazium.net/storage/uploads/diaktoll/\
                      ujsag_final_2021osz.pdf";
        let (issues, text) = get("/api/v1/diaktoll").await;
        assert_eq!(
            issues,
            json!([{
                "id": 1,
                "title": "2021. ősz",
                "issueDate": "2021-12-13",
                "coverImage": null,
                "pdf": viewer
            }])
        );
        assert!(text.contains(&format!(r#""pdf":"{viewer}""#)), "{text}");
        assert_eq!(get("/api/v1/notices").await.0, json!([]));
    })
    .await;
}

#[tokio::test]
async fn the_rows_are_the_importer_s_with_one_entry_per_table_and_the_reviewed_pictures() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (place, ctx) = Place::new(&ctx);
        import_wrote(&ctx.db, import_tables()).await;
        // The guards of the sitemap's worker and of `create_account` answer the
        // same before and after: the import's entries opened both.
        assert!(has_import_entry(&ctx.db).await.expect("read"));
        let gate = imported_tables(&ctx.db, &LISTED_TABLES)
            .await
            .expect("read");
        run(&ctx, &place).await.expect("a run");
        assert_eq!(
            imported_tables(&ctx.db, &LISTED_TABLES)
                .await
                .expect("read"),
            gate
        );
        assert!(has_import_entry(&ctx.db).await.expect("read"));

        let revisions = revisions::Entity::find()
            .order_by_asc(revisions::Column::Id)
            .all(&ctx.db)
            .await
            .expect("the revisions");
        let found: Vec<_> = revisions
            .iter()
            .map(|revision| {
                assert_eq!(revision.created_by, None);
                assert_eq!(
                    (revision.revision_no, revision.reason.as_str()),
                    (1, "import")
                );
                (revision.entity_type.as_str(), revision.entity_id)
            })
            .collect();
        assert_eq!(
            found,
            [
                ("banners", 1),
                ("banners", 2),
                ("banners", 3),
                ("site_settings", 1),
                ("diaktoll_issues", 1)
            ]
        );
        assert_eq!(entries(&ctx.db).await, [1, 1, 1, 0]);
        let seed = fs::read(repository_root().join(SEED).join("seed.toml")).expect("the seed");
        let digest = FileDigest::of(&seed).to_string();
        for (table, rows) in [("banners", 3), ("site_settings", 1), ("diaktoll_issues", 1)] {
            let entry = activity_log::Entity::find()
                .filter(activity_log::Column::EntityType.eq(table))
                .one(&ctx.db)
                .await
                .expect("read")
                .expect("the entry");
            assert_eq!((entry.action.as_str(), entry.entity_id), ("import", None));
            assert_eq!(entry.actor().expect("an actor"), Actor::Import);
            assert_eq!(
                entry.details,
                Some(json!({"task": TASK_NAME, "seed_sha256": digest, "rows": rows}))
            );
        }

        for name in PICTURES {
            let reviewed = fs::read(repository_root().join(SEED).join(name)).expect("a picture");
            let stored = place.picture(name);
            assert_eq!(fs::read(&stored).expect("the stored picture"), reviewed);
            let metadata = fs::metadata(&stored).expect("a file");
            // One name: the staging directory keeps none.
            assert_eq!((metadata.mode() & 0o7777, metadata.nlink()), (0o644, 1));
        }
        let folder = fs::metadata(place.at(FOLDER)).expect("the folder");
        assert_eq!(folder.mode() & 0o7777, 0o755);
        let staged = TempMedia::files(&place.volume.settings().tmp_dir);
        assert_eq!(staged, Vec::<PathBuf>::new());

        let report = fs::read_to_string(place.report()).expect("the report");
        assert_eq!(
            serde_json::from_str::<Value>(&report).expect("JSON"),
            json!({
                "report_format": 1,
                "task": TASK_NAME,
                "seed_sha256": digest,
                "rows": {
                    "banners": 3,
                    "site_settings": 1,
                    "diaktoll_issues": 1,
                    "notices": 0
                },
                "pictures": 3
            })
        );
        let mode = fs::metadata(place.report()).expect("a file").permissions();
        assert_eq!(mode.mode() & 0o7777, 0o600);
        // The import's own report is not touched.
        let summary = fs::read_to_string(place.reports.path().join("summary.json"));
        assert_eq!(summary.expect("the import's report"), IMPORT_SUMMARY);
    })
    .await;
}

#[tokio::test]
async fn a_second_run_writes_nothing_and_mends_only_a_missing_file() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (place, ctx) = Place::new(&ctx);
        import_wrote(&ctx.db, import_tables()).await;
        run(&ctx, &place).await.expect("the first run");
        let (rows, files) = (dump(&ctx.db).await, place.files());
        run(&ctx, &place).await.expect("the second run");
        assert_eq!((&dump(&ctx.db).await, &place.files()), (&rows, &files));

        // A run that was killed after its commit wrote no report, or a part of
        // one; and an older copy of the uploads lacks a picture.
        let report = fs::read(place.report()).expect("the report");
        fs::rename(place.report(), place.report().with_extension("json.part")).expect("a part");
        fs::remove_file(place.picture("ntp.png")).expect("remove");
        run(&ctx, &place).await.expect("the third run");
        assert_eq!(dump(&ctx.db).await, rows);
        assert_eq!(fs::read(place.report()).expect("the report"), report);
        let mended = place.files();
        assert_eq!(mended.len(), files.len());
        for (before, after) in files.iter().zip(&mended) {
            assert_eq!((&before.0, &before.2), (&after.0, &after.2));
            let written = before.0.ends_with("ntp.png") || before.0.ends_with(REPORT_FILE);
            assert!(
                written || before.3 == after.3,
                "{} changed",
                before.0.display()
            );
        }
    })
    .await;
}

#[tokio::test]
async fn before_the_import_has_written_every_table_the_seed_is_refused() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (place, ctx) = Place::new(&ctx);
        let words = ["the legacy import has not run", "`users`", "`menu_items`"];
        assert_refused(&ctx, &place, &words, "an empty database").await;
        // Whoever runs the seed too early opens no other task's guard.
        assert!(!has_import_entry(&ctx.db).await.expect("read"));

        // Entries of the seed's own form are no proof of the import, neither to
        // the seed nor to the sitemap.
        import_wrote(&ctx.db, SEEDED_TABLES).await;
        assert_refused(&ctx, &place, &words, "the seed's own entries").await;
        let listed = imported_tables(&ctx.db, &LISTED_TABLES)
            .await
            .expect("read");
        assert!(listed.is_empty(), "{listed:?}");

        import_wrote(&ctx.db, import_tables().filter(|table| *table != "events")).await;
        let words = ["holds no `import` entry about `events`)"];
        assert_refused(&ctx, &place, &words, "an import without a table").await;
    })
    .await;
}

/// What an editor did before the seed ran.
#[derive(Debug, Clone, Copy)]
enum Before {
    Banner,
    Settings,
    Issue,
    Notice,
}

#[tokio::test]
async fn an_editor_s_record_before_the_seed_refuses_and_names_its_table() {
    for (before, table) in [
        (Before::Banner, "banners"),
        (Before::Settings, "site_settings"),
        (Before::Issue, "diaktoll_issues"),
        (Before::Notice, "notices"),
    ] {
        with_app_at(instant(), |_router, ctx, _clock| async move {
            let (place, ctx) = Place::new(&ctx);
            import_wrote(&ctx.db, import_tables()).await;
            let txn = site_settings::begin_save(&ctx.db).await.expect("begin");
            let actor = Actor::System;
            match before {
                Before::Banner => {
                    let input = BannerInput::check("uploads/a.png", "Egy", "/", None, true);
                    banners::Model::create(&txn, actor, &input.expect("a banner"), None)
                        .await
                        .expect("saved");
                }
                Before::Settings => {
                    // Every field left empty still is a save.
                    let input = SiteSettingsInput::check(None, &[], None, None, None);
                    let based_on = BasedOn::new(NEVER_SAVED_VERSION, false);
                    let input = input.expect("settings");
                    site_settings::Model::save(&txn, actor, &input, based_on, None, None)
                        .await
                        .expect("saved");
                }
                Before::Issue => {
                    let day = "2021-12-13".parse().ok();
                    let input = backend3::domain::diaktoll::DiaktollInput::check(
                        "2021. ősz",
                        day,
                        PDF,
                        None,
                        true,
                    );
                    diaktoll_issues::Model::create(&txn, actor, &input.expect("an issue"), None)
                        .await
                        .expect("saved");
                }
                Before::Notice => {
                    let input =
                        NoticeInput::check("Egy hír", None, Some(NoticePriority::Medium), None);
                    notices::Model::create(&txn, actor, &input.expect("a notice"), None)
                        .await
                        .expect("saved");
                }
            }
            txn.commit().await.expect("commit");
            assert_refused(&ctx, &place, &[&names(table)], table).await;
        })
        .await;
    }
}

/// What an editor did after the seed ran.
#[derive(Debug, Clone, Copy)]
enum After {
    BannerChanged,
    BannerMoved,
    BannerTrashed,
    BannersPurged,
    SettingsSavedAgain,
    IssueTrashed,
}

#[tokio::test]
async fn an_editor_s_work_after_the_seed_is_never_written_over() {
    for (after, table, why) in [
        (
            After::BannerChanged,
            "banners",
            "not one of the seed file's",
        ),
        (After::BannerMoved, "banners", "their order is another"),
        (After::BannerTrashed, "banners", "one in the trash"),
        (After::BannersPurged, "banners", "it holds no row"),
        // The same values as the seed's, but saved by an editor.
        (After::SettingsSavedAgain, "site_settings", "changes of it"),
        (After::IssueTrashed, "diaktoll_issues", "one in the trash"),
    ] {
        with_app_at(instant(), |_router, ctx, _clock| async move {
            let (place, ctx) = Place::new(&ctx);
            import_wrote(&ctx.db, import_tables()).await;
            run(&ctx, &place).await.expect("the seed");
            let banners = banners::Entity::find()
                .order_by_asc(banners::Column::Id)
                .all(&ctx.db)
                .await
                .expect("the banners");
            let first = banners[0].clone();
            let txn = banners::begin_reorder(&ctx.db).await.expect("begin");
            let actor = Actor::System;
            match after {
                After::BannerChanged => {
                    let input = BannerInput::check(&first.image, "Más", &first.link, None, true);
                    let input = input.expect("a banner");
                    let banner = first.into_active_model();
                    banner
                        .edit(&txn, actor, &input, None, None)
                        .await
                        .expect("saved");
                }
                After::BannerMoved => {
                    let banner = first.into_active_model();
                    banner.move_to(&txn, actor, 2, None).await.expect("moved");
                }
                After::BannerTrashed => {
                    let banner = first.into_active_model();
                    banner
                        .move_to_trash(&txn, actor, None)
                        .await
                        .expect("deleted");
                }
                After::BannersPurged => {
                    for banner in banners {
                        let banner = banner.into_active_model();
                        let trashed = banner.move_to_trash(&txn, actor, None).await;
                        let banner = trashed.expect("deleted").into_active_model();
                        banner.purge(&txn, actor, None).await.expect("purged");
                    }
                }
                After::SettingsSavedAgain => {
                    let stored = site_settings::Entity::find().one(&txn).await.expect("read");
                    let stored = stored.expect("the settings");
                    let input = SiteSettingsInput::check(
                        stored.address.as_deref(),
                        &[
                            backend3::domain::site_settings::PhoneDraft {
                                number: "56/514-953",
                                label: None,
                            },
                            backend3::domain::site_settings::PhoneDraft {
                                number: "20/540-4896",
                                label: None,
                            },
                        ],
                        stored.contact_email.as_deref(),
                        stored.footer_email.as_deref(),
                        stored.om_identifier.as_deref(),
                    )
                    .expect("settings");
                    let based_on = BasedOn::new(stored.updated_at.to_utc(), false);
                    site_settings::Model::save(&txn, actor, &input, based_on, None, None)
                        .await
                        .expect("saved");
                }
                After::IssueTrashed => {
                    let issue = diaktoll_issues::Entity::find()
                        .one(&txn)
                        .await
                        .expect("read");
                    let issue = issue.expect("the issue").into_active_model();
                    issue
                        .move_to_trash(&txn, actor, None)
                        .await
                        .expect("deleted");
                }
            }
            txn.commit().await.expect("commit");
            let context = format!("{after:?}");
            assert_refused(&ctx, &place, &[&names(table), why], &context).await;
        })
        .await;
    }
}

#[tokio::test]
async fn something_else_in_a_picture_s_place_or_no_pdf_refuses_before_anything_is_written() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (place, ctx) = Place::new(&ctx);
        import_wrote(&ctx.db, import_tables()).await;
        // The last picture, so that a run that wrote the first two before it
        // looked would show.
        let last = PICTURES[2];
        let path = format!("{FOLDER}/{last}");
        let taken = format!("the media library has something else at {path}");
        place.write(&path, b"an editor's own logo");
        assert_refused(&ctx, &place, &[&taken], "another file").await;
        let picture = place.picture(last);
        fs::remove_file(&picture).expect("remove");
        fs::create_dir(&picture).expect("a folder");
        assert_refused(&ctx, &place, &[&taken], "a folder").await;
        fs::remove_dir(&picture).expect("remove");
        // A link is refused even when it leads to the same picture.
        symlink(repository_root().join(SEED).join(last), &picture).expect("a link");
        assert_refused(&ctx, &place, &[&taken], "a link").await;
        fs::remove_file(&picture).expect("remove");

        let words = [
            "the media library has no file uploads/diaktoll/ujsag_final_2021osz.pdf",
            "settings.media.root",
        ];
        fs::remove_file(place.at(PDF)).expect("remove");
        assert_refused(&ctx, &place, &words, "no PDF").await;
        place.write(PDF, b"no PDF at all");
        let words = [PDF, "content is not a PDF"];
        assert_refused(&ctx, &place, &words, "another content").await;

        // The same bytes are the picture, whoever put them there: they stay as
        // they are.
        place.write(PDF, b"%PDF-1.5 an invented issue");
        let reviewed = fs::read(repository_root().join(SEED).join(last)).expect("a picture");
        place.write(&path, &reviewed);
        let time = || {
            fs::metadata(place.picture(last))
                .expect("a file")
                .modified()
        };
        let before = time().expect("a time");
        run(&ctx, &place).await.expect("a run");
        assert_eq!(time().expect("a time"), before);
    })
    .await;
}

/// Makes the database refuse the last write of a run, or its commit.
async fn refuse_issues(db: &DatabaseConnection, trigger: &str) {
    db.execute_unprepared(&format!(
        "CREATE OR REPLACE FUNCTION refuse_issue() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
         IF NEW.entity_type = 'diaktoll_issues' THEN RAISE EXCEPTION 'no issue today'; END IF; \
         RETURN NEW; END $$; \
         CREATE {trigger} FOR EACH ROW EXECUTE FUNCTION refuse_issue()"
    ))
    .await
    .expect("the trigger");
}

#[tokio::test]
async fn a_run_that_fails_leaves_no_row_and_the_next_one_goes_on_with_its_pictures() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (place, ctx) = Place::new(&ctx);
        import_wrote(&ctx.db, import_tables()).await;
        let before = dump(&ctx.db).await;
        for (trigger, words) in [
            // After every other row, revision and entry.
            (
                "TRIGGER refuse_issue BEFORE INSERT ON activity_log",
                ["no row was written", "no issue today"],
            ),
            // At the commit, whose answer a run cannot trust in general.
            (
                "CONSTRAINT TRIGGER refuse_issue AFTER INSERT ON activity_log DEFERRABLE \
                 INITIALLY DEFERRED",
                ["the commit was not confirmed", "Run the task again"],
            ),
        ] {
            refuse_issues(&ctx.db, trigger).await;
            let message = run(&ctx, &place).await.expect_err(trigger);
            for word in words {
                assert!(message.contains(word), "{word:?} in {message}");
            }
            let drop = "DROP TRIGGER refuse_issue ON activity_log";
            ctx.db.execute_unprepared(drop).await.expect("drop");
            assert_eq!(dump(&ctx.db).await, before, "{trigger}");
            assert!(!place.report().exists(), "{trigger}");
        }
        // The pictures wait, whole, in their place, and nothing is staged.
        let left = place.files();
        let staged = TempMedia::files(&place.volume.settings().tmp_dir);
        assert_eq!(staged, Vec::<PathBuf>::new());
        assert!(PICTURES.iter().all(|name| place.picture(name).is_file()));

        run(&ctx, &place).await.expect("the next run");
        assert_eq!(entries(&ctx.db).await, [1, 1, 1, 0]);
        let files = place.files();
        assert_eq!(files.len(), left.len() + 1, "the report is new");
        assert!(left.iter().all(|file| files.contains(file)));
    })
    .await;
}

#[tokio::test]
async fn two_runs_never_overlap_and_a_save_under_way_is_waited_for() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (place, ctx) = Place::new(&ctx);
        import_wrote(&ctx.db, import_tables()).await;
        let before = (dump(&ctx.db).await, place.files());
        let holder = hold_task_lock(&ctx.db, TASK_NAME).await;
        run(&ctx, &place).await.expect("skipped");
        holder.rollback().await.expect("release");
        assert_eq!((dump(&ctx.db).await, place.files()), before);

        // An editor's banner that is not committed yet when the run looks.
        let (editor, save) = open_save(&ctx).await;
        let (outcome, ()) = tokio::join!(run(&ctx, &place), async {
            let request = LockRequest::Table {
                table: "banners",
                mode: "ShareRowExclusiveLock",
            };
            let observer = sea_orm::Database::connect(ctx.config.database.uri.clone())
                .await
                .expect("connect");
            wait_for_lock_request(&observer, request).await;
            observer.close().await.expect("close");
            save.commit().await.expect("commit");
        });
        editor.close().await.expect("close");
        let message = outcome.expect_err("a banner that was committed meanwhile");
        assert!(message.contains(&names("banners")), "{message}");
        assert_eq!(entries(&ctx.db).await, [1, 0, 0, 0]);
        assert_eq!(place.files(), before.1);
    })
    .await;
}

/// A save that somebody left open must not stop the cut-over window without a
/// word: the run gives up after its lock timeout, 10 seconds, and the same
/// command works once the save has ended.
#[tokio::test]
async fn a_save_that_stays_open_refuses_the_run_after_the_lock_timeout() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (place, ctx) = Place::new(&ctx);
        import_wrote(&ctx.db, import_tables()).await;
        let before = (dump(&ctx.db).await, place.files());
        let (editor, save) = open_save(&ctx).await;
        let limit = time_limit(Duration::from_secs(40));
        let message = timeout(limit, run(&ctx, &place))
            .await
            .expect("the run waited longer than its lock timeout")
            .expect_err("a table that stays locked");
        for word in ["could not be locked", "Nothing was written."] {
            assert!(message.contains(word), "{word:?} in {message}");
        }
        assert_eq!((dump(&ctx.db).await, place.files()), before);

        save.rollback().await.expect("the save ends");
        editor.close().await.expect("close");
        run(&ctx, &place).await.expect("the next run");
        assert_eq!(entries(&ctx.db).await, [1, 1, 1, 0]);
    })
    .await;
}

/// The rehearsal has two report directories, and the seed's report belongs in
/// the one of the run that wrote this database.
#[tokio::test]
async fn only_the_report_directory_of_the_import_s_apply_run_is_taken() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (place, ctx) = Place::new(&ctx);
        import_wrote(&ctx.db, import_tables()).await;
        let summary = place.reports.path().join("summary.json");
        let hint = "the report directory of the import's `mode:apply` run";
        for (content, reason) in [
            (None, "summary.json cannot be read"),
            (
                Some(IMPORT_SUMMARY.replace("apply", "dry-run")),
                "summary.json is the report of a dry run",
            ),
            (
                Some(IMPORT_SUMMARY.replace("completed", "failed")),
                "summary.json is the report of an import that failed",
            ),
            (
                Some(IMPORT_SUMMARY.replace("import_mysql", "content_normalize")),
                "summary.json is no report of import_mysql",
            ),
        ] {
            match &content {
                Some(content) => fs::write(&summary, content).expect("a report"),
                None => fs::remove_file(&summary).expect("remove"),
            }
            assert_refused(&ctx, &place, &[reason, hint], reason).await;
        }
        fs::write(&summary, IMPORT_SUMMARY).expect("the import's report");
        run(&ctx, &place).await.expect("a run");
    })
    .await;
}

#[tokio::test]
async fn a_seed_or_a_report_directory_that_is_not_in_order_is_refused() {
    with_app_at(instant(), |_router, ctx, _clock| async move {
        let (place, ctx) = Place::new(&ctx);
        import_wrote(&ctx.db, import_tables()).await;
        let before = (dump(&ctx.db).await, place.files());
        let committed = repository_root().join(SEED);
        let copy = ScratchDir::new("seed-copy");
        for name in PICTURES.into_iter().chain(["seed.toml"]) {
            fs::copy(committed.join(name), copy.path().join(name)).expect("a copy");
        }
        let reports = place.reports.path();
        let inside = place.at("uploads");
        let missing = reports.join("nincs");
        let refusal = |report: PathBuf, seed: PathBuf| {
            let ctx = &ctx;
            async move {
                run_with(ctx, &[("report", &report), ("seed", &seed)])
                    .await
                    .expect_err("a refusal")
            }
        };

        let message = refusal(inside.clone(), committed.clone()).await;
        assert!(message.contains("inside settings.media.root"), "{message}");
        let message = refusal(missing.clone(), committed.clone()).await;
        assert!(message.contains("the argument `report`"), "{message}");
        let message = refusal(reports.to_owned(), missing.clone()).await;
        assert!(message.contains("nincs/seed.toml"), "{message}");

        // Each change of the copy stays, and the first file of a run that is
        // not in order is the one that the refusal names.
        let seed = copy.path().join("seed.toml");
        let text = fs::read_to_string(&seed).expect("the seed");
        for (name, bytes, word) in [
            (PICTURES[2], b"another".to_vec(), "the seed file says"),
            (
                PICTURES[1],
                vec![0; (1 << 20) + 1],
                "is larger than 1048576",
            ),
            (
                "seed.toml",
                format!("{text}\nnotice = 1\n").into_bytes(),
                "unknown field",
            ),
            (
                "seed.toml",
                vec![b' '; (64 << 10) + 1],
                "is larger than 65536",
            ),
            ("seed.toml", vec![0xff], "utf-8"),
        ] {
            fs::write(copy.path().join(name), bytes).expect("a changed file");
            let message = refusal(reports.to_owned(), copy.path().to_owned()).await;
            assert!(message.contains(name), "{name}: {message}");
            assert!(message.contains(word), "{word}: {message}");
        }
        assert_eq!((dump(&ctx.db).await, place.files()), before);

        // The report of another seed is not written over.
        fs::write(place.report(), "{}").expect("a report");
        let words = ["is the report of another seed"];
        assert_refused(&ctx, &place, &words, "another report").await;
    })
    .await;
}

/// The order of the cut-over: the import itself, then the seed with the
/// import's report directory (cutover.md §6, phase 4).
#[cfg(feature = "import-mysql")]
#[tokio::test]
async fn the_seed_runs_after_the_import_and_leaves_its_report_as_it_is() {
    use super::import_mysql::{Paths, run_reported, with_importable_source};

    with_importable_source("", |ctx, _url| async move {
        let (place, ctx) = Place::new(&ctx);
        let paths = Paths::new();
        let import = run_reported(&ctx, "apply", &paths).await;
        assert_eq!(import.error, None);
        let summary = paths.report().join("summary.json");
        let before = fs::read(&summary).expect("the import's report");
        let seed = repository_root().join(SEED);
        run_with(&ctx, &[("report", &paths.report()), ("seed", &seed)])
            .await
            .expect("the seed after the import");
        assert_eq!(entries(&ctx.db).await, [1, 1, 1, 0]);
        assert_eq!(fs::read(&summary).expect("the import's report"), before);
        assert_eq!(
            paths.report_files(),
            [
                "pages.diff",
                "posts.diff",
                REPORT_FILE,
                "report.md",
                "signoff.md",
                "summary.json"
            ]
        );
        drop(place);
    })
    .await;
}
