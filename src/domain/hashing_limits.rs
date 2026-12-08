//! How many passwords backend3 hashes at once, and how long a request waits
//! for its turn (`settings.password_hashing`).
//!
//! Hashing a password is slow on purpose: a failed sign-in computes one
//! Argon2id and one bcrypt hash (ADR 0006 §4, ADR 0023 §3).
//! `crate::models::password_hashing` therefore hands out a few permits, and
//! the two values here say how many and what happens when none is free:
//!
//! - [`HashPermits`]: by default one fewer than the CPUs the process may
//!   use, and at least one, so that on two CPUs or more a burst of sign-ins
//!   leaves one for everything else. A number in the settings replaces it.
//! - [`HashWait`]: how long a request waits for a permit before it is
//!   answered `503 server_busy`.
//!
//! Permits also bound the memory: an Argon2id computation fills
//! [`ARGON2ID_MEMORY_KIB`], so the hashing uses at most that much per permit:
//! 19 MiB with one, 304 MiB with [`MAX_PERMITS`].
//!
//! That holds for the process only when the allocator gives a block back once
//! its hash is done, and glibc does not by default: it can keep one or two for
//! every blocking thread that has ever hashed a password, whatever the
//! permits. The image therefore sets `MALLOC_MMAP_THRESHOLD_` (the runtime
//! stage of the `Containerfile`, checked by `tests/image_data/`). A server
//! started without it, such as a local one, can keep many times the bound.

use std::{num::NonZeroUsize, time::Duration};

/// The memory that one Argon2id computation fills, in KiB: `m=19456`, the
/// argon2 crate's default, which `loco_rs::hash` uses (19 MiB). bcrypt needs
/// about 4 KiB.
pub const ARGON2ID_MEMORY_KIB: usize = 19_456;

/// The most permits, configured or counted from the CPUs: 304 MiB of
/// Argon2id memory.
pub const MAX_PERMITS: usize = 16;

/// The longest wait for a permit, in seconds. The admin gives up on a
/// sign-in in place after 30 seconds (`RESUME_TIMEOUT_MS` in
/// `admin/src/auth/auth-provider.ts`), and the hashing itself comes after the
/// wait.
pub const MAX_WAIT_SECS: u8 = 20;

/// `settings.password_hashing.permits`: how many passwords are hashed at
/// once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HashPermits(Option<NonZeroUsize>);

/// Why a value of `settings.password_hashing` is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HashingLimitsError {
    /// The number of permits is 0 or above [`MAX_PERMITS`].
    #[error(
        "is {0}; set `auto` (one fewer than the CPUs the process may use) or a whole number from \
         1 to {MAX_PERMITS}"
    )]
    Permits(u64),
    /// The wait is 0 or above [`MAX_WAIT_SECS`].
    #[error("is {0}; set a whole number of seconds from 1 to {MAX_WAIT_SECS}")]
    Wait(u64),
}

impl HashPermits {
    /// `auto`: as many as [`HashPermits::count`] derives from the CPUs.
    pub const AUTO: Self = Self(None);

    /// A fixed number of permits.
    ///
    /// - `permits`: the configured number.
    ///
    /// # Errors
    ///
    /// [`HashingLimitsError::Permits`] unless it is from 1 to
    /// [`MAX_PERMITS`].
    pub fn fixed(permits: u64) -> Result<Self, HashingLimitsError> {
        usize::try_from(permits)
            .ok()
            .filter(|permits| *permits <= MAX_PERMITS)
            .and_then(NonZeroUsize::new)
            .map(|permits| Self(Some(permits)))
            .ok_or(HashingLimitsError::Permits(permits))
    }

    /// The number of permits of a process.
    ///
    /// - `cpus`: how many CPUs the process may use, its cgroup's limit
    ///   included.
    ///
    /// `auto` is one fewer than `cpus`, from 1 to [`MAX_PERMITS`]. A fixed
    /// number is taken as it is.
    #[must_use]
    pub fn count(self, cpus: NonZeroUsize) -> NonZeroUsize {
        self.0.unwrap_or_else(|| {
            NonZeroUsize::new((cpus.get() - 1).min(MAX_PERMITS)).unwrap_or(NonZeroUsize::MIN)
        })
    }
}

/// `settings.password_hashing.wait_secs`: how long a request waits for a
/// permit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HashWait(u8);

impl HashWait {
    /// Checks the configured wait.
    ///
    /// - `secs`: the configured number of seconds.
    ///
    /// # Errors
    ///
    /// [`HashingLimitsError::Wait`] unless it is from 1 to
    /// [`MAX_WAIT_SECS`].
    pub fn new(secs: u64) -> Result<Self, HashingLimitsError> {
        u8::try_from(secs)
            .ok()
            .filter(|secs| (1..=MAX_WAIT_SECS).contains(secs))
            .map(Self)
            .ok_or(HashingLimitsError::Wait(secs))
    }

    /// The wait as a duration.
    #[must_use]
    pub fn duration(self) -> Duration {
        Duration::from_secs(u64::from(self.0))
    }
}

/// The `Retry-After` value of a request that waited `wait` for a permit in
/// vain: the same time again, in whole seconds, rounded up and at least 1.
///
/// - `wait`: how long the request waited.
#[must_use]
pub fn retry_after_secs(wait: Duration) -> u64 {
    wait.as_secs()
        .saturating_add(u64::from(wait.subsec_nanos() > 0))
        .max(1)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn cpus(count: usize) -> NonZeroUsize {
        NonZeroUsize::new(count).expect("at least one")
    }

    #[test]
    fn auto_leaves_one_cpu_free_where_there_are_two() {
        for (available, permits) in [
            (1, 1),
            (2, 1),
            (3, 2),
            (8, 7),
            (17, 16),
            (18, 16),
            (256, 16),
        ] {
            let count = HashPermits::AUTO.count(cpus(available));
            assert_eq!(count.get(), permits, "{available} CPUs");
        }
    }

    #[test]
    fn values_out_of_range_say_what_to_set() {
        for permits in [0, 17, u64::MAX] {
            let error = HashPermits::fixed(permits).expect_err("out of range");
            assert_eq!(
                error.to_string(),
                format!(
                    "is {permits}; set `auto` (one fewer than the CPUs the process may use) or a \
                     whole number from 1 to 16"
                )
            );
        }
        for secs in [0, 21, 256, u64::MAX] {
            let error = HashWait::new(secs).expect_err("out of range");
            assert_eq!(
                error.to_string(),
                format!("is {secs}; set a whole number of seconds from 1 to 20")
            );
        }
    }

    #[test]
    fn retry_after_is_the_wait_in_whole_seconds() {
        for (millis, secs) in [(0, 1), (1, 1), (1_000, 1), (1_001, 2), (5_000, 5)] {
            assert_eq!(
                retry_after_secs(Duration::from_millis(millis)),
                secs,
                "{millis} ms"
            );
        }
        assert_eq!(retry_after_secs(Duration::MAX), u64::MAX);
    }

    proptest! {
        #[test]
        fn auto_stays_in_range_and_never_takes_every_cpu_of_several(available in 1..=usize::MAX) {
            let count = HashPermits::AUTO.count(cpus(available)).get();
            prop_assert!((1..=MAX_PERMITS).contains(&count));
            prop_assert!(available == 1 || count < available);
        }

        #[test]
        fn a_fixed_number_is_taken_exactly_when_it_is_in_range(
            permits in prop_oneof![0..40_u64, any::<u64>()],
            available in 1..=usize::MAX,
        ) {
            let fixed = HashPermits::fixed(permits);
            prop_assert_eq!(fixed.is_ok(), (1..=16).contains(&permits));
            if let Ok(fixed) = fixed {
                prop_assert_eq!(fixed.count(cpus(available)).get() as u64, permits);
            }
        }

        #[test]
        fn a_wait_is_taken_exactly_when_it_is_in_range(
            secs in prop_oneof![0..40_u64, any::<u64>()],
        ) {
            let wait = HashWait::new(secs).map(HashWait::duration);
            let expected = (1..=20).contains(&secs).then(|| Duration::from_secs(secs));
            prop_assert_eq!(wait.ok(), expected);
        }

        #[test]
        fn retry_after_never_ends_before_the_wait_would(wait in any::<Duration>()) {
            let secs = retry_after_secs(wait);
            prop_assert!(secs >= 1);
            prop_assert!(secs == u64::MAX || Duration::from_secs(secs) >= wait);
            prop_assert!(secs - 1 <= wait.as_secs());
        }
    }
}
