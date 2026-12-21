//! The read path of a stored rich-text body, `serve_content`, and the
//! history's display copy of a body (ADR 0013 §6, ADR 0016 §2, editor.md
//! §8.2, §12.3, §12.4), at the model level.
//!
//! P7 of editor.md §13.6 for the read path: (a) a body with its own tag
//! under the current policy is served verbatim, without a turn at the
//! sanitiser; (b) a body that direct SQL changed is served as `S(content)`
//! and counted in `backend3_rich_text_read_resanitized_total{entity}`; (c) a
//! tag of another row or table and (d) a tag of a key that the ring does not
//! hold fall back too, as a missing tag does; (g) `<img src="x">` in a
//! fallback body comes out without the `img`. A NULL body stays NULL. During
//! a key rotation, a body tagged by the previous key is served verbatim
//! without a turn, until the key leaves the ring (editor.md §8.3). A body
//! that the previous policy tagged (content-v2, which kept a refused iframe
//! as an empty one) is sanitised again on read and comes out without it
//! (editor.md §3; research: DECISIONS R69 (D326)).
//!
//! The cache (ADR 0016 §2): every answer is the same with the `Null` cache
//! and with the in-memory one; a copy is kept under its key and read back
//! from there, and one whose value is over `serve::MAX_CACHED_BYTES` is never
//! kept; every insert has its expiry, `serve::CACHE_TTL`; a cache whose reads
//! fail is a miss with a warning. A body that the sanitiser refuses is served
//! empty and counted in `backend3_rich_text_sanitize_failed_total{reason}`
//! (D97); a read that gets no turn in time is busy, and its body is still
//! counted as unverified. A full once-log says so once, and the metrics go
//! on counting what it no longer logs.
//!
//! The display copy: `S(content)` for an ordinary revision, so a `<script>`
//! and an iframe of a foreign host are gone, and `S(normalise(raw))` for an
//! `import_original` revision; neither is counted as a fallback. A refused
//! one is `""` with the refusal's reason beside it, as a row's is, and every
//! other copy has none (research: DECISIONS R70 (D327)). Every body is
//! invented.

use std::{
    num::NonZeroUsize,
    sync::{
        Arc, Mutex,
        mpsc::{self, Sender},
    },
    time::Duration,
};

use async_trait::async_trait;
use backend3::{
    controllers::admin::content_serving,
    domain::{
        posts::PostFlags,
        revision::Reason,
        rich_text::{
            POLICY_VERSION, SanitizePolicy, Sanitizer,
            integrity::{
                ContentEntity, ContentIntegrity, MIN_KEY_LEN, MacKey, StoredBody, Unverified,
                Verdict, verify,
            },
            serve::{
                CACHE_TTL, CachedCopy, CopyKind, MAX_CACHED_BYTES, ONCE_LOG_CAPACITY, ReadRefusal,
                cache_key,
            },
        },
    },
    models::{
        content::{Busy, CanaryMetrics, ContentSanitising},
        content_serve::{ContentServing, ReadMetrics, RevisionBody, ServedBody},
        posts::Model,
    },
};
use loco_rs::{
    cache::{
        Cache, CacheDriver, CacheError, CacheResult,
        drivers::{inmem, null},
    },
    config::InMemCacheConfig,
};
use prometheus_client::{encoding::text::encode, registry::Registry};
use sea_orm::ConnectionTrait;
use tokio::sync::oneshot;

use super::posts_write::{create, flagged};
use crate::{requests::request_log::Log, support::with_app};

/// Ends a test that would hang; no passing test waits this long.
const HANG: Duration = Duration::from_secs(120);

/// A body with what the fallback removes: a script, an image without a
/// usable source (P7 (g)) and an embed of a host that the policy refuses.
const DIRTY: &str = "<p>Hír<script>alert(1)</script></p><p><img src=\"x\"></p>\
     <p><iframe src=\"https://evil.example/embed\"></iframe></p>";

/// What the sanitiser makes of [`DIRTY`]: the script, the image and the embed
/// are gone, the embed whole, because the policy refuses its address
/// (`embed_src_rejected`, editor.md §7.3, §7.5; research: DECISIONS R69
/// (D326)).
const CLEAN: &str = "<p>Hír</p><p></p><p></p>";

/// The policy before content-v3, which kept an iframe whose address it
/// refused as an empty one (research: DECISIONS R69 (D326)).
const PREVIOUS_POLICY: &str = "content-v2";

/// What the content write service stored for [`DIRTY`] under
/// [`PREVIOUS_POLICY`]: the embed as an empty iframe without the foreign
/// address, which loads nothing, with the attributes that every embed
/// carries.
const STORED_UNDER_PREVIOUS: &str = concat!(
    "<p>Hír</p><p></p><p><iframe allow=\"accelerometer; autoplay; clipboard-write; ",
    "encrypted-media; gyroscope; picture-in-picture; web-share\" allowfullscreen=\"\" ",
    "referrerpolicy=\"strict-origin-when-cross-origin\"></iframe></p>"
);

/// A key made of `byte`.
fn key(byte: u8) -> MacKey {
    MacKey::new(vec![byte; MIN_KEY_LEN]).expect("long enough")
}

/// A ring of one key made of `byte`.
fn ring(byte: u8) -> ContentIntegrity {
    ContentIntegrity::new(vec![key(byte)]).expect("one key")
}

/// The tag that the write service of `policy` gave `content` in post 7 under
/// the key made of `byte`: editor.md §8.1's formula written out, because
/// the crate tags under the current policy only, and a row of an older
/// release carries an older one.
///
/// - `policy`: the `content_policy` that the tag binds.
/// - `byte`: the byte the key is made of ([`key`]).
/// - `content`: the stored body.
fn tag_under(policy: &str, byte: u8, content: &str) -> String {
    use std::fmt::Write as _;

    use hmac::{Hmac, KeyInit as _, Mac as _};
    let mut mac =
        Hmac::<sha2::Sha256>::new_from_slice(&[byte; MIN_KEY_LEN]).expect("any key length");
    for part in [policy, ContentEntity::Posts.as_str(), "7"] {
        mac.update(part.as_bytes());
        mac.update(&[0]);
    }
    mac.update(content.as_bytes());
    let digest = mac.finalize().into_bytes();
    let hex = digest.iter().fold(String::new(), |mut hex, byte| {
        write!(hex, "{byte:02x}").expect("writing to a string");
        hex
    });
    format!("k{}:{hex}", key(byte).id())
}

/// An insert that [`Recording`] saw: its key, and its expiry, `None` for an
/// insert without one.
type Insert = (String, Option<Duration>);

/// A cache driver that records every insert with its expiry, `None` for an
/// insert without one, and whose reads fail when `failing_reads` says so.
#[derive(Clone, Default)]
struct Recording {
    /// The key and the expiry of each insert, in order.
    inserts: Arc<Mutex<Vec<Insert>>>,
    /// Whether every read fails, as a cache that is down would.
    failing_reads: bool,
}

impl Recording {
    /// The inserts so far.
    fn inserts(&self) -> Vec<Insert> {
        self.inserts.lock().expect("the inserts").clone()
    }

    /// Records an insert.
    fn record(&self, key: &str, expiry: Option<Duration>) {
        self.inserts
            .lock()
            .expect("the inserts")
            .push((key.to_owned(), expiry));
    }
}

#[async_trait]
impl CacheDriver for Recording {
    async fn ping(&self) -> CacheResult<()> {
        Ok(())
    }

    async fn contains_key(&self, _key: &str) -> CacheResult<bool> {
        Ok(false)
    }

    async fn get(&self, _key: &str) -> CacheResult<Option<String>> {
        if self.failing_reads {
            Err(CacheError::Any("the cache is down".into()))
        } else {
            Ok(None)
        }
    }

    async fn insert(&self, key: &str, _value: &str) -> CacheResult<()> {
        self.record(key, None);
        Ok(())
    }

    async fn insert_with_expiry(
        &self,
        key: &str,
        _value: &str,
        duration: Duration,
    ) -> CacheResult<()> {
        self.record(key, Some(duration));
        Ok(())
    }

    async fn remove(&self, _key: &str) -> CacheResult<()> {
        Ok(())
    }

    async fn clear(&self) -> CacheResult<()> {
        Ok(())
    }
}

/// A read path of its own, with the registry that its metrics are on.
struct Reader {
    /// The read path.
    serving: ContentServing,
    /// Its sanitiser, whose permits a test can hold.
    sanitising: ContentSanitising,
    /// The registry of its metrics.
    registry: Registry,
}

impl Reader {
    /// A read path over content-v1 and [`ring`]`(1)`, with `permits`
    /// permits for which a read waits `wait`.
    fn new(permits: usize, wait: Duration) -> Self {
        Self::over(permits, wait, ring(1), ONCE_LOG_CAPACITY)
    }

    /// [`Reader::new`] over the key ring `integrity`, with a once-log of
    /// `capacity` keys.
    fn over(permits: usize, wait: Duration, integrity: ContentIntegrity, capacity: usize) -> Self {
        let sanitising = ContentSanitising::new(
            Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy"),
            NonZeroUsize::new(permits).expect("at least one"),
            wait,
            CanaryMetrics::default(),
            integrity,
        );
        let mut registry = Registry::default();
        let metrics = ReadMetrics::register(&mut registry);
        Self {
            serving: ContentServing::with_log_capacity(sanitising.clone(), metrics, capacity),
            sanitising,
            registry,
        }
    }

    /// The value of `series` (`name_total{label="value"}`) in the registry.
    fn count(&self, series: &str) -> u64 {
        let mut exposition = String::new();
        encode(&mut exposition, &self.registry).expect("encode");
        let prefix = format!("{series} ");
        exposition
            .lines()
            .find_map(|line| line.strip_prefix(&prefix))
            .unwrap_or_else(|| panic!("no {series} in\n{exposition}"))
            .parse()
            .expect("a count")
    }

    /// Reads of unverified bodies of `entity`.
    fn resanitized(&self, entity: &str) -> u64 {
        self.count(&format!(
            "backend3_rich_text_read_resanitized_total{{entity=\"{entity}\"}}"
        ))
    }

    /// Copies refused for `reason`.
    fn failed(&self, reason: ReadRefusal) -> u64 {
        self.count(&format!(
            "backend3_rich_text_sanitize_failed_total{{reason=\"{}\"}}",
            reason.as_str()
        ))
    }

    /// What a read answers for `row`, which must get a turn: its body.
    async fn serve(&self, cache: &Cache, row: &StoredBody<'_>) -> Option<String> {
        self.served(cache, row).await.content
    }

    /// What a read answers for `row`, which must get a turn: its body and
    /// the refusal beside it.
    async fn served(&self, cache: &Cache, row: &StoredBody<'_>) -> ServedBody {
        self.serving
            .serve_content(cache, row)
            .await
            .expect("no panic")
            .expect("a turn")
    }

    /// The display copy of `revision`'s field, which must get a turn: its
    /// copy and the refusal beside it (research: DECISIONS R70 (D327)).
    async fn shown(&self, cache: &Cache, revision: RevisionBody<'_>) -> ServedBody {
        self.serving
            .display_copy(cache, revision)
            .await
            .expect("no panic")
            .expect("a turn")
    }
}

/// The `Null` cache, which keeps nothing: the test configuration's.
fn null_cache() -> Cache {
    Cache::new(null::new())
}

/// The in-memory cache of the other configurations.
fn memory_cache() -> Cache {
    inmem::new(&InMemCacheConfig { max_capacity: 1000 })
}

/// Post 7 with `content` and `mac` under the current policy.
fn post<'a>(content: Option<&'a str>, mac: Option<&'a str>) -> StoredBody<'a> {
    StoredBody {
        entity: ContentEntity::Posts,
        id: 7,
        content,
        policy: Some(POLICY_VERSION),
        mac,
    }
}

/// A revision of post 7 with `content`, written for `reason`.
const fn revision(reason: Reason, content: Option<&str>) -> RevisionBody<'_> {
    RevisionBody {
        entity_type: "posts",
        record_id: 7,
        revision_no: 2,
        reason,
        field: "content",
        content,
    }
}

/// Work for [`ContentSanitising::run`] that holds its permit until the test
/// releases it: the work, the signal that it has started, and the sender
/// that ends it.
fn held_run() -> (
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

#[tokio::test]
async fn a_body_with_its_own_tag_is_served_verbatim_without_a_turn() {
    let reader = Reader::new(1, Duration::from_millis(20));
    let cache = null_cache();
    // Bytes that the sanitiser would change: verbatim means verbatim.
    let tag = ring(1).tag(ContentEntity::Posts, 7, DIRTY);
    let (work, has_started, release) = held_run();
    let (released, ()) = tokio::join!(reader.sanitising.run(work), async {
        has_started.await.expect("the run started");
        assert_eq!(
            reader.served(&cache, &post(Some(DIRTY), Some(&tag))).await,
            ServedBody {
                content: Some(DIRTY.to_owned()),
                refusal: None,
            }
        );
        // A NULL body stays NULL, with or without a tag, and is no refusal.
        assert_eq!(
            reader.served(&cache, &post(None, None)).await,
            ServedBody {
                content: None,
                refusal: None,
            }
        );
        release.send(()).expect("the run still holds the permit");
    });
    assert_eq!(released.expect("no panic"), Ok(true));
    assert_eq!(reader.resanitized("posts"), 0);
    assert_eq!(reader.resanitized("pages"), 0);
}

#[tokio::test]
async fn a_body_that_does_not_verify_is_sanitised_again_and_counted() {
    let reader = Reader::new(2, Duration::from_secs(5));
    let cache = null_cache();
    let tag = ring(1).tag(ContentEntity::Posts, 7, "<p>Régi</p>");
    let other_key = ring(2).tag(ContentEntity::Posts, 7, DIRTY);
    let other_row = ring(1).tag(ContentEntity::Posts, 8, DIRTY);
    let a_page = ring(1).tag(ContentEntity::Pages, 7, DIRTY);
    for (case, row) in [
        // (b) The body changed after the tag was written.
        ("stale", post(Some(DIRTY), Some(&tag))),
        // (c) A tag of another row and one of a page with the same id.
        ("another row", post(Some(DIRTY), Some(&other_row))),
        ("another table", post(Some(DIRTY), Some(&a_page))),
        // (d) A key that the ring does not hold.
        ("unknown key", post(Some(DIRTY), Some(&other_key))),
        ("missing tag", post(Some(DIRTY), None)),
        (
            "older policy",
            StoredBody {
                policy: Some("content-v1"),
                ..post(Some(DIRTY), Some(&tag))
            },
        ),
    ] {
        assert_eq!(
            reader.serve(&cache, &row).await.as_deref(),
            Some(CLEAN),
            "{case}"
        );
    }
    assert_eq!(reader.resanitized("posts"), 6);
    assert_eq!(reader.resanitized("pages"), 0);
    for reason in ReadRefusal::ALL {
        assert_eq!(reader.failed(reason), 0, "{reason:?}");
    }
    // A page's body is counted as a page's.
    let page = StoredBody {
        entity: ContentEntity::Pages,
        ..post(Some(DIRTY), None)
    };
    assert_eq!(reader.serve(&cache, &page).await.as_deref(), Some(CLEAN));
    assert_eq!(reader.resanitized("pages"), 1);
}

#[tokio::test]
async fn a_body_stored_under_the_previous_policy_is_served_without_its_empty_iframe() {
    // editor.md §3, §8.3: after the bump to content-v3 (research: DECISIONS
    // R69 (D326)), a body that the write service stored under content-v2
    // takes the read fallback until `content_normalize` rewrites it.
    assert_ne!(PREVIOUS_POLICY, POLICY_VERSION);
    let reader = Reader::new(2, Duration::from_secs(5));
    let cache = null_cache();
    // The helper writes the tag that the crate writes: under the current
    // policy it is the ring's own.
    assert_eq!(
        tag_under(POLICY_VERSION, 1, STORED_UNDER_PREVIOUS),
        ring(1).tag(ContentEntity::Posts, 7, STORED_UNDER_PREVIOUS)
    );
    // The row as the previous release wrote it: its tag verifies, under the
    // policy that it names, which is not the current one.
    let tag = tag_under(PREVIOUS_POLICY, 1, STORED_UNDER_PREVIOUS);
    let row = StoredBody {
        policy: Some(PREVIOUS_POLICY),
        ..post(Some(STORED_UNDER_PREVIOUS), Some(&tag))
    };
    assert_eq!(
        verify(&row, &ring(1)),
        Verdict::Unverified(Unverified::OlderPolicy)
    );
    // So it is sanitised again on read and counted, and the empty iframe
    // that content-v2 kept is gone: the copy is what content-v3 makes of the
    // body that was submitted.
    assert_eq!(reader.serve(&cache, &row).await.as_deref(), Some(CLEAN));
    assert_eq!(reader.resanitized("posts"), 1);
    // The same bytes tagged under the current policy go out verbatim: the
    // policy alone sent the row to the fallback.
    let current = ring(1).tag(ContentEntity::Posts, 7, STORED_UNDER_PREVIOUS);
    assert_eq!(
        reader
            .serve(&cache, &post(Some(STORED_UNDER_PREVIOUS), Some(&current)))
            .await
            .as_deref(),
        Some(STORED_UNDER_PREVIOUS)
    );
    assert_eq!(reader.resanitized("posts"), 1);
}

#[tokio::test]
async fn a_body_changed_by_direct_sql_is_served_as_the_sanitisers_copy() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let serving = content_serving(&ctx).expect("the app's");
        let post = create(db, &flagged(None, PostFlags::default())).await;
        let out_of_band = |content: &str| {
            format!(
                "UPDATE posts SET content = '{content}', content_policy = '{POLICY_VERSION}' \
                 WHERE id = {}",
                post.id
            )
        };
        db.execute_unprepared(&out_of_band(DIRTY))
            .await
            .expect("an out-of-band write");
        let row = Model::find_live_body_row(db, post.id)
            .await
            .expect("the live post");
        assert_eq!(row.content.as_deref(), Some(DIRTY));
        let served = serving
            .serve_content(&ctx.cache, &row.stored_body())
            .await
            .expect("no panic")
            .expect("a turn");
        assert_eq!(served.content.as_deref(), Some(CLEAN));
        assert_eq!(served.refusal, None);
        // A post in the trash is no live post.
        db.execute_unprepared(&format!(
            "UPDATE posts SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
            post.id
        ))
        .await
        .expect("trash it");
        assert!(Model::find_live_body_row(db, post.id).await.is_err());
        // The finder reads the post as the write service left it: a new post
        // has no body.
        let fresh = create(db, &flagged(None, PostFlags::default())).await;
        let row = Model::find_live_body_row(db, fresh.id)
            .await
            .expect("the live post");
        assert_eq!(
            (row.id, row.content, row.content_policy, row.content_mac),
            (fresh.id, None, None, None)
        );
    })
    .await;
}

#[tokio::test]
async fn the_null_cache_and_the_memory_cache_give_the_same_answers() {
    let deep = "<div>".repeat(300);
    let large = format!("<p>{}</p>", "a".repeat(MAX_CACHED_BYTES));
    let bodies = [
        DIRTY,
        "<p>Rendben</p>",
        "",
        "<center><p>Régi</p></center>",
        deep.as_str(),
        large.as_str(),
    ];
    let mut answers = Vec::new();
    for cache in [null_cache(), memory_cache()] {
        let reader = Reader::new(2, Duration::from_secs(5));
        let mut served = Vec::new();
        // Each body twice, so the memory cache answers the second read; the
        // refusals beside the copies too.
        for body in bodies.iter().chain(&bodies) {
            served.push(reader.served(&cache, &post(Some(body), None)).await);
            for reason in [Reason::Update, Reason::ImportOriginal] {
                served.push(reader.shown(&cache, revision(reason, Some(body))).await);
            }
        }
        answers.push((
            served,
            reader.resanitized("posts"),
            reader.failed(ReadRefusal::ContentTooDeep),
        ));
    }
    assert_eq!(answers[0], answers[1]);
    // Each of the six bodies read twice as a row; the deep one refused on
    // both row reads and both ordinary display copies at least.
    assert_eq!(answers[0].1, 12);
    assert!(answers[0].2 >= 4, "{}", answers[0].2);
}

#[tokio::test]
async fn a_copy_is_kept_and_read_back_while_a_long_one_is_not() {
    let reader = Reader::new(2, Duration::from_secs(5));
    let cache = memory_cache();
    // A copy that fits is kept under its key.
    let served = reader.serve(&cache, &post(Some(DIRTY), None)).await;
    assert_eq!(served.as_deref(), Some(CLEAN));
    let key = cache_key(CopyKind::Sanitised, DIRTY);
    assert_eq!(
        cache.get::<CachedCopy>(&key).await.expect("a read"),
        Some(CachedCopy::Clean(CLEAN.to_owned()))
    );
    // What the cache holds is what a read serves: a planted copy shows that
    // the second read does not sanitise again.
    cache
        .insert(
            &key,
            &CachedCopy::Clean("<p>A gyorsítótárból</p>".to_owned()),
        )
        .await
        .expect("an insert");
    assert_eq!(
        reader
            .serve(&cache, &post(Some(DIRTY), None))
            .await
            .as_deref(),
        Some("<p>A gyorsítótárból</p>")
    );
    // A refusal is kept too, and served empty with its reason, from the
    // cache as when it was made.
    let deep = "<div>".repeat(300);
    for _ in 0..2 {
        assert_eq!(
            reader.served(&cache, &post(Some(&deep), None)).await,
            ServedBody {
                content: Some(String::new()),
                refusal: Some(ReadRefusal::ContentTooDeep),
            }
        );
    }
    assert_eq!(
        cache
            .get::<CachedCopy>(&cache_key(CopyKind::Sanitised, &deep))
            .await
            .expect("a read"),
        Some(CachedCopy::Refused(ReadRefusal::ContentTooDeep))
    );
    // A body whose copy is over the bound is served and never kept.
    let large = format!("<p>{}</p>", "a".repeat(MAX_CACHED_BYTES));
    let served = reader.serve(&cache, &post(Some(&large), None)).await;
    assert_eq!(served.as_deref(), Some(large.as_str()));
    assert!(
        !cache
            .contains_key(&cache_key(CopyKind::Sanitised, &large))
            .await
            .expect("a read")
    );
    // The display copy of a legacy body has a key of its own.
    let legacy = "<center><p>Régi</p></center>";
    let shown = reader
        .shown(&cache, revision(Reason::ImportOriginal, Some(legacy)))
        .await;
    assert_eq!(shown.refusal, None);
    assert_eq!(
        cache
            .get::<CachedCopy>(&cache_key(CopyKind::Normalised, legacy))
            .await
            .expect("a read"),
        shown.content.map(CachedCopy::Clean)
    );
    assert!(
        !cache
            .contains_key(&cache_key(CopyKind::Sanitised, legacy))
            .await
            .expect("a read")
    );
}

#[tokio::test]
async fn a_refused_body_is_served_empty_and_counted() {
    let reader = Reader::new(2, Duration::from_secs(5));
    let cache = null_cache();
    let deep = "<div>".repeat(300);
    let too_many = format!(
        "<p{}>x</p>",
        (0..300).fold(String::new(), |attributes, i| format!(
            "{attributes} data-a{i}=\"x\""
        ))
    );
    for (body, reason) in [
        (deep.as_str(), ReadRefusal::ContentTooDeep),
        (too_many.as_str(), ReadRefusal::ContentTooLarge),
    ] {
        // The empty body, with the reason beside it, which the editor's
        // read answers (research: DECISIONS R69 (D325)).
        assert_eq!(
            reader.served(&cache, &post(Some(body), None)).await,
            ServedBody {
                content: Some(String::new()),
                refusal: Some(reason),
            },
            "{reason:?}"
        );
        assert_eq!(reader.failed(reason), 1, "{reason:?}");
    }
    assert_eq!(reader.resanitized("posts"), 2);
    // A revision's refused copy is counted too, but not as a fallback, and
    // it names its reason as the row's does, which the history panel marks
    // (research: DECISIONS R70 (D327)).
    assert_eq!(
        reader
            .shown(&cache, revision(Reason::Update, Some(&deep)))
            .await,
        ServedBody {
            content: Some(String::new()),
            refusal: Some(ReadRefusal::ContentTooDeep),
        }
    );
    assert_eq!(reader.failed(ReadRefusal::ContentTooDeep), 2);
    assert_eq!(reader.resanitized("posts"), 2);
    // So does the legacy body of an `import_original` revision that the
    // normaliser or the sanitiser refuses.
    assert_eq!(
        reader
            .shown(&cache, revision(Reason::ImportOriginal, Some(&too_many)))
            .await,
        ServedBody {
            content: Some(String::new()),
            refusal: Some(ReadRefusal::ContentTooLarge),
        }
    );
    assert_eq!(reader.failed(ReadRefusal::ContentTooLarge), 2);
}

#[tokio::test]
async fn a_read_without_a_turn_is_busy_and_still_counted() {
    let reader = Reader::new(1, Duration::from_millis(20));
    let cache = memory_cache();
    let (work, has_started, release) = held_run();
    let (released, ()) = tokio::join!(reader.sanitising.run(work), async {
        has_started.await.expect("the run started");
        let busy = reader
            .serving
            .serve_content(&cache, &post(Some(DIRTY), None))
            .await
            .expect("no panic");
        assert_eq!(
            busy,
            Err(Busy {
                retry_after_secs: 1
            })
        );
        let shown = reader
            .serving
            .display_copy(&cache, revision(Reason::Update, Some(DIRTY)))
            .await
            .expect("no panic");
        assert_eq!(
            shown,
            Err(Busy {
                retry_after_secs: 1
            })
        );
        release.send(()).expect("the run still holds the permit");
    });
    assert_eq!(released.expect("no panic"), Ok(true));
    // The row needs content_normalize whether or not it was served; nothing
    // was made, so nothing was kept.
    assert_eq!(reader.resanitized("posts"), 1);
    assert!(
        !cache
            .contains_key(&cache_key(CopyKind::Sanitised, DIRTY))
            .await
            .expect("a read")
    );
    // With the permit free again, the same read is served.
    assert_eq!(
        reader
            .serve(&cache, &post(Some(DIRTY), None))
            .await
            .as_deref(),
        Some(CLEAN)
    );
}

#[tokio::test]
async fn a_revision_shows_its_display_copy_and_a_legacy_one_is_normalised_first() {
    let reader = Reader::new(2, Duration::from_secs(5));
    let cache = null_cache();
    // The copy alone: a copy that was made, or none, has no refusal beside
    // it (research: DECISIONS R70 (D327)).
    let shown = async |reason, content| {
        let shown = reader.shown(&cache, revision(reason, content)).await;
        assert_eq!(shown.refusal, None, "{reason:?}");
        shown.content
    };
    // An ordinary revision: S(content), without the script and the foreign
    // iframe, which goes whole (research: DECISIONS R69 (D326)).
    assert!(
        !CLEAN.contains("evil.example") && !CLEAN.contains("script") && !CLEAN.contains("<iframe")
    );
    for reason in [
        Reason::Create,
        Reason::Update,
        Reason::Revert,
        Reason::Import,
    ] {
        assert_eq!(
            shown(reason, Some(DIRTY)).await.as_deref(),
            Some(CLEAN),
            "{reason:?}"
        );
        assert_eq!(shown(reason, None).await, None, "{reason:?}");
    }
    // An `import_original` revision: the legacy body through the
    // normaliser, whose `<center>` becomes centred text (N3), which the
    // sanitiser alone would only unwrap.
    let legacy = "<center><p>Ünnepség</p></center><script>alert(1)</script>";
    let normalised = shown(Reason::ImportOriginal, Some(legacy))
        .await
        .expect("a copy");
    assert!(normalised.contains("text-align: center"), "{normalised}");
    assert!(!normalised.contains("script"), "{normalised}");
    let sanitised = shown(Reason::Update, Some(legacy)).await.expect("a copy");
    assert_eq!(sanitised, "<p>Ünnepség</p>");
    // Display copies are not fallbacks.
    assert_eq!(reader.resanitized("posts"), 0);
}

#[tokio::test]
async fn a_body_tagged_with_the_previous_key_is_served_verbatim_during_a_rotation() {
    // The rotation of editor.md §8.3: the new key first, the old one second.
    let rotated = ContentIntegrity::new(vec![key(2), key(1)]).expect("two keys");
    let reader = Reader::over(1, Duration::from_millis(20), rotated, ONCE_LOG_CAPACITY);
    let cache = memory_cache();
    // Bytes that the sanitiser would change, tagged by the old key.
    let old_tag = ring(1).tag(ContentEntity::Posts, 7, DIRTY);
    let (work, has_started, release) = held_run();
    let (released, ()) = tokio::join!(reader.sanitising.run(work), async {
        has_started.await.expect("the run started");
        // With the only permit held, a read that needed the sanitiser would
        // be busy: this one needs none.
        assert_eq!(
            reader
                .serve(&cache, &post(Some(DIRTY), Some(&old_tag)))
                .await,
            Some(DIRTY.to_owned())
        );
        release.send(()).expect("the run still holds the permit");
    });
    assert_eq!(released.expect("no panic"), Ok(true));
    assert_eq!(reader.resanitized("posts"), 0);
    assert!(
        !cache
            .contains_key(&cache_key(CopyKind::Sanitised, DIRTY))
            .await
            .expect("a read")
    );
    // Once the old key has left the ring, the same row falls back.
    let after = Reader::over(2, Duration::from_secs(5), ring(2), ONCE_LOG_CAPACITY);
    assert_eq!(
        after
            .serve(&cache, &post(Some(DIRTY), Some(&old_tag)))
            .await
            .as_deref(),
        Some(CLEAN)
    );
    assert_eq!(after.resanitized("posts"), 1);
}

#[tokio::test]
async fn every_copy_is_kept_with_its_expiry_and_a_cache_that_fails_is_a_miss() {
    let reader = Reader::new(2, Duration::from_secs(5));
    // ADR 0016 §2: every insert has an expiry, a refusal's and a display
    // copy's included.
    let driver = Recording::default();
    let cache = Cache::new(Box::new(driver.clone()));
    let deep = "<div>".repeat(300);
    let legacy = "<center><p>Régi</p></center>";
    assert_eq!(
        reader
            .serve(&cache, &post(Some(DIRTY), None))
            .await
            .as_deref(),
        Some(CLEAN)
    );
    assert_eq!(
        reader
            .serve(&cache, &post(Some(&deep), None))
            .await
            .as_deref(),
        Some("")
    );
    reader
        .serving
        .display_copy(&cache, revision(Reason::ImportOriginal, Some(legacy)))
        .await
        .expect("no panic")
        .expect("a turn");
    assert_eq!(
        driver.inserts(),
        [
            (cache_key(CopyKind::Sanitised, DIRTY), Some(CACHE_TTL)),
            (cache_key(CopyKind::Sanitised, &deep), Some(CACHE_TTL)),
            (cache_key(CopyKind::Normalised, legacy), Some(CACHE_TTL)),
        ]
    );
    assert_eq!(CACHE_TTL, Duration::from_secs(60));

    // A cache whose reads fail is a miss: the read makes its copy, answers
    // as ever, logs a warning and still offers the copy to the cache.
    let failing = Recording {
        failing_reads: true,
        ..Recording::default()
    };
    let cache = Cache::new(Box::new(failing.clone()));
    let (log, guard) = Log::capture();
    assert_eq!(
        reader
            .serve(&cache, &post(Some(DIRTY), None))
            .await
            .as_deref(),
        Some(CLEAN)
    );
    drop(guard);
    let lines = log.take();
    let misses: Vec<_> = lines
        .iter()
        .filter(|(text, _)| text.contains("could not read a rich-text copy"))
        .collect();
    let [(text, line)] = &misses[..] else {
        panic!("one warning expected: {lines:?}");
    };
    assert_eq!(line["level"], "WARN", "{text}");
    assert!(!text.contains("script"), "the body is never logged: {text}");
    assert_eq!(
        failing.inserts(),
        [(cache_key(CopyKind::Sanitised, DIRTY), Some(CACHE_TTL))]
    );
}

#[tokio::test]
async fn a_full_once_log_says_so_once_and_the_metrics_count_on() {
    /// Post `id` with `content` and no tag.
    fn row(id: i64, content: &str) -> StoredBody<'_> {
        StoredBody {
            id,
            ..post(Some(content), None)
        }
    }
    // A once-log of one key, where the server's holds
    // `serve::ONCE_LOG_CAPACITY`.
    let reader = Reader::over(2, Duration::from_secs(5), ring(1), 1);
    let cache = null_cache();
    let deep = "<div>".repeat(300);
    let (log, guard) = Log::capture();
    for id in [7, 8, 9, 7, 8] {
        assert_eq!(
            reader.serve(&cache, &row(id, DIRTY)).await.as_deref(),
            Some(CLEAN),
            "{id}"
        );
    }
    // A refusal of a row that the full log does not hold is counted, not
    // logged.
    assert_eq!(
        reader.serve(&cache, &row(10, &deep)).await.as_deref(),
        Some("")
    );
    drop(guard);
    assert_eq!(reader.resanitized("posts"), 6);
    assert_eq!(reader.failed(ReadRefusal::ContentTooDeep), 1);
    let lines = log.take();
    assert!(
        lines.iter().all(|(_, line)| line["level"] != "ERROR"),
        "{lines:?}"
    );
    let warnings: Vec<_> = lines
        .iter()
        .filter(|(_, line)| line["level"] == "WARN")
        .collect();
    let [(first, fallback), (second, full)] = &warnings[..] else {
        panic!("two warnings expected: {warnings:?}");
    };
    // Row 7, the one key that the log holds, then the log's own warning,
    // which names its bound.
    assert_eq!(fallback["fields"]["id"], 7, "{first}");
    assert_eq!(fallback["fields"]["reason"], "missing_tag", "{first}");
    assert_eq!(full["fields"]["capacity"], 1, "{second}");
    assert!(
        second.contains("as many rich-text bodies as it remembers"),
        "{second}"
    );
}
