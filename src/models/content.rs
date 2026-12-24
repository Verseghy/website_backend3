//! The content write service: the one way a rich-text body reaches a table
//! (ADR 0013 §5, §6; editor.md §7.7). A model module without an entity
//! (ADR 0008 rule 5), because the posts' and the pages' writes share it.
//!
//! Every body that backend3 stores is the sanitiser's output, so the service
//! takes only [`SanitizedHtml`], which only `Sanitizer::sanitize`
//! constructs, but for two values that stand for its output without a run:
//! the empty body (`SanitizedHtml::empty`) and stored bytes whose tag
//! verifies (`crate::domain::rich_text::serve::verified_html`). It is
//! wrapped in a [`StoredContent`] with its plain-text copy for
//! search (ADR 0020 §2) and the deployment's key ring.
//! [`StoredContent::post_columns`] sets the body, that copy, the policy
//! version and the integrity tag together on the columns of the record's
//! own `UPDATE`, so the four never disagree, and a revision and an activity
//! entry written in the same transaction see the stored body.
//!
//! **The integrity tag** (`content_mac`, ADR 0013 §6, editor.md §8.1) is
//! made for the row that the `UPDATE` writes, under the ring's current key
//! and the current policy (`crate::domain::rich_text::integrity`); an admin
//! write makes it ahead, on the sanitiser's thread, for the row that it
//! names ([`StoredContent::for_row`]). It is what
//! lets a body that backend3 wrote leave it verbatim, while one that came in
//! any other way is sanitised again on the way out (editor.md §8.2), so no
//! write may store a body without it: a [`StoredContent`] always carries the
//! ring ([`ContentSanitising::integrity`]), and its columns always hold the
//! tag. `crate::domain::rich_text::integrity::verify` checks a stored row
//! against the same ring (`posts::Model::stored_body`).
//!
//! An admin write's body goes through [`ContentSanitising::check_admin_write`]
//! first, which decides between three outcomes
//! (`crate::domain::rich_text::check_admin_write`):
//!
//! - **Accepted.** The body is stored as the sanitiser wrote it. When those
//!   bytes differ from the submitted ones, the drift canary fires
//!   ([`AcceptedContent::changed`]): the answer says so, with what was
//!   removed (`crate::dtos::admin::content::ContentNormalized`), the server
//!   logs a warning with the counts per rule, and [`CanaryMetrics`] counts
//!   it per rule in `backend3_rich_text_normalized_total{rule}` (ADR 0013
//!   §5). The editor never fires it, so each one is a client that is not
//!   the editor, or a drift between the editor and the sanitiser.
//! - **Refused.** The sanitiser's own refusal, or the findings of
//!   `validate_content`: the admin API answers `422` with them, and nothing
//!   is written. A body that did not reach a fixed point
//!   (`content_not_normalisable`) is also logged as an error, because it
//!   means that the parser and the serializer disagree (editor.md §7.4).
//! - **A defect.** The sanitiser broke one of its own invariants: logged as
//!   an error and answered `500`, never as the client's mistake.
//!
//! The sanitiser runs on tokio's blocking pool, under one of a few permits
//! (`settings.rich_text.permits`, `crate::domain::rich_text::run_limits`),
//! as the password hashing does (`super::password_hashing`), because a body
//! within the limits can keep a CPU busy for seconds (editor.md §7.4). A
//! write that gets no permit within `settings.rich_text.wait_secs` is
//! [`Busy`], and its body is never read: the admin API answers
//! `503 server_busy`. The permit belongs to the run
//! ([`ContentSanitising::run`]), so a client that disconnects cannot add
//! runs beyond the permits. A read that sanitises a stored body again, because
//! its tag does not verify, takes one of the same permits and waits as long
//! ([`ContentSanitising::make_copy`], `super::content_serve`, editor.md §8.2).
//!
//! **A new page** stores the empty body through the same service, tagged
//! for its row like any other body ([`ContentSanitising::empty_body`]), so
//! that its first read is verbatim, never a fallback (editor.md §8.2).
//!
//! **A copy** of a page (Clone, ADR 0018 §2.4) writes its source's body
//! through the same service, tagged for the copy's own row, whose id the
//! copy reserves first, so that the source's tag, which binds the source's
//! id, is never copied (editor.md §8.1): [`ContentSanitising::copy_body`]
//! copies a body whose tag verifies as it is, without a permit, and makes
//! `S(body)` of any other under the same permits as a write.
//!
//! **Re-normalisation** (editor.md §8.3): the `content_normalize` task makes
//! `S(normalise(content))` of every stored body under the same permits
//! ([`ContentSanitising::renormalise`]), and writes the result, or only its
//! tag, through [`StoredContent::post_columns`] and
//! [`StoredContent::page_columns`] (`super::content_normalize`), so that a
//! re-tagged or rewritten row gets its tag from the same place as every
//! other write.
//!
//! **The search text** of the posts (`content_text`, ADR 0020 §2) is
//! derived from the stored body, so the write service sets it with every
//! body, in the same `UPDATE`, not in a `before_save` hook (editor.md §7.7;
//! the editorial note of ADR 0020 §2), and [`rebuild_post_search_text`]
//! recomputes it for every post when [`html_to_search_text`] changes (the
//! `rebuild_search_text` task), in batches bounded by posts and by bytes
//! ([`SearchTextBatches`]).
//!
//! Hold no database connection or transaction across
//! [`ContentSanitising::check_admin_write`]: it can take seconds, and the
//! pool is small. A write sanitises first and opens its transaction after.

use std::{
    num::{NonZeroU64, NonZeroUsize},
    sync::Arc,
    time::Duration,
};

use loco_rs::model::{ModelError, ModelResult};
use prometheus_client::{
    metrics::{counter::Counter, family::Family},
    registry::Registry,
};
use sea_orm::{
    ActiveValue, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, sea_query::Expr,
};
use tokio::{sync::Semaphore, time::timeout};

use super::_entities::{pages, posts};
use crate::domain::{
    content_normalize::{Refusal, diff::unified_diff, diff_labels, renormalise_with_images},
    hashing_limits::retry_after_secs,
    normalise::{InlineImage, InlineImageFolder, InlineImages, NormaliseReport},
    rich_text::{
        AdminWrite, ContentError, POLICY_VERSION, RemovalReport, RemovalRule, SanitizePolicy,
        SanitizedHtml, Sanitizer, check_admin_write, html_to_search_text,
        integrity::{ContentEntity, ContentIntegrity, StoredBody},
        refusal,
        search_text::posts_within_bytes,
        serve::{CopyKind, MadeCopy, make_copy, verified_html},
    },
};

/// A body that the write service may store: the sanitiser's output, its
/// plain-text copy for search and the key ring that tags it.
///
/// Only [`StoredContent::new`] and [`StoredContent::for_row`] build one,
/// from [`SanitizedHtml`], so no other text can reach a body column through
/// it, and never without the ring, so no body reaches one without its tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredContent {
    /// The body as stored.
    html: SanitizedHtml,
    /// [`html_to_search_text`] of the body, for `content_text`.
    text: String,
    /// The deployment's key ring, whose current key tags the body for the
    /// row that a save writes it to.
    integrity: Arc<ContentIntegrity>,
    /// The tag of the body in the row that the write named, made ahead by
    /// [`Self::for_row`]; `None` from [`Self::new`].
    prepared: Option<PreparedTag>,
}

/// An integrity tag made ahead for one row ([`StoredContent::for_row`]).
#[derive(Debug, Clone, PartialEq, Eq)]
struct PreparedTag {
    /// The table of the row.
    entity: ContentEntity,
    /// The row's id.
    id: i64,
    /// The tag of the body in that row under the ring's current key.
    tag: String,
}

impl StoredContent {
    /// The stored form of a sanitised body, with its search text.
    ///
    /// - `html`: the sanitiser's output.
    /// - `integrity`: the deployment's key ring
    ///   ([`ContentSanitising::integrity`]), which tags the body when a save
    ///   writes it ([`Self::post_columns`]).
    ///
    /// The search text is computed here, from the stored bytes, so it always
    /// matches them. Its cost grows with the body, so an admin write builds
    /// it on the blocking thread that ran the sanitiser. The tag binds the
    /// row's id, so this body gets it when a save writes it
    /// ([`Self::tag`]); a write that knows its row ahead uses
    /// [`Self::for_row`] instead.
    #[must_use]
    pub fn new(html: SanitizedHtml, integrity: Arc<ContentIntegrity>) -> Self {
        let text = html_to_search_text(html.as_str());
        Self {
            html,
            text,
            integrity,
            prepared: None,
        }
    }

    /// [`Self::new`], and the integrity tag of the body in row `id` of
    /// `entity` made at once, for the save that will write it there.
    ///
    /// - `html`, `integrity`: as for [`Self::new`].
    /// - `entity`, `id`: the row that the save will write the body to, such
    ///   as the post that an edit names in its path.
    ///
    /// An admin write calls this on the blocking thread that ran the
    /// sanitiser ([`ContentSanitising::check_admin_write`]), because the tag
    /// is one HMAC-SHA256 pass over the body: about 70 ms for a body at the
    /// 8 MiB cap of `settings.rich_text.max_output_bytes` on a CPU without
    /// SHA instructions, twice the JSON copy of the body that the save's
    /// revision makes. Made when the save writes, it would hold up the async
    /// executor's thread while the save holds the row's lock. A save into
    /// another row still gets that row's own tag ([`Self::tag`]).
    #[must_use]
    pub fn for_row(
        html: SanitizedHtml,
        integrity: Arc<ContentIntegrity>,
        entity: ContentEntity,
        id: i64,
    ) -> Self {
        let mut stored = Self::new(html, integrity);
        let tag = stored.integrity.tag(entity, id, stored.html());
        stored.prepared = Some(PreparedTag { entity, id, tag });
        stored
    }

    /// The body as it is stored.
    #[must_use]
    pub fn html(&self) -> &str {
        self.html.as_str()
    }

    /// The body's plain-text copy, as `content_text` stores it.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The integrity tag of this body in row `id` of `entity`: under the
    /// ring's current key and the current `POLICY_VERSION`, the policy that
    /// the same save stores (editor.md §8.1).
    ///
    /// - `entity`: the table the body is written to.
    /// - `id`: the id of the row that the save writes it to.
    ///
    /// The tag that [`Self::for_row`] made is the answer for its own row;
    /// any other row's tag is made here. Both come from the same ring and
    /// the same bytes, so the answer is the same either way: what was made
    /// ahead only saves the work.
    #[must_use]
    pub fn tag(&self, entity: ContentEntity, id: i64) -> String {
        match &self.prepared {
            Some(prepared) if prepared.entity == entity && prepared.id == id => {
                prepared.tag.clone()
            }
            _ => self.integrity.tag(entity, id, self.html()),
        }
    }

    /// `columns` with the body set on it, for the `UPDATE` of post `id`:
    /// `content`, `content_text`, `content_policy` (the current
    /// `POLICY_VERSION`) and `content_mac`, the integrity tag of the body in
    /// that row ([`Self::tag`]).
    ///
    /// - `id`: the post that the statement writes, and no other: the tag
    ///   binds the id, so it verifies in that row alone.
    /// - `columns`: the other columns that the same statement writes.
    #[must_use]
    pub fn post_columns(&self, id: i64, columns: posts::ActiveModel) -> posts::ActiveModel {
        posts::ActiveModel {
            content: ActiveValue::Set(Some(self.html().to_owned())),
            content_text: ActiveValue::Set(self.text.clone()),
            content_policy: ActiveValue::Set(Some(POLICY_VERSION.to_owned())),
            content_mac: ActiveValue::Set(Some(self.tag(ContentEntity::Posts, id))),
            ..columns
        }
    }

    /// `columns` with the body set on it, for the `UPDATE` of page `id`:
    /// `content`, `content_policy` (the current `POLICY_VERSION`) and
    /// `content_mac`, the integrity tag of the body in that row
    /// ([`Self::tag`]). A page has no search text: ADR 0020 §2 keeps one
    /// for the posts alone (`posts.content_text`).
    ///
    /// - `id`: the page that the statement writes, and no other: the tag
    ///   binds the id, so it verifies in that row alone.
    /// - `columns`: the other columns that the same statement writes.
    #[must_use]
    pub fn page_columns(&self, id: i64, columns: pages::ActiveModel) -> pages::ActiveModel {
        pages::ActiveModel {
            content: ActiveValue::Set(self.html().to_owned()),
            content_policy: ActiveValue::Set(Some(POLICY_VERSION.to_owned())),
            content_mac: ActiveValue::Set(Some(self.tag(ContentEntity::Pages, id))),
            ..columns
        }
    }
}

/// What an admin write's body comes to, once the sanitiser ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminContent {
    /// The body may be stored.
    Accepted(AcceptedContent),
    /// The body is refused with these findings, at least one and at most
    /// `crate::domain::rich_text::validate::MAX_FINDINGS`, in the order of
    /// `validate_content`.
    Refused(Vec<ContentError>),
}

/// A body that an admin write may store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedContent {
    /// The body to store.
    pub stored: StoredContent,
    /// What the sanitiser removed or rewrote.
    pub report: RemovalReport,
    /// Whether the stored bytes differ from the submitted ones: the drift
    /// canary (ADR 0013 §5).
    pub changed: bool,
}

/// The `rule` value of a drift canary whose change no rule of the removal
/// report recorded, such as the serializer's own spelling of a void tag
/// (`<br/>` stored as `<br>`).
pub const UNRECORDED_RULE: &str = "unrecorded";

/// One label: its name and its value.
type RuleLabel = [(&'static str, &'static str); 1];

/// The drift canary's metric, `backend3_rich_text_normalized_total{rule}`
/// (ADR 0013 §5: "backend3 counts the event per rule in a metric"; editor.md
/// §7.7). A new family that only backend3 has, so it takes the prefix
/// `backend3_` (`AGENTS.md`, "Metrics"; research: DECISIONS R43 (D195)).
///
/// Each admin write whose body the sanitiser changed counts once under every
/// rule that removed something from it (`rule` is a name of
/// [`RemovalRule::as_str`]), or once under [`UNRECORDED_RULE`] when no rule
/// recorded the change. So the values count writes, not removals, and a
/// write that several rules changed counts under each of them. The labels
/// are the 19 rules and [`UNRECORDED_RULE`], a set the code bounds, and
/// every series exists from the start, so an alert on any increase needs no
/// first canary. It counts when the sanitiser accepts the body, as the
/// canary's log line does, also when the save then fails on something else.
///
/// `App::after_context` registers it and hands it to [`ContentSanitising`];
/// clones share the same series. The default handle is registered nowhere,
/// for tests that do not read it.
#[derive(Debug, Clone, Default)]
pub struct CanaryMetrics {
    /// `backend3_rich_text_normalized_total{rule}`.
    normalized: Family<RuleLabel, Counter>,
}

impl CanaryMetrics {
    /// Registers the canary's family on `registry`, with a series for every
    /// rule and for [`UNRECORDED_RULE`], and returns its handle.
    ///
    /// - `registry`: the application's registry, still being built in
    ///   `App::after_context`.
    #[must_use]
    pub fn register(registry: &mut Registry) -> Self {
        let metrics = Self::default();
        for rule in RemovalRule::ALL {
            let _ = metrics.normalized.get_or_create(&[("rule", rule.as_str())]);
        }
        let _ = metrics
            .normalized
            .get_or_create(&[("rule", UNRECORDED_RULE)]);
        registry.register(
            "backend3_rich_text_normalized",
            "Admin writes whose rich-text body the sanitiser changed (the drift canary), once \
             for each removal rule that changed it, or as unrecorded for a change that no rule \
             recorded",
            metrics.normalized.clone(),
        );
        metrics
    }

    /// Counts one drift canary.
    ///
    /// - `report`: what the sanitiser removed from the body that it changed.
    pub fn count(&self, report: &RemovalReport) {
        let rules = report.per_rule();
        if rules.is_empty() {
            self.normalized
                .get_or_create(&[("rule", UNRECORDED_RULE)])
                .inc();
        }
        for rule in rules.into_keys() {
            self.normalized
                .get_or_create(&[("rule", rule.as_str())])
                .inc();
        }
    }
}

/// The sanitiser of this process, the permits under which it cleans admin
/// writes, the drift canary's metric and the key ring of the integrity tag.
///
/// `App::after_context` builds one per process from `settings.rich_text`
/// and `settings.content_integrity` and puts it into the shared store; the
/// controllers take it from there (`controllers::admin::content_sanitising`)
/// and pass it down. Clones share the sanitiser, the permits, the metric and
/// the ring.
#[derive(Debug, Clone)]
pub struct ContentSanitising {
    /// The sanitiser, built once at boot (editor.md §7.2).
    sanitizer: Arc<Sanitizer>,
    /// The permits; one is taken for each running sanitiser.
    free: Arc<Semaphore>,
    /// How many there are in all.
    permits: NonZeroUsize,
    /// How long a write, or a read that sanitises a body again, waits for
    /// one.
    wait: Duration,
    /// Where the drift canary is counted.
    canary: CanaryMetrics,
    /// The key ring that tags every stored body and verifies it on the way
    /// out (editor.md §8.1, §8.2).
    integrity: Arc<ContentIntegrity>,
}

/// What [`ContentSanitising::renormalise`] made of a stored body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renormalised {
    /// The body as the normaliser and the sanitiser leave it. Boxed: the
    /// result holds the body, its search text and the normaliser's report,
    /// some 250 bytes, and a refusal only a reason and a message (clippy's
    /// `large_enum_variant`).
    Settled(Box<RenormalisedBody>),
    /// The normaliser or the sanitiser refused the body; it keeps its bytes
    /// and its tag.
    Refused(Refusal),
}

/// A stored body brought to the fixed point: [`Renormalised::Settled`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenormalisedBody {
    /// `S(normalise(body))`, with its tag for the row that it was read from:
    /// when its bytes are the stored ones, only that tag is new.
    pub stored: StoredContent,
    /// What the normaliser changed and observed.
    pub report: NormaliseReport,
    /// The unified diff of the stored bytes and the result, when they
    /// differ; `None` when the body is at the fixed point.
    pub diff: Option<String>,
    /// The files that the body names and that the caller writes before it
    /// stores the body: the inline images of a legacy body
    /// ([`ContentSanitising::renormalise_legacy`]). None for a body that
    /// backend3 stored.
    pub inline_images: Vec<InlineImage>,
}

/// The stored body of the record that a copy is made from, with what its
/// tag binds: the columns of the source's row that
/// `crate::domain::rich_text::integrity::verify` reads, owned, so that
/// [`ContentSanitising::copy_body`] can hand them to a blocking thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceBody {
    /// The table of the source, and of the copy.
    pub entity: ContentEntity,
    /// The source's id.
    pub id: i64,
    /// The source's `content`. A page always has a body, the empty one at
    /// least (ADR 0018 §2.1), and only pages are copied.
    pub content: String,
    /// The source's `content_policy`; `None` for NULL.
    pub policy: Option<String>,
    /// The source's `content_mac`; `None` for NULL.
    pub mac: Option<String>,
}

impl SourceBody {
    /// The body with what its tag binds, for `integrity::verify`.
    #[must_use]
    pub fn stored_body(&self) -> StoredBody<'_> {
        StoredBody {
            entity: self.entity,
            id: self.id,
            content: Some(&self.content),
            policy: self.policy.as_deref(),
            mac: self.mac.as_deref(),
        }
    }
}

/// What [`ContentSanitising::copy_body`] made of the stored body of the
/// record that a copy is made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopiedContent {
    /// The body that every read of the source serves, tagged for the copy's
    /// row: its stored bytes when they verify, `S(body)` otherwise
    /// (editor.md §8.2).
    Copied(StoredContent),
    /// The sanitiser refused the body, which every read of the source serves
    /// empty: the copy is not made (the finding, for the `422` on
    /// `content`).
    Refused(ContentError),
}

/// No permit became free in time, so the body was not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "the server is sanitising as many bodies as it may (settings.rich_text); try again in \
     {retry_after_secs} s"
)]
pub struct Busy {
    /// The seconds a client should wait before it tries again, for the
    /// `Retry-After` header.
    pub retry_after_secs: u64,
}

impl ContentSanitising {
    /// A sanitiser with a new set of permits, all of them free.
    ///
    /// - `sanitizer`: the sanitiser, built from the deployment's policy.
    /// - `permits`: how many bodies may be sanitised at once
    ///   (`crate::domain::rich_text::run_limits::RunPermits::count`).
    /// - `wait`: how long a write waits for a permit.
    /// - `canary`: where the drift canary is counted, the handle that
    ///   `App::after_context` registered ([`CanaryMetrics::register`]).
    /// - `integrity`: the key ring of `settings.content_integrity`, which
    ///   tags every body that the service accepts ([`StoredContent::new`]).
    #[must_use]
    pub fn new(
        sanitizer: Sanitizer,
        permits: NonZeroUsize,
        wait: Duration,
        canary: CanaryMetrics,
        integrity: ContentIntegrity,
    ) -> Self {
        Self {
            sanitizer: Arc::new(sanitizer),
            free: Arc::new(Semaphore::new(permits.get())),
            permits,
            wait,
            canary,
            integrity: Arc::new(integrity),
        }
    }

    /// The policy the sanitiser was built from.
    #[must_use]
    pub fn policy(&self) -> &SanitizePolicy {
        self.sanitizer.policy()
    }

    /// The deployment's key ring: what tags a body that the service stores
    /// ([`StoredContent::new`]) and what a reader checks a stored body
    /// against (`crate::domain::rich_text::integrity::verify`, editor.md
    /// §8.2, §8.3).
    #[must_use]
    pub fn integrity(&self) -> &Arc<ContentIntegrity> {
        &self.integrity
    }

    /// How many bodies may be sanitised at once.
    #[must_use]
    pub fn permits(&self) -> NonZeroUsize {
        self.permits
    }

    /// How long a write waits for a permit.
    #[must_use]
    pub fn wait(&self) -> Duration {
        self.wait
    }

    /// Runs `work` on a blocking thread under one of the permits, and
    /// returns its result, or [`Busy`] when no permit became free within the
    /// wait, in which case `work` never runs.
    ///
    /// - `work`: rich-text work that can keep a CPU busy, such as
    ///   [`Self::check_admin_write`]'s sanitiser run. It owns what it needs.
    ///
    /// The permit is moved into the blocking thread's closure, so it is
    /// released when `work` ends, also by a panic, and not when the caller's
    /// future is dropped: a client that disconnects cannot add runs beyond
    /// the permits. `spawn_blocking` is the runtime's own pool for blocking
    /// work, not the `tokio::spawn` that ADR 0016 keeps background work away
    /// from: the caller awaits it.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when `work` panicked. Its permit is free again.
    pub async fn run<T, F>(&self, work: F) -> ModelResult<Result<T, Busy>>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let acquire = Arc::clone(&self.free).acquire_owned();
        let Ok(permit) = timeout(self.wait, acquire).await else {
            return Ok(Err(Busy {
                retry_after_secs: retry_after_secs(self.wait),
            }));
        };
        // Only a closed semaphore fails, and nothing closes this one.
        let permit = permit.map_err(ModelError::wrap)?;
        let ran = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work()
        });
        ran.await.map(Ok).map_err(ModelError::wrap)
    }

    /// Makes the copy of a stored body that a read serves in its place, on a
    /// blocking thread under a permit ([`Self::run`]), as a write's body is
    /// sanitised: reads and writes share the permits, because both can keep
    /// a CPU busy for seconds (`crate::domain::rich_text::serve::make_copy`,
    /// editor.md §8.2, §12.4).
    ///
    /// - `kind`: `S(content)`, or `S(normalise(raw))` for an
    ///   `import_original` revision.
    /// - `body`: the stored body.
    ///
    /// The caller, `super::content_serve::ContentServing`, counts, logs and
    /// caches the copy; this only makes it.
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the run panicked. Its permit is free again.
    pub async fn make_copy(
        &self,
        kind: CopyKind,
        body: String,
    ) -> ModelResult<Result<MadeCopy, Busy>> {
        let sanitizer = Arc::clone(&self.sanitizer);
        self.run(move || make_copy(kind, &body, &sanitizer)).await
    }

    /// `S(normalise(body))` of a stored body for the `content_normalize`
    /// task (editor.md §8.3), on a blocking thread under a permit
    /// ([`Self::run`]), with what the task needs of it made on the same
    /// thread: the [`StoredContent`] of the result with its tag for the
    /// row, and, when the result differs from the stored bytes, the
    /// readable diff of the two for the run report
    /// (`crate::domain::content_normalize::diff`).
    ///
    /// - `entity`, `id`: the row that the body is stored in, whose tag the
    ///   result gets ([`StoredContent::for_row`]).
    /// - `body`: the stored body.
    ///
    /// The normaliser, the tag and the diff each cost a pass over the body
    /// or more, so none of them runs on the async executor's thread. A body
    /// with an inline `data:` image is refused
    /// (`crate::domain::content_normalize::renormalise`).
    ///
    /// # Errors
    ///
    /// [`ModelError::Any`] when the run panicked. Its permit is free again.
    pub async fn renormalise(
        &self,
        entity: ContentEntity,
        id: i64,
        body: String,
    ) -> ModelResult<Result<Renormalised, Busy>> {
        self.renormalise_with_images(entity, id, body, InlineImages::Refused)
            .await
    }

    /// [`Self::renormalise`] of a legacy body, for the import: its inline
    /// `data:` images become files in the row's folder of the uploads
    /// (data-migration.md §7.1, N4), planned in
    /// [`RenormalisedBody::inline_images`] for the import to write.
    ///
    /// - `entity`, `id`: the row that the import stores the body in, whose
    ///   id is the legacy row's.
    /// - `body`: the body as the legacy database holds it.
    ///
    /// # Errors
    ///
    /// As [`Self::renormalise`].
    pub async fn renormalise_legacy(
        &self,
        entity: ContentEntity,
        id: i64,
        body: String,
    ) -> ModelResult<Result<Renormalised, Busy>> {
        let folder = InlineImageFolder::new(entity, id);
        self.renormalise_with_images(entity, id, body, InlineImages::PlannedIn(folder))
            .await
    }

    /// What [`Self::renormalise`] and [`Self::renormalise_legacy`] share.
    ///
    /// - `entity`, `id`, `body`: as for [`Self::renormalise`].
    /// - `images`: what happens to an inline `data:` image.
    async fn renormalise_with_images(
        &self,
        entity: ContentEntity,
        id: i64,
        body: String,
        images: InlineImages,
    ) -> ModelResult<Result<Renormalised, Busy>> {
        let sanitizer = Arc::clone(&self.sanitizer);
        let integrity = Arc::clone(&self.integrity);
        self.run(
            move || match renormalise_with_images(&body, &sanitizer, images) {
                Err(refusal) => Renormalised::Refused(refusal),
                Ok(settled) => {
                    let diff = (settled.html.as_str() != body).then(|| {
                        let (stored_label, normalised_label) = diff_labels(entity, id);
                        unified_diff(
                            &stored_label,
                            &normalised_label,
                            &body,
                            settled.html.as_str(),
                        )
                    });
                    Renormalised::Settled(Box::new(RenormalisedBody {
                        stored: StoredContent::for_row(settled.html, integrity, entity, id),
                        report: settled.report,
                        diff,
                        inline_images: settled.inline_images,
                    }))
                }
            },
        )
        .await
    }

    /// The empty body as the service stores it in row `id` of `entity`: a
    /// new page's body (ADR 0018 §2.1), with its policy and its tag for that
    /// row, so that the page's first read serves it verbatim (editor.md
    /// §8.2) and `content_normalize` has nothing to re-tag (§8.3).
    ///
    /// - `entity`: the table of the new row (`pages`).
    /// - `id`: the new row's id, which the create reserved before its
    ///   insert (`super::pages::Model::create`).
    ///
    /// No sanitiser runs, so no permit is taken and a create is never
    /// [`Busy`]: the empty body is the sanitiser's output for the empty
    /// input ([`SanitizedHtml::empty`]), and its tag is one HMAC pass over
    /// no bytes, which the caller's thread makes.
    #[must_use]
    pub fn empty_body(&self, entity: ContentEntity, id: i64) -> StoredContent {
        StoredContent::for_row(
            SanitizedHtml::empty(),
            Arc::clone(&self.integrity),
            entity,
            id,
        )
    }

    /// The body of a copy of a record (Clone of a page, ADR 0018 §2.4): what
    /// every read of the source serves (editor.md §8.2), tagged for the
    /// copy's row ([`StoredContent::for_row`]).
    ///
    /// - `source`: the source's stored body, with its policy, its tag and
    ///   its table and id, which the log lines name, so that an operator
    ///   finds a body that was refused.
    /// - `id`: the copy's id, reserved before its insert so that the tag can
    ///   be made here (`super::pages::Model::prepare_copy`).
    ///
    /// Two cases, as a read has them:
    ///
    /// - **The source's tag verifies** under the current policy
    ///   (`crate::domain::rich_text::serve::verified_html`): the stored
    ///   bytes are the sanitiser's output already, and are copied as they
    ///   are. The sanitiser does not run again, so no permit is taken and the
    ///   copy is never [`Busy`] nor refused: a second run could refuse a body
    ///   that this service stored, because the sanitiser bounds its input by
    ///   `max_input_bytes` and only its output by the larger
    ///   `max_output_bytes`. The check of the tag and the copy's own tag,
    ///   two HMAC passes, run on a blocking thread ([`blocking`]): at about
    ///   70 ms each for a body at the 8 MiB output cap (on a CPU without SHA
    ///   instructions, [`StoredContent::for_row`]) they would hold up the
    ///   async executor, but they are too short to need a permit, which
    ///   bounds the runs of the sanitiser, that take seconds.
    /// - **Any other body** (one that came in another way than this service,
    ///   or one of an older policy or key): `S(body)`, on a blocking thread
    ///   under a permit ([`Self::run`]), with its tag made on the same
    ///   thread. The checks of an admin write ([`Self::check_admin_write`]),
    ///   such as an image's alt text, are not asked: the body is the
    ///   source's, which a copy does not change, and an imported body may
    ///   lack what a new one must have (editor.md §7.6). A body that the
    ///   sanitiser refuses, which every read of the source serves empty, is
    ///   logged as an error, never with the body, as a read logs it.
    ///
    /// The drift canary is not counted in either case, because no client
    /// sent the body.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with the `SanitizeError` when the sanitiser
    ///   broke one of its own invariants, a bug;
    /// - [`ModelError::Any`] when a blocking thread panicked. A run's permit
    ///   is free again.
    pub async fn copy_body(
        &self,
        source: SourceBody,
        id: i64,
    ) -> ModelResult<Result<CopiedContent, Busy>> {
        let integrity = Arc::clone(&self.integrity);
        let entity = source.entity;
        let checked = blocking(move || {
            // A `let` of its own: the borrow of `source` ends here, before
            // the arm that hands it back.
            let verified = verified_html(&source.stored_body(), &integrity);
            match verified {
                Some(html) => Ok(StoredContent::for_row(html, integrity, entity, id)),
                None => Err(source),
            }
        })
        .await?;
        let SourceBody {
            id: source_id,
            content: body,
            ..
        } = match checked {
            Ok(stored) => return Ok(Ok(CopiedContent::Copied(stored))),
            Err(source) => source,
        };
        let sanitizer = Arc::clone(&self.sanitizer);
        let integrity = Arc::clone(&self.integrity);
        let ran = self
            .run(move || match sanitizer.sanitize(&body) {
                Ok(output) => Ok(CopiedContent::Copied(StoredContent::for_row(
                    output.html,
                    integrity,
                    entity,
                    id,
                ))),
                Err(error) => refusal(&error).map(CopiedContent::Refused).ok_or(error),
            })
            .await?;
        let outcome = match ran {
            Ok(outcome) => outcome,
            Err(busy) => return Ok(Err(busy)),
        };
        let entity = entity.as_str();
        match &outcome {
            Ok(CopiedContent::Copied(_)) => {}
            Ok(CopiedContent::Refused(finding)) => tracing::error!(
                entity,
                source_id,
                copy_id = id,
                code = finding.code(),
                "the sanitiser refused the stored body of a copy's source; the copy is refused"
            ),
            Err(error) => tracing::error!(
                entity,
                source_id,
                copy_id = id,
                error = %error,
                "the sanitiser broke one of its invariants on a copy's body; the copy is refused"
            ),
        }
        outcome.map(Ok).map_err(ModelError::wrap)
    }

    /// Sanitises and checks the body of an admin write, on a blocking
    /// thread under a permit ([`Self::run`]), and says whether it may be
    /// stored.
    ///
    /// - `entity`: the table of the record that the body is written to,
    ///   which the log lines name (`posts`).
    /// - `id`: the record's id. An accepted body's integrity tag for that
    ///   row is made on the same thread ([`StoredContent::for_row`] says
    ///   why).
    /// - `body`: the body as the admin sent it.
    ///
    /// Counts the drift canary ([`CanaryMetrics`]) and logs it as a warning,
    /// and logs a refusal for a body that did not reach a fixed point, a
    /// defect and a style that broke the alphabet guard as errors (the
    /// module documentation says why); no log line holds the body.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with the `SanitizeError` when the sanitiser
    ///   broke one of its own invariants, a bug;
    /// - [`ModelError::Any`] when the run panicked. Its permit is free again.
    pub async fn check_admin_write(
        &self,
        entity: ContentEntity,
        id: i64,
        body: String,
    ) -> ModelResult<Result<AdminContent, Busy>> {
        let sanitizer = Arc::clone(&self.sanitizer);
        let integrity = Arc::clone(&self.integrity);
        let ran = self
            .run(move || {
                let checked =
                    check_admin_write(&body, sanitizer.sanitize(&body), sanitizer.policy());
                match checked {
                    AdminWrite::Accepted(accepted) => Ok(AdminContent::Accepted(AcceptedContent {
                        stored: StoredContent::for_row(accepted.html, integrity, entity, id),
                        report: accepted.report,
                        changed: accepted.changed,
                    })),
                    AdminWrite::Refused(findings) => Ok(AdminContent::Refused(findings)),
                    AdminWrite::Defect(error) => Err(error),
                }
            })
            .await?;
        let outcome = match ran {
            Ok(outcome) => outcome,
            Err(busy) => return Ok(Err(busy)),
        };
        let entity = entity.as_str();
        match &outcome {
            Ok(AdminContent::Accepted(accepted)) => self.record_accepted(entity, accepted),
            Ok(AdminContent::Refused(findings)) => log_refused(entity, findings),
            Err(error) => tracing::error!(
                entity,
                error = %error,
                "the sanitiser broke one of its invariants on an admin write; the write is refused"
            ),
        }
        outcome.map(Ok).map_err(ModelError::wrap)
    }

    /// Records what an accepted body says about the sanitiser: the drift
    /// canary, counted ([`CanaryMetrics::count`]) and logged as a warning,
    /// and a style that broke the alphabet guard, a bug of the style grammar
    /// (`RemovalRule::StyleOutsideAlphabet`), logged as an error.
    ///
    /// - `entity`: the table the body is written to.
    /// - `accepted`: the accepted body.
    fn record_accepted(&self, entity: &'static str, accepted: &AcceptedContent) {
        let outside_alphabet = accepted.report.count(RemovalRule::StyleOutsideAlphabet);
        if outside_alphabet > 0 {
            tracing::error!(
                entity,
                styles = outside_alphabet,
                "the style grammar wrote a style outside the alphabet guard; the styles were \
                 dropped"
            );
        }
        if accepted.changed {
            self.canary.count(&accepted.report);
            tracing::warn!(
                entity,
                rules = %rule_counts(&accepted.report),
                "the sanitiser changed an admin write's body (the drift canary)"
            );
        }
    }
}

/// Logs a refusal that means a bug rather than the client's mistake: a body
/// that did not reach a fixed point.
///
/// - `entity`: the table the body was to be written to.
/// - `findings`: the refusal's findings.
fn log_refused(entity: &'static str, findings: &[ContentError]) {
    for finding in findings {
        if let ContentError::ContentNotNormalisable { passes } = finding {
            tracing::error!(
                entity,
                passes,
                "an admin write's body did not reach a fixed point; the parser and the \
                 serializer disagree"
            );
        }
    }
}

/// Runs `work` on tokio's blocking pool, without a permit, and awaits it:
/// for work over a body that is too long for the async executor's thread
/// and too short to wait for one of the sanitiser's permits, such as the
/// HMAC passes of [`ContentSanitising::copy_body`] over a verified body.
///
/// - `work`: the work. It owns what it needs.
///
/// `spawn_blocking` is the runtime's own pool for blocking work, not the
/// `tokio::spawn` that ADR 0016 keeps background work away from: the caller
/// awaits it, as [`ContentSanitising::run`] does.
///
/// # Errors
///
/// [`ModelError::Any`] when `work` panicked.
async fn blocking<T, F>(work: F) -> ModelResult<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(ModelError::wrap)
}

/// How [`rebuild_post_search_text`] reads the posts: by id, in batches that
/// hold at most `rows` posts and, from the second post of a batch on, at
/// most `bytes` of stored body and search text.
///
/// The rebuild holds a whole batch in memory, and one stored body may be
/// several MiB (`settings.rich_text.max_output_bytes`, editor.md §7.2), so
/// a row limit alone would let a batch of large bodies take hundreds of MiB
/// in the pod beside the server. A post larger than `bytes` is read alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchTextBatches {
    /// The most posts that one batch reads.
    pub rows: NonZeroU64,
    /// The most bytes of `content` and `content_text` that one batch reads
    /// (`posts_within_bytes`); its first post is read whatever its size.
    pub bytes: u64,
}

impl SearchTextBatches {
    /// The `rebuild_search_text` task's batches: 100 posts and 16 MiB. A
    /// batch of the usual bodies, a few KiB each, is 100 posts; one of the
    /// largest that the write service stores is a single post.
    pub const TASK: Self = Self {
        rows: NonZeroU64::new(100).expect("positive"),
        bytes: 16 * 1024 * 1024,
    };
}

/// What [`rebuild_post_search_text`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchTextRebuild {
    /// The batches it read (`SearchTextBatches`).
    pub batches: u64,
    /// The posts it read, those in the trash included.
    pub posts: u64,
    /// The posts whose `content_text` it rewrote.
    pub rewritten: u64,
    /// The posts whose body a write changed between the read and the
    /// rewrite: that write stored their search text itself, so they were
    /// left as it left them.
    pub skipped: u64,
}

/// What [`refresh_post_search_text`] did with one post.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchTextStep {
    /// The search text that was read is already the body's.
    InStep,
    /// The search text was rewritten.
    Rewritten,
    /// The post's body is no longer the one that was read, or the post is
    /// gone: nothing was written.
    Skipped,
}

/// Brings the search text of post `id` in step with the body that was read
/// with it: [`rebuild_post_search_text`]'s step for one post.
///
/// - `db`: the application's pool; the rewrite is a statement of its own.
/// - `id`: the post.
/// - `read_body`: its `content` as it was read, `None` for NULL.
/// - `read_text`: its `content_text` as it was read with that body.
///
/// When `read_text` is already [`html_to_search_text`] of the body (the
/// empty text for no body, the column's default), it writes nothing.
/// Otherwise it sets only `content_text`, and only while the row still holds
/// `read_body`, compared in the `UPDATE` itself (`IS NULL` for no body): a
/// save that changed the body after the read stored the search text of its
/// own body, which this never undoes. `updated_at` and `updated_by` stay,
/// and no revision or activity entry is written, because the search text is
/// derived from the body that the last revision already holds.
///
/// # Errors
///
/// [`ModelError::DbErr`] when the `UPDATE` fails.
pub async fn refresh_post_search_text(
    db: &DatabaseConnection,
    id: i64,
    read_body: Option<&str>,
    read_text: &str,
) -> ModelResult<SearchTextStep> {
    let text = html_to_search_text(read_body.unwrap_or_default());
    if text == read_text {
        return Ok(SearchTextStep::InStep);
    }
    let unchanged = match read_body {
        Some(body) => posts::Column::Content.eq(body),
        None => posts::Column::Content.is_null(),
    };
    let rewritten = posts::Entity::update_many()
        .col_expr(posts::Column::ContentText, Expr::value(text))
        .filter(posts::Column::Id.eq(id))
        .filter(unchanged)
        .exec(db)
        .await?;
    Ok(if rewritten.rows_affected == 0 {
        SearchTextStep::Skipped
    } else {
        SearchTextStep::Rewritten
    })
}

/// Recomputes `content_text` of every post, live or in the trash, from its
/// stored body with [`html_to_search_text`] (ADR 0020 §2: "an idempotent task
/// recomputes every row, to be run whenever the function changes"), and
/// rewrites the rows whose copy differs. The `rebuild_search_text` task runs
/// it under its task lock.
///
/// - `db`: the application's pool; each rewrite is a statement of its own.
/// - `batches`: how many posts, and how many of their bytes, one read takes
///   ([`SearchTextBatches::TASK`] for the task).
///
/// Each batch reads the sizes of the next posts first, then the bodies and
/// texts of as many as `batches` allows. `octet_length` gives a value's
/// stored size from its header, without reading a value that PostgreSQL
/// keeps out of line, so the first read stays small whatever the bodies
/// hold. Each post then goes through [`refresh_post_search_text`], which
/// never undoes a save that came meanwhile. A second run rewrites nothing.
///
/// # Errors
///
/// [`ModelError::DbErr`] when a query fails; the rows rewritten before it
/// stay rewritten, which a second run completes.
pub async fn rebuild_post_search_text(
    db: &DatabaseConnection,
    batches: SearchTextBatches,
) -> ModelResult<SearchTextRebuild> {
    let mut done = SearchTextRebuild::default();
    let mut after = i64::MIN;
    loop {
        // Both columns count: the text can be as long as the body.
        let sizes: Vec<(i64, i64)> = posts::Entity::find()
            .select_only()
            .column(posts::Column::Id)
            .column_as(
                Expr::cust(
                    "(COALESCE(octet_length(content), 0) + octet_length(content_text))::bigint",
                ),
                "bytes",
            )
            .filter(posts::Column::Id.gt(after))
            .order_by_asc(posts::Column::Id)
            .limit(batches.rows.get())
            .into_tuple()
            .all(db)
            .await?;
        let bytes: Vec<u64> = sizes
            .iter()
            .map(|&(_, size)| u64::try_from(size).unwrap_or_default())
            .collect();
        let taken = posts_within_bytes(&bytes, batches.bytes);
        let Some(&(last, _)) = taken.checked_sub(1).and_then(|index| sizes.get(index)) else {
            return Ok(done);
        };
        // The posts up to the last one that fits; a post purged since the
        // first read is no longer there, and ids only grow, so no other
        // comes in between.
        let batch: Vec<(i64, Option<String>, String)> = posts::Entity::find()
            .select_only()
            .columns([
                posts::Column::Id,
                posts::Column::Content,
                posts::Column::ContentText,
            ])
            .filter(posts::Column::Id.gt(after))
            .filter(posts::Column::Id.lte(last))
            .order_by_asc(posts::Column::Id)
            .into_tuple()
            .all(db)
            .await?;
        after = last;
        done.batches += 1;
        for (id, content, stored_text) in batch {
            done.posts += 1;
            match refresh_post_search_text(db, id, content.as_deref(), &stored_text).await? {
                SearchTextStep::InStep => {}
                SearchTextStep::Rewritten => done.rewritten += 1,
                SearchTextStep::Skipped => done.skipped += 1,
            }
        }
    }
}

/// The removal counts per rule of `report` as one log value, such as
/// `attribute_not_allowed=2 comment_removed=1`, or `none` for an empty
/// report (a rewrite that the report does not record).
///
/// - `report`: what the sanitiser removed.
fn rule_counts(report: &RemovalReport) -> String {
    let counts: Vec<String> = report
        .per_rule()
        .into_iter()
        .map(|(rule, count)| format!("{}={count}", rule.as_str()))
        .collect();
    if counts.is_empty() {
        "none".to_owned()
    } else {
        counts.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, Sender};

    use prometheus_client::encoding::text::encode;
    use tokio::sync::oneshot;

    use super::*;
    use crate::domain::rich_text::integrity::{MacKey, StoredBody, Verdict, verify};

    /// Ends a test that would hang; no passing test waits this long.
    const HANG: Duration = Duration::from_secs(60);

    /// A sanitiser of content-v1 with `permits` permits, for which a write
    /// waits `wait`, counting its canaries nowhere.
    fn sanitising(permits: usize, wait: Duration) -> ContentSanitising {
        counted(permits, wait, CanaryMetrics::default())
    }

    /// [`sanitising`], counting its canaries in `canary`.
    fn counted(permits: usize, wait: Duration, canary: CanaryMetrics) -> ContentSanitising {
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
        ContentSanitising::new(
            sanitizer,
            NonZeroUsize::new(permits).expect("positive"),
            wait,
            canary,
            ring(),
        )
    }

    /// A ring of one key of 32 bytes: a fixed input of these tests alone.
    fn ring() -> ContentIntegrity {
        ContentIntegrity::new(vec![MacKey::new(vec![0x5c; 32]).expect("32 bytes")])
            .expect("one key")
    }

    /// Whether `tag` verifies for `body` in post `id` under [`ring`].
    fn verifies(tag: &str, body: &str, id: i64) -> bool {
        let row = StoredBody {
            entity: ContentEntity::Posts,
            id,
            content: Some(body),
            policy: Some(POLICY_VERSION),
            mac: Some(tag),
        };
        verify(&row, &ring()) == Verdict::Current
    }

    /// Work for [`ContentSanitising::run`] that takes until the test releases
    /// it: the work, the signal that it has started, and the sender that
    /// ends it. The work returns whether the test released it.
    fn held_work() -> (
        impl FnOnce() -> bool + Send + 'static,
        oneshot::Receiver<()>,
        Sender<()>,
    ) {
        let (started, has_started) = oneshot::channel();
        let (release, released) = mpsc::channel();
        let work = move || {
            // A test that has failed may have dropped the receiver.
            let _ = started.send(());
            released.recv_timeout(HANG).is_ok()
        };
        (work, has_started, release)
    }

    /// The canary's series of `registry` that are not zero, as `rule=value`,
    /// sorted.
    fn canaries(registry: &Registry) -> Vec<String> {
        let mut text = String::new();
        encode(&mut text, registry).expect("encodes");
        let mut counted: Vec<String> = text
            .lines()
            .filter_map(|line| line.strip_prefix("backend3_rich_text_normalized_total{rule=\""))
            .filter_map(|rest| rest.split_once("\"} "))
            .filter(|(_, value)| *value != "0")
            .map(|(rule, value)| format!("{rule}={value}"))
            .collect();
        counted.sort();
        counted
    }

    #[test]
    fn the_stored_content_is_the_sanitiser_s_output_with_its_search_text() {
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
        let output = sanitizer
            .sanitize("<p>Árvíztűrő <strong>tükörfúrógép</strong></p>")
            .expect("a small body");
        let stored = StoredContent::new(output.html.clone(), Arc::new(ring()));
        assert_eq!(stored.html(), output.html.as_str());
        assert_eq!(stored.text(), html_to_search_text(output.html.as_str()));
        let columns = stored.post_columns(
            41,
            posts::ActiveModel {
                title: ActiveValue::Set("Cím".to_owned()),
                ..Default::default()
            },
        );
        assert_eq!(
            columns.content,
            ActiveValue::Set(Some(stored.html().to_owned()))
        );
        assert_eq!(
            columns.content_text,
            ActiveValue::Set(stored.text().to_owned())
        );
        assert_eq!(
            columns.content_policy,
            ActiveValue::Set(Some("content-v3".to_owned()))
        );
        // The tag of this body in post 41, under the ring's current key; it
        // verifies there and in no other post.
        let ActiveValue::Set(Some(tag)) = &columns.content_mac else {
            panic!("{:?}", columns.content_mac);
        };
        assert_eq!(tag, &stored.tag(ContentEntity::Posts, 41));
        assert!(verifies(tag, stored.html(), 41));
        assert!(!verifies(tag, stored.html(), 42));
        assert_ne!(tag, &stored.tag(ContentEntity::Pages, 41));
        // The other columns of the statement stay.
        assert_eq!(columns.title, ActiveValue::Set("Cím".to_owned()));
        assert_eq!(columns.id, ActiveValue::NotSet);
    }

    #[tokio::test]
    async fn an_accepted_body_carries_the_service_s_ring_and_its_row_s_tag() {
        let sanitising = sanitising(1, HANG);
        assert_eq!(sanitising.integrity().as_ref(), &ring());
        let accepted = sanitising
            .check_admin_write(ContentEntity::Posts, 7, "<p>Szöveg</p>".to_owned())
            .await
            .expect("no defect")
            .expect("a permit");
        let AdminContent::Accepted(accepted) = accepted else {
            panic!("{accepted:?}");
        };
        // The tag of post 7, the row that the write named, was made on the
        // sanitiser's thread, and it verifies there.
        let made = ring().tag(ContentEntity::Posts, 7, "<p>Szöveg</p>");
        assert_eq!(
            accepted.stored.prepared,
            Some(PreparedTag {
                entity: ContentEntity::Posts,
                id: 7,
                tag: made.clone(),
            })
        );
        let tag = accepted.stored.tag(ContentEntity::Posts, 7);
        assert_eq!(tag, made);
        assert!(verifies(&tag, "<p>Szöveg</p>", 7));
    }

    #[test]
    fn a_tag_made_ahead_is_the_one_a_save_would_make() {
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
        let html = sanitizer
            .sanitize("<p>Előre</p>")
            .expect("a small body")
            .html;
        let ring = Arc::new(ring());
        let ahead =
            StoredContent::for_row(html.clone(), Arc::clone(&ring), ContentEntity::Posts, 5);
        let later = StoredContent::new(html, ring);
        assert_eq!(later.prepared, None);
        assert_eq!((ahead.html(), ahead.text()), (later.html(), later.text()));
        // Its own row, another post and a page with its id: the same tag
        // as one made when the save writes, so a save into any row gets
        // that row's tag.
        for (entity, id) in [
            (ContentEntity::Posts, 5),
            (ContentEntity::Posts, 6),
            (ContentEntity::Pages, 5),
        ] {
            assert_eq!(
                ahead.tag(entity, id),
                later.tag(entity, id),
                "{entity:?} {id}"
            );
        }
        let columns = |stored: &StoredContent, id| {
            stored
                .post_columns(id, posts::ActiveModel::default())
                .content_mac
        };
        assert_eq!(columns(&ahead, 5), columns(&later, 5));
        assert_eq!(columns(&ahead, 6), columns(&later, 6));
        assert!(verifies(
            &ahead.tag(ContentEntity::Posts, 6),
            ahead.html(),
            6
        ));
    }

    #[test]
    fn the_rule_counts_name_each_rule_once() {
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
        let report = sanitizer
            .sanitize(r#"<p class="a" id="b">x<!-- c --></p>"#)
            .expect("a small body")
            .report;
        assert_eq!(
            rule_counts(&report),
            "comment_removed=1 attribute_not_allowed=2"
        );
        assert_eq!(rule_counts(&RemovalReport::default()), "none");
    }

    #[tokio::test]
    async fn an_admin_write_is_accepted_refused_or_a_defect() {
        let sanitising = sanitising(1, HANG);
        let accepted = sanitising
            .check_admin_write(
                ContentEntity::Posts,
                1,
                r#"<p onclick="x">Szöveg</p>"#.to_owned(),
            )
            .await
            .expect("no defect")
            .expect("a permit");
        let AdminContent::Accepted(accepted) = accepted else {
            panic!("{accepted:?}");
        };
        assert_eq!(accepted.stored.html(), "<p>Szöveg</p>");
        assert_eq!(accepted.stored.text(), "Szöveg");
        assert!(accepted.changed);
        assert_eq!(accepted.report.count(RemovalRule::AttributeNotAllowed), 1);

        let refused = sanitising
            .check_admin_write(
                ContentEntity::Posts,
                1,
                "<p><img src=\"/storage/uploads/a.jpg\"></p>".to_owned(),
            )
            .await
            .expect("no defect")
            .expect("a permit");
        assert_eq!(
            refused,
            AdminContent::Refused(vec![ContentError::ImageAltMissing {
                index: NonZeroUsize::new(1),
                src: Some("/storage/uploads/a.jpg".to_owned()),
            }])
        );
    }

    #[tokio::test]
    async fn without_a_free_permit_the_body_is_never_read() {
        let sanitising = sanitising(1, Duration::from_millis(20));
        // Hold the only permit, as a running sanitiser would.
        let held = Arc::clone(&sanitising.free)
            .acquire_owned()
            .await
            .expect("a permit");
        let refused = sanitising
            .check_admin_write(ContentEntity::Posts, 1, "<p>x</p>".to_owned())
            .await
            .expect("no defect");
        assert_eq!(
            refused,
            Err(Busy {
                retry_after_secs: 1
            })
        );
        drop(held);
        let accepted = sanitising
            .check_admin_write(ContentEntity::Posts, 1, "<p>x</p>".to_owned())
            .await
            .expect("no defect");
        assert!(matches!(accepted, Ok(AdminContent::Accepted(_))));
    }

    /// Whether `tag` verifies for `body` in page `id` under [`ring`].
    fn verifies_for_page(tag: &str, body: &str, id: i64) -> bool {
        let row = StoredBody {
            entity: ContentEntity::Pages,
            id,
            content: Some(body),
            policy: Some(POLICY_VERSION),
            mac: Some(tag),
        };
        verify(&row, &ring()) == Verdict::Current
    }

    #[tokio::test]
    async fn the_empty_body_is_tagged_for_its_row_without_a_permit() {
        let sanitising = sanitising(1, Duration::from_millis(20));
        // Hold the only permit: the empty body needs none.
        let held = Arc::clone(&sanitising.free)
            .acquire_owned()
            .await
            .expect("a permit");
        let empty = sanitising.empty_body(ContentEntity::Pages, 7);
        assert_eq!((empty.html(), empty.text()), ("", ""));
        let tag = empty.tag(ContentEntity::Pages, 7);
        assert!(verifies_for_page(&tag, "", 7));
        assert!(!verifies_for_page(&tag, "", 8));
        // The tag that a write of the empty body stores in the same row.
        drop(held);
        let Ok(AdminContent::Accepted(written)) = sanitising
            .check_admin_write(ContentEntity::Pages, 7, String::new())
            .await
            .expect("no defect")
        else {
            panic!("the empty body is accepted");
        };
        assert_eq!(written.stored.tag(ContentEntity::Pages, 7), tag);
    }

    #[tokio::test]
    async fn a_verified_source_body_is_copied_as_stored_without_the_sanitiser() {
        let sanitising = sanitising(1, Duration::from_millis(20));
        // A body that the service stored in page 3, larger than the
        // sanitiser's input limit: every `&` that it was sent came out as
        // `&amp;`, five bytes.
        let limit = sanitising.policy().max_input_bytes;
        let sent = format!("<p>{}</p>", "&".repeat(limit / 5 + 1));
        let stored = StoredContent::new(
            sanitising
                .sanitizer
                .sanitize(&sent)
                .expect("within the input limit")
                .html,
            Arc::clone(sanitising.integrity()),
        );
        assert!(stored.html().len() > limit, "{}", stored.html().len());
        let source = |mac: Option<String>| SourceBody {
            entity: ContentEntity::Pages,
            id: 3,
            content: stored.html().to_owned(),
            policy: Some(POLICY_VERSION.to_owned()),
            mac,
        };
        let tagged = source(Some(stored.tag(ContentEntity::Pages, 3)));
        // Hold the only permit: the verified body needs none.
        let held = Arc::clone(&sanitising.free)
            .acquire_owned()
            .await
            .expect("a permit");
        let copied = sanitising.copy_body(tagged, 9).await.expect("no defect");
        let Ok(CopiedContent::Copied(copy)) = copied else {
            panic!("a verified body is copied: {copied:?}");
        };
        assert!(copy.html() == stored.html(), "byte for byte");
        let tag = copy.tag(ContentEntity::Pages, 9);
        assert!(verifies_for_page(&tag, copy.html(), 9));
        assert!(!verifies_for_page(&tag, copy.html(), 3));
        // The same bytes without their tag go through the sanitiser, which
        // waits for a permit, and then refuses them as too large an input.
        let untagged = sanitising
            .copy_body(source(None), 9)
            .await
            .expect("no defect");
        assert_eq!(
            untagged,
            Err(Busy {
                retry_after_secs: 1
            })
        );
        drop(held);
        let refused = sanitising
            .copy_body(source(None), 9)
            .await
            .expect("no defect");
        let Ok(CopiedContent::Refused(finding)) = refused else {
            panic!("an unverified body over the limit is refused: {refused:?}");
        };
        assert_eq!(finding.code(), "content_too_large");
        // A tag of another row, or of an older policy, does not verify.
        for (id, policy) in [(4, POLICY_VERSION), (3, "content-v1")] {
            let other = SourceBody {
                id,
                policy: Some(policy.to_owned()),
                ..source(Some(stored.tag(ContentEntity::Pages, 3)))
            };
            let outcome = sanitising.copy_body(other, 9).await.expect("no defect");
            assert!(
                matches!(&outcome, Ok(CopiedContent::Refused(_))),
                "{id} {policy}: {outcome:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_unverified_source_body_is_copied_as_the_sanitiser_writes_it() {
        let sanitising = sanitising(1, HANG);
        let copied = sanitising
            .copy_body(
                SourceBody {
                    entity: ContentEntity::Pages,
                    id: 3,
                    content: "<p>Menü<script>alert(1)</script></p>".to_owned(),
                    policy: None,
                    mac: None,
                },
                9,
            )
            .await
            .expect("no defect");
        let Ok(CopiedContent::Copied(copy)) = copied else {
            panic!("a clean body is copied: {copied:?}");
        };
        assert_eq!(copy.html(), "<p>Menü</p>");
        assert!(verifies_for_page(
            &copy.tag(ContentEntity::Pages, 9),
            copy.html(),
            9
        ));
    }

    #[tokio::test]
    async fn a_waiting_write_runs_once_the_permit_is_free() {
        // A run of the service on a blocking thread holds the only permit.
        // The runtime's one thread stays free meanwhile, so the test releases
        // the run while the write waits, and the write then gets the permit.
        let sanitising = sanitising(1, HANG);
        let (work, has_started, release) = held_work();
        let (released, outcome, ()) = tokio::join!(
            sanitising.run(work),
            async {
                has_started.await.expect("the blocking run started");
                sanitising
                    .check_admin_write(ContentEntity::Posts, 1, "<p>x</p>".to_owned())
                    .await
            },
            async {
                // Released only once the write waits: it is the run's
                // permit that it waits for, not a free one.
                tokio::time::sleep(Duration::from_millis(50)).await;
                release.send(()).expect("the blocking run waits");
            }
        );
        assert_eq!(
            released.expect("no panic"),
            Ok(true),
            "released by the test"
        );
        assert!(matches!(
            outcome.expect("no defect"),
            Ok(AdminContent::Accepted(_))
        ));
    }

    #[tokio::test]
    async fn a_run_holds_its_permit_until_its_work_ends() {
        // `check_admin_write` sanitises through `run`, so this is the bound on
        // how many sanitiser runs go at once: while a run of the service
        // works, a write finds no permit.
        let sanitising = sanitising(1, Duration::from_millis(20));
        let (work, has_started, release) = held_work();
        let (released, ()) = tokio::join!(sanitising.run(work), async {
            has_started.await.expect("the run started");
            for _ in 0..3 {
                let busy = sanitising
                    .check_admin_write(ContentEntity::Posts, 1, "<p>x</p>".to_owned())
                    .await
                    .expect("no defect");
                assert_eq!(
                    busy,
                    Err(Busy {
                        retry_after_secs: 1
                    })
                );
            }
            release.send(()).expect("the run still works");
        });
        assert_eq!(released.expect("no panic"), Ok(true));
        let accepted = sanitising
            .check_admin_write(ContentEntity::Posts, 1, "<p>x</p>".to_owned())
            .await
            .expect("no defect");
        assert!(matches!(accepted, Ok(AdminContent::Accepted(_))));
    }

    #[tokio::test]
    async fn a_run_keeps_its_permit_when_its_caller_is_dropped() {
        // A client that disconnects drops the request's future; the run goes
        // on and keeps the permit, so the client cannot start more runs than
        // there are permits by sending and dropping requests.
        let sanitising = sanitising(1, Duration::from_millis(20));
        let (work, has_started, release) = held_work();
        {
            let caller = sanitising.run(work);
            tokio::pin!(caller);
            tokio::select! {
                _ = &mut caller => panic!("the work ended before the release"),
                started = has_started => started.expect("the run started"),
            }
        }
        let busy = sanitising
            .check_admin_write(ContentEntity::Posts, 1, "<p>x</p>".to_owned())
            .await
            .expect("no defect");
        assert!(busy.is_err(), "{busy:?}");
        release.send(()).expect("the run still works");
        // The permit comes back when the work ends, a moment after the
        // release.
        let accepted = timeout(HANG, async {
            loop {
                let outcome = sanitising
                    .check_admin_write(ContentEntity::Posts, 1, "<p>x</p>".to_owned())
                    .await
                    .expect("no defect");
                if let Ok(outcome) = outcome {
                    break outcome;
                }
            }
        })
        .await
        .expect("the permit came back");
        assert!(matches!(accepted, AdminContent::Accepted(_)));
    }

    #[tokio::test]
    async fn a_run_that_panics_is_an_error_and_frees_its_permit() {
        let sanitising = sanitising(1, Duration::from_millis(500));
        let panicked = sanitising
            .run(|| -> u8 { panic!("a bug in the work") })
            .await;
        assert!(matches!(panicked, Err(ModelError::Any(_))), "{panicked:?}");
        let ran = sanitising.run(|| 7_u8).await.expect("no panic");
        assert_eq!(ran, Ok(7));
    }

    #[tokio::test]
    async fn the_canary_counts_each_changed_write_once_per_rule() {
        let mut registry = Registry::default();
        let sanitising = counted(1, HANG, CanaryMetrics::register(&mut registry));
        let mut text = String::new();
        encode(&mut text, &registry).expect("encodes");
        let series: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("backend3_rich_text_normalized_total{"))
            .collect();
        // Every rule and `unrecorded`, from the start, at zero.
        assert_eq!(series.len(), RemovalRule::ALL.len() + 1, "{text}");
        assert!(series.iter().all(|line| line.ends_with(" 0")), "{text}");
        for rule in RemovalRule::ALL
            .map(RemovalRule::as_str)
            .iter()
            .chain([&UNRECORDED_RULE])
        {
            let name = format!("backend3_rich_text_normalized_total{{rule=\"{rule}\"}} 0");
            assert!(series.contains(&name.as_str()), "{name}: {text}");
        }

        let write = |body: &str| {
            let body = body.to_owned();
            let sanitising = sanitising.clone();
            async move {
                sanitising
                    .check_admin_write(ContentEntity::Posts, 1, body)
                    .await
                    .expect("no defect")
                    .expect("a permit")
            }
        };
        // Two removals of one rule and one of another: once each.
        let AdminContent::Accepted(accepted) =
            write(r#"<p class="a" id="b">x<!-- c --></p>"#).await
        else {
            panic!("accepted");
        };
        assert!(accepted.changed);
        assert_eq!(
            canaries(&registry),
            ["attribute_not_allowed=1", "comment_removed=1"]
        );
        write(r#"<p onclick="x">y</p>"#).await;
        assert_eq!(
            canaries(&registry),
            ["attribute_not_allowed=2", "comment_removed=1"]
        );
        // A body that stays as it is, and a refused one, count nothing.
        let AdminContent::Accepted(kept) = write("<p>Szöveg</p>").await else {
            panic!("accepted");
        };
        assert!(!kept.changed);
        let refused = write(r#"<p><img src="/storage/uploads/a.jpg"></p>"#).await;
        assert!(matches!(refused, AdminContent::Refused(_)), "{refused:?}");
        assert_eq!(
            canaries(&registry),
            ["attribute_not_allowed=2", "comment_removed=1"]
        );
        // A change that no rule recorded.
        let AdminContent::Accepted(respelled) = write("<p>a<br/>b</p>").await else {
            panic!("accepted");
        };
        assert!(respelled.changed);
        assert!(respelled.report.per_rule().is_empty());
        assert_eq!(
            canaries(&registry),
            [
                "attribute_not_allowed=2",
                "comment_removed=1",
                "unrecorded=1"
            ]
        );
    }

    #[test]
    fn the_canary_counts_a_report_under_its_rules() {
        let mut registry = Registry::default();
        let canary = CanaryMetrics::register(&mut registry);
        canary.count(&RemovalReport::default());
        assert_eq!(canaries(&registry), ["unrecorded=1"]);
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
        let report = sanitizer
            .sanitize(r#"<p style="color: url(x)" class="a">x</p>"#)
            .expect("a small body")
            .report;
        canary.count(&report);
        let mut expected: Vec<String> = report
            .per_rule()
            .into_keys()
            .map(|rule| format!("{}=1", rule.as_str()))
            .chain(["unrecorded=1".to_owned()])
            .collect();
        expected.sort();
        assert_eq!(canaries(&registry), expected);
        assert!(expected.len() > 2, "{expected:?}");
    }

    #[test]
    fn a_removed_embed_has_its_own_rule_label() {
        // research: DECISIONS R69 (D326): an iframe whose address the
        // sanitiser refused goes whole, under its own rule, which has its
        // series from the start like every other.
        let mut registry = Registry::default();
        let canary = CanaryMetrics::register(&mut registry);
        let mut text = String::new();
        encode(&mut text, &registry).expect("encodes");
        assert!(
            text.lines().any(|line| line
                == "backend3_rich_text_normalized_total{rule=\"iframe_without_src_removed\"} 0"),
            "{text}"
        );
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
        let removed = sanitizer
            .sanitize(r#"<p><iframe src="https://evil.example/embed">x</iframe></p>"#)
            .expect("a small body");
        assert_eq!(removed.html.as_str(), "<p></p>");
        canary.count(&removed.report);
        assert_eq!(
            canaries(&registry),
            [
                "embed_src_rejected=1",
                "iframe_content_removed=1",
                "iframe_without_src_removed=1",
            ]
        );
    }

    #[test]
    fn the_permits_and_the_wait_are_as_built() {
        let sanitising = sanitising(3, Duration::from_secs(5));
        assert_eq!(sanitising.permits().get(), 3);
        assert_eq!(sanitising.wait(), Duration::from_secs(5));
        assert_eq!(sanitising.policy(), &SanitizePolicy::content_v1());
        assert_eq!(
            Busy {
                retry_after_secs: 5
            }
            .to_string(),
            "the server is sanitising as many bodies as it may (settings.rich_text); try again \
             in 5 s"
        );
    }

    #[test]
    fn a_page_s_columns_hold_the_body_and_its_tag_for_that_page() {
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
        let output = sanitizer.sanitize("<p>Oldal</p>").expect("a small body");
        let stored = StoredContent::new(output.html, Arc::new(ring()));
        let columns = stored.page_columns(
            9,
            pages::ActiveModel {
                title: ActiveValue::Set("Cím".to_owned()),
                ..Default::default()
            },
        );
        assert_eq!(columns.content, ActiveValue::Set("<p>Oldal</p>".to_owned()));
        assert_eq!(columns.title, ActiveValue::Set("Cím".to_owned()));
        assert_eq!(
            columns.content_policy,
            ActiveValue::Set(Some(POLICY_VERSION.to_owned()))
        );
        let ActiveValue::Set(Some(tag)) = columns.content_mac else {
            panic!("{:?}", columns.content_mac);
        };
        let page = |id| StoredBody {
            entity: ContentEntity::Pages,
            id,
            content: Some("<p>Oldal</p>"),
            policy: Some(POLICY_VERSION),
            mac: Some(tag.as_str()),
        };
        assert_eq!(verify(&page(9), &ring()), Verdict::Current);
        // The tag binds the page's id and the table: not post 9, not page 10.
        assert_ne!(verify(&page(10), &ring()), Verdict::Current);
        assert!(!verifies(&tag, "<p>Oldal</p>", 9));
    }

    #[tokio::test]
    async fn renormalise_gives_the_fixed_point_its_row_s_tag_and_the_diff() {
        let sanitising = sanitising(1, HANG);
        let changed = sanitising
            .renormalise(ContentEntity::Posts, 5, "<p><b>vastag</b></p>".to_owned())
            .await
            .expect("no panic")
            .expect("a permit");
        let Renormalised::Settled(changed) = changed else {
            panic!("{changed:?}");
        };
        let RenormalisedBody {
            stored,
            report,
            diff,
            inline_images,
        } = *changed;
        assert_eq!(inline_images, []);
        assert_eq!(stored.html(), "<p><strong>vastag</strong></p>");
        assert!(verifies(
            &stored.tag(ContentEntity::Posts, 5),
            stored.html(),
            5
        ));
        assert!(report.has_hits());
        let diff = diff.expect("the bytes changed");
        assert!(
            diff.starts_with("--- posts/5 stored\n+++ posts/5 normalised\n"),
            "{diff}"
        );
        assert!(diff.contains("\n-<b>vastag\n"), "{diff}");
        assert!(diff.contains("\n+<strong>vastag\n"), "{diff}");

        let fixed = sanitising
            .renormalise(ContentEntity::Pages, 2, "<p>Kész</p>".to_owned())
            .await
            .expect("no panic")
            .expect("a permit");
        let Renormalised::Settled(fixed) = fixed else {
            panic!("{fixed:?}");
        };
        let RenormalisedBody { stored, diff, .. } = *fixed;
        assert_eq!(stored.html(), "<p>Kész</p>");
        assert_eq!(diff, None);

        let deep = format!(
            "{}x{}",
            "<blockquote>".repeat(300),
            "</blockquote>".repeat(300)
        );
        let refused = sanitising
            .renormalise(ContentEntity::Posts, 6, deep)
            .await
            .expect("no panic")
            .expect("a permit");
        let Renormalised::Refused(refusal) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(
            refusal.reason,
            crate::domain::rich_text::serve::ReadRefusal::ContentTooDeep
        );
    }

    #[tokio::test]
    async fn only_a_legacy_body_gives_up_its_inline_images_as_files() {
        let sanitising = sanitising(1, HANG);
        // The header of a GIF of 2×1 px, which is all that N4 reads.
        let body =
            r#"<p><img src="data:image/gif;base64,R0lGODlhAgABAAAAAA==" alt="Kép"></p>"#.to_owned();
        let settled = sanitising
            .renormalise_legacy(ContentEntity::Posts, 91, body.clone())
            .await
            .expect("no panic")
            .expect("a permit");
        let Renormalised::Settled(settled) = settled else {
            panic!("{settled:?}");
        };
        let paths: Vec<_> = settled
            .inline_images
            .iter()
            .map(|image| image.path.as_str())
            .collect();
        assert_eq!(paths, ["uploads/posts/91/inline-1.gif"]);
        let html = settled.stored.html();
        assert!(
            html.contains(r#"src="/storage/uploads/posts/91/inline-1.gif""#),
            "{html}"
        );
        assert!(verifies(
            &settled.stored.tag(ContentEntity::Posts, 91),
            html,
            91
        ));

        // `content_normalize` refuses the same bytes, so they stay stored.
        let refused = sanitising
            .renormalise(ContentEntity::Posts, 91, body)
            .await
            .expect("no panic")
            .expect("a permit");
        let Renormalised::Refused(refusal) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(
            refusal.reason,
            crate::domain::rich_text::serve::ReadRefusal::ContentNotNormalisable
        );
        assert!(refusal.detail.contains("`data:` address"), "{refusal:?}");
    }
}
