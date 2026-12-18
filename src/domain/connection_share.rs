//! The sign-ins' share of the application's database pool
//! (`crate::models::sign_in_connections`).

use std::num::NonZeroUsize;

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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_sign_ins_get_less_than_half_of_the_pool() {
        for (max_connections, places) in [
            (0, 1),
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 1),
            (5, 2),
            (6, 2),
            (7, 3),
            (20, 9),
        ] {
            assert_eq!(
                sign_in_places(max_connections).get(),
                places,
                "a pool of {max_connections}"
            );
        }
    }

    proptest! {
        #[test]
        fn two_connections_per_place_leave_one_free(
            max_connections in prop_oneof![3..40_u32, 3..=u32::MAX],
        ) {
            let places = sign_in_places(max_connections).get() as u64;
            prop_assert!(2 * places < u64::from(max_connections));
            // And no more than one or two connections go unused by the rule.
            prop_assert!(2 * places + 2 >= u64::from(max_connections));
        }
    }
}
