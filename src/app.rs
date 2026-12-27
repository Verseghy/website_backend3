//! The Loco hooks of backend3: how the application loads its configuration,
//! builds its router and registers workers and tasks.
//!
//! Nine hooks carry project decisions:
//!
//! - `after_context` registers the app clock, the one source of "now"
//!   (ADR 0010 point 7). Handlers, workers and tasks read it with [`clock`]
//!   and pass the instant down; tests replace it with [`set_clock`]. It also
//!   creates the metrics registry, registers every metric family on it and
//!   puts the [`Metrics`] into the shared store, from where the hooks below
//!   hand it down (ADR 0023 §9, ADR 0008 rule 3). It also stores the upload
//!   handles ([`MediaUploads`]: the media settings and the process's one
//!   image optimiser permit, ADR 0015 §7), which upload handlers take from
//!   there, the media library's handle ([`MediaLibrary`]: the media settings
//!   and the public site address, ADR 0015 §5), the post links' handle
//!   ([`PostLinks`]: the public site address, ADR 0018 §1.5), the public
//!   API's media base ([`PublicMedia`]: `media.public_base_url`,
//!   public-api.md §2.3), the once-log of the row warnings
//!   ([`RowWarnings`]: each stored value that a public answer, or the
//!   admin's post, colleague or author answer, cannot send as stored is
//!   logged once per row and process; research: DECISIONS R77 (D358)), the
//!   handles of the `DeleteOwnedFiles` worker ([`OwnedFiles`]: the media
//!   settings and the file-owner registry, ADR 0011 §6), the handle of the
//!   `PurgeMediaTrash` worker ([`MediaTrash`]: the media settings, ADR 0015
//!   §5), the handle of the `GenerateSitemap` worker ([`Sitemap`]: the media
//!   settings, the public site address and whether it may write before the
//!   import, ADR 0136), the handle of the `ScanMediaStorage` worker
//!   ([`MediaScan`]: the media settings and the one permit to scan, ADR 0019
//!   §6), the
//!   session limits ([`SessionLimits`]: the absolute limit of ADR 0006 §8),
//!   which the sliding refresh of the admin session reads, the sign-in
//!   rules ([`SignInRules`]: the short legacy password rule of ADR 0006 §6,
//!   §8 and the sign-in throttle of ADR 0023 §3), which the two password
//!   sign-ins read, what the issued credentials take from the settings
//!   ([`CredentialSettings`]), what two-factor sign-in takes from them
//!   ([`TwoFactorSettings`]: the TOTP key of ADR 0006 §6, and the issuer,
//!   the admin origin's host), the
//!   permits under which passwords are hashed
//!   ([`PasswordHashing`]), the rich-text sanitiser, the permits under
//!   which it cleans admin writes, the drift canary's metric and the key
//!   ring of the integrity tag of every stored body
//!   ([`ContentSanitising`], [`CanaryMetrics`]), the read path of a stored
//!   body over the same sanitiser and permits, with its metrics
//!   ([`ContentServing`], [`ReadMetrics`]), the places under
//!   which the sign-ins and the public searches use the database pool
//!   ([`SignInConnections`], [`SearchConnections`]), the turn and the one
//!   connection of the dashboard's reads ([`DashboardReads`]), the public reads
//!   that were counted and not yet written, with the metric of the failed flushes
//!   ([`ReadCounts`], [`FlushFailures`], public-api.md §15), and
//!   the admin origin (`settings.admin_auth.origin`), which the admin route
//!   table's guard reads for the `Origin` check of cookie-authenticated
//!   writes (ADR 0006 §3, ADR 0044). It checks the file-owner registry
//!   before storing it and refuses to start on a name that is not a plain
//!   identifier, because the worker writes the names into SQL. On a
//!   read-only database it also replaces the job queue with one whose
//!   set-up writes nothing ([`read_only_queue`], ADR 0003).
//! - `load_config` runs the database-target guard of ADR 0024 §4 (layer 3),
//!   handing it the `PGHOSTADDR` variable that the PostgreSQL driver reads (ADR 0051),
//!   refuses a log file, because backend3 logs to stdout only (ADR 0023 §9),
//!   and validates the typed settings, including that `settings.metrics.port`
//!   is not `server.port`, and the admin session's `auth.jwt` section
//!   (ADR 0006 §1). In production it also refuses every public throwaway key
//!   of the local configurations (ADR 0034 §3), and outside the local
//!   environments a sitemap before the import (ADR 0136). Every Loco entry point calls
//!   it before it connects anywhere: the test boot helpers, `cargo loco` and
//!   the `backend3-cli` binary.
//!   In the process of `db migrate`, which [`bound_migrations`] marks, it
//!   hands `database.uri` on with the bound on the migrations' lock wait,
//!   `settings.migrations.lock_timeout_ms`, so that only the pool on which
//!   Loco applies the migrations gets it ([`with_migrator_uri`], ADR 0079).
//! - `before_routes` mounts the `/admin` router and the JSON `404` fallback.
//!   In loco-rs 1.4.0 the router returned here receives Loco's routes and is
//!   then wrapped by Loco's whole middleware stack, so `/admin` and the
//!   fallback get the same request id, logging and secure headers as the API
//!   (`boot::setup_routes`). A router added in `after_routes` would get none
//!   of them (ADR 0004 §3).
//! - `routes` adds every `/api/v1` route through one builder,
//!   `controllers::v1::routes`, which puts the CORS layer on those routes
//!   only, so `/admin` and `/api/admin` never send CORS headers (ADR 0014),
//!   and every `/api/admin` route through the admin route table,
//!   `controllers::admin::routes`, which guards each with its requirement
//!   (ADR 0007 §5).
//! - `middlewares` keeps Loco's default stack and puts
//!   [`NotModifiedCors`] right outside its `etag` middleware, so a `304`
//!   under `/api/v1` carries the CORS header that the `etag` middleware drops
//!   (public-api.md §9, ADR 0014), and [`RequestLog`] right outside its
//!   `logger`, so that the log names the client address of every request
//!   (ADR 0023 §2, §9). [`Compression`] takes the place of Loco's
//!   `compression`, and leaves the files of the admin build alone, which the
//!   build has compressed (ADR 0055), and [`RequestLogger`] that of its
//!   `logger`, which gets the address of a draft's preview without the token
//!   and that of a public search without its query.
//! - `init_logger` sets up Loco's logger with its lines written by
//!   [`LogWriter`], which queues them while `serve` answers requests, so that
//!   no request waits for whoever reads the log (ADR 0023 §9).
//! - `after_routes` wraps Loco's router, middleware stack included, in the
//!   layer that drops a client's `x-request-id` header, so that Loco makes
//!   the id of every request itself
//!   ([`controllers::request_id::without_client_request_id`]; research:
//!   DECISIONS R23 (D119)), then in the layer that counts the public reads of
//!   posts and pages by their final answers
//!   ([`count_reads`], public-api.md §15), then adds the fallback `/storage`
//!   router when `settings.media.serve_storage` is on (ADR 0015 §4), outside
//!   Loco's middleware stack and those layers, and then wraps the finished
//!   router, middleware stack and `/storage` included, in the HTTP request
//!   metrics layer.
//! - `serve` puts [`trim_trailing_slash`] in front of the finished router,
//!   so `/api/v1/posts/` is served exactly like `/api/v1/posts`
//!   (public-api.md DEC-10, open item O-2), and runs the `/metrics` listener
//!   of `settings.metrics` and the loop that writes the public read counts to
//!   the database next to it ([`serve_until`]).
//! - `seed` creates the invented account of the development, test and E2E
//!   seed, with the `admin` role, and refuses every other environment,
//!   production and staging included (`domain::seed`, ADR 0040).
//!
//! The session `TimeZone = UTC` of ADR 0002 ("Session settings") and ADR 0010
//! rule 9 needs no hook: every connection backend3 opens goes through
//! sqlx-postgres (the Sea-ORM pool and Loco's Postgres queue), which sends
//! `TimeZone=UTC` as a startup parameter of every connection
//! (sqlx-postgres 0.9, `connection/establish.rs`). PostgreSQL applies startup
//! parameters after the `options` switches and above database and role
//! defaults, so nothing in the server's configuration can change it.
//! `tests/boot/session_settings.rs` pins this, so a driver change that drops
//! the parameter fails the tests instead of going unnoticed.
//!
//! The hooks that generators extend (`routes`, `connect_workers`,
//! `register_tasks`) keep the shapes `cargo loco generate` injects into, and
//! the names the injected lines use are imported below even before anything
//! uses them.

use std::{
    future::IntoFuture,
    io,
    net::SocketAddr,
    num::NonZeroUsize,
    path::Path,
    sync::{Arc, OnceLock},
    thread,
    time::Duration,
};

use async_trait::async_trait;
use axum::{Router as AxumRouter, ServiceExt, extract::Request};
use chrono::{DateTime, Utc};
// `cargo loco generate worker` injects
// `queue.register(crate::workers::<name>::Worker::build(ctx)).await?;` into
// `connect_workers` (loco-gen 1.4.0, `templates/worker/worker.t`). `build` is
// a method of the `BackgroundWorker` trait, so the trait stays in scope here,
// as in Loco's own `app.rs` template.
use loco_rs::bgworker::BackgroundWorker;
use loco_rs::{
    Error, Result,
    app::{AppContext, Hooks, SharedStore},
    bgworker::Queue,
    boot::{BootResult, ServeParams, StartMode, create_app, shutdown_signal},
    config::{Config, Logger, QueueConfig},
    controller::{
        AppRoutes,
        middleware::{self, MiddlewareLayer, MiddlewareStackExt as _},
    },
    db::truncate_table,
    environment::Environment,
    logger::{init_env_filter, init_layer},
    task::Tasks,
};
use migration::Migrator;
use prometheus_client::registry::Registry;
use tokio::{
    net::TcpListener,
    sync::{oneshot, watch},
};
use tower::Layer;
use tower_http::normalize_path::{NormalizePath, NormalizePathLayer};
use tracing_subscriber::{layer::SubscriberExt as _, util::SubscriberInitExt as _};

// `cargo loco generate task` injects `tasks.register(tasks::<name>::<Task>);`
// above the marker comment in `register_tasks` (loco-gen 1.4.0,
// `templates/task/task.t`). The path `tasks::...` names this module, not the
// `tasks` parameter (paths resolve in the type namespace), so it stays in
// scope, as in Loco's own `app.rs` template.
use crate::tasks;
use crate::{
    controllers::{
        self,
        admin::{
            auth::SignInRules, content_sanitising, credentials::CredentialSettings,
            media::MediaUploads, media_library::MediaLibrary, origin::set_admin_origin,
            pages::PageLinks, password_hashing, post_links::PostLinks, session::SessionLimits,
            two_factor::TwoFactorSettings,
        },
        admin_ui::{self, DistRequirement},
        compression::Compression,
        logger::Logger as RequestLogger,
        metrics::{
            self, HttpMetrics, Metrics, logins::LoginMetrics, runtime::RuntimeMetrics,
            uploads::UploadMetrics,
        },
        not_found,
        request_log::RequestLog,
        row_warnings::{ROW_WARNING_CAPACITY, RowWarnings},
        storage,
        v1::{
            caching::NotModifiedCors,
            media::PublicMedia,
            openapi,
            read_count::{count_reads, read_counts},
        },
    },
    domain::{
        clock::Clock,
        connection_share::{
            SMALLEST_SHARED_POOL, left_for_others, search_places, search_wait, sign_in_places,
        },
        database_target::{self, Connection},
        migration_locks::migrator_uri,
        rich_text::Sanitizer,
        seed,
    },
    log_writer::{DroppedLines, LogWriter},
    models::{
        authors, banners, canteen_day_dishes, canteen_days, colleagues,
        content::{CanaryMetrics, ContentSanitising},
        content_serve::{ContentServing, ReadMetrics},
        dashboard::DashboardReads,
        diaktoll_issues, dishes, events, labels, login_throttle_accounts, login_throttle_addresses,
        media_storage::MediaScan,
        media_storage_folders, media_storage_scans, menu_items, notices, pages,
        password_hashing::PasswordHashing,
        post_labels, posts,
        public_read_counts::{self, ReadCounts},
        search_connections::SearchConnections,
        sign_in_connections::SignInConnections,
        site_settings,
        users::{self, SeedOutcome},
    },
    settings::{
        METRICS_BINDING_KEY, METRICS_PORT_KEY, MetricsSettings, Settings, check_session_jwt,
    },
    tasks::smoke_public_api::OwnContract,
    workers::{
        delete_owned_files::OwnedFiles,
        generate_sitemap::Sitemap,
        purge_media_trash::MediaTrash,
        read_count_flush::{FLUSH_INTERVAL, FLUSH_LIMITS, FlushFailures, ReadCountFlush},
        read_only_queue,
    },
};

/// The Loco application.
pub struct App;

/// The log of this process, which [`App::init_logger`] sets up and
/// [`App::serve`] queues. It is a static like tracing's subscriber, and the
/// shared store cannot hold it: for `start`, Loco sets up the logger with one
/// context and serves with another (loco-rs 1.4.0 `src/cli.rs`).
static LOG: OnceLock<LogWriter> = OnceLock::new();

/// Set in the process that runs `db migrate`, by [`bound_migrations`],
/// before Loco loads the configuration. While it is set, [`App::load_config`]
/// hands `database.uri` on as the migrator's URI, which bounds the lock
/// wait of every migration (ADR 0079).
///
/// A static, because nothing else reaches the hook: Loco's CLI calls
/// `Hooks::load_config` with the environment alone and builds the pool of
/// `db migrate` from what it returns (loco-rs 1.4.0 `src/cli.rs`,
/// `src/boot.rs` `create_context`). It is set once and never cleared, so a
/// process either migrates with the bound or never sees it, and only
/// `src/bin/main.rs` sets it, through `workers::migration_locks::run`.
static MIGRATOR: OnceLock<()> = OnceLock::new();

/// Marks this process as the one that runs `db migrate`: from here on,
/// [`App::load_config`] gives `database.uri` the parameters of
/// [`with_migrator_uri`], so that every migration that Loco applies on that
/// pool waits at most `settings.migrations.lock_timeout_ms` for a lock
/// (ADR 0079). A second call changes nothing.
///
/// Only the `db migrate` of `backend3-cli` calls it
/// (`workers::migration_locks::run`): a server's pool, a task's or a
/// test's never gets the bound, because `lock_timeout` would end their
/// statements on an ordinary wait.
pub fn bound_migrations() {
    // `set` refuses a second value, which is the same marker.
    let _ = MIGRATOR.set(());
}

/// Whether [`bound_migrations`] marked this process.
fn migrations_bound() -> bool {
    MIGRATOR.get().is_some()
}

/// `config` with `database.uri` replaced by the migrator's URI
/// (`domain::migration_locks::migrator_uri`): the same database, with the
/// `options` parameter that sets `lock_timeout` to
/// `settings.migrations.lock_timeout_ms` of `config` itself in every session
/// of the pool, and, last, the migrator's own `application_name` with
/// `process_id` in it. Nothing else changes: `queue.uri`, the queue's pool
/// and every other section stay as loaded (ADR 0079, and ADR 0076's refusal
/// of a `lock_timeout` in `queue.uri`).
///
/// It reads the bound from `config`, not from an argument, so that the
/// bound of the migrations is always the one that the command's own
/// configuration gives (`tests/workers/migration_locks.rs` holds that with a
/// value that no committed configuration has).
///
/// - `config`: the loaded and checked configuration.
/// - `process_id`: the process id of `db migrate`, `std::process::id()`,
///   for the name of the migrator's sessions
///   (`domain::migration_locks::migrator_application_name`).
///
/// # Errors
///
/// - [`Error::Message`] with `Settings::from_section`'s refusal, which names
///   the key, when the `settings` section is refused.
/// - [`Error::Message`] when `database.uri` is not a URL, which names the
///   key and never the URI, because it holds the database password.
pub fn with_migrator_uri(mut config: Config, process_id: u32) -> Result<Config> {
    let bound = Settings::from_section(config.settings.as_ref())
        .map_err(Error::msg)?
        .migrations
        .lock_timeout_ms;
    config.database.uri = migrator_uri(&config.database.uri, bound, process_id)
        .map_err(Error::msg)?
        .uri;
    Ok(config)
}

/// How long the end of [`App::serve`] waits for the queued log lines, well
/// within the 30 seconds that the kubelet gives a pod by default. It limits
/// only this wait: after `serve`, Loco prints a line of its own straight to
/// stdout (loco-rs 1.4.0 `src/boot.rs`, `shutdown_and_await_queue_worker`).
const LOG_PATIENCE: Duration = Duration::from_secs(5);

/// The clock of a running backend3: the operating system's. Its `now` is
/// the only read of the system time in `src/`; `tests/architecture.rs` allows
/// one nowhere else. The type is private, so nothing can bypass [`clock`] by
/// naming it.
#[derive(Debug, Clone, Copy)]
struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// The shared-store entry of the app clock. `SharedStore` is keyed by type,
/// and this one is private, so only [`clock`] and [`set_clock`] reach it. A
/// read clones the `Arc` and releases the store's lock at once, so no guard
/// is held across an `.await`.
#[derive(Debug, Clone)]
struct AppClock(Arc<dyn Clock>);

/// Returns the clock of this app context, the one source of "now"
/// (ADR 0010 point 7, public-api.md §16.2).
///
/// - `ctx`: the app context of the request, worker or task.
///
/// Controllers, workers and tasks call it once per request or job run and
/// pass `.now()` down (ADR 0008 rules 1-3). In production it is the system
/// clock; tests replace it with [`set_clock`] (`tests/support::with_app_at`).
///
/// # Errors
///
/// [`Error::Message`] when the context carries no clock: every context Loco
/// builds has one (`App::after_context`), one built by hand does not.
pub fn clock(ctx: &AppContext) -> Result<Arc<dyn Clock>> {
    clock_in(&ctx.shared_store)
}

/// Replaces the clock of an app context.
///
/// - `ctx`: the context; every copy of it sees the new clock, including the
///   copies the router, workers and tasks took at boot (they share one
///   `SharedStore` through an `Arc`).
/// - `clock`: the clock that [`clock`] returns from now on.
///
/// Only `App::after_context` and `tests/support` call it; it is public because
/// the integration tests are a crate of their own, and `tests/architecture.rs`
/// fails on a call anywhere else in `src/`.
pub fn set_clock(ctx: &AppContext, clock: Arc<dyn Clock>) {
    set_clock_in(&ctx.shared_store, clock);
}

/// The clock held in `store`, or the error that [`clock`] documents.
fn clock_in(store: &SharedStore) -> Result<Arc<dyn Clock>> {
    store
        .get::<AppClock>()
        .map(|AppClock(clock)| clock)
        .ok_or_else(|| {
            Error::string(
                "this AppContext carries no app clock: App::after_context registers it in the \
                 shared store, so build the context through Loco's boot (create_context) or call \
                 backend3::app::set_clock on it first",
            )
        })
}

/// Stores `clock` in `store`, replacing any clock already there.
fn set_clock_in(store: &SharedStore, clock: Arc<dyn Clock>) {
    store.insert(AppClock(clock));
}

/// Wraps the finished application router so that trailing slashes are
/// trimmed from the request path *before* routing (public-api.md DEC-10:
/// `/api/v1/posts/` is served exactly like `/api/v1/posts`, with no
/// redirect).
///
/// - `router`: the router Loco built, with every route, the `/admin` router,
///   the fallback and Loco's middleware stack already applied.
///
/// Why outside the router: axum runs layers added with `Router::layer` only
/// after a route has matched, so a path rewrite there would come too late;
/// wrapping the router itself is the pattern axum documents for rewriting the
/// URI. tower-http trims every trailing `/` and collapses leading `//` to
/// `/`, keeps the query, and leaves `/` alone.
///
/// The admin UI is unaffected (public-api.md O-2): `/admin/` and `/admin`
/// both answer with `index.html`, and a client route reads the same with or
/// without the slash. [`App::serve`] uses this function, and the request
/// tests put the same wrapper in front of their test server.
#[must_use]
pub fn trim_trailing_slash(router: AxumRouter) -> NormalizePath<AxumRouter> {
    NormalizePathLayer::trim_trailing_slash().layer(router)
}

/// Builds the guard input from a loaded configuration and runs the
/// database-target guard (ADR 0024 §4, layer 3).
///
/// - `environment`: the environment the configuration was loaded for.
/// - `config`: the loaded configuration.
/// - `pghostaddr`: the value of the `PGHOSTADDR` environment variable, `None`
///   when it is unset. The PostgreSQL driver may connect to the address in it
///   instead of the host in either URI (`domain::database_target`, ADR 0051).
///
/// It checks the application database (`database.uri`, with
/// `dangerously_truncate` and `dangerously_recreate`) and, when present, the
/// Postgres job queue (`queue.uri`, with `dangerously_flush`, which empties
/// the queue table at startup).
///
/// # Errors
///
/// Returns the guard's refusal as an [`Error::Message`]. A queue kind other
/// than Postgres is refused as well: backend3 compiles no other queue
/// backend and runs no Redis (ADR 0016 §1).
pub fn enforce_database_guard(
    environment: &Environment,
    config: &Config,
    pghostaddr: Option<&str>,
) -> Result<()> {
    let database = &config.database;
    let mut database_flags = Vec::new();
    if database.dangerously_truncate {
        database_flags.push("database.dangerously_truncate");
    }
    if database.dangerously_recreate {
        database_flags.push("database.dangerously_recreate");
    }
    let mut connections = vec![Connection {
        uri_key: "database.uri",
        uri: &database.uri,
        enabled_destructive_flags: database_flags,
    }];

    match &config.queue {
        None => {}
        Some(QueueConfig::Postgres(queue)) => connections.push(Connection {
            uri_key: "queue.uri",
            uri: &queue.uri,
            enabled_destructive_flags: if queue.dangerously_flush {
                vec!["queue.dangerously_flush"]
            } else {
                Vec::new()
            },
        }),
        // `QueueConfig` is non-exhaustive; Redis is its only other variant
        // in this build.
        Some(_) => {
            return Err(Error::string(
                "Refusing to start: queue.kind must be Postgres. backend3 runs its job queue in \
                 PostgreSQL and has no Redis (ADR 0016); set `queue.kind: Postgres`.",
            ));
        }
    }

    database_target::check(&environment.to_string(), &connections, pghostaddr).map_err(Error::msg)
}

/// Refuses a log file, which [`App::init_logger`] would not write: backend3
/// logs to stdout only (ADR 0023 §9).
///
/// - `logger`: the `logger` section of the configuration.
fn refuse_log_file(logger: &Logger) -> Result<()> {
    if logger
        .file_appender
        .as_ref()
        .is_some_and(|file| file.enable)
    {
        return Err(Error::string(
            "Refusing to start: logger.file_appender.enable must be false. backend3 logs to \
             stdout only (ADR 0023); remove `logger.file_appender`.",
        ));
    }
    Ok(())
}

/// The bound listener of `settings.metrics`, from [`bind_metrics_listener`].
///
/// A type of its own, so that [`serve_until`] cannot be handed its two
/// listeners the wrong way round: that would serve `/metrics` on the routed
/// HTTP port (ADR 0023 §9).
#[derive(Debug)]
pub struct MetricsListener(TcpListener);

impl MetricsListener {
    /// The address the listener is bound to.
    ///
    /// # Errors
    ///
    /// Returns the operating system's error when it cannot be read.
    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.0.local_addr()
    }
}

/// Binds the `/metrics` listener of `settings.metrics`.
///
/// - `settings`: the IP address and port to listen on. Exactly that one
///   address is bound, never a fallback: [`Settings`] accepts no host name.
///
/// # Errors
///
/// Returns an [`Error::Message`] naming the address and both setting keys
/// when the address cannot be bound, for example because a second server
/// started with the same `settings.metrics.port`.
pub async fn bind_metrics_listener(settings: &MetricsSettings) -> Result<MetricsListener> {
    let address = SocketAddr::new(settings.binding, settings.port);
    match TcpListener::bind(address).await {
        Ok(listener) => Ok(MetricsListener(listener)),
        Err(error) => Err(Error::Message(format!(
            "Refusing to start: cannot listen for /metrics on {address} \
             ({METRICS_BINDING_KEY}, {METRICS_PORT_KEY}; the port must be free): {error}"
        ))),
    }
}

/// Serves the application router on `http` and [`metrics::router`] on
/// `metrics_listener` until `shutdown` resolves, then shuts both down
/// gracefully, and writes the public read counts meanwhile and at the end.
///
/// - `http`: the HTTP server's listener.
/// - `app`: the router Loco built; [`trim_trailing_slash`] goes in front of
///   it, with the client address as connect info, as in Loco's `serve`.
/// - `metrics_listener`: the listener of `settings.metrics`.
/// - `metrics`: the registry that the metrics listener serves.
/// - `read_counts`: the loop that writes the public read counts
///   (public-api.md §15).
/// - `shutdown`: resolves when the process should stop (Loco's
///   `shutdown_signal`, or a channel in tests).
/// - `on_shutdown`: `Hooks::on_shutdown`.
///
/// The public and the metrics side take different types, so they cannot be
/// swapped. On shutdown it keeps Loco's order (log, `on_shutdown`, then
/// drain), and a watch channel stops the metrics listener on the same signal.
/// Both servers run in this task with [`tokio::try_join!`], never
/// `tokio::spawn` (ADR 0008 "Enforcement", ADR 0016 §3); an initializer's
/// `before_run` would need a spawn, because Loco awaits it before serving.
///
/// The loop of the read counts runs beside them in the same way. It is told
/// to stop when both servers have ended, also by an error, so its last flush
/// has the reads of the requests that were open at the signal. It returns
/// soon after ([`ReadCountFlush::run_until`]) and has no error to return, so
/// it decides nothing about the outcome.
///
/// # Errors
///
/// Returns the I/O error of the server that failed first; the other is
/// dropped.
pub async fn serve_until(
    http: TcpListener,
    app: AxumRouter,
    metrics_listener: MetricsListener,
    metrics: Metrics,
    read_counts: ReadCountFlush,
    shutdown: impl Future<Output = ()> + Send + 'static,
    on_shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let (stop_metrics, mut metrics_stopping) = watch::channel(false);
    let service = ServiceExt::<Request>::into_make_service_with_connect_info::<SocketAddr>(
        trim_trailing_slash(app),
    );
    let http_server = axum::serve(http, service).with_graceful_shutdown(async move {
        shutdown.await;
        tracing::info!("shutting down...");
        // `send_replace` succeeds even if the metrics server already ended.
        stop_metrics.send_replace(true);
        on_shutdown.await;
    });
    let metrics_server = axum::serve(metrics_listener.0, metrics::router(metrics))
        .with_graceful_shutdown(async move {
            // An error means the sender was dropped together with the HTTP
            // server's future; the metrics listener stops then as well.
            let _ = metrics_stopping.wait_for(|stopping| *stopping).await;
        });
    let (served, stopped) = oneshot::channel::<()>();
    let servers = async move {
        let outcome = tokio::try_join!(http_server.into_future(), metrics_server.into_future());
        // Resolves the loop's `stopped`, as would dropping this future.
        drop(served);
        outcome
    };
    let (outcome, ()) = tokio::join!(
        servers,
        read_counts.run_until(async {
            // Always an error, that of the dropped sender: nothing is sent.
            let _ = stopped.await;
        })
    );
    outcome.map(|((), ())| ())
}

/// How many CPUs this process may use: the smallest of the machine's count,
/// the CPU affinity and the CPU limit of its cgroup (v1 or v2), which is the
/// container's limit in the cluster, rounded down to whole CPUs and at least
/// 1. tokio sizes its worker threads by the same number.
///
/// When the system does not tell, it counts as 1, which gives one hashing
/// permit.
fn available_cpus() -> NonZeroUsize {
    thread::available_parallelism().unwrap_or(NonZeroUsize::MIN)
}

/// Logs, once at the start of the server, how the database pool is shared,
/// and warns when the pool is too small for it: with every place of the
/// sign-ins and of the searches taken, no connection would be left for the
/// readiness probe and the other requests (ADR 0130). The start goes on,
/// because such a pool still answers everything, one after the other.
///
/// - `max_connections`: the size of the pool, `database.max_connections`.
fn log_pool_shares(max_connections: u32) {
    tracing::info!(
        max_connections,
        sign_ins = sign_in_places(max_connections),
        searches = search_places(max_connections),
        "sharing the database pool"
    );
    if left_for_others(max_connections) == 0 {
        tracing::warn!(
            max_connections,
            "the database pool is too small to leave the readiness probe and the other requests a \
             connection while sign-ins and searches use their places; set \
             database.max_connections to {SMALLEST_SHARED_POOL} or more"
        );
    }
}

/// The loop that writes this context's public read counts, with the interval
/// and the limits of a running server. `App::serve` runs it in
/// [`serve_until`].
///
/// - `ctx`: the app context, which holds the counts that the requests add to,
///   the pool, and the metric that `/metrics` exposes.
///
/// # Errors
///
/// [`Error::Message`] when the context carries no counts or no metric. A loop
/// with counts or a metric of its own would write nothing, or hide its
/// failures, without a word, so the server refuses to start instead.
pub fn read_count_flush(ctx: &AppContext) -> Result<ReadCountFlush> {
    let failures = ctx.shared_store.get::<FlushFailures>().ok_or_else(|| {
        Error::string(
            "the metric of the failed read count flushes is missing from the shared store; \
             App::after_context registers it, so this context was not built by App::boot",
        )
    })?;
    Ok(ReadCountFlush::new(
        ctx.db.clone(),
        read_counts(ctx)?,
        failures,
        FLUSH_INTERVAL,
        FLUSH_LIMITS,
    ))
}

/// The [`Metrics`] that `after_context` put into the shared store.
fn shared_metrics(ctx: &AppContext) -> Result<Metrics> {
    ctx.shared_store.get::<Metrics>().ok_or_else(|| {
        Error::string(
            "the metrics registry is missing from the shared store; App::after_context \
             registers it, so this context was not built by App::boot",
        )
    })
}

#[async_trait]
impl Hooks for App {
    fn app_name() -> &'static str {
        env!("CARGO_CRATE_NAME")
    }

    fn app_version() -> String {
        // The Containerfile passes the commit as a build argument
        // (ADR 0012 §4); local builds report `dev`.
        let commit = option_env!("SOURCE_COMMIT").filter(|commit| !commit.is_empty());
        format!(
            "{} ({})",
            env!("CARGO_PKG_VERSION"),
            commit.unwrap_or("dev")
        )
    }

    /// Registers the system clock as the app clock, then creates the metrics
    /// registry of this context and registers every metric family on it
    /// (ADR 0023 §9). Loco calls this hook at the end of `create_context`,
    /// where every entry point builds its context (server, workers, tasks,
    /// CLI and test harness; loco-rs 1.4.0 `src/boot.rs`, `src/cli.rs`), so
    /// the clock and the registry are there before any other hook,
    /// initializer, route or worker runs. Tasks get a registry as well; an
    /// unused one costs a few allocations. Last, it stores the upload
    /// handles ([`MediaUploads`]), one optimiser permit per process, the
    /// media library's and the post links' handles ([`MediaLibrary`],
    /// [`PostLinks`]), the public API's media base ([`PublicMedia`]), the
    /// once-log of both APIs' row warnings ([`RowWarnings`]), the handles of the
    /// `DeleteOwnedFiles` worker
    /// ([`OwnedFiles`]), whose file-owner registry it checks, the handle of
    /// the `PurgeMediaTrash` worker ([`MediaTrash`]), of the
    /// `GenerateSitemap` worker ([`Sitemap`]) and of the `ScanMediaStorage`
    /// worker ([`MediaScan`]), the session
    /// limits that the sliding refresh reads ([`SessionLimits`]), the rule of
    /// a short legacy password and the throttle that the sign-ins read
    /// ([`SignInRules`]),
    /// the sign-in metrics that they record ([`LoginMetrics`]), what the
    /// issued credentials take from the settings ([`CredentialSettings`]),
    /// what two-factor sign-in takes from them ([`TwoFactorSettings`]),
    /// the hashing permits ([`PasswordHashing`]), the sanitiser of rich-text
    /// bodies with the permits under which it cleans admin writes, the
    /// drift canary's metric and the key ring of the integrity tag
    /// ([`ContentSanitising`], [`CanaryMetrics`]), the read path of a
    /// stored body with its metrics ([`ContentServing`], [`ReadMetrics`]) and
    /// the sign-ins' and the public searches' shares of the database pool
    /// ([`SignInConnections`], [`SearchConnections`]), one set of each per process,
    /// the turn and the one connection of the dashboard's reads
    /// ([`DashboardReads`]),
    /// the public read counts with the metric of their failed flushes
    /// ([`ReadCounts`], [`FlushFailures`]), and the admin origin of
    /// `settings.admin_auth.origin` ([`set_admin_origin`]). On a read-only database it also replaces the
    /// job queue, whose set-up would end the start there
    /// ([`read_only_queue::install`]).
    async fn after_context(ctx: AppContext) -> Result<AppContext> {
        let ctx = read_only_queue::install(ctx).await?;
        set_clock(&ctx, Arc::new(SystemClock));
        let mut registry = Registry::default();
        let http = HttpMetrics::register(&mut registry);
        // The pool, queue and process families: read at scrape time, from
        // the application's pool and its database (ADR 0016 §3).
        let runtime = RuntimeMetrics::register(&mut registry, ctx.db.clone());
        // The upload families, which every upload endpoint records.
        let uploads = UploadMetrics::register(&mut registry);
        // The sign-in families, which every check of a password records.
        ctx.shared_store
            .insert(LoginMetrics::register(&mut registry));
        // The log lines that were not written, which `serve` hands to the log.
        ctx.shared_store
            .insert(DroppedLines::register(&mut registry));
        // The public reads that this process counts, and the metric of the
        // flushes that could not write them (public-api.md §15). Only a server
        // counts and flushes; in a task both stay empty.
        ctx.shared_store.insert(ReadCounts::default());
        ctx.shared_store
            .insert(FlushFailures::register(&mut registry));
        // The drift canary's family, which the content sanitiser below counts
        // (ADR 0013 §5).
        let canary = CanaryMetrics::register(&mut registry);
        // The read path's families, which `serve_content` and the history's
        // display copies count (editor.md §7.7, §8.2).
        let read_metrics = ReadMetrics::register(&mut registry);
        // Later families register here, on the same registry, before it is
        // frozen.
        ctx.shared_store
            .insert(Metrics::new(registry, http, runtime));
        // The upload handles: the media settings, the one optimiser permit
        // of this process (ADR 0015 §7) and the upload metrics. `load_config`
        // has already validated the settings, so this parse cannot fail on
        // them.
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        ctx.shared_store
            .insert(MediaUploads::new(&settings, uploads));
        // The media library's volume and the public site address of its
        // copied URLs (ADR 0015 §5).
        ctx.shared_store.insert(MediaLibrary::new(&settings));
        // The public site address of the posts' preview links and public
        // addresses (ADR 0018 §1.5).
        ctx.shared_store.insert(PostLinks::new(&settings));
        // The public site address of the pages' „Megnyitás a honlapon”
        // (ADR 0018 §2.5).
        ctx.shared_store.insert(PageLinks::new(&settings));
        // The base of the public API's absolute media URLs (public-api.md
        // §2.3).
        ctx.shared_store.insert(PublicMedia::new(&settings));
        // The OpenAPI document that `smoke_public_api` holds a server to. The
        // document is the controllers', which a task does not name (ADR 0008).
        ctx.shared_store.insert(OwnContract(openapi::document_json));
        // The once-log of the warnings that public answers (public-api.md
        // §6.2, DEC-5d, DEC-5f) and the admin's post, colleague and author
        // answers (research: DECISIONS R77 (D358)) log about stored values
        // they cannot send as stored, one per row and kind, so that a request
        // loop or a list that is loaded again and again cannot flood the log.
        ctx.shared_store
            .insert(RowWarnings::new(ROW_WARNING_CAPACITY));
        // The handles of the DeleteOwnedFiles worker: the media settings and
        // the file-owner registry, refused here when a name in it is not a
        // plain identifier, because the worker writes the names into SQL.
        ctx.shared_store
            .insert(OwnedFiles::new(&settings).map_err(Error::wrap)?);
        // The PurgeMediaTrash worker's volume (ADR 0015 §5).
        ctx.shared_store.insert(MediaTrash::new(&settings));
        // The GenerateSitemap worker's volume and site address (ADR 0136).
        ctx.shared_store.insert(Sitemap::new(&settings));
        // The ScanMediaStorage worker's volume and the one permit of this
        // process to scan it (ADR 0019 §6).
        ctx.shared_store.insert(MediaScan::new(&settings.media));
        // The session refresh's absolute limit (ADR 0006 §1, §8), from the
        // same validated settings.
        ctx.shared_store.insert(SessionLimits::new(&settings));
        // The password sign-ins' legacy password rule (ADR 0006 §6, §8) and
        // throttle (ADR 0023 §3).
        ctx.shared_store.insert(SignInRules::new(&settings));
        // The admin origin of the reset links and the lifetimes of the reset
        // links and the temporary passwords (ADR 0006 §5, §8).
        ctx.shared_store.insert(CredentialSettings::new(&settings));
        // The TOTP key of two-factor sign-in (ADR 0006 §6), and the issuer
        // that authenticator apps show, the admin origin's host.
        ctx.shared_store.insert(TwoFactorSettings::new(&settings));
        // The permits under which this process hashes passwords, counted
        // from the CPUs it may use unless the settings say how many.
        ctx.shared_store.insert(PasswordHashing::new(
            settings.password_hashing.permits.count(available_cpus()),
            settings.password_hashing.wait_secs.duration(),
        ));
        // The sanitiser, built once from content-v1 and the limits of
        // `settings.rich_text` (editor.md §7.2), the permits under which it
        // cleans admin writes, the canary's family, and the key ring of
        // `settings.content_integrity` that tags every stored body (ADR 0013
        // §6). `load_config` has validated the limits and the ring, so
        // neither build can fail on them.
        let sanitizer = Sanitizer::new(settings.rich_text.policy()).map_err(Error::wrap)?;
        let integrity = settings.content_integrity.ring().map_err(Error::wrap)?;
        let sanitising = ContentSanitising::new(
            sanitizer,
            settings.rich_text.permits.count(),
            settings.rich_text.wait_secs.duration(),
            canary,
            integrity,
        );
        // The read path over the same sanitiser, permits and ring, with its
        // families and an empty once-log: every stored body that a handler
        // answers goes through it (editor.md §8.2).
        ctx.shared_store
            .insert(ContentServing::new(sanitising.clone(), read_metrics));
        ctx.shared_store.insert(sanitising);
        // The sign-ins' share of the pool that Loco opened from this section.
        // They wait for a place as long as the pool itself would wait for a
        // connection.
        let database = &ctx.config.database;
        let pool_wait =
            Duration::from_millis(database.acquire_timeout.unwrap_or(database.connect_timeout));
        ctx.shared_store.insert(SignInConnections::new(
            sign_in_places(database.max_connections),
            pool_wait,
        ));
        // The public searches' share of the same pool (ADR 0130), with a
        // shorter wait, because a visitor waits for the answer.
        ctx.shared_store.insert(SearchConnections::new(
            search_places(database.max_connections),
            search_wait(pool_wait),
        ));
        // The turn of the dashboard's reads and their one connection, which is
        // not one of that pool's and opens with the first read (ADR 0019 §6).
        ctx.shared_store
            .insert(DashboardReads::beside(&ctx.db).map_err(Error::wrap)?);
        // The admin origin, which the route table's guard compares with the
        // `Origin` of every cookie-authenticated write (ADR 0006 §3,
        // ADR 0044).
        set_admin_origin(&ctx, settings.admin_auth.origin.clone());
        Ok(ctx)
    }

    /// Loads the configuration and refuses it before anything connects: the
    /// database guard, a log file, the typed settings, the metrics port, the
    /// session's JWT section (ADR 0006 §1; D92, research: DECISIONS R15), and
    /// in production the public throwaway keys of the local environments, the
    /// TOTP key and the JWT secrets (ADR 0034 §3), and outside the local
    /// environments a sitemap before the import (ADR 0136). Every entry point
    /// loads its configuration here.
    async fn load_config(env: &Environment) -> Result<Config> {
        let config = env.load()?;
        // Like the driver, this ignores a value that is not UTF-8.
        #[expect(
            clippy::disallowed_methods,
            reason = "sqlx reads PGHOSTADDR from the process environment, not from the \
                      configuration, so the guard must see the same value (ADR 0051)"
        )]
        let pghostaddr = std::env::var(database_target::HOSTADDR_VARIABLE).ok();
        enforce_database_guard(env, &config, pghostaddr.as_deref())?;
        refuse_log_file(&config.logger)?;
        Settings::from_section(config.settings.as_ref())
            .and_then(|settings| {
                settings.check_server_port(config.server.port)?;
                settings.refuse_sitemap_without_import(env)?;
                let jwt_secret = check_session_jwt(config.auth.as_ref())?;
                settings.refuse_published_keys(env, &jwt_secret)
            })
            .map_err(Error::msg)?;
        // Only in the process of `db migrate` (ADR 0079). After the guard,
        // which has checked the URI as configured: the bound adds only
        // `options` and `application_name`, which name no other target
        // (`domain::database_target` lists the parameters that do).
        if migrations_bound() {
            return with_migrator_uri(config, std::process::id());
        }
        Ok(config)
    }

    /// Sets up the logger as Loco does (loco-rs 1.4.0 `src/logger.rs`: its
    /// layer, format, colours and filter, and nothing when `logger.enable` is
    /// off), with [`LogWriter`] in the place of stdout itself. Only the CLI
    /// calls it, once. `load_config` has refused the one part that this
    /// leaves out, a log file.
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the program's own subscriber; the lint is for those of the tests"
    )]
    fn init_logger(ctx: &AppContext) -> Result<bool> {
        let logger = &ctx.config.logger;
        if logger.enable {
            let log = LOG.get_or_init(|| LogWriter::new(io::stdout()));
            tracing_subscriber::registry()
                .with(init_layer(move || log.clone(), &logger.format, true))
                .with(init_env_filter::<Self>(
                    logger.override_filter.as_ref(),
                    &logger.level,
                ))
                .try_init()
                .map_err(Error::wrap)?;
        }
        Ok(true)
    }

    async fn boot(
        mode: StartMode,
        environment: &Environment,
        config: Config,
    ) -> Result<BootResult> {
        create_app::<Self, Migrator>(mode, environment, config).await
    }

    /// Serves the router like Loco's default `serve` (same listener, connect
    /// info and graceful shutdown), with [`trim_trailing_slash`] in front of
    /// it, `/metrics` on the listener of `settings.metrics`, and the loop that
    /// writes the public read counts ([`serve_until`]). From the first request
    /// to the last, the log lines are queued ([`LogWriter::queue`]).
    async fn serve(app: AxumRouter, ctx: &AppContext, serve_params: &ServeParams) -> Result<()> {
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        let metrics = shared_metrics(ctx)?;
        // Same address format as loco-rs 1.4.0's default implementation.
        let http =
            TcpListener::bind(&format!("{}:{}", serve_params.binding, serve_params.port)).await?;
        let metrics_listener = bind_metrics_listener(&settings.metrics).await?;
        // Loco's banner names only the HTTP address.
        tracing::info!(
            binding = %settings.metrics.binding,
            port = settings.metrics.port,
            "serving /metrics on its own port"
        );
        let hashing = password_hashing(ctx)?;
        tracing::info!(
            permits = hashing.permits(),
            wait_secs = hashing.wait().as_secs(),
            "hashing passwords off the request threads"
        );
        log_pool_shares(ctx.config.database.max_connections);
        // Dropped when this function ends, also by an error or a panic: the
        // drop blocks this thread, the main one, until the lines are written.
        let dropped = ctx.shared_store.get::<DroppedLines>().unwrap_or_default();
        let _log_queue = LOG
            .get()
            .map(|log| log.queue(dropped, LOG_PATIENCE))
            .transpose()?;
        let shutdown_ctx = ctx.clone();
        serve_until(
            http,
            app,
            metrics_listener,
            metrics,
            read_count_flush(ctx)?,
            shutdown_signal(),
            async move { Self::on_shutdown(&shutdown_ctx).await },
        )
        .await?;
        Ok(())
    }

    /// Loco's default middleware stack, configured by `server.middlewares`,
    /// with [`NotModifiedCors`] inserted right after `etag`, [`RequestLog`]
    /// right after `logger`, `remote_ip` moved behind `request_id`, and
    /// [`Compression`] and [`RequestLogger`] in the place of Loco's
    /// `compression` and `logger`, under the same names.
    ///
    /// Loco applies the stack in order and each entry wraps the router built
    /// so far, so the entry after `etag` is the layer just outside it and
    /// sees the `304` that `etag` answers. Every other entry keeps its place,
    /// so compression, the secure headers and the request id still reach the
    /// `304` from outside (loco-rs 1.4.0 `controller/app_routes.rs`,
    /// `controller/middleware/mod.rs`). `tests/requests/public_caching.rs`
    /// checks the order.
    ///
    /// [`RequestLog`] must be outside `logger`, whose span it wraps, and
    /// inside `request_id` and `remote_ip`, whose values it reads. Loco's own
    /// place for `remote_ip` is inside `logger`. Moving it out changes
    /// nothing else, because it only tells later code which source to trust.
    /// `tests/requests/request_log.rs` checks this order.
    fn middlewares(ctx: &AppContext) -> Vec<Box<dyn MiddlewareLayer>> {
        let mut stack = middleware::default_middleware_stack(ctx);
        stack.insert_after("etag", Box::new(NotModifiedCors));
        stack.insert_after("logger", Box::new(RequestLog));
        let compression = Compression::new(&ctx.config.server.middlewares);
        stack.replace("compression", Box::new(compression));
        let logger = RequestLogger::new(&ctx.config.server.middlewares, &ctx.environment);
        stack.replace("logger", Box::new(logger));
        if let Some(at) = stack.iter().position(|layer| layer.name() == "remote_ip") {
            let remote_ip = stack.remove(at);
            stack.insert_after("request_id", remote_ip);
        }
        stack
    }

    /// Wraps Loco's router in the layer that drops a client's `x-request-id`
    /// ([`controllers::request_id::without_client_request_id`]) and in the one
    /// that counts the public reads ([`count_reads`]), adds the
    /// fallback `/storage` router when `settings.media.serve_storage` is on
    /// ([`storage::mount`], ADR 0015 §4), then wraps everything in the HTTP
    /// request metrics layer ([`metrics::with_http_metrics`]).
    ///
    /// Loco calls this hook with its middleware stack already applied
    /// (loco-rs 1.4.0 `boot::setup_routes`), so the request id layer sits
    /// outside Loco's middlewares: the header is gone before Loco's
    /// `request_id` middleware reads it, and Loco makes a UUID v4 for every
    /// request (research: DECISIONS R23 (D119)). The layer of the read counts
    /// is outside it too, so that it counts by the status that leaves the
    /// stack, a `304` of the `etag` middleware included (public-api.md §15).
    /// The `/storage` routes are merged after them and stay outside all: no
    /// body limit, request timeout, `etag`, compression or request id layer
    /// reaches them, and they carry no request id to drop. The metrics layer
    /// comes last and stays the outermost, so it times everything inside and
    /// counts `/storage` requests too.
    async fn after_routes(router: AxumRouter, ctx: &AppContext) -> Result<AxumRouter> {
        let metrics = shared_metrics(ctx)?;
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        let router = controllers::request_id::without_client_request_id(router);
        let router = count_reads(router, ctx)?;
        let router = storage::mount(router, &settings.media);
        Ok(metrics::with_http_metrics(router, metrics.http().clone()))
    }

    async fn before_routes(ctx: &AppContext) -> Result<AxumRouter<AppContext>> {
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        // Production refuses to start without the built admin UI; elsewhere
        // the Vite dev server may serve it instead (ADR 0004 §4). The check
        // runs here, where the router is built, so tasks and CronJobs, which
        // never build a router, do not need the directory.
        let requirement = if ctx.environment == Environment::Production {
            DistRequirement::Required
        } else {
            DistRequirement::Optional
        };
        let admin = admin_ui::router(&settings.admin_ui, requirement).map_err(Error::msg)?;
        Ok(AxumRouter::new().merge(admin).fallback(not_found::fallback))
    }

    fn routes(_ctx: &AppContext) -> AppRoutes {
        // `cargo loco generate controller` injects `.add_route(...)` lines
        // after the next line; keep the route chain in this shape.
        AppRoutes::with_default_routes() // controller routes below
            .add_route(controllers::site::routes())
            // Every /api/v1 route, with the public API's CORS and panic layers
            // (src/controllers/v1/mod.rs). A public controller merges its routes
            // there, never here: a route added here would miss those layers.
            .add_route(controllers::v1::routes())
            // Every /api/admin route, built from the admin route table only
            // (src/controllers/admin/routes.rs, ADR 0007 §5). An admin
            // controller adds its routes to that table, never here.
            .add_route(controllers::admin::routes::routes())
    }

    // `cargo loco generate worker` injects `queue.register(...)` right after
    // the signature line below, using these parameter names.
    async fn connect_workers(ctx: &AppContext, queue: &Queue) -> Result<()> {
        queue
            .register(crate::workers::delete_owned_files::Worker::build(ctx))
            .await?;
        queue
            .register(crate::workers::purge_media_trash::Worker::build(ctx))
            .await?;
        queue
            .register(crate::workers::generate_sitemap::Worker::build(ctx))
            .await?;
        queue
            .register(crate::workers::scan_media_storage::Worker::build(ctx))
            .await?;
        Ok(())
    }

    fn register_tasks(tasks: &mut Tasks) {
        // The legacy import exists only with its Cargo feature (data-migration.md §3.3).
        #[cfg(feature = "import-mysql")]
        tasks.register(tasks::import_mysql::ImportMysql);
        tasks.register(tasks::compare_import_reports::CompareImportReports);
        tasks.register(tasks::rich_text_manifest::RichTextManifest);
        tasks.register(tasks::purge_login_throttle::PurgeLoginThrottle);
        tasks.register(tasks::create_account::CreateAccount);
        tasks.register(tasks::events_tz_report::EventsTzReport);
        tasks.register(tasks::rebuild_search_text::RebuildSearchText);
        tasks.register(tasks::orphan_sweep::OrphanSweep);
        tasks.register(tasks::content_normalize::ContentNormalize);
        tasks.register(tasks::export_rich_text_bodies::ExportRichTextBodies);
        tasks.register(tasks::export_activity::ExportActivity);
        tasks.register(tasks::enqueue_media_trash_purge::EnqueueMediaTrashPurge);
        tasks.register(tasks::enqueue_sitemap::EnqueueSitemap);
        tasks.register(tasks::enqueue_media_storage_scan::EnqueueMediaStorageScan);
        tasks.register(tasks::staging_seed::StagingSeed);
        tasks.register(tasks::seed_release1::SeedRelease1);
        tasks.register(tasks::smoke_public_api::SmokePublicApi);
        // tasks-inject (do not remove)
    }

    /// Truncates the application tables. Loco calls it for `db truncate`
    /// and for `dangerously_truncate`, which backend3 keeps off everywhere.
    ///
    /// It never covers `users`, `activity_log` or `revisions`. The two
    /// history tables are append-only, and their triggers reject `TRUNCATE`
    /// (ADR 0011 §5); they reference `users`, so PostgreSQL would refuse to
    /// truncate `users` without them. Emptying the accounts alone would also
    /// leave history pointing at nobody. A development database is reset by
    /// recreating it instead (AGENTS.md, "Commands"). Each entity slice adds
    /// only its own tables here.
    ///
    /// `user_roles` and `user_permissions` stay with the accounts they
    /// belong to: emptying them alone would strip every kept account of its
    /// roles and grants, a state no operation produces. The
    /// `password_reset_tokens` and the two-factor `user_recovery_codes` stay
    /// with them too: without its codes, an account with two-factor on
    /// would have lost its way back in. `roles` holds the
    /// four rows that only its migration writes, which nothing would put
    /// back (ADR 0007 §3).
    ///
    /// The entity tables so far: `post_labels`, `posts`, `labels`, `authors`,
    /// `menu_items`, `pages`, `colleagues`, `events`, `canteen_day_dishes`,
    /// `canteen_days`, `dishes`, `site_settings`, `diaktoll_issues`,
    /// `banners` and `notices`, each before the tables it references: a menu
    /// item references its page, and its parent in its own table, which one
    /// `DELETE` empties together (the `RESTRICT` key is checked at the end of
    /// the statement), and a canteen day's dish link references its day and
    /// its dish. All but the two join tables also reference `users` (the
    /// audit columns), which this leaves alone. The sign-in throttle's
    /// `login_throttle_accounts` and `login_throttle_addresses` go too: they
    /// reference nothing, and without their rows every lock is simply over. So
    /// does `public_read_counts`, whose counts name posts and pages by id
    /// without referencing them (ADR 0019 §6), and so do the figures of the
    /// media storage, `media_storage_folders` and `media_storage_scans`, which
    /// the next scan measures again.
    async fn truncate(ctx: &AppContext) -> Result<()> {
        truncate_table(&ctx.db, post_labels::Entity).await?;
        truncate_table(&ctx.db, posts::Entity).await?;
        truncate_table(&ctx.db, labels::Entity).await?;
        truncate_table(&ctx.db, authors::Entity).await?;
        truncate_table(&ctx.db, menu_items::Entity).await?;
        truncate_table(&ctx.db, pages::Entity).await?;
        truncate_table(&ctx.db, colleagues::Entity).await?;
        truncate_table(&ctx.db, events::Entity).await?;
        truncate_table(&ctx.db, canteen_day_dishes::Entity).await?;
        truncate_table(&ctx.db, canteen_days::Entity).await?;
        truncate_table(&ctx.db, dishes::Entity).await?;
        truncate_table(&ctx.db, site_settings::Entity).await?;
        truncate_table(&ctx.db, diaktoll_issues::Entity).await?;
        truncate_table(&ctx.db, banners::Entity).await?;
        truncate_table(&ctx.db, notices::Entity).await?;
        truncate_table(&ctx.db, login_throttle_accounts::Entity).await?;
        truncate_table(&ctx.db, login_throttle_addresses::Entity).await?;
        truncate_table(&ctx.db, public_read_counts::Entity).await?;
        truncate_table(&ctx.db, media_storage_folders::Entity).await?;
        truncate_table(&ctx.db, media_storage_scans::Entity).await?;
        Ok(())
    }

    /// Seeds a local database: `cargo loco db seed` (and `backend3-cli db
    /// seed`, which the E2E job runs) creates the invented account of
    /// [`seed::SEED_ACCOUNT`], with its `admin` role, unless an account
    /// already has its address ([`users::Model::seed_account`]), the
    /// invented labels of [`seed::SEED_LABELS`] that no live label names yet
    /// ([`labels::Model::seed_labels`]), and in the same way the invented
    /// authors of [`seed::SEED_AUTHORS`] ([`authors::Model::seed_authors`])
    /// and then the posts of [`seed::SEED_POSTS`], which name those authors
    /// ([`posts::Model::seed_posts`]), the pages of [`seed::SEED_PAGES`]
    /// ([`pages::Model::seed_pages`]), the colleagues of
    /// [`seed::SEED_COLLEAGUES`] ([`colleagues::Model::seed_colleagues`]), the
    /// events of [`seed::SEED_EVENTS`] ([`events::Model::seed_events`]) and
    /// the canteen days of [`seed::SEED_CANTEEN_DAYS`] whose date no live day
    /// has yet, with the dishes they name
    /// ([`canteen_days::Model::seed_canteen_days`]); the E2E suite lists them
    /// all.
    ///
    /// - `ctx`: the application context; the hook takes the environment and
    ///   the database from it.
    /// - `_base`: the `--from` directory, unused. backend3 seeds no fixture
    ///   files: its entities derive no serde, so Loco's YAML loader
    ///   (`loco_rs::db::seed`) cannot read them, and seeds are built through
    ///   the models instead (recipe 1 step 3 of the project skill).
    ///
    /// It refuses every environment but development, test and e2e before it
    /// touches the database ([`seed::check_environment`]). The CLI pre-check
    /// already refuses `db seed` in production; this refusal also covers any
    /// other environment name and any caller that reaches the hook without
    /// the CLI, such as Loco's testing helper `loco_rs::testing::db::seed`.
    async fn seed(ctx: &AppContext, _base: &Path) -> Result<()> {
        seed::check_environment(&ctx.environment.to_string()).map_err(Error::msg)?;
        let hashing = password_hashing(ctx)?;
        match users::Model::seed_account(&ctx.db, &hashing, &seed::SEED_ACCOUNT).await? {
            SeedOutcome::Created(_) => {
                tracing::info!(email = seed::SEED_ACCOUNT.email, "created the seed account");
            }
            SeedOutcome::AlreadyPresent(_) => {
                tracing::info!(
                    email = seed::SEED_ACCOUNT.email,
                    "an account with the seed address already exists; the seed left it unchanged"
                );
            }
        }
        let created = labels::Model::seed_labels(&ctx.db, seed::SEED_LABELS).await?;
        tracing::info!(
            created,
            listed = seed::SEED_LABELS.len(),
            "created the seed labels that no live label named yet"
        );
        let created = authors::Model::seed_authors(&ctx.db, seed::SEED_AUTHORS).await?;
        tracing::info!(
            created,
            listed = seed::SEED_AUTHORS.len(),
            "created the seed authors that no live author named yet"
        );
        let created = posts::Model::seed_posts(&ctx.db, seed::SEED_POSTS).await?;
        tracing::info!(
            created,
            listed = seed::SEED_POSTS.len(),
            "created the seed posts that no live post named yet"
        );
        // The content write service tags each seed page's empty body, as a
        // create's, so that the E2E suite's reads of it are verbatim.
        let sanitising = content_sanitising(ctx)?;
        let created = pages::Model::seed_pages(&ctx.db, &sanitising, seed::SEED_PAGES).await?;
        tracing::info!(
            created,
            listed = seed::SEED_PAGES.len(),
            "created the seed pages that no live page named yet"
        );
        let created = colleagues::Model::seed_colleagues(&ctx.db, seed::SEED_COLLEAGUES).await?;
        tracing::info!(
            created,
            listed = seed::SEED_COLLEAGUES.len(),
            "created the seed colleagues that no live colleague named yet"
        );
        let created = events::Model::seed_events(&ctx.db, seed::SEED_EVENTS).await?;
        tracing::info!(
            created,
            listed = seed::SEED_EVENTS.len(),
            "created the seed events that no live event named yet"
        );
        let created =
            canteen_days::Model::seed_canteen_days(&ctx.db, seed::SEED_CANTEEN_DAYS).await?;
        tracing::info!(
            created,
            listed = seed::SEED_CANTEEN_DAYS.len(),
            "created the seed canteen days whose date no live day had yet"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::{StatusCode, Uri},
        routing::get,
    };
    use loco_rs::config::LoggerFileAppender;
    use tower::ServiceExt as _;

    use super::*;
    use crate::{domain::clock::FixedClock, log_capture::capture};

    #[test]
    fn a_store_without_a_clock_says_how_to_get_one() {
        let error = clock_in(&SharedStore::default())
            .expect_err("an empty store has no clock")
            .to_string();
        assert!(error.contains("App::after_context"), "{error}");
        assert!(error.contains("backend3::app::set_clock"), "{error}");
    }

    /// What [`log_pool_shares`] logs for a pool of `max_connections`.
    fn pool_shares_lines(max_connections: u32) -> String {
        let (lines, writer) = std::io::pipe().expect("a pipe");
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(Arc::new(writer))
            .finish();
        let capture = capture(subscriber);
        log_pool_shares(max_connections);
        // Drops the subscriber and with it the pipe's only writer.
        drop(capture);
        std::io::read_to_string(lines).expect("UTF-8")
    }

    #[test]
    fn the_start_logs_the_pool_s_shares_and_warns_of_a_pool_that_is_too_small() {
        let shared = pool_shares_lines(5);
        assert_eq!(shared.lines().count(), 1, "{shared}");
        assert!(
            shared.contains("max_connections=5 sign_ins=2 searches=1"),
            "{shared}"
        );
        let small = pool_shares_lines(2);
        assert_eq!(small.lines().count(), 2, "{small}");
        assert!(small.contains("WARN"), "{small}");
        assert!(
            small.contains("set database.max_connections to 3 or more"),
            "{small}"
        );
    }

    #[test]
    fn an_enabled_log_file_is_refused_and_names_its_key() {
        let mut logger = Logger::default();
        refuse_log_file(&logger).expect("none");
        logger.file_appender = Some(LoggerFileAppender::default());
        refuse_log_file(&logger).expect("off");
        logger.file_appender = Some(LoggerFileAppender {
            enable: true,
            ..LoggerFileAppender::default()
        });
        let error = refuse_log_file(&logger).expect_err("on").to_string();
        assert!(error.contains("logger.file_appender.enable"), "{error}");
    }

    #[test]
    fn the_last_clock_stored_is_the_one_returned() {
        let store = SharedStore::default();
        let [first, second] = ["2026-03-29T00:59:59Z", "2026-03-29T01:00:00Z"]
            .map(|rfc3339| rfc3339.parse::<DateTime<Utc>>().expect("RFC 3339"));
        set_clock_in(&store, Arc::new(FixedClock(first)));
        assert_eq!(clock_in(&store).expect("a clock").now(), first);
        set_clock_in(&store, Arc::new(FixedClock(second)));
        assert_eq!(clock_in(&store).expect("a clock").now(), second);
    }

    /// A router that answers with the URI it was routed with, so a test sees
    /// what the routing layer saw.
    fn echo_router() -> AxumRouter {
        AxumRouter::new()
            .route("/", get(|| async { "root".to_owned() }))
            .route("/posts", get(|uri: Uri| async move { uri.to_string() }))
            .fallback(|uri: Uri| async move { (StatusCode::NOT_FOUND, uri.to_string()) })
    }

    /// Sends one GET for `target` through [`trim_trailing_slash`].
    async fn get_through_trim(target: &str) -> (StatusCode, String) {
        let response = trim_trailing_slash(echo_router())
            .oneshot(
                Request::get(target)
                    .body(Body::empty())
                    .expect("valid request"),
            )
            .await
            .expect("the router is infallible");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read the body");
        (
            status,
            String::from_utf8(body.to_vec()).expect("UTF-8 body"),
        )
    }

    #[tokio::test]
    async fn trailing_slashes_are_trimmed_before_routing() {
        for target in ["/posts", "/posts/", "/posts//", "//posts/"] {
            assert_eq!(
                get_through_trim(target).await,
                (StatusCode::OK, "/posts".to_owned()),
                "{target}"
            );
        }
    }

    #[tokio::test]
    async fn the_query_survives_the_trim() {
        assert_eq!(
            get_through_trim("/posts/?page=2&q=a/b").await,
            (StatusCode::OK, "/posts?page=2&q=a/b".to_owned())
        );
    }

    #[tokio::test]
    async fn the_root_path_is_left_alone() {
        assert_eq!(
            get_through_trim("/").await,
            (StatusCode::OK, "root".to_owned())
        );
    }

    #[tokio::test]
    async fn unknown_paths_reach_the_fallback_trimmed() {
        assert_eq!(
            get_through_trim("/api/v1/nope/").await,
            (StatusCode::NOT_FOUND, "/api/v1/nope".to_owned())
        );
    }
}
