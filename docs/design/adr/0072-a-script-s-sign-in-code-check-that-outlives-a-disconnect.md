# 0072. A script's sign-in code check that outlives a disconnect

- Status: Accepted (2026-12-10)
- Decision questions: none: records the maintainer's answer of 2026-12-10 to item D239 of the third decision register (research: DECISIONS R54 (D239)), on the check of the TOTP code that a script sends with its password when the script's client disconnects. It amends [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1, as [ADR 0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md) §3, [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md) §3, [ADR 0066](0066-reset-link-steps-that-outlive-a-disconnect-and-end-the-addre.md) §5 and [ADR 0067](0067-two-factor-sign-in-code-steps-that-outlive-a-disconnect.md) §3 give it, and the "Not covered" bullet of ADR 0067 §1.

## Context

| Fact | Source |
|---|---|
| A script signs in at `POST /api/admin/auth/token` with the e-mail address, the password and, when the account has two-factor sign-in on, the code of its authenticator app, all in one request. It gets the Bearer token of a full `admin` session, or `403 password_change_required` when the password must change first. | [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §3 |
| A script's sign-in uses the database in two steps, both through `SignInConnections::step`: the throttle check with the account's lookup before the password is hashed, and the record of the outcome after it. | ADR 0057, Context and §1 |
| For an account with two-factor on, the code is checked in the second step, on the transaction that records the password step and removes the e-mail address's throttle counter. A right code stores its step on the locked row against replay (ADR 0006 §6), and a full session sets `last_login_at` and writes `login`. A wrong or used code rolls that transaction back and is counted as a failed sign-in in the same step. A missing code opens no such transaction: the sign-in is counted as a failed one in that step, like a wrong password. The check adds no step of its own. | `users::ActiveModel::record_sign_in_with_code`, `controllers::admin::auth` (`Attempt::record`) |
| ADR 0057 §1 lets a started step of "a password sign-in (browser or script)" run to its end after the client has disconnected. | ADR 0057 §1 |
| ADR 0067 §1 does the same for the browser's code step, `POST /api/admin/auth/totp`, and says: "A code checked anywhere else than at the sign-in's code step is not covered by this ADR". ADR 0057 §3 leaves any further exception to a new ADR. | ADR 0067 §1, ADR 0057 §3 |

So the step that records a script's sign-in was covered as a step of a password sign-in, while the code check inside it was named by neither ADR. The check was built on the reading that ADR 0057 §1 covers it, and the maintainer was asked to confirm that reading.

The maintainer answered on 2026-12-10, with the recommended option:

- **D239**, "Should the code check of the scripts' sign-in also run to its end after a disconnect, like the browser's code step?": "Yes, the same as for the browser's code step" (research: DECISIONS R54 (D239)). The option said that a short ADR names the scripts' code check, as ADR 0067 named the browser's.

## Decision

### 1. The code check runs to its end with the record

- **What.** ADR 0057 §1 also covers the check of the TOTP code that a script's sign-in sends with its password (`POST /api/admin/auth/token`, ADR 0006 §3). The code is checked inside the step that records the script's sign-in, which already runs to its end after the client has disconnected, its commit included. A right code still signs in as if the client were there: its step is stored, the e-mail address's counter removed, `last_login_at` set and `login` written, or, when the password must change first, the due change stored with the code's step. A wrong or used code that was checked is still counted as a failed sign-in, with `login_failed`, and `account_locked` when the failure locks the address.
- **No step of its own.** The check adds no database step. It runs in the step that records the sign-in, through `SignInConnections::step`, so one answer's record never waits for a second place, and a wrong code is counted in the step that checked it.
- **Before the start.** As ADR 0057 §1 has it, a client that disconnects while its request waits for the record step's place leaves the queue: no code is checked, and nothing is recorded or counted.
- **Every check stays.** The throttle comes before the password, and the password before the code (ADR 0006 §3, ADR 0023 §3). This ADR changes only what a disconnect does to the check of a script's code.
- **Not covered.** A code checked anywhere else than at the sign-in's code step (ADR 0067) or in the step that records a script's sign-in (this ADR) is still not covered: ADR 0065 decides the checks of the own account page, and any other check needs its own ADR (ADR 0057 §3).

### 2. No place in time is still `503 server_busy`

ADR 0057 §2 already covers the step that records a script's sign-in, and this ADR changes nothing there. Without a place or a database connection in time for that step, the answer is `503 server_busy` with `Retry-After`, the same for a right code and a wrong one. No code is checked, nothing is counted or changed, and the code stays unused, so the script can send it again while it is current.

### 3. What this amends

| Amended text | Change |
|---|---|
| ADR 0057 §1, "What": "A database step of a password sign-in (browser or script) or of an own password change", with the additions of ADR 0060 §3, ADR 0065 §3, ADR 0066 §5 and ADR 0067 §3 | Names the check of the TOTP code that a script's sign-in sends with its password, which runs inside the step that records that sign-in. |
| ADR 0067 §1, "Not covered": "A code checked anywhere else than at the sign-in's code step is not covered by this ADR: ADR 0065 decides the checks of the own account page." | A code checked in the step that records a script's sign-in is covered as well, by this ADR. |

Everything else in ADR 0057, ADR 0060, ADR 0065, ADR 0066 and ADR 0067 holds, the rule of ADR 0057 §3 that a further exception needs its own ADR included.

## Consequences

- Positive: one rule for every check of a sign-in's code, the browser's and the script's, as for the password checks. Once the step that checks a wrong code has started, a disconnect does not keep the code from being counted, so disconnecting at the right moment does not make guessing codes cheaper at `/auth/token` either.
- Negative: after a disconnect, a script's sign-in may complete without the script receiving its token: `last_login_at` and the `login` entry record a sign-in whose token never arrived, and the code is used. The script signs in again with a new code; the used one is refused (ADR 0006 §6, "Replay").
- Neutral: the code check adds no step, so the sign-ins' places bound the scripts' sign-ins as before, and a busy pool gives them the `503` of ADR 0057 §2.
- Follow-up work: none.
- What must be true in code and tests:
  - a right code whose request is dropped while the record step waits for the account's row still signs in, with its step stored, the `login` entry written and the e-mail address's counter removed, and the same code is refused afterwards;
  - a wrong code whose request is dropped while its failure is being counted is still counted, and can lock the address;
  - without a place in time for the record step, the answer is `503 server_busy` with `Retry-After`, for a right code and a wrong one; nothing is counted or changed, and the same code signs in once a place is free again.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| No: the code check stops with the request, in a step that ends when the client disconnects | research: DECISIONS R54 (D239) | Not chosen: "Yes, the same as for the browser's code step". A client that disconnects at the right moment could keep a wrong code from being counted, and the check would need a database step of its own beside the record. |

## References

- research: DECISIONS R45 (D199), R51 (D229), R54 (D239)
- Amends: [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1, as ADR 0060, ADR 0065, ADR 0066 and ADR 0067 give it; [ADR 0067](0067-two-factor-sign-in-code-steps-that-outlive-a-disconnect.md) §1
- Related: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §3, §6; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; [ADR 0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md); [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md); [ADR 0066](0066-reset-link-steps-that-outlive-a-disconnect-and-end-the-addre.md); [parity.md](../parity.md) AUTH-01, NEW-09
