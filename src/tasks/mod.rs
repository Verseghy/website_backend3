//! Loco tasks, run as `backend3-cli task <name>` by operators and by the
//! Kubernetes `CronJob`s of ADR 0016 §4.
//!
//! `cargo loco generate task` appends its module here and registers it in
//! `App::register_tasks`. Every task is idempotent and does all of its
//! database work inside [`crate::models::task_lock::with_task_lock`], which
//! skips the run while another run holds the task's lock. The skipped run
//! exits with 0 (ADR 0016 §4; recipe 6 of the backend3 skill), but for
//! `compare_import_reports` (ADR 0123) and `smoke_public_api` (ADR 0143),
//! which fail then.
//! `tests/architecture.rs` fails for a task whose `impl Task` does not call
//! the helper under the name the task registers.
//!
//! `import_mysql`, the legacy import, exists only with the default Cargo
//! feature `import-mysql` (data-migration.md §3.3).
//!
//! `compare_import_reports` compares the reports of two import runs, by hand or
//! in the nightly rehearsal (data-migration.md §10 V12). It writes nothing, so
//! it can run at any time, also beside an import. It exits with 0 only when the
//! two are equal, so a run that another one kept from comparing fails too
//! (ADR 0123).
//!
//! `create_account` runs by hand only, never in a `CronJob`. Two runs with
//! the same address leave what one leaves: the second is refused and writes
//! nothing.
//!
//! `events_tz_report` runs by hand only too, for a tz-data bump (ADR 0041 §3
//! step 5, as ADR 0118 amends it). It writes nothing, so it can run at any
//! time, as often as needed.
//!
//! `rebuild_search_text` runs by hand when the search text's function
//! changes (ADR 0020 §2). It rewrites only rows whose copy is out of step,
//! so it can run at any time, beside the server, as often as needed.
//!
//! `orphan_sweep` runs by hand only, in a backend3 pod, which mounts the
//! uploads volume that a `CronJob` pod never mounts (ADR 0015 §3; research:
//! DECISIONS R31 (D141)). In every environment it lists a folder only once
//! the import has written each of the folder's owner tables, and fails on
//! the others (research: DECISIONS R65 (D298)), and it only queues
//! `DeleteOwnedFiles`, whose own check decides what goes, so a second run
//! removes nothing more.
//!
//! `enqueue_media_trash_purge` runs in a daily `CronJob` (ADR 0016 §4). It
//! only queues the `PurgeMediaTrash` job, whose worker has the volume.
//!
//! `enqueue_sitemap` runs in a daily `CronJob` too, as the backstop of the
//! content changes that queue the same job (ADR 0019 §4). It only queues the
//! `GenerateSitemap` job, whose worker has the volume, and adds none while one
//! waits.
//!
//! `enqueue_media_storage_scan` runs in a daily `CronJob` as well (ADR 0019 §6).
//! It only queues the `ScanMediaStorage` job, whose worker has the volume, and
//! adds none while one waits.
//!
//! `content_normalize` runs by hand, after a policy change, a key rotation, a
//! lost key or a restored backup (editor.md §8.3): a dry run, its default,
//! reports and writes its report and nothing else, and `mode:apply` writes
//! the new tags, and the new bodies with their revisions, each only while
//! its row is still the one it read, so a second run writes nothing.
//!
//! `export_rich_text_bodies` runs by hand or in a rehearsal, before the check
//! that the admin's editor returns every stored body unchanged (editor.md
//! §13.4). It reads the database only and writes one private file into a
//! directory that is new or empty, so a second run needs another directory.
//!
//! `export_activity` runs by hand, in the reverse move of the cut-over
//! (cutover.md §9.2): it lists what people changed since an instant, for the
//! person who redoes it in the old admin. It reads the database only, so it
//! runs on the read-only database of that move, and writes two private files
//! into a directory that is new or empty.
//!
//! `seed_release1` runs once, right after the cut-over import, and in each
//! rehearsal after its import (ADR 0142). It writes the partner banners, the site
//! settings and one Diáktoll issue from the reviewed files of
//! `data/seed/release1/`. Before the import it is refused in every environment, a
//! second run over the untouched rows writes nothing, and one over an editor's
//! work is refused.
//!
//! `staging_seed` runs by hand only, in staging's backend3 pod after the
//! go-live step, and fills an empty database with invented content. It never
//! runs on production: four guards each refuse by themselves (ADR 0113 §2).
//! A second run is refused, because the first one's content is there.
//!
//! `smoke_public_api` runs in the nightly rehearsal on staging and once in
//! the cut-over window on production (cutover.md §5.2, §7 G8). It asks the
//! server that its argument names, over HTTP and with `GET` alone, and writes
//! nothing but its report, so it can run at any time. It exits with 0 only
//! when every check passed, so a run that another one kept from checking fails
//! too (ADR 0143).

pub mod compare_import_reports;
pub mod content_normalize;
pub mod create_account;
pub mod enqueue_media_storage_scan;
pub mod enqueue_media_trash_purge;
pub mod enqueue_sitemap;
pub mod events_tz_report;
pub mod export_activity;
pub mod export_rich_text_bodies;
#[cfg(feature = "import-mysql")]
pub mod import_mysql;
pub mod orphan_sweep;
pub mod purge_login_throttle;
pub mod rebuild_search_text;
pub mod rich_text_manifest;
pub mod seed_release1;
pub mod smoke_public_api;
pub mod staging_seed;
