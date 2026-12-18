//! What a right password opens (ADR 0006 §4, "Order of steps"): the full
//! `admin` session, or only the forced password change.
//!
//! The new password is due for an account whose `must_change_password` is
//! set, for a temporary password (§5) and for a legacy password shorter than
//! 12 characters (§6, [`super::password_hash::legacy_password_must_change`]).
//! A temporary password that has expired opens nothing.

use chrono::{DateTime, Utc};

use super::session::SessionScope;

/// What decides whether an account's password, which has just been checked
/// and is right, must be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasswordState {
    /// `users.must_change_password`.
    pub must_change: bool,
    /// `users.temp_password_expires_at`: set while the password is a
    /// temporary one.
    pub temporary_until: Option<DateTime<Utc>>,
    /// The password matched a legacy hash and is too short to keep.
    pub short_legacy: bool,
}

/// How a sign-in goes on after the right password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PasswordStep {
    /// The sign-in is complete.
    Done,
    /// The account sets a new password first.
    ChangePassword,
}

impl PasswordStep {
    /// The scope of the session that this step opens.
    #[must_use]
    pub const fn scope(self) -> SessionScope {
        match self {
            Self::Done => SessionScope::Admin,
            Self::ChangePassword => SessionScope::PasswordChange,
        }
    }
}

/// How the sign-in with a right password goes on, or `None` when the password
/// is a temporary one that has expired.
///
/// - `state`: the account's password, as stored and as typed.
/// - `now`: the app clock's instant of the sign-in. A temporary password has
///   expired from its `temporary_until` on.
///
/// Only a sign-in asks this. A `password_change` session that was opened in
/// time may still replace a temporary password that expires meanwhile
/// (ADR 0061 §2).
#[must_use]
pub fn password_step(state: PasswordState, now: DateTime<Utc>) -> Option<PasswordStep> {
    match state.temporary_until {
        Some(expires_at) if expires_at <= now => None,
        Some(_) => Some(PasswordStep::ChangePassword),
        None if state.must_change || state.short_legacy => Some(PasswordStep::ChangePassword),
        None => Some(PasswordStep::Done),
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use proptest::prelude::*;

    use super::*;

    /// A password that nothing asks to change.
    const KEPT: PasswordState = PasswordState {
        must_change: false,
        temporary_until: None,
        short_legacy: false,
    };

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).expect("in chrono's range")
    }

    #[test]
    fn each_reason_alone_asks_for_a_new_password() {
        let now = at(1_790_000_000);
        assert_eq!(password_step(KEPT, now), Some(PasswordStep::Done));
        for state in [
            PasswordState {
                must_change: true,
                ..KEPT
            },
            PasswordState {
                short_legacy: true,
                ..KEPT
            },
            PasswordState {
                temporary_until: Some(now + TimeDelta::nanoseconds(1)),
                ..KEPT
            },
        ] {
            let step = password_step(state, now);
            assert_eq!(step, Some(PasswordStep::ChangePassword), "{state:?}");
        }
    }

    #[test]
    fn a_temporary_password_expires_at_its_instant() {
        let until = at(1_790_000_000);
        let state = PasswordState {
            must_change: true,
            temporary_until: Some(until),
            short_legacy: false,
        };
        let before = until - TimeDelta::nanoseconds(1);
        assert_eq!(
            password_step(state, before),
            Some(PasswordStep::ChangePassword)
        );
        assert_eq!(password_step(state, until), None);
    }

    #[test]
    fn only_a_completed_sign_in_opens_the_full_session() {
        assert_eq!(PasswordStep::Done.scope(), SessionScope::Admin);
        assert_eq!(
            PasswordStep::ChangePassword.scope(),
            SessionScope::PasswordChange
        );
    }

    proptest! {
        #[test]
        fn the_full_session_needs_a_password_that_nothing_asks_to_change(
            must_change: bool,
            short_legacy: bool,
            until in proptest::option::of(0..4_000_000_000_i64),
            now in 0..4_000_000_000_i64,
        ) {
            let state = PasswordState {
                must_change,
                temporary_until: until.map(at),
                short_legacy,
            };
            let step = password_step(state, at(now));
            prop_assert_eq!(step == Some(PasswordStep::Done), state == KEPT);
            prop_assert_eq!(step.is_none(), until.is_some_and(|until| until <= now));
        }
    }
}
