//! The shares of the application's database pool that the sign-ins
//! (`crate::models::sign_in_connections`, ADR 0057) and the public searches
//! (`crate::models::search_connections`, ADR 0130) get.
//!
//! In every pool of [`SMALLEST_SHARED_POOL`] connections or more, both shares
//! fit beside each other and leave at least one connection to everything
//! else ([`left_for_others`]).

use std::{num::NonZeroUsize, time::Duration};

/// The smallest pool in which a place for the sign-ins, one for the searches
/// and a connection for everything else fit beside each other. A smaller one
/// works, and the start logs a warning: while a sign-in and a search are both
/// at work, the readiness probe waits for one of them.
pub const SMALLEST_SHARED_POOL: u32 = 3;

/// The most searches that use the database at once, however large the pool is.
pub const MAX_SEARCH_PLACES: NonZeroUsize = NonZeroUsize::MIN.saturating_add(1);

/// The longest that a search waits for a place. A visitor waits for the
/// answer, so a refusal has to come before the visitor gives up.
pub const MAX_SEARCH_WAIT: Duration = Duration::from_secs(2);

/// How many sign-ins may use the database at once: their places.
///
/// - `max_connections`: the size of the application's pool,
///   `database.max_connections`.
///
/// A place stands for up to two connections. The driver checks a connection
/// with the server when it gives it out and once more when it gets it back,
/// so a place can pass from one statement to the next while the connection of
/// the statement before is still on its way back. With half of the pool
/// without one connection, rounded down, the sign-ins therefore always leave
/// one for the readiness probe and the other requests: 2 places in a pool of
/// 5.
///
/// There is always one place, or nobody could sign in. A pool of 1 or 2
/// connections is too small for the rule: its one place can use all of it
/// for a moment.
#[must_use]
pub fn sign_in_places(max_connections: u32) -> NonZeroUsize {
    let places = max_connections.saturating_sub(1) / 2;
    usize::try_from(places)
        .ok()
        .and_then(NonZeroUsize::new)
        .unwrap_or(NonZeroUsize::MIN)
}

/// How many searches may use the database at once: their places.
///
/// - `max_connections`: the size of the application's pool,
///   `database.max_connections`.
///
/// Half of the connections that the sign-ins' places and one connection for
/// everything else leave, rounded down, at least one and at most
/// [`MAX_SEARCH_PLACES`]: 1 place in a pool of 5, which leaves two
/// connections. A search keeps the database's processor busy, not only a
/// connection, so more places would not answer more searches, only each of
/// them later.
#[must_use]
pub fn search_places(max_connections: u32) -> NonZeroUsize {
    let connections = usize::try_from(max_connections).unwrap_or(usize::MAX);
    let left = connections.saturating_sub(1 + sign_in_places(max_connections).get());
    NonZeroUsize::new(left / 2)
        .unwrap_or(NonZeroUsize::MIN)
        .min(MAX_SEARCH_PLACES)
}

/// How many connections of the pool are left to everything else while every
/// place of the sign-ins and of the searches is taken: at least one in a pool
/// of [`SMALLEST_SHARED_POOL`] connections or more, none in a smaller one.
///
/// - `max_connections`: the size of the application's pool.
///
/// It counts a place as one connection. A connection that is on its way back
/// to the pool ([`sign_in_places`]) can take one of the rest as well, for as
/// long as the database needs to answer a ping.
#[must_use]
pub fn left_for_others(max_connections: u32) -> usize {
    let taken = sign_in_places(max_connections).get() + search_places(max_connections).get();
    usize::try_from(max_connections)
        .unwrap_or(usize::MAX)
        .saturating_sub(taken)
}

/// How long a search waits for a place: at most [`MAX_SEARCH_WAIT`], and half
/// of the pool's own timeout where that is shorter, so that a search without
/// a place is always refused before a request that began to wait for a
/// connection of the pool at the same time gives up.
///
/// - `pool_wait`: how long the pool waits for a connection
///   (`database.acquire_timeout`, or without it `database.connect_timeout`).
#[must_use]
pub fn search_wait(pool_wait: Duration) -> Duration {
    MAX_SEARCH_WAIT.min(pool_wait / 2)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_shares_of_the_pools_that_the_configuration_can_have() {
        // The pool, the sign-ins' places, the searches' and what is left.
        for (max_connections, sign_ins, searches, left) in [
            // Too small: one place each, and nothing left.
            (0, 1, 1, 0),
            (1, 1, 1, 0),
            (2, 1, 1, 0),
            (3, 1, 1, 1),
            (4, 1, 1, 2),
            // Production's.
            (5, 2, 1, 2),
            (6, 2, 1, 3),
            (7, 3, 1, 3),
            (8, 3, 2, 3),
            (20, 9, 2, 9),
        ] {
            let shares = (
                sign_in_places(max_connections).get(),
                search_places(max_connections).get(),
                left_for_others(max_connections),
            );
            let expected = (sign_ins, searches, left);
            assert_eq!(shares, expected, "a pool of {max_connections}");
        }
    }

    #[test]
    fn a_search_waits_for_two_seconds_or_half_of_a_shorter_pool_timeout() {
        for (pool_wait, wait) in [(0, 0), (500, 250), (4_000, 2_000), (5_000, 2_000)] {
            assert_eq!(
                search_wait(Duration::from_millis(pool_wait)),
                Duration::from_millis(wait),
                "a pool timeout of {pool_wait} ms"
            );
        }
    }

    proptest! {
        #[test]
        fn two_connections_per_place_of_the_sign_ins_leave_one_free(
            max_connections in prop_oneof![3..40_u32, 3..=u32::MAX],
        ) {
            let places = sign_in_places(max_connections).get() as u64;
            prop_assert!(2 * places < u64::from(max_connections));
            // And no more than one or two connections go unused by the rule.
            prop_assert!(2 * places + 2 >= u64::from(max_connections));
        }

        #[test]
        fn both_shares_and_a_free_connection_fit_from_the_smallest_shared_pool_on(
            max_connections in prop_oneof![0..40_u32, 0..=u32::MAX],
        ) {
            let sign_ins = sign_in_places(max_connections).get() as u64;
            let searches = search_places(max_connections);
            prop_assert!(searches <= MAX_SEARCH_PLACES);
            let left = left_for_others(max_connections) as u64;
            if max_connections >= SMALLEST_SHARED_POOL {
                prop_assert!(left >= 1);
                let all = sign_ins + searches.get() as u64 + left;
                prop_assert_eq!(all, u64::from(max_connections));
            } else {
                prop_assert_eq!(left, 0);
            }
        }

        #[test]
        fn a_search_gives_up_before_a_request_that_waits_for_the_pool(
            pool_wait in 1..=u64::MAX,
        ) {
            let pool_wait = Duration::from_millis(pool_wait);
            let wait = search_wait(pool_wait);
            prop_assert!(wait < pool_wait && wait <= MAX_SEARCH_WAIT);
        }
    }
}
