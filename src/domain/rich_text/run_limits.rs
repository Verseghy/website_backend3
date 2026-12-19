//! How many sanitiser runs of admin writes backend3 lets go at once, and how
//! long a write waits for its turn (`settings.rich_text.permits` and
//! `wait_secs`).
//!
//! The sanitiser's work on one body is bounded (editor.md §7.2: the input's
//! size, its attributes and depth before any parse, each pass's output
//! after it), but within those bounds a body can keep a CPU busy for
//! seconds (§7.4, "The sanitiser writes ammonia's document itself"). So
//! `crate::models::content` runs it on tokio's blocking pool, off the
//! threads that serve the other requests, under one of a few permits:
//!
//! - [`RunPermits`]: how many runs at once, a number from 1 to
//!   [`MAX_RUN_PERMITS`]. Each run also holds the body, its parsed tree and
//!   the output of its passes in memory, so the permits bound that too.
//! - [`RunWait`]: how long a write waits for a permit before it is answered
//!   `503 server_busy`, from 1 to [`MAX_RUN_WAIT_SECS`] seconds.
//!
//! The values are the password hashing permits' shape
//! (`crate::domain::hashing_limits`), without its `auto`: an admin write is
//! rare, and a fixed number keeps the memory bound the same on every node.

use std::{num::NonZeroUsize, time::Duration};

/// The most permits. Each run holds a body, its parsed tree and the output of
/// its passes in memory, so the bound keeps a mistyped number from letting
/// many such runs go at once.
pub const MAX_RUN_PERMITS: usize = 8;

/// The longest wait for a permit, in seconds, as for the password hashing:
/// the run itself comes after the wait, and the admin's request must end
/// well before a proxy gives up on it.
pub const MAX_RUN_WAIT_SECS: u8 = 20;

/// `settings.rich_text.permits`: how many sanitiser runs of admin writes go
/// at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunPermits(NonZeroUsize);

/// `settings.rich_text.wait_secs`: how long an admin write waits for a
/// permit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunWait(u8);

/// Why a value of `settings.rich_text` that bounds the runs is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RunLimitsError {
    /// The number of permits is 0 or above [`MAX_RUN_PERMITS`].
    #[error("is {0}; set a whole number from 1 to {MAX_RUN_PERMITS}")]
    Permits(u64),
    /// The wait is 0 or above [`MAX_RUN_WAIT_SECS`].
    #[error("is {0}; set a whole number of seconds from 1 to {MAX_RUN_WAIT_SECS}")]
    Wait(u64),
}

impl RunPermits {
    /// Checks the configured number of permits.
    ///
    /// - `permits`: the configured number.
    ///
    /// # Errors
    ///
    /// [`RunLimitsError::Permits`] unless it is from 1 to
    /// [`MAX_RUN_PERMITS`].
    pub fn new(permits: u64) -> Result<Self, RunLimitsError> {
        usize::try_from(permits)
            .ok()
            .filter(|permits| *permits <= MAX_RUN_PERMITS)
            .and_then(NonZeroUsize::new)
            .map(Self)
            .ok_or(RunLimitsError::Permits(permits))
    }

    /// The number of permits.
    #[must_use]
    pub const fn count(self) -> NonZeroUsize {
        self.0
    }
}

impl RunWait {
    /// Checks the configured wait.
    ///
    /// - `secs`: the configured number of seconds.
    ///
    /// # Errors
    ///
    /// [`RunLimitsError::Wait`] unless it is from 1 to
    /// [`MAX_RUN_WAIT_SECS`].
    pub fn new(secs: u64) -> Result<Self, RunLimitsError> {
        u8::try_from(secs)
            .ok()
            .filter(|secs| (1..=MAX_RUN_WAIT_SECS).contains(secs))
            .map(Self)
            .ok_or(RunLimitsError::Wait(secs))
    }

    /// The wait as a duration.
    #[must_use]
    pub fn duration(self) -> Duration {
        Duration::from_secs(u64::from(self.0))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn permits_are_from_one_to_the_most() {
        assert_eq!(RunPermits::new(0), Err(RunLimitsError::Permits(0)));
        assert_eq!(RunPermits::new(1).map(|p| p.count().get()), Ok(1));
        assert_eq!(
            RunPermits::new(MAX_RUN_PERMITS as u64).map(|p| p.count().get()),
            Ok(MAX_RUN_PERMITS)
        );
        assert_eq!(
            RunPermits::new(MAX_RUN_PERMITS as u64 + 1),
            Err(RunLimitsError::Permits(MAX_RUN_PERMITS as u64 + 1))
        );
        assert_eq!(
            RunPermits::new(u64::MAX),
            Err(RunLimitsError::Permits(u64::MAX))
        );
    }

    #[test]
    fn waits_are_from_one_to_twenty_seconds() {
        assert_eq!(RunWait::new(0), Err(RunLimitsError::Wait(0)));
        assert_eq!(
            RunWait::new(1).map(RunWait::duration),
            Ok(Duration::from_secs(1))
        );
        assert_eq!(
            RunWait::new(20).map(RunWait::duration),
            Ok(Duration::from_secs(20))
        );
        assert_eq!(RunWait::new(21), Err(RunLimitsError::Wait(21)));
        assert_eq!(RunWait::new(256), Err(RunLimitsError::Wait(256)));
    }

    #[test]
    fn the_messages_say_what_to_set() {
        assert_eq!(
            RunLimitsError::Permits(0).to_string(),
            "is 0; set a whole number from 1 to 8"
        );
        assert_eq!(
            RunLimitsError::Wait(30).to_string(),
            "is 30; set a whole number of seconds from 1 to 20"
        );
    }

    proptest! {
        #[test]
        fn a_number_of_permits_is_taken_exactly_when_it_is_in_range(permits in any::<u64>()) {
            match RunPermits::new(permits) {
                Ok(taken) => {
                    prop_assert!((1..=MAX_RUN_PERMITS as u64).contains(&permits));
                    prop_assert_eq!(taken.count().get() as u64, permits);
                }
                Err(error) => {
                    prop_assert!(!(1..=MAX_RUN_PERMITS as u64).contains(&permits));
                    prop_assert_eq!(error, RunLimitsError::Permits(permits));
                }
            }
        }

        #[test]
        fn a_wait_is_taken_exactly_when_it_is_in_range(secs in any::<u64>()) {
            match RunWait::new(secs) {
                Ok(wait) => {
                    prop_assert!((1..=u64::from(MAX_RUN_WAIT_SECS)).contains(&secs));
                    prop_assert_eq!(wait.duration(), Duration::from_secs(secs));
                }
                Err(error) => {
                    prop_assert!(!(1..=u64::from(MAX_RUN_WAIT_SECS)).contains(&secs));
                    prop_assert_eq!(error, RunLimitsError::Wait(secs));
                }
            }
        }
    }
}
