//! The two sign-in throttles (ADR 0023 §3): when failed attempts refuse the
//! next one, for how long, and what a failure does to the stored state.
//!
//! **Per account** ([`AccountThrottle`]):
//!
//! - After [`AccountThrottle::max_failures`] consecutive failures (5) the
//!   account is locked for `lock_secs` (1 minute). Each failure after a lock
//!   has ended doubles the next one (2, 4, 8 minutes), up to `max_lock_secs`
//!   (15 minutes).
//! - A success removes the counter, and so does a pause of `decay_secs`
//!   (24 hours) after the last failure.
//! - The counter belongs to what was typed, not to a stored account
//!   ([`ThrottleKey`]), so an address without an account is counted and
//!   locked exactly like one with an account.
//!
//! Only the number of failures and the instant of the last one are stored
//! ([`Failures`]). The end of a lock follows from them and the settings, so
//! no stored value can disagree with the rule, and a changed setting applies
//! to the locks that already run.
//!
//! A counter whose last failure lies more than `max_lock_secs` after "now"
//! was written while a clock ran ahead, and counts like none. Otherwise a
//! clock that was hours ahead for a moment would keep an address locked for
//! those hours after it was corrected.
//!
//! **Per client address** ([`AddressThrottle`]): a sliding window. Once
//! `max_failures` attempts (20) from one address have failed within
//! `window_secs` (15 minutes), its attempts are refused until the oldest of
//! those failures is that old. An IPv4 client is counted by its address and
//! an IPv6 client by its /64 network ([`client_network`]). The instants of
//! the failures are stored, and only those that can still matter. Unlike the
//! account's counter, a success clears nothing: otherwise someone with an
//! account of their own could sign in after every few guesses and never
//! reach the limit. A failure more than `window_secs` ahead of "now" is
//! ignored, as above.
//!
//! An attempt that either throttle refuses is not a failure, because nothing
//! was checked, so trying again too early makes nobody wait longer.
//!
//! **Which failures count** is one rule for both, a [`CountingSpan`] around
//! "now". The throttles judge a stored failure by it, and the purge removes
//! the rows that hold none inside it, so a purge changes no answer at its own
//! instant. A failure stored too far ahead is gone for good after a purge.
//! Without one, it would count once "now" came close enough to it.
//!
//! Every function takes "now" (ADR 0008 rule 1). `crate::models::login_throttle`
//! reads and writes the stored counters and decides nothing itself.

// `core::net`, not `std::net`, which `src/domain/` must not name (ADR 0008):
// the same address types, without the socket APIs.
use core::net::{IpAddr, Ipv6Addr};
use std::num::{NonZeroU16, NonZeroU32};

use chrono::{DateTime, TimeDelta, Utc};

use super::email_address::MAX_CHARS;

/// The configured rules of the per-account throttle,
/// `settings.login_throttle.account` (ADR 0023 §3).
///
/// Built only by [`AccountThrottle::new`], so the three durations are always
/// in order: `lock_secs <= max_lock_secs <= decay_secs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountThrottle {
    max_failures: NonZeroU16,
    lock_secs: NonZeroU32,
    max_lock_secs: NonZeroU32,
    decay_secs: NonZeroU32,
}

/// Why [`AccountThrottle::new`] refused its values. Each message starts with
/// the key that is at fault, below `settings.login_throttle.account`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AccountThrottleError {
    /// The longest lock is shorter than the first one.
    #[error(
        "max_lock_secs is {max_lock_secs}, less than lock_secs ({lock_secs}); the longest lock \
         cannot be shorter than the first one (ADR 0023 §3: 900 and 60)"
    )]
    MaxLockBelowLock {
        /// The configured `max_lock_secs`.
        max_lock_secs: NonZeroU32,
        /// The configured `lock_secs`.
        lock_secs: NonZeroU32,
    },
    /// The counter would be forgotten while its lock still runs.
    #[error(
        "decay_secs is {decay_secs}, less than max_lock_secs ({max_lock_secs}); the failures \
         would be forgotten before their lock ends (ADR 0023 §3: 86400 and 900)"
    )]
    DecayBelowMaxLock {
        /// The configured `decay_secs`.
        decay_secs: NonZeroU32,
        /// The configured `max_lock_secs`.
        max_lock_secs: NonZeroU32,
    },
}

/// The stored counter of one [`ThrottleKey`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failures {
    /// How many attempts failed in a row; 0 is the same as no counter.
    pub count: u32,
    /// When the last of them failed, on the app clock.
    pub last_failed_at: DateTime<Utc>,
}

/// What one counted failure did, for the activity log and the metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountedFailure {
    /// The counter of its key, this failure included.
    pub failures: Failures,
    /// Whether it locked its key. Every failure from the limit on does.
    pub locks_account: bool,
    /// Whether it filled the window of its client address. Always `false`
    /// for an attempt without an address.
    pub locks_address: bool,
}

/// The instants at which a stored failure counts, as seen from one "now".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountingSpan {
    /// A failure at this instant or earlier is forgotten.
    pub after: DateTime<Utc>,
    /// The last instant that counts. It is ahead of "now": the module
    /// documentation says why a failure further ahead does not count.
    pub until: DateTime<Utc>,
}

impl CountingSpan {
    /// The span around `now`.
    ///
    /// - `now`: the instant of the attempt or the purge.
    /// - `age_secs`: the age at which a failure is forgotten.
    /// - `ahead_secs`: how far ahead of `now` a failure still counts.
    fn around(now: DateTime<Utc>, age_secs: NonZeroU32, ahead_secs: NonZeroU32) -> Self {
        let age = TimeDelta::seconds(i64::from(age_secs.get()));
        Self {
            after: now
                .checked_sub_signed(age)
                .unwrap_or(DateTime::<Utc>::MIN_UTC),
            until: later(now, TimeDelta::seconds(i64::from(ahead_secs.get()))),
        }
    }

    /// Whether a failure at `at` counts.
    ///
    /// - `at`: the instant of the stored failure.
    #[must_use]
    pub fn contains(self, at: DateTime<Utc>) -> bool {
        self.after < at && at <= self.until
    }
}

/// The most failures a counter holds: the largest value of the `integer`
/// column that stores it. The lock has long reached its longest by then.
pub const MAX_COUNT: u32 = i32::MAX.unsigned_abs();

/// A lock that still runs, of an account or of a client address whose window
/// is full: no attempt is checked before it ends.
///
/// The lock that ends later is the greater one, and no lock (`None`) is less
/// than any, so `max` of two `Option<Locked>` is the one to wait for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Locked {
    /// When the lock ends; an attempt at this instant is checked again.
    pub until: DateTime<Utc>,
}

impl Locked {
    /// The whole seconds a client has to wait, for the `Retry-After` header:
    /// the time left, rounded up, and at least 1.
    ///
    /// - `now`: the instant of the refused attempt.
    ///
    /// Rounded up, so that a client that waits exactly this long finds the
    /// lock over.
    #[must_use]
    pub fn retry_after_secs(self, now: DateTime<Utc>) -> u64 {
        let left = self.until - now;
        let partial = i64::from(left.subsec_nanos() > 0);
        u64::try_from(left.num_seconds() + partial).map_or(1, |secs| secs.max(1))
    }
}

impl AccountThrottle {
    /// Checks the configured rules.
    ///
    /// - `max_failures`: the consecutive failures that lock the account.
    /// - `lock_secs`: how long the first lock lasts.
    /// - `max_lock_secs`: the longest a doubled lock gets.
    /// - `decay_secs`: how long after the last failure the counter is
    ///   forgotten.
    ///
    /// # Errors
    ///
    /// [`AccountThrottleError`] when `max_lock_secs` is below `lock_secs`, or
    /// `decay_secs` below `max_lock_secs`.
    pub fn new(
        max_failures: NonZeroU16,
        lock_secs: NonZeroU32,
        max_lock_secs: NonZeroU32,
        decay_secs: NonZeroU32,
    ) -> Result<Self, AccountThrottleError> {
        if max_lock_secs < lock_secs {
            return Err(AccountThrottleError::MaxLockBelowLock {
                max_lock_secs,
                lock_secs,
            });
        }
        if decay_secs < max_lock_secs {
            return Err(AccountThrottleError::DecayBelowMaxLock {
                decay_secs,
                max_lock_secs,
            });
        }
        Ok(Self {
            max_failures,
            lock_secs,
            max_lock_secs,
            decay_secs,
        })
    }

    /// The consecutive failures that lock the account.
    #[must_use]
    pub fn max_failures(self) -> u32 {
        u32::from(self.max_failures.get())
    }

    /// How long the lock after the `count`th consecutive failure lasts, or
    /// `None` when that failure does not lock.
    ///
    /// - `count`: the consecutive failures so far, the last one included.
    #[must_use]
    pub fn lock_duration(self, count: u32) -> Option<TimeDelta> {
        let doublings = count.checked_sub(self.max_failures())?;
        // A `u32` shifted by 32 bits still fits a `u64`, and 32 doublings of
        // one second are longer than any cap, so further ones change nothing.
        let doubled = u64::from(self.lock_secs.get()) << doublings.min(32);
        // Only a value above the cap can fail to fit a `u32`.
        let secs = u32::try_from(doubled).map_or(self.max_lock_secs.get(), |secs| {
            secs.min(self.max_lock_secs.get())
        });
        Some(TimeDelta::seconds(i64::from(secs)))
    }

    /// When the last failure of a counter must lie for the counter to count
    /// at `now`: less than `decay_secs` ago, and at most `max_lock_secs`
    /// ahead.
    ///
    /// - `now`: the instant of the attempt or the purge.
    #[must_use]
    pub fn counting(self, now: DateTime<Utc>) -> CountingSpan {
        CountingSpan::around(now, self.decay_secs, self.max_lock_secs)
    }

    /// `failures`, unless they no longer count at `now`
    /// ([`AccountThrottle::counting`]).
    ///
    /// - `failures`: the stored counter, or `None` when there is none.
    /// - `now`: the instant of the attempt.
    fn current(self, failures: Option<Failures>, now: DateTime<Utc>) -> Option<Failures> {
        let counting = self.counting(now);
        failures.filter(|failures| counting.contains(failures.last_failed_at))
    }

    /// The lock that still runs at `now`, if any.
    ///
    /// - `failures`: the stored counter, or `None` when there is none.
    /// - `now`: the instant of the attempt.
    ///
    /// An attempt whose `now` is up to `max_lock_secs` before the last
    /// failure (it began earlier and took longer, or another replica's clock
    /// is ahead) sees the lock as well. No lock therefore has more than twice
    /// `max_lock_secs` left.
    #[must_use]
    pub fn locked(self, failures: Option<Failures>, now: DateTime<Utc>) -> Option<Locked> {
        let failures = self.current(failures, now)?;
        let until = later(failures.last_failed_at, self.lock_duration(failures.count)?);
        (now < until).then_some(Locked { until })
    }

    /// The counter after one more failure at `now`.
    ///
    /// - `failures`: the stored counter, or `None` when there is none.
    /// - `now`: the instant of the failed attempt.
    ///
    /// A counter whose last failure is `decay_secs` old or older, or more
    /// than `max_lock_secs` ahead, starts again at 1. In every other case
    /// `last_failed_at` never moves back, so an attempt that began earlier
    /// cannot shorten a lock.
    #[must_use]
    pub fn after_failure(self, failures: Option<Failures>, now: DateTime<Utc>) -> Failures {
        match self.current(failures, now) {
            Some(failures) => Failures {
                count: failures.count.saturating_add(1).min(MAX_COUNT),
                last_failed_at: failures.last_failed_at.max(now),
            },
            None => Failures {
                count: 1,
                last_failed_at: now,
            },
        }
    }
}

/// The client addresses that share one window of the per-address throttle:
/// one IPv4 address, or one IPv6 /64 network. [`client_network`] makes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientNetwork {
    /// The IPv4 address, or the first address of the IPv6 network.
    pub address: IpAddr,
    /// The length of the network's prefix in bits: 32 for IPv4, 64 for IPv6.
    pub prefix: u8,
}

/// What the per-address throttle counts the client at `address` on
/// (ADR 0023 §3, as amended by ADR 0050 §3).
///
/// - `address`: the client's full address.
///
/// An IPv4 client is counted by its address, and an IPv6 client by its /64
/// network, because one IPv6 connection usually gets a whole /64. An IPv4
/// address in its IPv6 form (`::ffff:192.0.2.1`) is that IPv4 address: as an
/// IPv6 one it would share `::/64` with every other.
///
/// Only the throttle groups addresses. What people read, such as the `ip` of
/// an activity entry, keeps the full one.
#[must_use]
pub fn client_network(address: IpAddr) -> ClientNetwork {
    match address.to_canonical() {
        IpAddr::V4(host) => ClientNetwork {
            address: host.into(),
            prefix: 32,
        },
        IpAddr::V6(host) => {
            let [a, b, c, d, ..] = host.segments();
            ClientNetwork {
                address: Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0).into(),
                prefix: 64,
            }
        }
    }
}

/// The configured rules of the per-address throttle,
/// `settings.login_throttle.address` (ADR 0023 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddressThrottle {
    max_failures: NonZeroU16,
    window_secs: NonZeroU32,
}

impl AddressThrottle {
    /// The rules from the configured values, every one of which is valid.
    ///
    /// - `max_failures`: the failures that fill the window.
    /// - `window_secs`: how long a failure counts.
    #[must_use]
    pub const fn new(max_failures: NonZeroU16, window_secs: NonZeroU32) -> Self {
        Self {
            max_failures,
            window_secs,
        }
    }

    /// How long a failure counts.
    fn window(self) -> TimeDelta {
        TimeDelta::seconds(i64::from(self.window_secs.get()))
    }

    /// When a failure must lie to count at `now`: less than `window_secs`
    /// ago, and at most `window_secs` ahead.
    ///
    /// - `now`: the instant of the attempt or the purge.
    #[must_use]
    pub fn counting(self, now: DateTime<Utc>) -> CountingSpan {
        CountingSpan::around(now, self.window_secs, self.window_secs)
    }

    /// The failures that count at `now` ([`AddressThrottle::counting`]),
    /// oldest first.
    ///
    /// - `failed_at`: the stored failures, in any order.
    /// - `now`: the instant of the attempt.
    fn current(self, failed_at: &[DateTime<Utc>], now: DateTime<Utc>) -> Vec<DateTime<Utc>> {
        let counting = self.counting(now);
        let mut current: Vec<_> = failed_at
            .iter()
            .copied()
            .filter(|&at| counting.contains(at))
            .collect();
        current.sort_unstable();
        current
    }

    /// The newest `max_failures` of `sorted`, or all of them when there are
    /// fewer: the older ones decide nothing.
    ///
    /// - `sorted`: failures, oldest first.
    fn newest(self, sorted: &[DateTime<Utc>]) -> &[DateTime<Utc>] {
        let limit = usize::from(self.max_failures.get());
        &sorted[sorted.len().saturating_sub(limit)..]
    }

    /// The lock of a client address whose window is full at `now`, if it is.
    /// It ends when the window has room again.
    ///
    /// - `failed_at`: the stored failures of its [`client_network`], in any
    ///   order; empty when there are none.
    /// - `now`: the instant of the attempt.
    ///
    /// As for an account, an attempt that began before the last failure sees
    /// the lock as well, so no lock has more than twice `window_secs` left.
    #[must_use]
    pub fn locked(self, failed_at: &[DateTime<Utc>], now: DateTime<Utc>) -> Option<Locked> {
        let current = self.current(failed_at, now);
        let newest = self.newest(&current);
        if newest.len() < usize::from(self.max_failures.get()) {
            return None;
        }
        let until = later(*newest.first()?, self.window());
        (now < until).then_some(Locked { until })
    }

    /// The failures to store after one more at `now`, oldest first: those
    /// that still count, at most `max_failures` of them.
    ///
    /// - `failed_at`: the stored failures of the client's [`client_network`],
    ///   in any order.
    /// - `now`: the instant of the failed attempt.
    #[must_use]
    pub fn after_failure(
        self,
        failed_at: &[DateTime<Utc>],
        now: DateTime<Utc>,
    ) -> Vec<DateTime<Utc>> {
        let mut after = self.current(failed_at, now);
        after.push(now);
        after.sort_unstable();
        self.newest(&after).to_vec()
    }
}

/// `instant` plus `delta`, or the end of chrono's range when that is past
/// it.
fn later(instant: DateTime<Utc>, delta: TimeDelta) -> DateTime<Utc> {
    instant
        .checked_add_signed(delta)
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

/// What a throttle counter counts: the e-mail address that an attempt named,
/// or the reset link that it tried to use.
///
/// The text goes to PostgreSQL, which folds it with `lower()` and stores
/// only its SHA-256 (`crate::models::login_throttle` says why). It starts
/// with the kind of secret it guards, so that a reset link's counter can
/// never be a typed address's (ADR 0023 §3).
///
/// An address's key holds what the caller typed, which may be anything, a
/// password in the wrong field included: never log a key.
// No `Debug`, so that it cannot be logged by mistake.
#[derive(Clone)]
pub struct ThrottleKey(String);

impl ThrottleKey {
    /// The counter of the account that has, or would have, the address
    /// `email`.
    ///
    /// - `email`: the address as typed, or an account's stored one.
    ///
    /// No account has an address that
    /// [`super::email_address::can_be_an_accounts`] refuses, but its attempts
    /// are counted like any other's:
    ///
    /// - U+0000, which PostgreSQL `text` cannot hold, becomes U+FFFD;
    /// - an address above [`MAX_CHARS`] characters is cut one character past
    ///   that limit. PostgreSQL then never folds and hashes megabytes for an
    ///   attempt that the throttle is about to refuse. The cut address is
    ///   still too long to be an account's, so it shares a counter only with
    ///   other such addresses.
    #[must_use]
    pub fn email(email: &str) -> Self {
        let typed = email.chars().take(MAX_CHARS + 1);
        let bindable = typed.map(|c| if c == '\0' { '\u{fffd}' } else { c });
        Self("email:".chars().chain(bindable).collect())
    }

    /// The counter of the reset link whose token has the SHA-256
    /// `token_sha256`, whether such a link was ever issued or not.
    ///
    /// - `token_sha256`: `super::credentials::reset_token_sha256` of the token
    ///   as sent.
    ///
    /// Hex in lower case, which `lower()` leaves as it is: folding base64
    /// would give two tokens one counter.
    #[must_use]
    pub fn reset_link(token_sha256: [u8; 32]) -> Self {
        use std::fmt::Write as _;
        let mut key = String::from("reset_link:");
        for byte in token_sha256 {
            // Writing to a String cannot fail.
            let _ = write!(key, "{byte:02x}");
        }
        Self(key)
    }

    /// The text to bind as the query parameter.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use core::net::Ipv4Addr;

    use proptest::prelude::*;

    use super::*;

    /// Rules from plain numbers, each at least 1.
    fn rules(
        max_failures: u16,
        lock: u32,
        max_lock: u32,
        decay: u32,
    ) -> Result<AccountThrottle, AccountThrottleError> {
        let secs = |value| NonZeroU32::new(value).expect("positive");
        AccountThrottle::new(
            NonZeroU16::new(max_failures).expect("positive"),
            secs(lock),
            secs(max_lock),
            secs(decay),
        )
    }

    /// The values of ADR 0023 §3.
    fn adr() -> AccountThrottle {
        rules(5, 60, 900, 86_400).expect("valid")
    }

    fn at(rfc3339: &str) -> DateTime<Utc> {
        rfc3339.parse().expect("RFC 3339")
    }

    fn start() -> DateTime<Utc> {
        at("2026-12-07T08:00:00Z")
    }

    #[test]
    fn the_fifth_failure_locks_for_a_minute_and_later_ones_double_it_to_fifteen() {
        let minutes: Vec<Option<i64>> = (0..=11)
            .map(|count| adr().lock_duration(count).map(|lock| lock.num_minutes()))
            .collect();
        let locks = [1, 2, 4, 8, 15, 15, 15].map(Some);
        assert_eq!(minutes[..5], [None; 5]);
        assert_eq!(minutes[5..], locks);
        assert_eq!(
            adr().lock_duration(u32::MAX),
            Some(TimeDelta::minutes(15)),
            "the cap holds for any count"
        );
        assert_eq!(adr().max_failures(), 5);
    }

    #[test]
    fn a_lock_runs_up_to_its_last_instant() {
        let failures = Some(Failures {
            count: 5,
            last_failed_at: start(),
        });
        let until = start() + TimeDelta::minutes(1);
        for (now, expected) in [
            // A last failure too far ahead: a clock ran ahead.
            (
                start() - TimeDelta::minutes(15) - TimeDelta::nanoseconds(1),
                None,
            ),
            // An attempt that began before the failure that locked.
            (start() - TimeDelta::minutes(15), Some(Locked { until })),
            (start() - TimeDelta::seconds(3), Some(Locked { until })),
            (start(), Some(Locked { until })),
            (until - TimeDelta::nanoseconds(1), Some(Locked { until })),
            (until, None),
            (until + TimeDelta::days(1), None),
        ] {
            assert_eq!(adr().locked(failures, now), expected, "{now}");
        }
        assert_eq!(adr().locked(None, start()), None);
        let four = Failures {
            count: 4,
            last_failed_at: start(),
        };
        assert_eq!(adr().locked(Some(four), start()), None);
    }

    #[test]
    fn the_counter_is_forgotten_a_day_after_the_last_failure() {
        let failures = Failures {
            count: 7,
            last_failed_at: start(),
        };
        let day = start() + TimeDelta::days(1);
        for (now, count) in [(day - TimeDelta::nanoseconds(1), 8), (day, 1)] {
            assert_eq!(
                adr().after_failure(Some(failures), now),
                Failures {
                    count,
                    last_failed_at: now
                },
                "{now}"
            );
        }
        // The neutral counter of a new row counts like none.
        let neutral = Failures {
            count: 0,
            last_failed_at: start(),
        };
        assert_eq!(
            adr().after_failure(Some(neutral), start()),
            adr().after_failure(None, start())
        );
    }

    #[test]
    fn a_failure_stamped_by_a_clock_that_ran_ahead_is_forgotten() {
        // Counted three hours ahead, before the clock was corrected.
        let ahead = Failures {
            count: 9,
            last_failed_at: start() + TimeDelta::hours(3),
        };
        assert_eq!(adr().locked(Some(ahead), start()), None);
        assert_eq!(
            adr().after_failure(Some(ahead), start()),
            Failures {
                count: 1,
                last_failed_at: start()
            }
        );
        // Up to the longest lock ahead it counts, and stays where it is.
        let slightly = Failures {
            last_failed_at: start() + TimeDelta::minutes(15),
            ..ahead
        };
        assert_eq!(
            adr().after_failure(Some(slightly), start()),
            Failures {
                count: 10,
                ..slightly
            }
        );
    }

    #[test]
    fn a_failure_counts_inside_its_span_only() {
        let (nano, quarter) = (TimeDelta::nanoseconds(1), TimeDelta::minutes(15));
        let account = adr().counting(start());
        let address = window(20, 900).counting(start());
        for (span, age) in [(account, TimeDelta::days(1)), (address, quarter)] {
            let (after, until) = (start() - age, start() + quarter);
            assert_eq!(span, CountingSpan { after, until });
            for (at, counts) in [
                (after, false),
                (after + nano, true),
                (start(), true),
                (until, true),
                (until + nano, false),
            ] {
                assert_eq!(span.contains(at), counts, "{at}, age {age}");
            }
        }
    }

    #[test]
    fn retry_after_is_the_time_left_rounded_up_and_never_zero() {
        let locked = Locked {
            until: start() + TimeDelta::minutes(1),
        };
        for (elapsed, secs) in [
            (TimeDelta::zero(), 60),
            (TimeDelta::nanoseconds(1), 60),
            (TimeDelta::milliseconds(500), 60),
            (TimeDelta::seconds(1), 59),
            (TimeDelta::milliseconds(59_999), 1),
            // Not a running lock any more; the header still names a wait.
            (TimeDelta::minutes(1), 1),
            (TimeDelta::minutes(5), 1),
            // An attempt that began before the failure that locked.
            (TimeDelta::milliseconds(-1500), 62),
        ] {
            assert_eq!(
                locked.retry_after_secs(start() + elapsed),
                secs,
                "{elapsed}"
            );
        }
    }

    #[test]
    fn durations_out_of_order_are_refused_with_their_key() {
        for (refused, message) in [
            (
                rules(5, 60, 59, 86_400),
                "max_lock_secs is 59, less than lock_secs (60);",
            ),
            (
                rules(5, 60, 900, 899),
                "decay_secs is 899, less than max_lock_secs (900);",
            ),
        ] {
            let error = refused.expect_err(message).to_string();
            assert!(error.starts_with(message), "{error}");
        }
        assert!(rules(1, 60, 60, 60).is_ok());
    }

    #[test]
    fn a_key_names_its_kind_and_can_always_be_bound() {
        for (email, key) in [
            ("Szerkeszto@example.test", "email:Szerkeszto@example.test"),
            ("", "email:"),
            ("a\0b@example.test", "email:a\u{fffd}b@example.test"),
        ] {
            assert_eq!(ThrottleKey::email(email).as_str(), key, "{email:?}");
        }
    }

    #[test]
    fn a_reset_links_key_is_the_hash_in_lower_case_hex() {
        let mut sha256 = [0xab; 32];
        sha256[0] = 0x07;
        assert_eq!(
            ThrottleKey::reset_link(sha256).as_str(),
            format!("reset_link:07{}", "ab".repeat(31))
        );
    }

    #[test]
    fn an_address_too_long_for_an_account_is_cut_past_the_limit() {
        // `ű` has two bytes: the limit counts characters.
        let longest = "ű".repeat(MAX_CHARS);
        let key = |email: &str| ThrottleKey::email(email).as_str().to_owned();
        assert_eq!(key(&longest), format!("email:{longest}"));
        let one_more = format!("{longest}ű");
        assert_eq!(key(&one_more), format!("email:{one_more}"));
        assert_eq!(key(&one_more.repeat(1000)), key(&one_more));
    }

    /// Per-address rules from plain numbers, each at least 1.
    fn window(max_failures: u16, secs: u32) -> AddressThrottle {
        AddressThrottle::new(
            NonZeroU16::new(max_failures).expect("positive"),
            NonZeroU32::new(secs).expect("positive"),
        )
    }

    #[test]
    fn an_ipv4_client_is_counted_by_its_address_and_an_ipv6_client_by_its_64() {
        for (address, network, prefix) in [
            ("192.0.2.1", "192.0.2.1", 32),
            ("192.0.2.2", "192.0.2.2", 32),
            // An IPv4 address in its IPv6 form.
            ("::ffff:192.0.2.1", "192.0.2.1", 32),
            // The first and the last address of one /64, and its neighbours.
            ("2001:db8:0:7::", "2001:db8:0:7::", 64),
            ("2001:db8:0:7:ffff:ffff:ffff:ffff", "2001:db8:0:7::", 64),
            ("2001:db8:0:6:ffff:ffff:ffff:ffff", "2001:db8:0:6::", 64),
            ("2001:db8:0:8::", "2001:db8:0:8::", 64),
            ("::1", "::", 64),
        ] {
            let parse = |text: &str| text.parse::<IpAddr>().expect("an address");
            assert_eq!(
                client_network(parse(address)),
                ClientNetwork {
                    address: parse(network),
                    prefix
                },
                "{address}"
            );
        }
    }

    #[test]
    fn twenty_failures_in_fifteen_minutes_fill_the_window_of_an_address() {
        // ADR 0023 §3, with one failure every 30 seconds.
        let rules = window(20, 900);
        let mut failed_at = Vec::new();
        let mut now = start();
        for attempt in 1..=20 {
            assert_eq!(rules.locked(&failed_at, now), None, "attempt {attempt}");
            failed_at = rules.after_failure(&failed_at, now);
            now += TimeDelta::seconds(30);
        }
        // Full until the first failure is 15 minutes old, and no longer.
        let until = start() + TimeDelta::minutes(15);
        for at in [now, until - TimeDelta::nanoseconds(1)] {
            assert_eq!(rules.locked(&failed_at, at), Some(Locked { until }), "{at}");
        }
        assert_eq!(rules.locked(&failed_at, until), None);
        // There is room for one: the next failure fills the window until the
        // second one is 15 minutes old. The first is no longer stored.
        failed_at = rules.after_failure(&failed_at, until);
        assert_eq!(failed_at.len(), 20);
        assert_eq!(failed_at[0], start() + TimeDelta::seconds(30));
        let next = until + TimeDelta::seconds(30);
        assert_eq!(
            rules.locked(&failed_at, until),
            Some(Locked { until: next })
        );
        assert_eq!(rules.locked(&failed_at, next), None);
    }

    #[test]
    fn an_address_failure_stamped_by_a_clock_that_ran_ahead_is_forgotten() {
        let rules = window(1, 900);
        let quarter = TimeDelta::minutes(15);
        // Up to one window ahead it counts; further ahead it does not.
        let ahead = start() + quarter;
        assert_eq!(
            rules.locked(&[ahead], start()),
            Some(Locked {
                until: ahead + quarter
            })
        );
        let too_far = [ahead + TimeDelta::nanoseconds(1)];
        assert_eq!(rules.locked(&too_far, start()), None);
        assert_eq!(rules.after_failure(&too_far, start()), [start()]);
    }

    #[test]
    fn a_lowered_limit_applies_to_the_failures_already_stored() {
        // Four stored failures, a minute apart, under a limit that is now 2.
        let failed_at = [0, 1, 2, 3].map(|minute| start() + TimeDelta::minutes(minute));
        let rules = window(2, 900);
        let until = failed_at[2] + TimeDelta::minutes(15);
        assert_eq!(
            rules.locked(&failed_at, failed_at[3]),
            Some(Locked { until })
        );
        assert_eq!(rules.locked(&failed_at, until), None);
    }

    #[test]
    fn the_later_of_two_locks_is_the_one_to_wait_for() {
        let short = Some(Locked { until: start() });
        let long = Some(Locked {
            until: start() + TimeDelta::seconds(1),
        });
        assert_eq!(short.max(long), long);
        assert_eq!(long.max(None), long);
        assert_eq!(None.max(short), short);
    }

    /// Any valid rules.
    fn any_rules() -> impl Strategy<Value = AccountThrottle> {
        (1..=u16::MAX, prop::array::uniform3(1..=u32::MAX)).prop_map(|(max_failures, mut secs)| {
            secs.sort_unstable();
            rules(max_failures, secs[0], secs[1], secs[2]).expect("in order")
        })
    }

    /// Any instant chrono can hold, the ends of its range included.
    fn any_instant() -> impl Strategy<Value = DateTime<Utc>> {
        prop_oneof![
            Just(DateTime::<Utc>::MIN_UTC),
            Just(DateTime::<Utc>::MAX_UTC),
            (
                DateTime::<Utc>::MIN_UTC.timestamp()..=DateTime::<Utc>::MAX_UTC.timestamp(),
                0..1_000_000_000_u32,
            )
                .prop_map(|(secs, nanos)| {
                    DateTime::from_timestamp(secs, nanos).expect("in range")
                }),
        ]
    }

    fn any_failures() -> impl Strategy<Value = Option<Failures>> {
        prop::option::of(
            (any::<u32>(), any_instant()).prop_map(|(count, last_failed_at)| Failures {
                count,
                last_failed_at,
            }),
        )
    }

    /// A counter, and an attempt at most 200 years from its last failure:
    /// longer than any lock, and close enough that many of the locks run.
    fn counter_and_attempt() -> impl Strategy<Value = (Failures, DateTime<Utc>)> {
        (
            any::<u32>(),
            -6_000_000_000..=6_000_000_000_i64,
            0..1_000_000_000_i64,
        )
            .prop_map(|(count, secs, nanos)| {
                let failures = Failures {
                    count,
                    last_failed_at: start(),
                };
                let distance = TimeDelta::seconds(secs) + TimeDelta::nanoseconds(nanos);
                (failures, start() + distance)
            })
    }

    proptest! {
        #[test]
        fn rules_are_accepted_exactly_when_the_durations_are_in_order(
            max_failures in 1..=u16::MAX,
            lock in 1..=1000_u32,
            max_lock in 1..=1000_u32,
            decay in 1..=1000_u32,
        ) {
            prop_assert_eq!(
                rules(max_failures, lock, max_lock, decay).is_ok(),
                lock <= max_lock && max_lock <= decay
            );
        }

        #[test]
        fn a_lock_never_shrinks_with_another_failure_and_stays_in_its_bounds(
            rules in any_rules(),
            count in any::<u32>(),
        ) {
            let lock = rules.lock_duration(count);
            prop_assert_eq!(lock.is_some(), count >= rules.max_failures());
            if let Some(lock) = lock {
                prop_assert!(lock >= TimeDelta::seconds(rules.lock_secs.get().into()));
                prop_assert!(lock <= TimeDelta::seconds(rules.max_lock_secs.get().into()));
            }
            prop_assert!(rules.lock_duration(count.saturating_add(1)) >= lock);
        }

        #[test]
        fn a_failure_counts_one_more_or_starts_again(
            rules in any_rules(),
            failures in any_failures(),
            now in any_instant(),
        ) {
            let after = rules.after_failure(failures, now);
            let before = failures.map_or(0, |failures| failures.count);
            prop_assert!(after.count == 1 || after.count == before.saturating_add(1).min(MAX_COUNT));
            prop_assert!((1..=MAX_COUNT).contains(&after.count));
            prop_assert!(after.last_failed_at >= now);
        }

        #[test]
        fn a_counted_failure_never_moves_the_last_one_back(
            rules in any_rules(),
            (failures, now) in counter_and_attempt(),
        ) {
            let after = rules.after_failure(Some(failures), now);
            let max_lock = TimeDelta::seconds(rules.max_lock_secs.get().into());
            if failures.last_failed_at - now <= max_lock {
                prop_assert!(after.last_failed_at >= failures.last_failed_at);
            } else {
                prop_assert_eq!(after, rules.after_failure(None, now));
            }
        }

        #[test]
        fn exactly_the_configured_number_of_failures_locks(
            max_failures in 1..=40_u16,
            now in (0..4_000_000_000_i64).prop_map(|secs| {
                DateTime::from_timestamp(secs, 0).expect("in range")
            }),
        ) {
            let rules = rules(max_failures, 60, 900, 86_400).expect("valid");
            let mut failures = None;
            for attempt in 1..=max_failures {
                prop_assert_eq!(rules.locked(failures, now), None, "attempt {}", attempt);
                failures = Some(rules.after_failure(failures, now));
            }
            let until = now + TimeDelta::minutes(1);
            prop_assert_eq!(rules.locked(failures, now), Some(Locked { until }));
            prop_assert_eq!(rules.locked(failures, until), None);
        }

        #[test]
        fn waiting_retry_after_ends_the_lock(
            rules in any_rules(),
            (failures, now) in counter_and_attempt(),
        ) {
            if let Some(locked) = rules.locked(Some(failures), now) {
                let wait = locked.retry_after_secs(now);
                prop_assert!((1..=2 * u64::from(rules.max_lock_secs.get())).contains(&wait));
                let waited = now + TimeDelta::seconds(i64::try_from(wait).expect("in range"));
                prop_assert!(waited >= locked.until);
                // One second less is not enough.
                prop_assert!(waited - TimeDelta::seconds(1) < locked.until);
            }
        }

        #[test]
        fn any_counter_at_any_instant_is_judged_without_a_panic(
            rules in any_rules(),
            failures in any_failures(),
            now in any_instant(),
        ) {
            if let Some(locked) = rules.locked(failures, now) {
                prop_assert!(locked.until > now);
                prop_assert!(locked.retry_after_secs(now) >= 1);
            }
        }

        #[test]
        fn a_failure_outside_its_span_is_judged_like_none(
            account in any_rules(),
            (failures, now) in counter_and_attempt(),
            max_failures in 1..=4_u16,
            secs in 1..=u32::MAX,
        ) {
            // So removing it, as the purge does, changes no answer at `now`.
            if !account.counting(now).contains(failures.last_failed_at) {
                prop_assert_eq!(account.locked(Some(failures), now), None);
                prop_assert_eq!(
                    account.after_failure(Some(failures), now),
                    account.after_failure(None, now)
                );
            }
            let address = window(max_failures, secs);
            let failed_at = vec![failures.last_failed_at; max_failures.into()];
            if !address.counting(now).contains(failures.last_failed_at) {
                prop_assert_eq!(address.locked(&failed_at, now), None);
                prop_assert_eq!(address.after_failure(&failed_at, now), [now]);
            }
        }

        #[test]
        fn two_ipv6_clients_share_a_window_exactly_when_they_share_a_64(
            // Not `::/64`, which holds the IPv4 addresses in their IPv6 form.
            network in 1..=u64::MAX,
            other_bit in 0..64_u32,
            hosts in prop::array::uniform2(any::<u64>()),
        ) {
            let counted = |network: u64, host: u64| {
                let bits = (u128::from(network) << 64) | u128::from(host);
                client_network(Ipv6Addr::from_bits(bits).into())
            };
            let start = Ipv6Addr::from_bits(u128::from(network) << 64);
            let first = counted(network, hosts[0]);
            prop_assert_eq!(first, counted(network, hosts[1]));
            prop_assert_eq!(first, ClientNetwork { address: start.into(), prefix: 64 });
            // The numerically next network, and one that differs in any bit.
            for other in [network.wrapping_add(1), network ^ (1 << other_bit)] {
                prop_assert_ne!(first, counted(other, hosts[0]));
                prop_assert_ne!(first, counted(other, hosts[1]));
            }
        }

        #[test]
        fn an_ipv4_client_is_counted_alone_in_either_form(bits in any::<u32>()) {
            let host = Ipv4Addr::from_bits(bits);
            let alone = ClientNetwork { address: host.into(), prefix: 32 };
            prop_assert_eq!(client_network(host.into()), alone);
            prop_assert_eq!(client_network(host.to_ipv6_mapped().into()), alone);
        }

        #[test]
        fn an_address_fails_at_most_the_limit_in_any_window(
            max_failures in 1..=6_u16,
            secs in 1..=60_u32,
            pauses in prop::collection::vec(0..=30_000_i64, 0..80),
        ) {
            // Attempts that all fail, against a list of every failure so far.
            let rules = window(max_failures, secs);
            let length = TimeDelta::seconds(secs.into());
            let mut all = Vec::new();
            let mut stored = Vec::new();
            let mut now = start();
            for pause in pauses {
                now += TimeDelta::milliseconds(pause);
                let counted = all.iter().filter(|&&at| now - at < length).count();
                let locked = rules.locked(&stored, now);
                prop_assert_eq!(locked.is_some(), counted >= usize::from(max_failures));
                if let Some(Locked { until }) = locked {
                    // The wait ends exactly when there is room again.
                    prop_assert!(until > now && until <= now + length);
                    prop_assert!(rules.locked(&stored, until).is_none());
                    prop_assert!(
                        rules.locked(&stored, until - TimeDelta::nanoseconds(1)).is_some()
                    );
                } else {
                    all.push(now);
                    stored = rules.after_failure(&stored, now);
                    prop_assert!(stored.len() <= usize::from(max_failures));
                    prop_assert_eq!(stored.last(), Some(&now));
                }
            }
        }

        #[test]
        fn any_stored_failures_at_any_instant_are_judged_without_a_panic(
            max_failures in 1..=4_u16,
            secs in 1..=u32::MAX,
            mut failed_at in prop::collection::vec(any_instant(), 0..10),
            now in any_instant(),
        ) {
            let rules = window(max_failures, secs);
            let locked = rules.locked(&failed_at, now);
            if let Some(locked) = locked {
                let wait = locked.retry_after_secs(now);
                prop_assert!((1..=2 * u64::from(secs)).contains(&wait));
            }
            let after = rules.after_failure(&failed_at, now);
            prop_assert!(after.contains(&now) || after.len() == usize::from(max_failures));
            prop_assert!(after.is_sorted());
            // The stored order does not matter.
            failed_at.reverse();
            prop_assert_eq!(rules.locked(&failed_at, now), locked);
            prop_assert_eq!(rules.after_failure(&failed_at, now), after);
        }

        #[test]
        fn a_key_holds_no_u0000_and_keeps_every_other_character(email in any::<String>()) {
            let key = ThrottleKey::email(&email);
            prop_assert!(!key.as_str().contains('\0'));
            prop_assert_eq!(key.as_str().chars().count(), "email:".len() + email.chars().count());
            if !email.contains('\0') {
                prop_assert_eq!(key.as_str(), format!("email:{email}"));
            }
        }

        /// A reset link's key keeps every bit of its hash through PostgreSQL's
        /// `lower()`, and is never an address's key.
        #[test]
        fn a_reset_links_key_keeps_its_hash_and_its_kind(
            sha256 in any::<[u8; 32]>(),
            other in any::<[u8; 32]>(),
        ) {
            let key = ThrottleKey::reset_link(sha256);
            let hex = key.as_str().strip_prefix("reset_link:");
            prop_assert!(hex.is_some(), "{}", key.as_str());
            let hex = hex.unwrap_or_default();
            prop_assert_eq!(hex.len(), 64);
            prop_assert!(hex.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
            let decoded = (0..32)
                .map(|at| u8::from_str_radix(hex.get(2 * at..2 * at + 2).unwrap_or_default(), 16))
                .collect::<Result<Vec<u8>, _>>();
            prop_assert_eq!(decoded, Ok(sha256.to_vec()));
            // PostgreSQL folds a key with `lower()`, which leaves lower-case
            // ASCII as it is.
            prop_assert_eq!(key.as_str().to_lowercase(), key.as_str());
            prop_assert!(!key.as_str().starts_with("email:"));
            let other_key = ThrottleKey::reset_link(other);
            prop_assert_eq!(other_key.as_str() == key.as_str(), other == sha256);
        }
    }
}
