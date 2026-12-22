//! The `PurgeMediaTrash` worker as the queue runs it (ADR 0015 §5, ADR 0016
//! §3): its app clock, its handle, its log lines, and its outcome when an
//! item fails. What a run does with each kind of item is
//! `tests/models/media_library_trash_clean_up.rs`'s.
//!
//! `config/test.yaml` runs jobs inline, so `perform_later` returns the job's
//! own outcome. The entries' time comes from PostgreSQL's clock, so the tests
//! set the app clock from it.

use backend3::{
    domain::{
        activity::{Action, Actor},
        media_paths::UploadsPath,
        media_trash::KEPT_FOR,
    },
    models::{
        activity_log::{self, EntityRef},
        media_library::trash::{delete, list},
    },
    workers::purge_media_trash::{MediaTrash, Worker, WorkerArgs},
};
use chrono::{DateTime, TimeDelta, Utc};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker};
use sea_orm::{ConnectionTrait as _, EntityTrait as _, QueryOrder as _};
use serde_json::Value;

use crate::{
    requests::request_log::Log,
    support::{TempMedia, with_app_at},
};

/// The instant at which each test's clock starts, before anything is due.
fn start() -> DateTime<Utc> {
    "2026-12-22T03:00:00Z".parse().expect("RFC 3339")
}

/// A volume of the test's own, given to the worker, with `names` as files of
/// `uploads/`.
fn volume_with(ctx: &AppContext, names: &[&str]) -> TempMedia {
    let volume = TempMedia::new();
    let uploads = volume.settings().root.join("uploads");
    std::fs::create_dir(&uploads).expect("create");
    for name in names {
        std::fs::write(uploads.join(name), "an invented file").expect("write");
    }
    ctx.shared_store.insert(MediaTrash {
        media: volume.settings().clone(),
    });
    volume
}

/// Deletes `uploads/<name>` into the trash; its trash id, and when it is
/// exactly 30 days old.
async fn deleted(ctx: &AppContext, volume: &TempMedia, name: &str) -> (i64, DateTime<Utc>) {
    let path = UploadsPath::parse(&format!("uploads/{name}")).expect(name);
    let id = delete(&ctx.db, Actor::System, None, volume.settings(), &path)
        .await
        .expect("deleted");
    let entry = activity_log::Entity::find()
        .order_by_desc(activity_log::Column::Id)
        .one(&ctx.db)
        .await
        .expect("read")
        .expect("its entry");
    (id, entry.occurred_at.to_utc() + KEPT_FOR)
}

/// Runs one job, inline.
async fn run(ctx: &AppContext) -> loco_rs::Result<String> {
    Worker::perform_later(ctx, WorkerArgs {}).await
}

/// How many items the trash lists.
async fn listed(ctx: &AppContext) -> usize {
    list(&ctx.db).await.expect("listed").len()
}

/// The fields of the one line of `log` whose message has `message`, with its
/// level.
fn line(lines: &[(String, Value)], message: &str) -> (String, Value) {
    let found: Vec<_> = lines
        .iter()
        .filter(|(_, line)| {
            line["fields"]["message"]
                .as_str()
                .is_some_and(|text| text.contains(message))
        })
        .collect();
    let [(_, line)] = found.as_slice() else {
        panic!("one line {message:?}: {found:?}");
    };
    (
        line["level"].as_str().expect("a level").to_owned(),
        line["fields"].clone(),
    )
}

#[tokio::test]
async fn the_job_deletes_what_is_older_than_thirty_days_by_the_app_clock() {
    with_app_at(start(), |_router, ctx, clock| async move {
        let volume = volume_with(&ctx, &["a.pdf"]);
        let (id, due) = deleted(&ctx, &volume, "a.pdf").await;
        let item = volume.settings().trash_dir.join(id.to_string());

        clock.set(due);
        run(&ctx).await.expect("nothing is due yet");
        assert!(item.exists());
        assert_eq!(listed(&ctx).await, 1);

        clock.advance(TimeDelta::microseconds(1));
        let (log, _guard) = Log::capture();
        run(&ctx).await.expect("the job succeeds");
        assert!(!item.exists());
        assert_eq!(listed(&ctx).await, 0);
        let (level, fields) = line(&log.take(), "cleaned the media trash up");
        assert_eq!(level, "INFO");
        assert_eq!(
            (&fields["purged"], &fields["failed"]),
            (&1.into(), &0.into())
        );

        // Idempotent (ADR 0016 §3).
        run(&ctx).await.expect("the second run succeeds");
        let entries = activity_log::Entity::find().all(&ctx.db).await;
        assert_eq!(entries.expect("read").len(), 2);
    })
    .await;
}

/// The log names a kept item by its trash id and says why (research:
/// DECISIONS R81 (D367)), and repeats nothing that an editor wrote.
#[tokio::test]
async fn a_kept_item_is_logged_on_every_run_and_fails_none() {
    with_app_at(start(), |_router, ctx, clock| async move {
        let volume = volume_with(&ctx, &["titkos-nev.pdf", "b.pdf"]);
        let (kept, _) = deleted(&ctx, &volume, "titkos-nev.pdf").await;
        let (_, due) = deleted(&ctx, &volume, "b.pdf").await;
        std::fs::write(volume.settings().trash_dir.join("jegyzet.txt"), "x").expect("write");
        ctx.db
            .execute_unprepared(
                "INSERT INTO banners (image, alt, link, position) \
                 VALUES ('uploads/titkos-nev.pdf', 'Titkos partner', '/', 0)",
            )
            .await
            .expect("insert");
        clock.set(due + TimeDelta::days(1));
        for purged in [1, 0] {
            let (log, guard) = Log::capture();
            run(&ctx).await.expect("a kept item is no failure");
            drop(guard);
            let lines = log.take();
            let (level, fields) = line(&lines, "kept a media trash item");
            assert_eq!(level, "WARN");
            assert_eq!(fields["trash_id"], kept);
            assert_eq!(fields["needed_by"], "Banner");
            assert_eq!(fields["total"], 1);
            let (level, fields) = line(&lines, "left alone what is no item");
            assert_eq!(level, "WARN");
            assert!(fields["names"].to_string().contains("jegyzet.txt"));
            let (_, fields) = line(&lines, "cleaned the media trash up");
            assert_eq!(
                (&fields["purged"], &fields["kept"]),
                (&purged.into(), &1.into())
            );
            for (text, _) in &lines {
                assert!(!text.to_lowercase().contains("titkos"), "{text}");
            }
        }
        assert_eq!(listed(&ctx).await, 1);
    })
    .await;
}

#[tokio::test]
async fn a_missing_volume_fails_the_job_and_a_retry_after_mounting_finishes_it() {
    with_app_at(start(), |_router, ctx, clock| async move {
        let volume = volume_with(&ctx, &["a.pdf"]);
        let (_, due) = deleted(&ctx, &volume, "a.pdf").await;
        clock.set(due + TimeDelta::days(1));
        let root = volume.settings().root.clone();
        let unmounted = volume.base().join("unmounted");
        std::fs::rename(&root, &unmounted).expect("unmount the root");
        let (log, guard) = Log::capture();
        let error = run(&ctx).await.expect_err("no root").to_string();
        drop(guard);
        assert!(
            error.starts_with("PurgeMediaTrash did not finish"),
            "{error}"
        );
        assert!(error.contains("settings.media.root"), "{error}");
        assert!(error.contains("jobs retry"), "{error}");
        assert_eq!(listed(&ctx).await, 1);
        // Loco logs the failed job at `DEBUG` only, so this line is what an
        // operator sees, and no other says that the run went well.
        let lines = log.take();
        let (level, fields) = line(&lines, "PurgeMediaTrash");
        assert_eq!(level, "ERROR");
        let message = fields["message"].as_str().expect("a message");
        assert!(message.contains("stopped before"), "{message}");
        let reason = fields["error"].as_str().expect("the reason");
        assert!(reason.contains("settings.media.root"), "{reason}");
        assert_eq!(fields["purged"], 0);

        std::fs::rename(&unmounted, &root).expect("mount the root");
        let (log, _guard) = Log::capture();
        run(&ctx).await.expect("the retry succeeds");
        assert_eq!(line(&log.take(), "PurgeMediaTrash").0, "INFO");
        assert_eq!(listed(&ctx).await, 0);
    })
    .await;
}

/// What no record could be asked for is named, so that an operator who
/// misses a file finds the run that deleted it.
#[tokio::test]
async fn an_item_whose_former_path_is_unknown_is_named_in_the_log() {
    with_app_at(start(), |_router, ctx, clock| async move {
        let volume = volume_with(&ctx, &["a.pdf"]);
        let (listed, due) = deleted(&ctx, &volume, "a.pdf").await;
        std::fs::write(volume.settings().trash_dir.join("71"), "x").expect("write");
        let entry = activity_log::Entry {
            entity: Some(EntityRef::table("posts")),
            ..activity_log::Entry::new(Action::Import)
        };
        activity_log::record(&ctx.db, Actor::Import, entry)
            .await
            .expect("recorded");
        clock.set(due + TimeDelta::days(1));
        let (log, _guard) = Log::capture();
        run(&ctx).await.expect("both go");
        let lines = log.take();
        let (level, fields) = line(&lines, "whose former path none tells");
        assert_eq!(level, "WARN");
        assert_eq!(
            (&fields["total"], &fields["trash_ids"]),
            (&1.into(), &"[71]".into())
        );
        assert_eq!(line(&lines, "cleaned the media trash up").1["purged"], 2);
        assert_ne!(listed, 71);
    })
    .await;
}

#[tokio::test]
async fn an_item_that_fails_is_named_in_the_error_and_the_others_go() {
    with_app_at(start(), |_router, ctx, clock| async move {
        let volume = volume_with(&ctx, &["a.pdf", "b.pdf"]);
        let (refused, _) = deleted(&ctx, &volume, "a.pdf").await;
        let (other, due) = deleted(&ctx, &volume, "b.pdf").await;
        ctx.db
            .execute_unprepared(&format!(
                "CREATE FUNCTION refuse_entry() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN RAISE EXCEPTION 'an invented failure'; END $$; \
                 CREATE TRIGGER refuse_entry BEFORE INSERT ON activity_log FOR EACH ROW \
                 WHEN (NEW.entity_id = {refused}) EXECUTE FUNCTION refuse_entry()"
            ))
            .await
            .expect("create the trigger");
        clock.set(due + TimeDelta::days(1));
        let (log, guard) = Log::capture();
        let error = run(&ctx).await.expect_err("one item failed").to_string();
        drop(guard);
        let (level, fields) = line(&log.take(), "PurgeMediaTrash");
        assert_eq!(level, "WARN");
        assert_eq!(
            (&fields["purged"], &fields["failed"]),
            (&1.into(), &1.into())
        );
        assert_eq!(fields["failed_items"], format!("[\"{refused}\"]"));
        assert!(
            error.contains(&format!("1 of its items could not be settled: {refused}: ")),
            "{error}"
        );
        assert!(!error.contains(&other.to_string()), "{error}");
        let trash = &volume.settings().trash_dir;
        assert!(trash.join(refused.to_string()).exists());
        assert!(!trash.join(other.to_string()).exists());

        // What `jobs retry` does once the cause is gone.
        ctx.db
            .execute_unprepared("DROP TRIGGER refuse_entry ON activity_log")
            .await
            .expect("drop the trigger");
        run(&ctx).await.expect("the retry succeeds");
        assert_eq!(listed(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn the_process_gives_the_worker_its_media_settings() {
    with_app_at(start(), |_router, ctx, _clock| async move {
        let handle = ctx.shared_store.get::<MediaTrash>().expect("the handle");
        assert!(handle.media.trash_dir.ends_with("target/media/test/trash"));
        drop(ctx.shared_store.remove::<MediaTrash>());
        let error = run(&ctx).await.expect_err("no handle").to_string();
        assert!(error.contains("App::after_context"), "{error}");
    })
    .await;
}
