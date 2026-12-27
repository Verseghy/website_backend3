//! A scene that a test must stage while a bound of backend3 runs.
//!
//! `db migrate` gives up on a lock after two seconds (ADR 0076, ADR 0079).
//! A test that shows what another session sees meanwhile has these two
//! seconds to bring that session in, and on a busy machine they can be over
//! before it did. Such a run shows nothing: neither that backend3 keeps its
//! rule, nor that it breaks it. A longer bound for the test alone would only
//! make it rarer, and would no longer test the committed one.
//!
//! So the test stages the scene again, up to [`ATTEMPTS`] times. An attempt
//! checks everything that holds however late the machine is, and fails the
//! test at once when it does not, and says [`TooLate`] only about what a slow
//! machine can spoil: a session that came in, or a read that was made, after
//! the bound, or a wait that lasted longer than it should.
//!
//! backend3 that breaks the rule in every attempt still fails the test. One
//! that breaks it in only some runs mostly passes, because one good attempt is
//! enough and an attempt cannot tell such a fault from a late machine. So a
//! rule about the moment itself needs a test without a clock too, as
//! `domain::migration_locks::seen_in_time` has.

use std::fmt::Write;

/// How many times a scene is staged at most.
pub const ATTEMPTS: usize = 5;

/// Why an attempt shows nothing, or saw a wait that was too long, for the
/// message of a test that failed.
#[derive(Debug)]
pub struct TooLate(pub String);

/// Runs `attempt` until one is in time.
///
/// - `attempt`: stages the scene once, from the same state each time, and
///   panics on whatever load cannot explain.
///
/// # Panics
///
/// When none of [`ATTEMPTS`] attempts was in time, with the reason of each.
pub async fn stage(attempt: impl AsyncFn() -> Result<(), TooLate>) {
    let mut reasons = String::new();
    for number in 1..=ATTEMPTS {
        match attempt().await {
            Ok(()) => return,
            Err(TooLate(reason)) => {
                write!(reasons, "\n{number}. {reason}").expect("write to a String");
            }
        }
    }
    panic!("none of {ATTEMPTS} attempts was in time:{reasons}");
}
