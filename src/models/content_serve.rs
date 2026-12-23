//! The read path of a stored rich-text body, `serve_content` (ADR 0013 §6,
//! editor.md §8.2), and the history's display copy of a body (editor.md
//! §12.3, §12.4). A model module without an entity (ADR 0008 rule 5),
//! because the posts' and the pages' reads and the history share it.
//!
//! Every handler that answers a stored body goes through
//! [`ContentServing::serve_content`]: the admin's reads of a post's and a
//! page's body for editing, and the public reads of a published post and a
//! published page (`crate::controllers::v1`). A body whose integrity tag
//! verifies under the current policy leaves verbatim; any other is sanitised
//! again, `S(content)`, so bytes that backend3 did not write never reach a
//! renderer, the editor included; a NULL body stays NULL
//! (`crate::domain::rich_text::serve`). The history never sends a stored
//! body: [`ContentServing::display_copy`] makes the copy that it shows and
//! that a revert loads, `S(content)`, or `S(normalise(raw))` for an
//! `import_original` revision, whose inline images show the files that the
//! import wrote for the record (`InlineImages::PlannedIn`).
//!
//! **The work and the wait.** Making a copy can keep a CPU busy for seconds,
//! so it runs on a blocking thread under one of the sanitiser's permits,
//! the ones that admin writes take (`super::content::ContentSanitising::make_copy`).
//! A read that gets none within `settings.rich_text.wait_secs` is
//! [`Busy`]: the admin API answers `503 server_busy` with `Retry-After`, as
//! it does for a write, and never serves the stored bytes, which may be
//! what the fallback is there to stop, nor an empty body, which an editor
//! could save over the real one.
//!
//! **The hashing on the caller's thread.** Deciding what a read serves
//! checks the tag, one HMAC-SHA256 pass over the body, on the async
//! executor's thread, for every read; a fallback also hashes the body for
//! its cache key there. At the rate that `super::content::StoredContent::for_row`
//! cites, about 70 ms for 8 MiB on a CPU without SHA instructions, that is
//! about 1.3 ms a pass for a body of 150 KB and about 35 ms at the admin
//! API's 4 MiB request limit. ADR 0108 records this bound. The public routes,
//! which read on every request, keep the check there too: editor.md §8.2 has
//! their measurement, the reason, and what would move it to a blocking
//! thread.
//!
//! **The cache.** A copy depends only on the bytes, its kind and the policy,
//! so it is kept in Loco's cache (`ctx.cache`, ADR 0016 §2) under
//! `crate::domain::rich_text::serve::cache_key` for
//! `serve::CACHE_TTL`, when its serialised value is at most
//! `serve::MAX_CACHED_BYTES`; ADR 0108 records why and what was measured. The
//! exception is the copy of a legacy body with an inline image, which names
//! files of its own record (`serve::MadeCopy::of_one_record`), so it is made
//! on every read.
//! The cache is an optimisation only: a read that finds nothing, or whose
//! cache fails, makes the copy, and with the `Null` cache, which the test
//! configuration runs, every read makes it. A failed read of the cache is
//! logged as a warning; a failed insert only at `debug`, since it changes
//! no answer and the `Null` cache refuses every insert.
//!
//! **What is counted and logged.** [`ReadMetrics`]: every read of a body
//! that does not verify counts in
//! `backend3_rich_text_read_resanitized_total{entity}`, also when it then
//! waits in vain, because the series says that a row needs
//! `content_normalize` (editor.md §8.3); every copy that the sanitiser or the
//! normaliser refused counts in `backend3_rich_text_sanitize_failed_total{reason}`
//! and is served as the empty body (D97, "Same as §7.5"). The first fallback
//! of a row is logged as a warning, and the first refusal of a row or a
//! revision as an error, once per process, with the row's or the revision's
//! numbers and the reason, never the body. What has been logged is kept in
//! a bounded set (`serve::OnceLog`, `serve::ONCE_LOG_CAPACITY` keys): once
//! it is full it says so once and the metrics alone count the rest.
//!
//! Hold no database connection or transaction across a call: it can take
//! seconds, and the pool is small.

use std::sync::{Arc, Mutex, PoisonError};

use loco_rs::{cache::Cache, model::ModelResult};
use prometheus_client::{
    metrics::{counter::Counter, family::Family},
    registry::Registry,
};

use super::content::{Busy, ContentSanitising};
use crate::domain::{
    normalise::{InlineImageFolder, InlineImages},
    revision::Reason,
    rich_text::{
        integrity::{ContentEntity, StoredBody},
        serve::{
            CACHE_TTL, CachedCopy, CopyKind, ONCE_LOG_CAPACITY, OnceLog, ReadRefusal, ServePlan,
            Sighting, cache_key, fits_cache, plan,
        },
    },
};

/// The label set of the two families: one pair, from a set the code bounds.
type Label = [(&'static str, &'static str); 1];

/// The read path's metric families (editor.md §7.7, §8.2), with the
/// `backend3_` prefix that a family only backend3 has takes (`AGENTS.md`,
/// "Metrics"; research: DECISIONS R43 (D195)):
///
/// - `backend3_rich_text_read_resanitized_total{entity}`: reads of a body
///   whose tag does not verify, by table (`posts`, `pages`);
/// - `backend3_rich_text_sanitize_failed_total{reason}`: copies that a read
///   could not make, by [`ReadRefusal`], each served as the empty body.
///
/// Every series exists from the start, so an alert on any increase needs no
/// first event. `App::after_context` registers them and hands them to
/// [`ContentServing`]; clones share the same series. The default handle is
/// registered nowhere, for tests that do not read it.
#[derive(Debug, Clone, Default)]
pub struct ReadMetrics {
    /// `backend3_rich_text_read_resanitized_total{entity}`.
    resanitized: Family<Label, Counter>,
    /// `backend3_rich_text_sanitize_failed_total{reason}`.
    failed: Family<Label, Counter>,
}

impl ReadMetrics {
    /// Registers the two families on `registry`, with a series for every
    /// table and every reason, and returns their handle.
    ///
    /// - `registry`: the application's registry, still being built in
    ///   `App::after_context`.
    #[must_use]
    pub fn register(registry: &mut Registry) -> Self {
        let metrics = Self::default();
        for entity in ContentEntity::ALL {
            let _ = metrics
                .resanitized
                .get_or_create(&[("entity", entity.as_str())]);
        }
        for reason in ReadRefusal::ALL {
            let _ = metrics.failed.get_or_create(&[("reason", reason.as_str())]);
        }
        registry.register(
            "backend3_rich_text_read_resanitized",
            "Reads of a stored rich-text body whose integrity tag does not verify under the \
             current policy, which are served sanitised again; content_normalize re-tags them",
            metrics.resanitized.clone(),
        );
        registry.register(
            "backend3_rich_text_sanitize_failed",
            "Copies of a stored rich-text body that a read could not make, because the \
             sanitiser or the normaliser refused the body; each is served as the empty body",
            metrics.failed.clone(),
        );
        metrics
    }

    /// Counts one read of a body of `entity` that does not verify.
    ///
    /// - `entity`: the body's table.
    fn resanitized(&self, entity: ContentEntity) {
        self.resanitized
            .get_or_create(&[("entity", entity.as_str())])
            .inc();
    }

    /// Counts one copy that a read could not make.
    ///
    /// - `reason`: why.
    fn failed(&self, reason: ReadRefusal) {
        self.failed
            .get_or_create(&[("reason", reason.as_str())])
            .inc();
    }
}

/// What the once-log remembers: a row or a revision's rich-text field, and
/// which of its events was logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Logged {
    /// A row's body did not verify (a warning).
    Fallback {
        /// Its table.
        entity: ContentEntity,
        /// Its id.
        id: i64,
    },
    /// A row's copy was refused (an error).
    RowRefused {
        /// Its table.
        entity: ContentEntity,
        /// Its id.
        id: i64,
    },
    /// A revision's display copy was refused (an error).
    RevisionRefused {
        /// The record's table, as the revisions name it.
        entity_type: &'static str,
        /// The record's id.
        record_id: i64,
        /// The revision's number.
        revision_no: i32,
        /// The rich-text field.
        field: &'static str,
    },
}

/// What a read serves for a row's body ([`ContentServing::serve_content`]),
/// or for a rich-text field of a revision ([`ContentServing::display_copy`]).
///
/// The public routes send only `content`. The admin's edit read sends the
/// refusal beside it, so that the editor can tell a body that the sanitiser
/// refused, which `content` serves as `""` (D97), from an empty one, and warn
/// before a save would store a new body over it (ADR 0108 Q6; the
/// maintainer's answer, research: DECISIONS R69 (D325)). The history sends
/// it beside a revision's display copy in the same way, so that the panel
/// marks a refused version and asks before a revert loads it ("Mark it and
/// warn before a revert", research: DECISIONS R70 (D327)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedBody {
    /// The body: the stored bytes, the sanitiser's copy, `""` for a body
    /// that the sanitiser refused, or `None` for a NULL body.
    pub content: Option<String>,
    /// Why the sanitiser (or, for an `import_original` revision, the
    /// normaliser) refused the stored body, when it did; then `content` is
    /// `Some("")`. `None` for every body that it did not refuse, a verified
    /// or NULL one included.
    pub refusal: Option<ReadRefusal>,
}

/// A rich-text field of a revision, as the history reads it
/// (`super::history::snapshot_fields`), for [`ContentServing::display_copy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevisionBody<'a> {
    /// The record's table, as the revisions name it (`posts`).
    pub entity_type: &'static str,
    /// The record's id.
    pub record_id: i64,
    /// The revision's number.
    pub revision_no: i32,
    /// Why the revision was written: an `import_original` revision holds
    /// the legacy bytes, which are normalised first.
    pub reason: Reason,
    /// The field's name, as the snapshot type names it (`content`).
    pub field: &'static str,
    /// The stored body; `None` for `null`.
    pub content: Option<&'a str>,
}

/// Where the inline `data:` images of a legacy body went: the folder in
/// which the import wrote them (data-migration.md §7.1, N4), so that the
/// display copy shows the picture that the import stored. A revision of a
/// table without a rich-text body has no such folder.
///
/// - `revision`: an `import_original` revision.
fn inline_images_of(revision: &RevisionBody<'_>) -> InlineImages {
    ContentEntity::ALL
        .into_iter()
        .find(|entity| entity.as_str() == revision.entity_type)
        .map_or(InlineImages::Refused, |entity| {
            InlineImages::PlannedIn(InlineImageFolder::new(entity, revision.record_id))
        })
}

/// The read path of this process: the content sanitiser and its permits,
/// the read metrics and the once-log.
///
/// `App::after_context` builds one per process and puts it into the shared
/// store; the controllers take it from there
/// (`controllers::admin::content_serving`) and pass `ctx.cache` with it.
/// Clones share the sanitiser, the permits, the metrics and the once-log.
#[derive(Debug, Clone)]
pub struct ContentServing {
    /// The sanitiser, its permits and the key ring.
    sanitising: ContentSanitising,
    /// Where fallbacks and refusals are counted.
    metrics: ReadMetrics,
    /// What has been logged, so that each row is logged once.
    logged: Arc<Mutex<OnceLog<Logged>>>,
}

impl ContentServing {
    /// The read path over `sanitising`, with an empty once-log of
    /// `serve::ONCE_LOG_CAPACITY` keys.
    ///
    /// - `sanitising`: the content sanitiser of this process, whose permits
    ///   and key ring the reads share with the writes.
    /// - `metrics`: where the reads are counted, the handle that
    ///   `App::after_context` registered ([`ReadMetrics::register`]).
    #[must_use]
    pub fn new(sanitising: ContentSanitising, metrics: ReadMetrics) -> Self {
        Self::with_log_capacity(sanitising, metrics, ONCE_LOG_CAPACITY)
    }

    /// [`Self::new`] with a once-log of `capacity` keys: the server takes
    /// `serve::ONCE_LOG_CAPACITY`, and a test a small bound, to see what a
    /// full log does without reading thousands of rows.
    ///
    /// - `sanitising`, `metrics`: as for [`Self::new`].
    /// - `capacity`: how many rows and revisions the process logs at most;
    ///   with `0`, none.
    #[must_use]
    pub fn with_log_capacity(
        sanitising: ContentSanitising,
        metrics: ReadMetrics,
        capacity: usize,
    ) -> Self {
        Self {
            sanitising,
            metrics,
            logged: Arc::new(Mutex::new(OnceLog::new(capacity))),
        }
    }

    /// The body that a read answers for `row` (editor.md §8.2): the stored
    /// bytes when the tag verifies with a key of the ring under the current
    /// policy, `None` for a NULL body, and otherwise the copy `S(content)`,
    /// or `""` with the refusal's reason when the sanitiser refuses the body
    /// (D97; [`ServedBody`]). The module documentation says what is
    /// counted, logged and cached.
    ///
    /// - `cache`: the application's cache, `ctx.cache`.
    /// - `row`: the stored body with its policy, its tag and what the tag
    ///   binds (`posts::BodyRow::stored_body`).
    ///
    /// A verified or NULL body takes no permit and never waits.
    ///
    /// # Errors
    ///
    /// [`loco_rs::model::ModelError::Any`] when the sanitiser's run panicked.
    pub async fn serve_content(
        &self,
        cache: &Cache,
        row: &StoredBody<'_>,
    ) -> ModelResult<Result<ServedBody, Busy>> {
        let (content, reason) = match plan(row, self.sanitising.integrity()) {
            ServePlan::Null => {
                return Ok(Ok(ServedBody {
                    content: None,
                    refusal: None,
                }));
            }
            ServePlan::Verbatim(content) => {
                return Ok(Ok(ServedBody {
                    content: Some(content.to_owned()),
                    refusal: None,
                }));
            }
            ServePlan::Fallback { content, reason } => (content, reason),
        };
        let entity = row.entity.as_str();
        self.metrics.resanitized(row.entity);
        if self.first_time(Logged::Fallback {
            entity: row.entity,
            id: row.id,
        }) {
            tracing::warn!(
                entity,
                id = row.id,
                reason = reason.as_str(),
                "a stored rich-text body does not verify, so it is served sanitised again; \
                 content_normalize re-tags it"
            );
        }
        let copy = match self.copy(cache, CopyKind::Sanitised, content).await? {
            Ok(copy) => copy,
            Err(busy) => return Ok(Err(busy)),
        };
        let refusal = copy.refusal();
        if let Some(refusal) = refusal {
            self.metrics.failed(refusal);
            if self.first_time(Logged::RowRefused {
                entity: row.entity,
                id: row.id,
            }) {
                tracing::error!(
                    entity,
                    id = row.id,
                    reason = refusal.as_str(),
                    "the sanitiser refused a stored rich-text body on a read, so it is served \
                     empty"
                );
            }
        }
        Ok(Ok(ServedBody {
            content: Some(copy.into_body()),
            refusal,
        }))
    }

    /// The display copy of a revision's rich-text field (editor.md §12.3,
    /// §12.4): `S(content)`, or `S(normalise(raw))` for an `import_original`
    /// revision, `None` for `null`, and `""` with the refusal's reason when
    /// the sanitiser or the normaliser refuses the body (D97; [`ServedBody`],
    /// research: DECISIONS R70 (D327)). Every revision takes it, since no
    /// tag says what a snapshot holds; it is not a fallback, so it is not
    /// counted in `backend3_rich_text_read_resanitized_total`, while a
    /// refusal is counted and logged as on a row.
    ///
    /// - `cache`: the application's cache, `ctx.cache`.
    /// - `revision`: the field and the revision it belongs to.
    ///
    /// # Errors
    ///
    /// [`loco_rs::model::ModelError::Any`] when the sanitiser's run panicked.
    pub async fn display_copy(
        &self,
        cache: &Cache,
        revision: RevisionBody<'_>,
    ) -> ModelResult<Result<ServedBody, Busy>> {
        let Some(content) = revision.content else {
            return Ok(Ok(ServedBody {
                content: None,
                refusal: None,
            }));
        };
        let kind = if revision.reason == Reason::ImportOriginal {
            CopyKind::Normalised(inline_images_of(&revision))
        } else {
            CopyKind::Sanitised
        };
        let copy = match self.copy(cache, kind, content).await? {
            Ok(copy) => copy,
            Err(busy) => return Ok(Err(busy)),
        };
        let refusal = copy.refusal();
        if let Some(refusal) = refusal {
            self.metrics.failed(refusal);
            if self.first_time(Logged::RevisionRefused {
                entity_type: revision.entity_type,
                record_id: revision.record_id,
                revision_no: revision.revision_no,
                field: revision.field,
            }) {
                tracing::error!(
                    entity = revision.entity_type,
                    id = revision.record_id,
                    revision_no = revision.revision_no,
                    field = revision.field,
                    reason = refusal.as_str(),
                    "the display copy of a revision's rich-text body was refused, so the history \
                     shows it empty"
                );
            }
        }
        Ok(Ok(ServedBody {
            content: Some(copy.into_body()),
            refusal,
        }))
    }

    /// The copy of `content`, from the cache or made under a permit and then
    /// cached when it fits and is the same for every record.
    ///
    /// - `cache`: the application's cache.
    /// - `kind`: which copy.
    /// - `content`: the stored body.
    async fn copy(
        &self,
        cache: &Cache,
        kind: CopyKind,
        content: &str,
    ) -> ModelResult<Result<CachedCopy, Busy>> {
        let key = cache_key(kind, content);
        match cache.get::<CachedCopy>(&key).await {
            Ok(Some(copy)) => return Ok(Ok(copy)),
            Ok(None) => {}
            Err(error) => tracing::warn!(
                error = %error,
                "the cache could not read a rich-text copy; the copy is made again"
            ),
        }
        let made = match self.sanitising.make_copy(kind, content.to_owned()).await? {
            Ok(made) => made,
            Err(busy) => return Ok(Err(busy)),
        };
        if !made.of_one_record
            && fits_cache(&made.copy)
            && let Err(error) = cache.insert_with_expiry(&key, &made.copy, CACHE_TTL).await
        {
            tracing::debug!(
                error = %error,
                "the cache did not keep a rich-text copy; the next read makes it again"
            );
        }
        Ok(Ok(made.copy))
    }

    /// Whether `key` is logged now: the first time that this process sees
    /// it. The first key that finds the once-log full is told in a warning
    /// of its own, and no key after it is logged.
    ///
    /// - `key`: the row or revision and its event.
    fn first_time(&self, key: Logged) -> bool {
        // The lock is held for one set operation, never across an await;
        // a panic elsewhere cannot leave the set half-written, so a poisoned
        // lock is used as it is.
        let (sighting, capacity) = {
            let mut logged = self.logged.lock().unwrap_or_else(PoisonError::into_inner);
            (logged.note(key), logged.capacity())
        };
        match sighting {
            Sighting::First => true,
            Sighting::Again | Sighting::Full { announce: false } => false,
            Sighting::Full { announce: true } => {
                tracing::warn!(
                    capacity,
                    "the read path has logged as many rich-text bodies as it remembers; later \
                     ones are counted by the metrics but not logged until the process restarts"
                );
                false
            }
        }
    }
}
