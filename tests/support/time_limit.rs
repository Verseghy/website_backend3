//! The wall-clock limits of the tests, stretched for a slow machine.
//!
//! Some tests fail when something takes too long: the cost tests of the
//! import's resolution file (`tests/domain/import_resolutions.rs`), one of
//! which tells linear code from quadratic code by its limit, and the waits
//! that keep a hang from stalling the run. Such a limit fits CI's runners
//! and a developer's laptop; on a much slower machine, correct code can
//! exceed it.
//! Raising it in the code would let the quadratic code that a cost test
//! looks for pass on a fast machine, so the value in the code stays, and the
//! slow machine sets [`FACTOR_VARIABLE`] for its own runs (`AGENTS.md`,
//! "Before you call it done").
//!
//! Use the smallest factor with which the tests pass: one well above the
//! machine's real slowdown lets quadratic code pass there too.
//!
//! A new cost test counts its work instead, if it can, as those of the
//! normaliser and the sanitiser do (`src/domain/normalise/cost.rs`): a count
//! needs no limit in seconds. A new limit that only speed can exceed goes
//! through [`time_limit`]. These do not:
//!
//! - a time with a meaning of its own: one compared with a timeout of
//!   backend3 (`QUEUE_QUERY_TIMEOUT` in `tests/requests/metrics.rs`), or a
//!   short wait that shows that something is still pending;
//! - a loop that counts its polls instead of reading a clock
//!   (`until_one_waits` in `tests/support/concurrent.rs`): every poll runs a
//!   query, so the loop already lasts longer on a slower machine.

use std::{ffi::OsStr, time::Duration};

/// The environment variable that holds the factor: a number from 1 to
/// [`MAX_FACTOR`], 1 when it is not set.
const FACTOR_VARIABLE: &str = "TEST_TIME_LIMIT_FACTOR";

/// The largest factor. It already turns a wait of 30 seconds into one of five
/// minutes, so a larger value is taken for a typing mistake.
const MAX_FACTOR: f64 = 10.0;

/// `limit`, multiplied by the factor of [`FACTOR_VARIABLE`].
///
/// - `limit`: how long the work may take on CI's runners, in any build.
///
/// # Panics
///
/// When the variable holds anything but a number from 1 to [`MAX_FACTOR`];
/// the message says what to set.
pub fn time_limit(limit: Duration) -> Duration {
    #[allow(
        clippy::disallowed_methods,
        reason = "a setting of the test run, not of the application (ADR 0008)"
    )]
    let value = std::env::var_os(FACTOR_VARIABLE);
    match factor(value.as_deref()) {
        Ok(factor) => limit.mul_f64(factor),
        Err(message) => panic!("{message}"),
    }
}

/// The factor that `value` stands for, or the message that says what to fix.
///
/// - `value`: the variable's value; `None` when it is not set.
fn factor(value: Option<&OsStr>) -> Result<f64, String> {
    let Some(value) = value else {
        return Ok(1.0);
    };
    let text = value.to_string_lossy();
    text.parse()
        .ok()
        // False for NaN and the infinities too.
        .filter(|factor| (1.0..=MAX_FACTOR).contains(factor))
        .ok_or_else(|| {
            format!(
                "{FACTOR_VARIABLE} is {text:?}: set it to a number from 1 to {MAX_FACTOR}, such \
                 as 2.5 on a machine 2.5 times slower than CI's, or unset it"
            )
        })
}

#[test]
fn the_factor_is_one_unless_the_variable_sets_it() {
    for (value, expected) in [
        (None, 10_000),
        (Some("1"), 10_000),
        (Some("2.5"), 25_000),
        (Some("10"), 100_000),
    ] {
        let factor = factor(value.map(OsStr::new)).expect("a valid factor");
        assert_eq!(
            Duration::from_secs(10).mul_f64(factor),
            Duration::from_millis(expected),
            "{value:?}"
        );
    }
}

#[test]
fn a_factor_that_is_not_a_number_from_1_to_10_is_refused() {
    for value in [
        "", " 2", "2x", "2,5", "NaN", "inf", "-inf", "0", "0.99", "-3", "10.1", "1e300",
    ] {
        let message = factor(Some(OsStr::new(value))).expect_err(value);
        assert!(
            message.starts_with(&format!(
                "TEST_TIME_LIMIT_FACTOR is {value:?}: set it to a number from 1 to 10,"
            )),
            "{message}"
        );
    }
}
