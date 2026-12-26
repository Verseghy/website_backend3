//! The public read counts (ADR 0019 §6, public-api.md §15, parity NEW-13):
//! which answers count as a read, on which day, and how the counts wait in
//! memory until they are written.
//!
//! - **The rule** is [`counted`], and nothing else decides whether an answer
//!   is a read: a `GET` of one published post or one page whose final answer
//!   is `200` or `304`. `controllers::v1::read_count` hands it what happened.
//! - **The day** of a read is the Europe/Budapest calendar day of the instant
//!   at which it was counted ([`ReadDay`]), not of the later instant at which
//!   the counts are written. So a flush right after midnight writes the reads
//!   of two days, each on its own.
//! - **The waiting counts** are [`PendingReads`], a map from the day and the
//!   record to a number. `models::public_read_counts` keeps the process's one
//!   map behind a lock and writes it to the database.
//!
//! **No personal data.** A key is a day, a kind of record and its id. Nothing
//! here can hold an address, a user agent, a referrer or a time of day.
//!
//! **The size is bounded.** Only a record that was found is ever counted, so a
//! day has at most as many keys as there are published posts and pages, a few
//! hundred (data-migration.md §6). A map keeps [`MAX_KEYS`] keys at most,
//! because the counts wait for as long as the database refuses them. When it
//! is full, records that it already has count on, and reads of a record or
//! day that is new to it are left out, and the number of those is kept
//! ([`PendingReads::left_out`]) for the log.

use std::{collections::BTreeMap, mem};

use chrono::{DateTime, Utc};

use super::budapest::{self, BudapestTimeError};

/// How many keys, a key being one record on one day, wait in memory at most.
///
/// More than two weeks in which every published post and page is read every
/// day while the database takes no writes. A key and its count take 32 bytes
/// (a unit test holds that), so a full map stays well under one megabyte.
pub const MAX_KEYS: usize = 10_000;

/// The method of a request that can be a read. `HEAD` runs the same handler,
/// but asks for no content, so it is not one.
const READ_METHOD: &str = "GET";

/// The statuses of an answer that is a read: the content, and the
/// confirmation that the copy that the client has is still the content. The
/// second is a view as much as the first (ADR 0019 §6).
const READ_STATUSES: [u16; 2] = [200, 304];

/// A kind of record whose reads are counted. The order is that of the stored
/// names, so that a [`ReadKey`] sorts as the table's primary key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Resource {
    /// An information page.
    Page,
    /// A post.
    Post,
}

impl Resource {
    /// Every kind, in the order of the stored names.
    pub const ALL: [Self; 2] = [Self::Page, Self::Post];

    /// The kind as `public_read_counts.resource` stores it. The table's CHECK
    /// lists the same names and the stored rows carry them, so a name never
    /// changes.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Post => "post",
        }
    }
}

/// Which route answered a request, as far as counting tells routes apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// `GET /api/v1/posts/{id}`.
    Post,
    /// `GET /api/v1/pages/{slug}`.
    Page,
    /// Every other route, and a request that no route answered.
    Other,
}

/// What happened to one request: all that the rule [`counted`] looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answered<'a> {
    /// The route that answered.
    pub route: Route,
    /// The request's method, as sent.
    pub method: &'a str,
    /// Whether the request asked for a preview, by a `token` in its query,
    /// whatever the token was worth.
    pub preview: bool,
    /// The status that the client gets, after every layer around the handler.
    pub status: u16,
}

/// The kind of record that the request read, or `None` when it is no read
/// that counts (public-api.md §15).
///
/// - `answered`: the request and its final answer.
///
/// Counted: a `GET` of one post without a preview token, or of one page,
/// that answers `200` or `304`. Not counted: `HEAD`, a preview, every error
/// (an unknown or refused id, a refused token, a busy server) and every other
/// route, the lists and the search among them.
#[must_use]
pub fn counted(answered: Answered<'_>) -> Option<Resource> {
    let resource = match answered.route {
        Route::Post => Resource::Post,
        Route::Page => Resource::Page,
        Route::Other => return None,
    };
    (answered.method == READ_METHOD
        && !answered.preview
        && READ_STATUSES.contains(&answered.status))
    .then_some(resource)
}

/// The Europe/Budapest calendar day of a read, as the instant that
/// `public_read_counts.day` stores: that day's midnight (ADR 0010 point 2).
///
/// It is made when the read is counted, so that writing the counts later
/// converts nothing and cannot fail on a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReadDay(DateTime<Utc>);

impl ReadDay {
    /// The day of a read at `now`.
    ///
    /// - `now`: the instant of the application's clock.
    ///
    /// # Errors
    ///
    /// [`BudapestTimeError`] when `now` lies on no day that can be stored:
    /// from 2100 on ([`budapest::date_to_stored_midnight`]).
    pub fn of(now: DateTime<Utc>) -> Result<Self, BudapestTimeError> {
        budapest::date_to_stored_midnight(budapest::today(now)?).map(Self)
    }

    /// The day's midnight in Budapest, the value of the column.
    #[must_use]
    pub const fn midnight(self) -> DateTime<Utc> {
        self.0
    }
}

/// One record on one day: what a count is kept for. Keys sort as the
/// table's primary key `(day, resource, resource_id)` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReadKey {
    /// The day of the reads.
    pub day: ReadDay,
    /// The kind of the record.
    pub resource: Resource,
    /// The record's id. A page is counted under its id, not under its slug,
    /// which an editor can change.
    pub id: i64,
}

/// The reads that were counted and not yet written.
///
/// Additions saturate and nothing here panics or fails, because it runs on
/// the way of a public answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReads {
    /// The number of reads of each key, at least 1. Sorted, so that every
    /// writer takes the rows of the table in one order.
    reads: BTreeMap<ReadKey, i64>,
    /// How many keys `reads` holds at most.
    room: usize,
    /// How many reads were left out.
    left_out: i64,
}

impl PendingReads {
    /// No reads, with room for `room` keys.
    ///
    /// - `room`: how many keys are kept at most: [`MAX_KEYS`], or fewer in a
    ///   test.
    #[must_use]
    pub const fn new(room: usize) -> Self {
        Self {
            reads: BTreeMap::new(),
            room,
            left_out: 0,
        }
    }

    /// Counts one read.
    ///
    /// - `key`: the record and the day. A key that is new to a full map is
    ///   left out ([`Self::left_out`]).
    pub fn count(&mut self, key: ReadKey) {
        self.add(key, 1);
    }

    /// Counts one read that has no key, because its instant lies on no day
    /// that can be stored: it is left out ([`Self::left_out`]).
    pub fn leave_out(&mut self) {
        self.left_out = self.left_out.saturating_add(1);
    }

    /// Adds `reads` reads of `key`, or leaves them out when the map is full
    /// and does not have the key.
    fn add(&mut self, key: ReadKey, reads: i64) {
        if let Some(count) = self.reads.get_mut(&key) {
            *count = count.saturating_add(reads);
        } else if self.reads.len() < self.room {
            self.reads.insert(key, reads);
        } else {
            self.left_out = self.left_out.saturating_add(reads);
        }
    }

    /// Takes everything out and leaves an empty map with the same room. It
    /// moves a few words, however many keys there are, so the lock around the
    /// map is held for no longer than for a count.
    #[must_use]
    pub fn take(&mut self) -> Self {
        let room = self.room;
        mem::replace(self, Self::new(room))
    }

    /// Adds the reads that were taken out and could not be written to those
    /// that were counted since.
    ///
    /// - `taken`: what [`Self::take`] gave, less what was written.
    ///
    /// The smaller map is added to the larger one, so that the cost is that
    /// of the smaller. When both together have too many keys, keys of the
    /// smaller are left out.
    pub fn put_back(&mut self, mut taken: Self) {
        if taken.reads.len() > self.reads.len() {
            mem::swap(&mut self.reads, &mut taken.reads);
        }
        for (key, reads) in taken.reads {
            self.add(key, reads);
        }
        self.left_out = self.left_out.saturating_add(taken.left_out);
    }

    /// The first `size` keys with their reads, in the order of the keys: what
    /// one statement writes.
    ///
    /// - `size`: how many rows a statement writes at most.
    #[must_use]
    pub fn batch(&self, size: usize) -> Vec<(ReadKey, i64)> {
        self.reads
            .iter()
            .take(size)
            .map(|(key, reads)| (*key, *reads))
            .collect()
    }

    /// Removes the keys of `batch`, which are written now.
    ///
    /// - `batch`: what [`Self::batch`] gave.
    pub fn written(&mut self, batch: &[(ReadKey, i64)]) {
        for (key, _) in batch {
            self.reads.remove(key);
        }
    }

    /// How many keys wait.
    #[must_use]
    pub fn keys(&self) -> usize {
        self.reads.len()
    }

    /// How many reads wait, over all keys.
    #[must_use]
    pub fn reads(&self) -> i64 {
        self.reads
            .values()
            .fold(0, |sum: i64, reads| sum.saturating_add(*reads))
    }

    /// How many reads were left out since the last [`Self::take`], because
    /// the map was full or their day cannot be stored.
    #[must_use]
    pub const fn left_out(&self) -> i64 {
        self.left_out
    }

    /// Whether there is nothing to write and nothing to report.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.reads.is_empty() && self.left_out == 0
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use chrono::NaiveDate;
    use proptest::prelude::*;

    use super::*;
    use crate::domain::budapest::midnight_to_date;

    /// A `GET` of a post that answered `200`.
    const READ: Answered<'static> = Answered {
        route: Route::Post,
        method: "GET",
        preview: false,
        status: 200,
    };

    #[test]
    fn every_row_of_the_table_in_public_api_md_15_holds() {
        // "Counted".
        for status in [200, 304] {
            let post = Answered { status, ..READ };
            assert_eq!(counted(post), Some(Resource::Post), "a post, {status}");
            let page = Answered {
                route: Route::Page,
                ..post
            };
            assert_eq!(counted(page), Some(Resource::Page), "a page, {status}");
            // "Not counted": `HEAD`, a preview, and every other endpoint,
            // whatever they answer.
            for route in [Route::Post, Route::Page] {
                let head = Answered {
                    route,
                    method: "HEAD",
                    ..post
                };
                assert_eq!(counted(head), None, "HEAD of {route:?}, {status}");
            }
            let preview = Answered {
                preview: true,
                ..post
            };
            assert_eq!(counted(preview), None, "a preview, {status}");
            let other = Answered {
                route: Route::Other,
                ..post
            };
            assert_eq!(counted(other), None, "a list or the search, {status}");
        }
        // "Not counted": errors, a refused token's 404 among them.
        for status in [400, 404, 405, 408, 422, 429, 500, 503] {
            for route in [Route::Post, Route::Page] {
                for preview in [false, true] {
                    let error = Answered {
                        route,
                        preview,
                        status,
                        ..READ
                    };
                    assert_eq!(counted(error), None, "{error:?}");
                }
            }
        }
    }

    #[test]
    fn a_method_is_compared_as_sent() {
        // Methods are case-sensitive (RFC 9110 §9.1): `get` is not `GET`, and
        // the router answers it with 405.
        for method in ["get", "HEAD", "POST", "OPTIONS", ""] {
            assert_eq!(counted(Answered { method, ..READ }), None, "{method:?}");
        }
    }

    #[test]
    fn the_stored_names_sort_as_the_kinds_do() {
        assert_eq!(Resource::ALL.map(Resource::name), ["page", "post"]);
        assert!(Resource::ALL.is_sorted());
        assert!(Resource::ALL.map(Resource::name).is_sorted());
    }

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("an instant")
    }

    fn day_of(text: &str) -> String {
        let day = ReadDay::of(instant(text)).expect("a day");
        midnight_to_date(day.midnight())
            .expect("the midnight of a day")
            .to_string()
    }

    #[test]
    fn a_read_belongs_to_its_budapest_day() {
        for (now, day) in [
            // Winter (+01:00): midnight is 23:00 UTC.
            ("2027-01-14T22:59:59.999Z", "2027-01-14"),
            ("2027-01-14T23:00:00Z", "2027-01-15"),
            // Summer (+02:00): midnight is 22:00 UTC.
            ("2027-07-14T21:59:59.999Z", "2027-07-14"),
            ("2027-07-14T22:00:00Z", "2027-07-15"),
            // The clocks go forward on 2027-03-28, a day of 23 hours.
            ("2027-03-27T22:59:59Z", "2027-03-27"),
            ("2027-03-27T23:00:00Z", "2027-03-28"),
            ("2027-03-28T21:59:59Z", "2027-03-28"),
            ("2027-03-28T22:00:00Z", "2027-03-29"),
            // The clocks go back on 2027-10-31, a day of 25 hours: both runs
            // of its repeated hour are the same day.
            ("2027-10-30T21:59:59Z", "2027-10-30"),
            ("2027-10-30T22:00:00Z", "2027-10-31"),
            ("2027-10-31T00:30:00Z", "2027-10-31"),
            ("2027-10-31T01:30:00Z", "2027-10-31"),
            ("2027-10-31T22:59:59Z", "2027-10-31"),
            ("2027-10-31T23:00:00Z", "2027-11-01"),
        ] {
            assert_eq!(day_of(now), day, "{now}");
        }
    }

    #[test]
    fn a_day_that_cannot_be_stored_is_an_error_and_its_read_is_left_out() {
        assert!(ReadDay::of(instant("2099-12-31T22:59:59Z")).is_ok());
        assert!(matches!(
            ReadDay::of(instant("2099-12-31T23:00:00Z")),
            Err(BudapestTimeError::AfterTzTable { .. })
        ));
        let mut pending = PendingReads::new(1);
        pending.leave_out();
        assert_eq!((pending.keys(), pending.left_out()), (0, 1));
        assert!(!pending.is_empty(), "there is something to report");
    }

    fn key(day: u32, resource: Resource, id: i64) -> ReadKey {
        let date = NaiveDate::from_ymd_opt(2027, 1, day).expect("a day");
        ReadKey {
            day: ReadDay(budapest::date_to_stored_midnight(date).expect("a midnight")),
            resource,
            id,
        }
    }

    #[test]
    fn a_full_map_counts_on_for_its_keys_and_leaves_new_ones_out() {
        let mut pending = PendingReads::new(2);
        pending.count(key(1, Resource::Post, 1));
        pending.count(key(1, Resource::Page, 1));
        // Full: another record and another day are left out.
        pending.count(key(1, Resource::Post, 2));
        pending.count(key(2, Resource::Post, 1));
        pending.count(key(1, Resource::Post, 1));
        assert_eq!(
            pending.batch(10),
            [
                (key(1, Resource::Page, 1), 1),
                (key(1, Resource::Post, 1), 2)
            ]
        );
        assert_eq!((pending.reads(), pending.left_out()), (3, 2));
        // The room is back once the counts are taken out.
        let taken = pending.take();
        assert_eq!(taken.left_out(), 2);
        assert!(pending.is_empty());
        pending.count(key(2, Resource::Post, 1));
        pending.count(key(1, Resource::Post, 2));
        // Of the four keys two stay, and no read is forgotten.
        pending.put_back(taken);
        assert_eq!(pending.keys(), 2);
        assert_eq!(pending.reads() + pending.left_out(), 7);
    }

    #[test]
    fn a_count_ends_at_the_largest_number_of_the_column() {
        let mut pending = PendingReads::new(2);
        pending.add(key(1, Resource::Post, 1), i64::MAX);
        pending.add(key(1, Resource::Post, 1), 5);
        pending.add(key(1, Resource::Post, 2), 1);
        assert_eq!(pending.reads(), i64::MAX);
        assert_eq!(
            pending.batch(1),
            [(key(1, Resource::Post, 1), i64::MAX)],
            "no overflow"
        );
    }

    #[test]
    fn a_full_map_is_as_small_as_the_documentation_says() {
        // The B-tree of the standard library keeps its nodes at least half
        // full but for the last ones, so twice the entries is a safe upper
        // bound.
        let entry = size_of::<ReadKey>() + size_of::<i64>();
        assert_eq!(entry, 32, "a key and its count");
        assert!(2 * MAX_KEYS * entry < 1024 * 1024);
        // "More than two weeks" of 580 published records (541 posts and 39
        // pages, data-migration.md §6.1 and §6.10).
        const { assert!(MAX_KEYS > 14 * 580) };
    }

    prop_compose! {
        /// A key out of few, so that sequences repeat them.
        fn some_key()(day in 1_u32..4, resource in prop::sample::select(&Resource::ALL[..]),
                      id in 1_i64..6) -> ReadKey {
            key(day, resource, id)
        }
    }

    /// One thing that happens to the counts of a process.
    #[derive(Debug, Clone)]
    enum Step {
        /// A read is counted.
        Count(ReadKey),
        /// A flush takes the counts.
        Take,
        /// The flush writes a batch of at most this many keys.
        Write(usize),
        /// The flush ends, and what it did not write goes back.
        PutBack,
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            6 => some_key().prop_map(Step::Count),
            1 => Just(Step::Take),
            2 => (0_usize..5).prop_map(Step::Write),
            1 => Just(Step::PutBack),
        ]
    }

    /// Runs `steps` as one process does: a flush holds what it took until it
    /// ends, and the next one starts after that. Returns the counts at the
    /// end, everything put back, with what was written.
    fn run(room: usize, steps: &[Step]) -> (PendingReads, HashMap<ReadKey, i64>) {
        let mut pending = PendingReads::new(room);
        let mut written: HashMap<ReadKey, i64> = HashMap::new();
        let mut taken: Option<PendingReads> = None;
        for step in steps {
            match step {
                Step::Count(key) => pending.count(*key),
                Step::Take => {
                    if taken.is_none() {
                        taken = Some(pending.take());
                    }
                }
                Step::Write(size) => {
                    if let Some(taken) = &mut taken {
                        let batch = taken.batch(*size);
                        for (key, reads) in &batch {
                            *written.entry(*key).or_default() += reads;
                        }
                        taken.written(&batch);
                    }
                }
                Step::PutBack => {
                    if let Some(taken) = taken.take() {
                        pending.put_back(taken);
                    }
                }
            }
            assert!(pending.keys() <= room, "more keys than room");
        }
        if let Some(taken) = taken {
            pending.put_back(taken);
        }
        (pending, written)
    }

    /// How often each key was counted in `steps`.
    fn counts(steps: &[Step]) -> HashMap<ReadKey, i64> {
        let mut counts = HashMap::new();
        for step in steps {
            if let Step::Count(key) = step {
                *counts.entry(*key).or_default() += 1;
            }
        }
        counts
    }

    proptest! {
        #[test]
        fn with_room_every_read_is_written_or_waits_once(
            steps in prop::collection::vec(step(), 0..120),
        ) {
            // 3 days, 2 kinds and 5 ids: never more than 30 keys.
            let (pending, mut found) = run(30, &steps);
            for (key, reads) in pending.batch(usize::MAX) {
                *found.entry(key).or_default() += reads;
            }
            prop_assert_eq!(found, counts(&steps));
            prop_assert_eq!(pending.left_out(), 0);
        }

        #[test]
        fn without_room_the_reads_that_are_left_out_are_counted(
            room in 0_usize..6,
            steps in prop::collection::vec(step(), 0..120),
        ) {
            let (pending, written) = run(room, &steps);
            prop_assert!(pending.keys() <= room);
            let written: i64 = written.values().sum();
            let counted: i64 = counts(&steps).values().sum();
            prop_assert_eq!(written + pending.reads() + pending.left_out(), counted);
        }

        #[test]
        fn a_batch_is_sorted_and_the_batches_of_a_flush_are_all_of_it(
            keys in prop::collection::vec(some_key(), 0..60),
            size in 1_usize..9,
        ) {
            let mut pending = PendingReads::new(MAX_KEYS);
            for key in &keys {
                pending.count(*key);
            }
            let whole = pending.batch(usize::MAX);
            prop_assert!(whole.is_sorted());
            let mut batches = Vec::new();
            while pending.keys() > 0 {
                let batch = pending.batch(size);
                prop_assert!(!batch.is_empty() && batch.len() <= size);
                pending.written(&batch);
                batches.extend(batch);
            }
            prop_assert_eq!(batches, whole);
            prop_assert!(pending.is_empty());
        }

        #[test]
        fn only_a_get_that_answered_200_or_304_is_ever_a_read(
            route in prop::sample::select(vec![Route::Post, Route::Page, Route::Other]),
            method in prop::sample::select(vec!["GET", "HEAD", "POST", "OPTIONS"]),
            preview in any::<bool>(),
            status in 100_u16..600,
        ) {
            let resource = counted(Answered { route, method, preview, status });
            let is_read = method == "GET" && !preview && (status == 200 || status == 304);
            prop_assert_eq!(resource, match route {
                Route::Post if is_read => Some(Resource::Post),
                Route::Page if is_read => Some(Resource::Page),
                _ => None,
            });
        }

        #[test]
        fn a_day_holds_the_instant_that_it_was_made_of(
            seconds in 1_700_000_000_i64..4_102_440_000,
        ) {
            let now = DateTime::from_timestamp(seconds, 0).expect("an instant");
            let day = ReadDay::of(now).expect("a day").midnight();
            let date = midnight_to_date(day).expect("a midnight");
            prop_assert_eq!(budapest::today(now), Ok(date));
            prop_assert!(day <= now && now - day < chrono::TimeDelta::hours(25));
        }
    }
}
