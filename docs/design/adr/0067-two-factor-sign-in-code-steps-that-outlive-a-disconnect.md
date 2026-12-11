# 0067. Two-factor sign-in code steps that outlive a disconnect

- Status: Amended by [0072](0072-a-script-s-sign-in-code-check-that-outlives-a-disconnect.md) and [0074](0074-the-database-steps-of-a-sign-in-with-a-recovery-code.md) (2026-12-10)
- Decision questions: none: records the maintainer's answer of 2026-12-09 to item D229 of the third decision register (research: DECISIONS R51 (D229)), on the code step of a two-factor sign-in whose client disconnects. It amends [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1 and §2, as [ADR 0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md) §3, [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md) §3 and [ADR 0066](0066-reset-link-steps-that-outlive-a-disconnect-and-end-the-addre.md) §5 give them.

## Context

An account with two-factor sign-in on signs in in two steps ([ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §4). The right password at `POST /api/admin/auth/login` opens no session: it answers `{"step": "totp"}` and sets the `__Host-admin_mfa` cookie for five minutes. The code of the authenticator app then goes to `POST /api/admin/auth/totp`, the code step, and only a right code opens the session. The code is a secret, so the code step goes through the sign-in throttle of [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3, on the counter of the account's e-mail address that the password step uses and on the client address. It uses the database in three steps:

1. the lookup of the account that the cookie names, which tells the throttle on which address to count;
2. the throttle check;
3. the check of the code with the record of its outcome, in one step: for a right code, on one transaction, the code's step stored against replay (ADR 0006 §6), the session opened and the e-mail address's counter removed; for a wrong or used code, the check's transaction rolled back and the failure counted on a transaction of its own.

As built, all three run through `SignInConnections::step`, as the password step's do. [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1 lets a started database step run to its end after a disconnect for a password sign-in (browser or script) and an own password change, [ADR 0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md) adds the own e-mail address change, [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md) every check of the current password on the own account page, and [ADR 0066](0066-reset-link-steps-that-outlive-a-disconnect-and-end-the-addre.md) the use of a reset link. The code step completes a password sign-in, but it checks a code, not a password, and none of these ADRs names it. ADR 0057 §3 leaves any further exception to a new ADR, and ADR 0065 §3 repeats that for a check of a password anywhere else than the sign-in, the own password change and the own account page; for a code, the general rule of ADR 0057 §3 applies. So the step was built on a reading of ADR 0057 §1 that the maintainer was asked to confirm.

The answer decides two things. If a disconnect stopped a started step, a client that disconnects at the right moment could keep a wrong code from being counted, and the code step would not be bounded by the sign-ins' places. If the steps run on, a sign-in may complete without the browser learning of it.

The maintainer answered on 2026-12-09, with the recommended option:

- **D229**, "When someone types the authenticator code at sign-in, may a database step that has already started run to its end after the browser has disconnected, and share the sign-ins' places in the database pool with their 503 answer when the pool is busy, as the password step does (D199, D217, D219)?": "Yes, the same as for the password step" (research: DECISIONS R51 (D229)). The option said that a short ADR names the code step in ADR 0057, that every wrong code is counted, and that a busy pool answers `503`.

## Decision

### 1. A started step runs to its end

- **What.** ADR 0057 §1 also covers the database steps of the sign-in's code step, `POST /api/admin/auth/totp` (ADR 0006 §4): the lookup of the account that the `__Host-admin_mfa` cookie names, the throttle check, and the check of the code with its record. One that has started runs to its end after the client has disconnected, its commit included. A right code completes the sign-in as if the client were there: its step is stored, the e-mail address's counter removed, and a full session sets `last_login_at` and writes `login`. A wrong or used code is counted as a failed sign-in, with `login_failed`, and `account_locked` when it locks the address.
- **How.** Through `SignInConnections::step`, like the password step. The last of the three steps records either outcome, so that one answer's record never waits for a second place: a wrong code is counted in the step that checked it.
- **Before the start.** A client that disconnects while its request waits for a place starts no further step. It gets no answer, nothing is counted or changed, and its `mfa` cookie still holds for the rest of its five minutes.
- **Every check stays.** The cookie and its account are checked before the throttle, and the throttle before the code (ADR 0006 §4, ADR 0023 §3). This ADR changes only what a disconnect and a busy pool do.
- **Not covered.** A code checked anywhere else than at the sign-in's code step is not covered by this ADR: ADR 0065 decides the checks of the own account page.
- **Both bodies of the route.** ADR 0006 §4 gives `POST /api/admin/auth/totp` the code of the authenticator app or, in its place, one of the account's recovery codes (`{code}` or `{recovery_code}`; §6, "Recovery codes"), and ADR 0023 §3 throttles both. The steps that "What" names are the route's whichever body it holds. This bullet is an editorial clarification under [ADR 0001](0001-record-architecture-decisions.md) §6: this section names the route, which has both bodies.

### 2. No connection in time is `503 server_busy`

ADR 0057 §2 also covers the code step: without a place or a database connection in time, each of its three steps answers `503 server_busy` with `Retry-After`, the same for a right code and a wrong one, and that step counts and changes nothing. The `mfa` cookie stays, so the code can be sent again.

### 3. What this amends

| Amended text of ADR 0057, as ADR 0060 §3, ADR 0065 §3 and ADR 0066 §5 give it | Change |
|---|---|
| §1, "What": "A database step of a password sign-in (browser or script) or of an own password change", with ADR 0060's own e-mail address change, ADR 0065's every check of the current password on the own account page and ADR 0066's use of a one-time reset link | The code step of a two-factor sign-in as well. |
| §2: "A sign-in or own password change that gets no place or no database connection in time", with the same additions | The code step of a two-factor sign-in as well. |

Everything else in ADR 0057, ADR 0060, ADR 0065 and ADR 0066 holds, the rule of ADR 0057 §3 that a further exception needs its own ADR (as ADR 0065 §3 repeats it) included.

## Consequences

- Positive: one rule for both steps of a sign-in, the password and the code, and the number of places bounds the code step too, also when clients disconnect. Once the step that checks a wrong code has started, a disconnect does not keep the code from being counted, and a request dropped before that step has had no code checked, so disconnecting at the right moment does not make guessing codes cheaper.
- Negative: after a disconnect, a sign-in may complete at the code step without the browser showing it: `last_login_at` and the `login` entry record a sign-in whose session cookie never arrived. The person signs in again, with a new code: the one that was used is refused (ADR 0006 §6, "Replay").
- Neutral: a busy pool gives the code step the same `503 server_busy` as the password step, not a general server error.
- Follow-up work: none.
- What must be true in code and tests:
  - a right code whose request is dropped while it waits for the account's row still signs in, with its step stored, the `login` entry written and the e-mail address's counter removed, and the same code is refused afterwards;
  - a wrong code whose request is dropped while it is being counted is still counted, and can lock the address;
  - a request dropped while it waits for a place runs nothing, for a right code and a wrong one;
  - without a place in time for any of its three steps (the account's lookup, the throttle check, the code's check), and without a database connection for the account's lookup, the code step answers `503 server_busy` with `Retry-After`, for a right code and a wrong one; nothing is counted or changed, and the same `mfa` cookie and code sign in once the place or the connection is free again.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| No: a disconnect stops the step, and a busy pool gives a general error | research: DECISIONS R51 (D229) | Not chosen: "Yes, the same as for the password step". A client that disconnects at the right moment could keep a wrong code from being counted, and the code step would not be bounded by the sign-ins' places. |

## References

- research: DECISIONS R45 (D198, D199), R47 (D203), R49 (D217), R50 (D219), R51 (D229)
- Amends: [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1, §2, as ADR 0060, ADR 0065 and ADR 0066 give them
- Related: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §4, §6; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; [ADR 0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md); [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md); [ADR 0066](0066-reset-link-steps-that-outlive-a-disconnect-and-end-the-addre.md); [parity.md](../parity.md) AUTH-01, AUTH-03, NEW-09
