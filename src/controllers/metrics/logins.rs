//! The sign-in metrics (ADR 0023 §9, PLT-24): failed checks of a password, a
//! two-factor code or a reset link, the locks they cause, and the attempts
//! that the throttle refuses.
//!
//! An address without an account is counted exactly like one with an
//! account. The activity log has no entry for it, so these counters and the
//! throttle's own tables are the only places that show such attempts
//! (ADR 0050 §4).
//!
//! Every handler that checks a secret behind the sign-in throttle takes the
//! handle with `crate::controllers::admin::login_metrics`. It passes what
//! `users::record_failed_sign_in` returned to [`LoginMetrics::failure`], and
//! `too_many_attempts_response` counts the refusals itself. Every series
//! exists from the start, so a rate or an alert needs no first failure.

use prometheus_client::{
    metrics::{counter::Counter, family::Family},
    registry::Registry,
};

use crate::domain::throttle::CountedFailure;

/// The `target` label of a lock: an e-mail address, whether an account has
/// it or not, or a reset link.
const ACCOUNT: Label = [("target", "account")];
/// The `target` label of a lock: a client address, for IPv6 its /64 network.
const ADDRESS: Label = [("target", "address")];

/// One label: its name and its value.
type Label = [(&'static str, &'static str); 1];

/// The sign-in families. Clones share the same series.
#[derive(Debug, Clone)]
pub struct LoginMetrics {
    /// `backend3_login_failures_total`.
    failures: Counter,
    /// `backend3_login_locks_total{target}`.
    locks: Family<Label, Counter>,
    /// `backend3_login_throttled_total`.
    throttled: Counter,
}

impl LoginMetrics {
    /// Registers the sign-in families on `registry` and returns their handle.
    ///
    /// - `registry`: the application's registry, still being built in
    ///   `App::after_context`.
    #[must_use]
    pub fn register(registry: &mut Registry) -> Self {
        let metrics = Self {
            failures: Counter::default(),
            locks: Family::default(),
            throttled: Counter::default(),
        };
        for target in [ACCOUNT, ADDRESS] {
            let _ = metrics.locks.get_or_create(&target);
        }
        registry.register(
            "backend3_login_failures",
            "Failed checks of a password, a two-factor code or a reset link that the sign-in \
             throttle counted, with or without an account",
            metrics.failures.clone(),
        );
        registry.register(
            "backend3_login_locks",
            "Locks that failed checks of a password, a two-factor code or a reset link started, \
             by target: account (an e-mail address, with or without an account, or a reset \
             link) or address (a client address, or an IPv6 /64 network)",
            metrics.locks.clone(),
        );
        registry.register(
            "backend3_login_throttled",
            "Attempts that the sign-in throttle refused with 429",
            metrics.throttled.clone(),
        );
        metrics
    }

    /// Counts one failed check and the locks it started.
    ///
    /// - `counted`: what the failure did, once it is committed.
    pub fn failure(&self, counted: CountedFailure) {
        self.failures.inc();
        for (locks, target) in [
            (counted.locks_account, ACCOUNT),
            (counted.locks_address, ADDRESS),
        ] {
            if locks {
                self.locks.get_or_create(&target).inc();
            }
        }
    }

    /// Counts one attempt that the throttle refused.
    pub fn throttled(&self) {
        self.throttled.inc();
    }
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use prometheus_client::encoding::text::encode;

    use super::*;
    use crate::domain::throttle::Failures;

    /// The samples of `registry`: failures, account locks, address locks and
    /// refused attempts.
    fn samples(registry: &Registry) -> [String; 4] {
        let mut text = String::new();
        encode(&mut text, registry).expect("encodes");
        [
            "backend3_login_failures_total ",
            r#"backend3_login_locks_total{target="account"} "#,
            r#"backend3_login_locks_total{target="address"} "#,
            "backend3_login_throttled_total ",
        ]
        .map(|series| {
            let value = text.lines().find_map(|line| line.strip_prefix(series));
            value.unwrap_or_else(|| panic!("{series}: {text}")).into()
        })
    }

    #[test]
    fn failures_locks_and_refusals_are_counted_from_zero() {
        let mut registry = Registry::default();
        let metrics = LoginMetrics::register(&mut registry);
        assert_eq!(samples(&registry), ["0", "0", "0", "0"]);
        for (locks_account, locks_address, expected) in [
            (false, false, ["1", "0", "0", "0"]),
            (true, false, ["2", "1", "0", "0"]),
            (false, true, ["3", "1", "1", "0"]),
            (true, true, ["4", "2", "2", "0"]),
        ] {
            metrics.failure(CountedFailure {
                failures: Failures {
                    count: 1,
                    last_failed_at: DateTime::from_timestamp(1_796_630_400, 0).expect("in range"),
                },
                locks_account,
                locks_address,
            });
            assert_eq!(samples(&registry), expected);
        }
        metrics.throttled();
        assert_eq!(samples(&registry), ["4", "2", "2", "1"]);
    }
}
