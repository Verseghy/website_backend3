//! Tests of the `orphan_sweep` task (research: DECISIONS R31 (D141); ADR 0011
//! §6, ADR 0016 §3), on a per-test database and a media volume of the
//! test's own, with the registrations of the test-only `owned_file_probes`
//! entity (`tests/support/owned_file_probes.rs`) in place of the production
//! ones, as the `DeleteOwnedFiles` worker's tests have them.
//!
//! `config/test.yaml` runs jobs in `ForegroundBlocking` mode, so an apply
//! runs the worker inline and its removals are visible at once. The tests
//! that look at the jobs themselves run the sweep on a copy of the context
//! that queues them as production does (`support::queued`), where no
//! worker runs them.
//!
//! The import guard is checked per folder (research: DECISIONS R65 (D298)):
//! the probe registrations give all three of their folders one owner table,
//! so the tests of the guard per table run on the production registry,
//! `FILE_OWNERS`, whose tables (`authors`, `colleagues`, `posts`) the
//! migrated test database has, each folder with an unreferenced file. The
//! `import` entries are written as the import's table writer writes them.
//!
//! The task writes to stdout, where no test in this process reads it, so the
//! tests of its output call `sweep` with a buffer, and the tests of the task
//! run it as the CLI runs it, through `loco_rs::boot::run_task` with the
//! app's own task registry: the lock-held path, the refusals of the
//! arguments and the import guard's failed run. What the built binary does
//! is `tests/cli/orphan_sweep.rs`'s. The output's form, line by line, is
//! tested in `src/domain/orphan_sweep.rs`.
//!
//! A file's age comes from the file system, so the tests read the times of
//! the files they wrote and place the app clock relative to them, never
//! reading the wall clock (recipe 7 of the project skill). Every file name
//! is invented.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    os::unix::{ffi::OsStrExt as _, fs::MetadataExt as _},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use backend3::{
    app::App,
    domain::{
        activity::{Action, Actor},
        media_rules::EntityImageFolder,
        orphan_sweep::{
            MIN_AGE, RECREATE_THE_DATABASE, RUN_THE_IMPORT, SweepMode, TASK_NAME, owner_tables,
        },
        owned_files::{FILE_OWNERS, FileOwner, MAX_PATHS_PER_JOB, OwnedPath},
    },
    models::activity_log::{self, EntityRef, Entry},
    tasks::orphan_sweep::sweep,
    workers::delete_owned_files::{OwnedFiles, WorkerArgs},
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{Result, app::AppContext, boot::run_task, task::Vars};
use tokio::time::timeout;

use crate::support::{
    TempMedia, create_queue_table, hold_task_lock,
    owned_file_probes::{
        self, OWNERS, ProbeRevision, append_revision, insert, new_name, path, stored,
    },
    queued::{queued_context, queued_jobs},
    time_limit, with_app_at,
};

const AUTHORS: EntityImageFolder = EntityImageFolder::AuthorImages;
const GALLERY: EntityImageFolder = EntityImageFolder::PostImages;
const INDEX: EntityImageFolder = EntityImageFolder::PostIndexImages;

/// Where the app clock starts; every test moves it relative to the files.
fn start() -> DateTime<Utc> {
    "2026-12-18T09:00:00Z".parse().expect("RFC 3339")
}

/// Points the context's owned-files handles, which the task and the worker
/// share, at `volume` and `owners`.
fn use_volume(ctx: &AppContext, volume: &TempMedia, owners: &'static [FileOwner]) {
    ctx.shared_store.insert(
        OwnedFiles::with_owners(volume.settings().clone(), owners).expect("valid registrations"),
    );
}

/// Writes an invented file at `relative` below the volume's root, with its
/// folders, and returns its full path.
fn write_at(volume: &TempMedia, relative: &str) -> PathBuf {
    let file = volume.settings().root.join(relative);
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("create the folder");
    std::fs::write(&file, b"invented image bytes").expect("write the file");
    file
}

/// Writes an invented file for the owned path `path`.
fn write_file(volume: &TempMedia, path: &OwnedPath) -> PathBuf {
    write_at(volume, path.path())
}

/// The files below the volume's root, links included and followed by none,
/// as paths relative to it.
fn files(volume: &TempMedia) -> BTreeSet<PathBuf> {
    TempMedia::files(&volume.settings().root)
        .into_iter()
        .collect()
}

/// The same set, from owned paths and other relative paths.
fn set<'a>(paths: impl IntoIterator<Item = &'a str>) -> BTreeSet<PathBuf> {
    paths.into_iter().map(PathBuf::from).collect()
}

/// The modification and status-change times of the entry at `file`, read
/// without following a link, as the task reads them.
fn times(file: &Path) -> (DateTime<Utc>, DateTime<Utc>) {
    let meta = std::fs::symlink_metadata(file).expect("the entry's status");
    let instant = |seconds, nanoseconds: i64| {
        DateTime::from_timestamp(seconds, u32::try_from(nanoseconds).expect("nanoseconds"))
            .expect("an instant")
    };
    (
        instant(meta.mtime(), meta.mtime_nsec()),
        instant(meta.ctime(), meta.ctime_nsec()),
    )
}

/// The later of the two times of `file`, from which its age counts.
fn latest(file: &Path) -> DateTime<Utc> {
    let (modified, changed) = times(file);
    modified.max(changed)
}

/// The first instant at which every entry below the volume's root is old
/// enough: [`MIN_AGE`] after the latest of their times.
fn all_old_enough(volume: &TempMedia) -> DateTime<Utc> {
    let root = &volume.settings().root;
    TempMedia::files(root)
        .iter()
        .map(|relative| latest(&root.join(relative)))
        .max()
        .expect("files on the volume")
        + MIN_AGE
}

/// Sets the modification time of `file` (its status-change time becomes the
/// time of the call, as for any change of a file's status).
fn set_modified(file: &Path, modified: DateTime<Utc>) {
    std::fs::File::options()
        .write(true)
        .open(file)
        .expect("open the file")
        .set_modified(SystemTime::from(modified))
        .expect("set the modification time");
}

/// Writes the `import` entry that the import's table writer writes for each
/// of `tables` (`tasks::import_mysql::writer`): `import`, by the `import`
/// actor, about the whole table.
async fn import_wrote(ctx: &AppContext, tables: &[&'static str]) {
    for &table in tables {
        activity_log::record(
            &ctx.db,
            Actor::Import,
            Entry {
                entity: Some(EntityRef::table(table)),
                ..Entry::new(Action::Import)
            },
        )
        .await
        .expect("record the import entry");
    }
}

/// Writes the `import` entries of the probe registrations' one owner
/// table, which lift the task's import guard for all three of their
/// folders.
async fn import_ran(ctx: &AppContext) {
    import_wrote(ctx, &owner_tables(&OWNERS)).await;
}

/// Writes an invented file that nothing names in each of the four folders,
/// for the tests that run on the production registry, and returns them in
/// the order of `EntityImageFolder::ALL`.
fn one_orphan_per_folder(volume: &TempMedia) -> Vec<OwnedPath> {
    EntityImageFolder::ALL
        .into_iter()
        .map(|folder| {
            let file = path(folder, &new_name());
            write_file(volume, &file);
            file
        })
        .collect()
}

/// Runs one sweep with an output buffer, as the task runs it under its lock.
async fn swept(ctx: &AppContext, mode: SweepMode, now: DateTime<Utc>) -> (Result<()>, String) {
    let mut out = Vec::new();
    let result = sweep(ctx, mode, now, &mut out).await.map(|_| ());
    (result, String::from_utf8(out).expect("UTF-8 output"))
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

/// The text after `marker` on each line of `output` that starts with it.
fn after(output: &str, marker: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter_map(|line| line.strip_prefix(marker))
        .map(str::to_owned)
        .collect()
}

/// The paths of an apply's job lines, `  job <n>: <path>`.
fn queued_paths(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("  job "))
        .filter_map(|rest| rest.split_once(": "))
        .map(|(_, path)| path.to_owned())
        .collect()
}

/// The strings of owned paths.
fn strings<'a>(paths: impl IntoIterator<Item = &'a OwnedPath>) -> BTreeSet<String> {
    paths
        .into_iter()
        .map(|path| path.path().to_owned())
        .collect()
}

/// The files of the tests of a dry run and an apply, all written and with
/// the app clock's instant at which every one but `young` is old enough.
struct Scene {
    /// Files a probe row, live or trashed, or only a revision names.
    referenced: Vec<OwnedPath>,
    /// Files nothing names, one in each registered folder.
    unreferenced: Vec<OwnedPath>,
    /// A file nothing names, younger than a day at `now`.
    young: OwnedPath,
    /// Files outside the registered folders, relative to the root.
    elsewhere: Vec<&'static str>,
    /// The instant of the run.
    now: DateTime<Utc>,
}

/// Writes the [`Scene`]: a live probe with all three columns, which a
/// revision shows with two other files, a trashed probe, a file of each
/// folder that nothing names, a young one, and files outside the
/// registered folders (a media-library file, a sitemap, a colleague photo,
/// whose folder the probe registrations leave out).
async fn scene(ctx: &AppContext, volume: &TempMedia) -> Scene {
    let live = path(AUTHORS, &new_name());
    let trashed = path(AUTHORS, &new_name());
    let revision_only = path(AUTHORS, &new_name());
    let gallery = path(GALLERY, &new_name());
    let gallery_revision_only = path(GALLERY, &new_name());
    let index = path(INDEX, &new_name());
    let id = insert(
        &ctx.db,
        &ProbeRevision {
            image: Some(stored(AUTHORS, live.name())),
            index_image: Some(index.stored_value().to_owned()),
            images: vec![stored(GALLERY, gallery.name())],
        },
        false,
    )
    .await;
    append_revision(
        &ctx.db,
        id,
        &ProbeRevision {
            image: Some(stored(AUTHORS, revision_only.name())),
            images: vec![stored(GALLERY, gallery_revision_only.name())],
            ..ProbeRevision::default()
        },
    )
    .await;
    insert(
        &ctx.db,
        &ProbeRevision {
            image: Some(stored(AUTHORS, trashed.name())),
            ..ProbeRevision::default()
        },
        true,
    )
    .await;
    let referenced = vec![
        live,
        trashed,
        revision_only,
        gallery,
        gallery_revision_only,
        index,
    ];
    let unreferenced = vec![
        path(AUTHORS, &new_name()),
        path(GALLERY, &new_name()),
        path(INDEX, &new_name()),
    ];
    let young = path(AUTHORS, &new_name());
    let elsewhere = vec![
        "uploads/docs/invented.pdf",
        "sitemap.xml",
        "colleagues_images/0123456789abcdef0123456789abcdef.jpg",
    ];
    for file in referenced.iter().chain(&unreferenced).chain([&young]) {
        write_file(volume, file);
    }
    for relative in &elsewhere {
        write_at(volume, relative);
    }
    let now = all_old_enough(volume);
    // Changed an hour before the run: the later of its two times.
    set_modified(
        &volume.settings().root.join(young.path()),
        now - TimeDelta::hours(1),
    );
    Scene {
        referenced,
        unreferenced,
        young,
        elsewhere,
        now,
    }
}

impl Scene {
    /// Every file of the scene, as paths relative to the root.
    fn all(&self) -> BTreeSet<PathBuf> {
        let mut all = set(self.referenced.iter().map(OwnedPath::path));
        all.extend(set(self.unreferenced.iter().map(OwnedPath::path)));
        all.insert(PathBuf::from(self.young.path()));
        all.extend(set(self.elsewhere.iter().copied()));
        all
    }

    /// What an apply leaves: everything but the unreferenced files.
    fn kept(&self) -> BTreeSet<PathBuf> {
        let mut kept = self.all();
        for file in &self.unreferenced {
            kept.remove(Path::new(file.path()));
        }
        kept
    }
}

#[tokio::test]
async fn before_the_import_of_its_owner_table_no_folder_is_listed_or_queued_and_the_run_fails() {
    with_app_at(start(), |_router, ctx, clock| async move {
        owned_file_probes::create_table(&ctx.db).await;
        create_queue_table(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, &OWNERS);
        let orphan = path(AUTHORS, &new_name());
        write_file(&volume, &orphan);
        let now = all_old_enough(&volume);
        clock.set(now);
        let queued = queued_context(&ctx);
        // An `import` entry of a table that owns no file lifts nothing: the
        // guard as first built (D141) would have gone on here.
        import_wrote(&ctx, &["users", "labels"]).await;

        for (mode, done) in [
            (SweepMode::DryRun, "dry run done"),
            (SweepMode::Apply, "apply done"),
        ] {
            let (result, output) = swept(&queued, mode, now).await;
            let message = result.expect_err("every folder waits").to_string();
            assert!(
                message.starts_with(
                    "orphan_sweep did not sweep posts_images/ (owned_file_probes), \
                     posts_images/index/ (owned_file_probes), authors_images/ \
                     (owned_file_probes): the activity log holds no `import` entry"
                ),
                "{message}"
            );
            // An import has committed (the `users` and `labels` entries), so
            // the import would refuse this database: the error never says to
            // run it.
            assert!(message.contains(RECREATE_THE_DATABASE), "{message}");
            assert!(!message.contains(RUN_THE_IMPORT), "{message}");
            // Every folder's one line, and no entry of it.
            let waits = "not swept: waits for the import of the table owned_file_probes, which \
                         has no `import` entry yet; nothing in it was listed";
            assert_eq!(
                output.lines().skip(1).collect::<Vec<_>>(),
                [
                    format!("posts_images/: {waits}"),
                    format!("posts_images/index/: {waits}"),
                    format!("authors_images/: {waits}"),
                    format!(
                        "orphan_sweep: {done}: 0 entries in 0 folders: 0 skipped, 0 too young, \
                         0 old enough; {}; not swept, waiting for the import: posts_images/ \
                         (owned_file_probes), posts_images/index/ (owned_file_probes), \
                         authors_images/ (owned_file_probes)",
                        if mode == SweepMode::Apply {
                            "queued 0 paths in 0 jobs"
                        } else {
                            "the worker would remove 0 files; nothing was queued"
                        }
                    ),
                ],
                "{output}"
            );
        }
        // The task itself, as the CLI runs it: the error is its non-zero exit.
        for arguments in [&[][..], &[("apply", "yes")][..]] {
            let error = run(&ctx, arguments).await.expect_err("every folder waits");
            assert!(
                error.to_string().starts_with("orphan_sweep did not sweep "),
                "{error}"
            );
        }
        assert_eq!(queued_jobs(&ctx).await, Vec::new());
        assert_eq!(files(&volume), set([orphan.path()]));

        // A run in which every folder waits opens no folder, so an
        // unmounted volume does not change its message.
        let unmounted = volume.base().join("unmounted");
        std::fs::rename(&volume.settings().root, &unmounted).expect("unmount the root");
        let (result, _) = swept(&ctx, SweepMode::DryRun, now).await;
        let message = result.expect_err("every folder waits").to_string();
        assert!(
            message.starts_with("orphan_sweep did not sweep "),
            "{message}"
        );
        std::fs::rename(&unmounted, &volume.settings().root).expect("mount the root again");

        // Once the import has committed the owner table, the same run goes
        // through.
        import_ran(&ctx).await;
        run(&ctx, &[("apply", "yes")]).await.expect("the sweep");
        assert_eq!(files(&volume), BTreeSet::new());
    })
    .await;
}

/// D298's case: a database that an importer without a step for one owner
/// table filled (here `colleagues`). The folders whose owner tables have
/// their entries are swept; the colleagues' folder is skipped and named with
/// its table, and the run exits non-zero after the others are done, with
/// the advice that fits a database on which the import will not run again.
#[tokio::test]
async fn only_the_folders_whose_owner_tables_were_imported_are_swept_and_the_run_fails() {
    with_app_at(start(), |_router, ctx, clock| async move {
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, FILE_OWNERS);
        import_wrote(&ctx, &["users", "authors", "labels", "posts", "events"]).await;
        let orphans = one_orphan_per_folder(&volume);
        let colleague = orphans
            .iter()
            .find(|file| file.folder() == EntityImageFolder::ColleagueImages)
            .expect("a colleague's file")
            .clone();
        let now = all_old_enough(&volume);
        clock.set(now);

        let waits = "colleagues_images/: not swept: waits for the import of the table \
                     colleagues, which has no `import` entry yet; nothing in it was listed\n";
        let (result, output) = swept(&ctx, SweepMode::DryRun, now).await;
        let message = result.expect_err("a folder waits").to_string();
        assert!(
            message.starts_with(
                "orphan_sweep did not sweep colleagues_images/ (colleagues): the activity log \
                 holds no `import` entry of the owner tables in brackets"
            ),
            "{message}"
        );
        // The import that filled this database will not run again on it
        // (data-migration.md §4.2): the error says to recreate the database
        // or leave the folder unswept, never to run the import.
        assert!(message.contains(RECREATE_THE_DATABASE), "{message}");
        assert!(!message.contains(RUN_THE_IMPORT), "{message}");
        let others: Vec<&OwnedPath> = orphans.iter().filter(|file| **file != colleague).collect();
        assert_eq!(
            after(&output, "  would remove: "),
            strings(others.iter().copied()),
            "{output}"
        );
        assert!(output.contains(waits), "{output}");
        assert!(
            output.ends_with(
                "the worker would remove 3 files; nothing was queued; not swept, waiting for the \
                 import: colleagues_images/ (colleagues)\n"
            ),
            "{output}"
        );
        assert_eq!(files(&volume), set(orphans.iter().map(OwnedPath::path)));

        // An apply removes the other folders' files and keeps the colleague's.
        let (result, output) = swept(&ctx, SweepMode::Apply, now).await;
        result.expect_err("a folder waits");
        assert_eq!(queued_paths(&output), strings(others.iter().copied()));
        assert!(output.contains(waits), "{output}");
        assert_eq!(files(&volume), set([colleague.path()]));
        // The task, as the CLI runs it, exits non-zero for it.
        let error = run(&ctx, &[("apply", "yes")])
            .await
            .expect_err("a folder waits");
        assert!(
            error
                .to_string()
                .starts_with("orphan_sweep did not sweep colleagues_images/ (colleagues): "),
            "{error}"
        );
        assert_eq!(files(&volume), set([colleague.path()]));

        // The step's entry, also for a table without rows, lifts it.
        import_wrote(&ctx, &["colleagues"]).await;
        run(&ctx, &[("apply", "yes")]).await.expect("the sweep");
        assert_eq!(files(&volume), BTreeSet::new());
    })
    .await;
}

/// The import has written every owner table: every folder is swept and the
/// run exits 0.
#[tokio::test]
async fn once_every_owner_table_was_imported_every_folder_is_swept_and_the_run_succeeds() {
    with_app_at(start(), |_router, ctx, clock| async move {
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, FILE_OWNERS);
        import_wrote(&ctx, &owner_tables(FILE_OWNERS)).await;
        let orphans = one_orphan_per_folder(&volume);
        let now = all_old_enough(&volume);
        clock.set(now);

        let mut out = Vec::new();
        let totals = sweep(&ctx, SweepMode::DryRun, now, &mut out)
            .await
            .expect("the dry run");
        let output = String::from_utf8(out).expect("UTF-8 output");
        assert_eq!(totals.folders, EntityImageFolder::ALL.len());
        assert!(totals.waiting.is_empty(), "{totals:?}");
        assert_eq!(after(&output, "  would remove: "), strings(&orphans));
        assert!(!output.contains("not swept"), "{output}");
        run(&ctx, &[("apply", "yes")]).await.expect("the sweep");
        assert_eq!(files(&volume), BTreeSet::new());
    })
    .await;
}

/// No owner table has its entry, as on a database before the cut-over
/// import: every folder is skipped and named, nothing is listed or queued,
/// and the run exits non-zero with the advice to run the import, which can
/// still run on this database.
#[tokio::test]
async fn before_any_import_every_folder_of_the_registry_is_skipped_and_named() {
    with_app_at(start(), |_router, ctx, clock| async move {
        create_queue_table(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, FILE_OWNERS);
        let orphans = one_orphan_per_folder(&volume);
        let now = all_old_enough(&volume);
        clock.set(now);
        let queued = queued_context(&ctx);

        let (result, output) = swept(&queued, SweepMode::Apply, now).await;
        let message = result.expect_err("every folder waits").to_string();
        assert!(
            message.starts_with(
                "orphan_sweep did not sweep posts_images/ (posts), posts_images/index/ (posts), \
                 authors_images/ (authors), colleagues_images/ (colleagues): "
            ),
            "{message}"
        );
        // No import has committed, so it can still run: the error says so.
        assert!(message.contains(RUN_THE_IMPORT), "{message}");
        assert!(!message.contains(RECREATE_THE_DATABASE), "{message}");
        assert_eq!(
            output
                .lines()
                .filter(|line| line.contains(": not swept: waits for the import of the table "))
                .count(),
            EntityImageFolder::ALL.len(),
            "{output}"
        );
        assert_eq!(queued_paths(&output), BTreeSet::new(), "{output}");
        assert_eq!(queued_jobs(&ctx).await, Vec::new());
        run(&ctx, &[("apply", "yes")])
            .await
            .expect_err("every folder waits");
        assert_eq!(files(&volume), set(orphans.iter().map(OwnedPath::path)));
    })
    .await;
}

#[tokio::test]
async fn a_dry_run_removes_and_queues_nothing_and_reports_exactly_the_unreferenced_files() {
    with_app_at(start(), |_router, ctx, clock| async move {
        owned_file_probes::create_table(&ctx.db).await;
        create_queue_table(&ctx).await;
        import_ran(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, &OWNERS);
        let scene = scene(&ctx, &volume).await;
        clock.set(scene.now);
        let queued = queued_context(&ctx);

        let (result, output) = swept(&queued, SweepMode::DryRun, scene.now).await;
        result.expect("the dry run");
        assert_eq!(
            after(&output, "  would remove: "),
            strings(&scene.unreferenced),
            "{output}"
        );
        assert_eq!(
            after(&output, "  too young: "),
            strings([&scene.young]),
            "{output}"
        );
        assert!(output.starts_with("orphan_sweep: dry run: "), "{output}");
        assert!(
            output.ends_with("the worker would remove 3 files; nothing was queued\n"),
            "{output}"
        );
        // Only the three registered folders; the colleague photo, the
        // library and the sitemap are never listed.
        assert!(!output.contains("colleagues_images"), "{output}");
        assert!(!output.contains("uploads"), "{output}");
        assert!(!output.contains("sitemap"), "{output}");
        assert_eq!(queued_jobs(&ctx).await, Vec::new());
        assert_eq!(files(&volume), scene.all());

        // The task's default is the dry run: under ForegroundBlocking, a job
        // would have run at once and removed the unreferenced files.
        run(&ctx, &[]).await.expect("the dry run");
        assert_eq!(files(&volume), scene.all());
    })
    .await;
}

#[tokio::test]
async fn apply_removes_exactly_the_unreferenced_files_old_enough_and_a_second_apply_nothing_more() {
    with_app_at(start(), |_router, ctx, clock| async move {
        owned_file_probes::create_table(&ctx.db).await;
        import_ran(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, &OWNERS);
        let scene = scene(&ctx, &volume).await;
        clock.set(scene.now);

        let (result, output) = swept(&ctx, SweepMode::Apply, scene.now).await;
        result.expect("the apply");
        // Every file old enough is queued; the worker's own check keeps the
        // ones that a live row, a trashed row or only a revision names.
        let mut old_enough = strings(&scene.referenced);
        old_enough.extend(strings(&scene.unreferenced));
        assert_eq!(queued_paths(&output), old_enough, "{output}");
        assert_eq!(after(&output, "  too young: "), strings([&scene.young]));
        assert!(output.ends_with("queued 9 paths in 3 jobs\n"), "{output}");
        assert_eq!(files(&volume), scene.kept());

        // Idempotent (ADR 0016 §4): the task again removes nothing more and
        // does not fail.
        run(&ctx, &[("apply", "yes")])
            .await
            .expect("the second apply");
        assert_eq!(files(&volume), scene.kept());
        let (result, output) = swept(&ctx, SweepMode::DryRun, scene.now).await;
        result.expect("a dry run after it");
        assert_eq!(after(&output, "  would remove: "), BTreeSet::new());
    })
    .await;
}

#[tokio::test]
async fn a_young_unreferenced_file_is_kept_until_the_later_of_its_times_is_a_day_old() {
    with_app_at(start(), |_router, ctx, clock| async move {
        owned_file_probes::create_table(&ctx.db).await;
        import_ran(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, &OWNERS);

        // The boundary: a nanosecond short of a day is young, a day is not.
        let file = path(AUTHORS, &new_name());
        let written = write_file(&volume, &file);
        let day_old = latest(&written) + MIN_AGE;
        clock.set(day_old - TimeDelta::nanoseconds(1));
        run(&ctx, &[("apply", "yes")]).await.expect("the apply");
        assert_eq!(files(&volume), set([file.path()]));
        let (_, output) = swept(&ctx, SweepMode::DryRun, day_old - TimeDelta::nanoseconds(1)).await;
        assert_eq!(after(&output, "  too young: "), strings([&file]));
        clock.set(day_old);
        run(&ctx, &[("apply", "yes")]).await.expect("the apply");
        assert_eq!(files(&volume), BTreeSet::new());

        // Renamed into place an hour ago with content from long ago: the
        // status-change time keeps it young.
        let moved = path(AUTHORS, &new_name());
        let written = write_file(&volume, &moved);
        set_modified(&written, "2001-03-04T05:06:07Z".parse().expect("RFC 3339"));
        let (_, changed) = times(&written);
        clock.set(changed + TimeDelta::hours(1));
        run(&ctx, &[("apply", "yes")]).await.expect("the apply");
        assert_eq!(files(&volume), set([moved.path()]));
        clock.set(changed + MIN_AGE);
        run(&ctx, &[("apply", "yes")]).await.expect("the apply");
        assert_eq!(files(&volume), BTreeSet::new());

        // A modification time in the future counts as young, however long
        // after its status change the run is.
        let ahead = path(AUTHORS, &new_name());
        let written = write_file(&volume, &ahead);
        set_modified(&written, "2999-01-01T00:00:00Z".parse().expect("RFC 3339"));
        let (_, changed) = times(&written);
        clock.set(changed + TimeDelta::days(30));
        run(&ctx, &[("apply", "yes")]).await.expect("the apply");
        assert_eq!(files(&volume), set([ahead.path()]));
    })
    .await;
}

#[tokio::test]
async fn the_index_folder_a_link_and_an_unregistered_folder_are_never_taken_as_files() {
    with_app_at(start(), |_router, ctx, clock| async move {
        owned_file_probes::create_table(&ctx.db).await;
        import_ran(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, &OWNERS);
        let root = volume.settings().root.clone();

        let in_index = path(INDEX, &new_name());
        let in_gallery = path(GALLERY, &new_name());
        write_file(&volume, &in_index);
        write_file(&volume, &in_gallery);
        // A link in a registered folder to a file outside it, and one to a
        // folder: neither is a file of the folder, and neither is followed.
        let outside = volume.base().join("elsewhere");
        std::fs::create_dir_all(&outside).expect("create");
        let target = outside.join("0123456789abcdef0123456789abcdef.jpg");
        std::fs::write(&target, b"invented").expect("write");
        std::fs::create_dir_all(root.join("authors_images")).expect("create");
        std::os::unix::fs::symlink(&target, root.join("authors_images/linked.jpg"))
            .expect("link the file");
        std::os::unix::fs::symlink(&outside, root.join("authors_images/linked_folder"))
            .expect("link the folder");
        // A name that no owned file can have; one that is not UTF-8 (`k`,
        // the Latin-1 byte of `é`, then `p.jpg`), which no row can name and
        // whose lossy form, a path that does not exist, is never queued; and
        // an unregistered folder.
        write_at(&volume, "authors_images/.hidden.jpg");
        let not_utf8 = PathBuf::from("authors_images").join(OsStr::from_bytes(b"k\xe9p.jpg"));
        std::fs::write(root.join(&not_utf8), b"invented").expect("write the file");
        let colleague = "colleagues_images/0123456789abcdef0123456789abcdef.jpg";
        write_at(&volume, colleague);
        let now = all_old_enough(&volume).max(latest(&target) + MIN_AGE);
        clock.set(now);

        let (result, output) = swept(&ctx, SweepMode::Apply, now).await;
        result.expect("the apply");
        let skipped = after(&output, "  skipped: ");
        assert_eq!(
            skipped,
            BTreeSet::from([
                "authors_images/.hidden.jpg: no owned file can have this path: the path is not \
                 a safe path below the media root: a path segment is or starts with a dot"
                    .to_owned(),
                "authors_images/linked.jpg: a symbolic link, which is never followed".to_owned(),
                "authors_images/linked_folder: a symbolic link, which is never followed".to_owned(),
                "authors_images/k\u{fffd}p.jpg: its name is not UTF-8, so no row can name it"
                    .to_owned(),
                "posts_images/index: a directory; a run takes only the files directly inside a \
                 folder"
                    .to_owned(),
            ]),
            "{output}"
        );
        // posts_images/index/ is a folder of its own, not a file of
        // posts_images/; its file and the gallery's went.
        assert_eq!(
            queued_paths(&output),
            strings([&in_gallery, &in_index]),
            "{output}"
        );
        assert!(
            output.contains("posts_images/index/: 1 entry listed: "),
            "{output}"
        );
        assert!(!output.contains("colleagues_images"), "{output}");
        let mut kept = set([
            "authors_images/.hidden.jpg",
            "authors_images/linked.jpg",
            "authors_images/linked_folder",
            colleague,
        ]);
        kept.insert(not_utf8);
        assert_eq!(files(&volume), kept);
        assert!(target.exists(), "the file behind the link stays");
    })
    .await;
}

#[tokio::test]
async fn a_registered_folder_that_is_a_link_is_not_listed_and_fails_the_run_after_the_others() {
    with_app_at(start(), |_router, ctx, clock| async move {
        owned_file_probes::create_table(&ctx.db).await;
        import_ran(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, &OWNERS);
        let in_gallery = path(GALLERY, &new_name());
        write_file(&volume, &in_gallery);
        let outside = volume.base().join("elsewhere");
        std::fs::create_dir_all(&outside).expect("create");
        let target = outside.join("0123456789abcdef0123456789abcdef.jpg");
        std::fs::write(&target, b"invented").expect("write");
        std::os::unix::fs::symlink(&outside, volume.settings().root.join("authors_images"))
            .expect("link the folder");
        let now = all_old_enough(&volume).max(latest(&target) + MIN_AGE);
        clock.set(now);

        let (result, output) = swept(&ctx, SweepMode::Apply, now).await;
        let error = result.expect_err("an unlisted folder").to_string();
        assert!(
            error.starts_with("orphan_sweep could not list authors_images/: "),
            "{error}"
        );
        assert!(
            output.contains(
                "authors_images/: not listed: authors_images/ is a symbolic link or not a \
                 directory, which is never followed\n"
            ),
            "{output}"
        );
        assert!(
            output.ends_with("; not listed: authors_images/\n"),
            "{output}"
        );
        // The other folders were taken up; the file behind the link stays.
        assert_eq!(queued_paths(&output), strings([&in_gallery]));
        assert!(target.exists());
        assert_eq!(files(&volume), set(["authors_images"]));
        // The task fails the same way, with the same files.
        run(&ctx, &[("apply", "yes")])
            .await
            .expect_err("an unlisted folder");
    })
    .await;
}

#[tokio::test]
async fn more_than_one_jobs_worth_of_files_go_out_in_several_jobs_each_within_the_limit() {
    with_app_at(start(), |_router, ctx, clock| async move {
        owned_file_probes::create_table(&ctx.db).await;
        create_queue_table(&ctx).await;
        import_ran(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, &OWNERS);
        let authors: Vec<OwnedPath> = (0..=MAX_PATHS_PER_JOB)
            .map(|_| path(AUTHORS, &new_name()))
            .collect();
        let gallery = [path(GALLERY, &new_name()), path(GALLERY, &new_name())];
        for file in authors.iter().chain(&gallery) {
            write_file(&volume, file);
        }
        let now = all_old_enough(&volume);
        clock.set(now);
        let queued = queued_context(&ctx);

        let (result, output) = swept(&queued, SweepMode::Apply, now).await;
        result.expect("the apply");
        let jobs = queued_jobs(&ctx).await;
        let sizes: Vec<usize> = jobs
            .iter()
            .map(|(_, _, data)| data["paths"].as_array().map_or(0, Vec::len))
            .collect();
        assert_eq!(sizes, [MAX_PATHS_PER_JOB, 2, 1]);
        let mut paths = BTreeSet::new();
        for (name, status, data) in &jobs {
            assert_eq!(
                (name.as_str(), status.as_str()),
                ("DeleteOwnedFiles", "queued")
            );
            let args: WorkerArgs = serde_json::from_value(data.clone()).expect("the args");
            assert!(args.paths.len() <= MAX_PATHS_PER_JOB);
            // A job holds the files of one folder.
            let folders: BTreeSet<_> = args
                .paths
                .iter()
                .map(|path| {
                    OwnedPath::parse(path)
                        .expect("an owned path")
                        .folder()
                        .path()
                })
                .collect();
            assert_eq!(folders.len(), 1, "{args:?}");
            paths.extend(args.paths);
        }
        let mut expected = strings(&authors);
        expected.extend(strings(&gallery));
        assert_eq!(paths, expected);
        assert_eq!(queued_paths(&output), expected);
        assert!(
            output.contains(
                "authors_images/: 257 entries listed: 0 skipped, 0 too young, 257 \
                             old enough, queued in 2 jobs\n"
            ),
            "{output}"
        );
        assert!(output.ends_with("queued 259 paths in 3 jobs\n"), "{output}");
        // No worker ran them: every file waits on the volume.
        assert_eq!(files(&volume).len(), MAX_PATHS_PER_JOB + 3);
    })
    .await;
}

/// The lock-held test every task has (ADR 0016, Consequences; recipe 6).
#[tokio::test]
async fn the_task_lists_and_queues_nothing_while_another_run_holds_the_lock() {
    with_app_at(start(), |_router, ctx, clock| async move {
        owned_file_probes::create_table(&ctx.db).await;
        import_ran(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, &OWNERS);
        let orphan = path(AUTHORS, &new_name());
        write_file(&volume, &orphan);
        clock.set(all_old_enough(&volume));

        let other_run = hold_task_lock(&ctx.db, TASK_NAME).await;
        timeout(
            time_limit(Duration::from_secs(10)),
            run(&ctx, &[("apply", "yes")]),
        )
        .await
        .expect("a skipped run returns at once")
        .expect("exit 0 while the lock is held");
        assert_eq!(files(&volume), set([orphan.path()]));

        other_run.rollback().await.expect("release the other run");
        run(&ctx, &[("apply", "yes")])
            .await
            .expect("a free lock runs the task");
        assert_eq!(files(&volume), BTreeSet::new());
    })
    .await;
}

#[tokio::test]
async fn every_other_argument_is_refused_by_name_before_anything_is_done() {
    with_app_at(start(), |_router, ctx, clock| async move {
        owned_file_probes::create_table(&ctx.db).await;
        import_ran(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, &OWNERS);
        let orphan = path(AUTHORS, &new_name());
        write_file(&volume, &orphan);
        clock.set(all_old_enough(&volume));

        for (arguments, expected) in [
            (
                &[("apply", "no")][..],
                "takes only the value `yes`, not \"no\"",
            ),
            (&[("apply", "YES")][..], "not \"YES\""),
            (&[("force", "yes")][..], "it takes no argument \"force\""),
            (
                &[("apply", "yes"), ("dry_run", "no")][..],
                "it takes no argument \"dry_run\"",
            ),
            (
                &[("apply", "no"), ("apply", "yes")][..],
                "the argument `apply` is given more than once",
            ),
        ] {
            let error = run(&ctx, arguments).await.expect_err("refused").to_string();
            assert!(
                error.starts_with("Refusing to run task `orphan_sweep`: "),
                "{error}"
            );
            assert!(error.contains(expected), "{arguments:?}: {error}");
            assert!(
                error.ends_with(
                    "Usage: backend3-cli task orphan_sweep [apply:yes]. Nothing was \
                                 listed or queued."
                ),
                "{error}"
            );
            assert_eq!(files(&volume), set([orphan.path()]));
        }
    })
    .await;
}

#[tokio::test]
async fn a_missing_media_root_fails_the_run_before_anything_is_listed() {
    with_app_at(start(), |_router, ctx, _clock| async move {
        import_ran(&ctx).await;
        let volume = TempMedia::new();
        use_volume(&ctx, &volume, &OWNERS);
        let unmounted = volume.base().join("unmounted");
        std::fs::rename(&volume.settings().root, &unmounted).expect("unmount the root");

        let (result, output) = swept(&ctx, SweepMode::DryRun, start()).await;
        let error = result.expect_err("no root").to_string();
        assert!(error.contains("settings.media.root"), "{error}");
        assert!(error.contains("mount the media volume"), "{error}");
        assert_eq!(output, "");
    })
    .await;
}
