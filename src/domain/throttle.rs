//! The per-account sign-in throttle (ADR 0023 §3): when an account is
//! locked, for how long, and what a failure does to its counter.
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
//! Every function takes "now" (ADR 0008 rule 1). `crate::models::login_throttle`
//! reads and writes the stored counters and decides nothing itself.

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

/// The most failures a counter holds: the largest value of the `integer`
/// column that stores it. The lock has long reached its longest by then.
pub const MAX_COUNT: u32 = i32::MAX.unsigned_abs();

/// A lock that still runs: no attempt is checked before it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

    /// `failures`, unless they no longer count at `now`: the last one is
    /// `decay_secs` old or older, or more than `max_lock_secs` ahead of `now`
    /// (the module documentation says why).
    ///
    /// - `failures`: the stored counter, or `None` when there is none.
    /// - `now`: the instant of the attempt.
    fn current(self, failures: Option<Failures>, now: DateTime<Utc>) -> Option<Failures> {
        let secs = |value: NonZeroU32| TimeDelta::seconds(i64::from(value.get()));
        failures.filter(|failures| {
            now < later(failures.last_failed_at, secs(self.decay_secs))
                && failures.last_failed_at <= later(now, secs(self.max_lock_secs))
        })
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

/// `instant` plus `delta`, or the end of chrono's range when that is past
/// it.
fn later(instant: DateTime<Utc>, delta: TimeDelta) -> DateTime<Utc> {
    instant
        .checked_add_signed(delta)
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

/// What a throttle counter counts: the e-mail address that an attempt named.
///
/// The text goes to PostgreSQL, which folds it with `lower()` and stores
/// only its SHA-256 (`crate::models::login_throttle` says why). It starts
/// with the kind of secret it guards, so that a counter of another kind (a
/// reset link, ADR 0023 §3) can never share a typed address's.
///
/// It holds what the caller typed, which may be anything, a password in the
/// wrong field included: never log it.
// No `Debug`, so that it cannot be logged by mistake.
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

    /// The text to bind as the query parameter.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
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
    fn an_address_too_long_for_an_account_is_cut_past_the_limit() {
        // `ű` has two bytes: the limit counts characters.
        let longest = "ű".repeat(MAX_CHARS);
        let key = |email: &str| ThrottleKey::email(email).as_str().to_owned();
        assert_eq!(key(&longest), format!("email:{longest}"));
        let one_more = format!("{longest}ű");
        assert_eq!(key(&one_more), format!("email:{one_more}"));
        assert_eq!(key(&one_more.repeat(1000)), key(&one_more));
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
        fn a_key_holds_no_u0000_and_keeps_every_other_character(email in any::<String>()) {
            let key = ThrottleKey::email(&email);
            prop_assert!(!key.as_str().contains('\0'));
            prop_assert_eq!(key.as_str().chars().count(), "email:".len() + email.chars().count());
            if !email.contains('\0') {
                prop_assert_eq!(key.as_str(), format!("email:{email}"));
            }
        }
    }
}
