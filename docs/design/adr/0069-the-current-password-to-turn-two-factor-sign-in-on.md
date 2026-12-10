# 0069. The current password to turn two-factor sign-in on

- Status: Accepted (2026-12-09)
- Decision questions: none: records the maintainer's answer of 2026-12-09 to item D228 of the third decision register (research: DECISIONS R51 (D228)), on the password when two-factor sign-in is turned on, and the answer of the same day to D227, which keeps a wrong first code uncounted as built (research: DECISIONS R51 (D227)). It amends the "Enrolment" row of [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6 and, for the confirmation of a set-up, §1 and the "What must be true in code and tests" of [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md).

## Context

Every account can turn two-factor sign-in on from its own account page, „Fiókom” ([ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6). `POST /api/admin/account/totp/start` makes a new secret and shows it once, as a QR code and as text. `POST /api/admin/account/totp/confirm` turns two-factor on once one code of that secret is valid: "two-factor turns on only after the user confirms one valid code" ("Enrolment"). Turning it off needs the password and a current code ("Turning it off"), and the own password change (§6) and a new e-mail address (§7) need the password too. Each of these password checks goes through the sign-in throttle ([ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3), and their database steps run to their end after a disconnect ([ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md)).

Whoever holds a session can start a set-up and read its secret. If the session and one code were enough to turn two-factor on, somebody with a stolen session cookie could add an authenticator of their own. Turning it on ends every other session of the account (§2), and once the sign-in asks for the code, the owner would sign in again only after an `edit users` holder had reset two-factor (§6, "Lost device and lost codes").

The maintainer answered on 2026-12-09, both times with the recommended option:

- **D228**, "Should turning two-factor on also ask for the current password, as changing the password, the e-mail address or turning two-factor off already do?": "Yes, ask for it" (research: DECISIONS R51 (D228)). The question said that the set-up then asks for the password through the same throttle as the other changes on „Fiókom”, and that ADR 0065 already covers how such a check is counted.
- **D227**, "During two-factor set-up, should a wrong first code from the new authenticator be left off the sign-in throttle (the counter that locks an account after too many failed attempts)?": "Yes, as built" (research: DECISIONS R51 (D227)).

## Decision

### 1. The confirmation takes the current password

- **What.** `POST /api/admin/account/totp/confirm` reads `{"current_password": ..., "code": ...}`, the members of a turn-off. Two-factor sign-in turns on only with the account's full session, its current password and one valid code of the secret that the last start stored.
- **Where.** On the confirmation, together with the code, and not on the start. That is the request that changes what protects the account, and the turn-off and the own e-mail address change ask for the password on theirs too. The start changes nothing that protects the account: it ends no session, writes no entry, and the next start replaces its secret. A password checked on the start would have to be carried to the confirmation between two requests, as state of its own, while on the confirmation a stolen session confirms no secret without the password.
- **The check.** The password goes through the own account page's check exactly as a turn-off's does (ADR 0065): the sign-in throttle of ADR 0023 §3 on the counter of the account's e-mail address and on the client address, before any hash; the same hashing permits; `429 too_many_attempts` for a locked address, `503 server_busy` when no permit or place is free in time, and `401 invalid_credentials` on `current_password` for a wrong password, counted as a failed sign-in, with `login_failed` (and `account_locked` when it locks the address) and the system as their actor (research: DECISIONS R43 (D192)).
- **The order.** First the body and its fields: `422 field_required` on `current_password` for an empty password, then the format of the code. Then the state that the session saw: `409 totp.already_enabled`, or `409 totp.not_started` when no set-up was started. Nothing is hashed or counted for these. Then the throttle and the password, and then, on the account's locked row, the state again and the code.
- **A wrong password keeps the set-up.** It changes nothing but the count, so the stored secret stays: the authenticator that has read it confirms it with the right password, and no new start is needed. The admin shows the message at the password's input and keeps the key on the page.
- **The right password.** With a valid code, the transaction that turns two-factor on also removes the throttle counter of the account's address, as a successful sign-in does. When the code is wrong, or the locked row refuses (`409`, or `401 unauthorized` for a session that ended meanwhile), nothing changes, and the counter stays as it was.
- **The entry.** `totp_enabled` is written as before ([ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5): the account as its actor and its record, with the client address, and no revision.

### 2. A wrong first code stays uncounted

As built, and as D227 answered: a code that is not one of the new secret's current codes answers `422 totp.code_wrong` on `code` and is no failed attempt, also after a right password. Whoever holds the session and the password can start a set-up and read its secret, so counting its codes would protect nothing: the code only shows that the app has read the secret. A wrong or used code of a turn-off is still counted (ADR 0023 §3, ADR 0065 §1).

### 3. Its steps outlive a disconnect

ADR 0065 §1 covers every check of the current password on the own account page, later ones included, so the confirmation's steps follow it from now on: the throttle check, the count of a wrong password and the step that turns two-factor on run through `SignInConnections::step`; a step that has started runs to its end after the client has disconnected, its commit included; and without a place or a database connection in time the request answers `503 server_busy` with `Retry-After` (ADR 0065 §2). A client that disconnects while its request waits for a place, or while its password is being checked, starts no further step: nothing is counted or changed. A started step whose code is wrong rolls back, and counts nothing.

### 4. What this amends

| Amended text | Change |
|---|---|
| ADR 0006 §6, "Two-factor (TOTP)", Enrolment: "two-factor turns on only after the user confirms one valid code" | Two-factor turns on only with the account's session, its current password and one valid code (section 1). |
| ADR 0065 §1, "Not covered": "Today starting a two-factor set-up and confirming it with its first code check no password either." | Starting a set-up checks no password; confirming it does, and is covered (section 3). |
| ADR 0065, "What must be true in code and tests": "a confirmation of a set-up ends with its request." | A confirmation dropped while it is being written still turns two-factor on, and one dropped while its wrong password is being counted is still counted (section 3). |

Everything else in ADR 0006 and ADR 0065 holds, the turn-off and the start included.

## Consequences

- Positive: a stolen session alone cannot add an authenticator and keep the owner out; every change on „Fiókom” that protects the account asks for the password.
- Negative: the set-up has one more input, and somebody who has forgotten the password turns two-factor on only after a reset link or a temporary password (ADR 0006 §5).
- Neutral: the start still needs the session only. A stolen session can replace a set-up that waits for its code, which the owner's next start replaces again; nothing that protects the account changes then.
- Follow-up work: none.
- What must be true in code and tests:
  - the right password and a valid code turn two-factor on, with the `totp_enabled` entry as before, the throttle counter removed and every other session ended;
  - a wrong password answers `401 invalid_credentials` on `current_password`, is counted with a failed sign-in's entries, and keeps the stored secret, whose code then confirms with the right password;
  - an empty password answers `422 field_required` on `current_password`, and a body without it `422 invalid_body`, with nothing hashed or counted;
  - a wrong code after a right password answers `422 totp.code_wrong`, counts nothing and keeps the counter as it was;
  - a locked address answers `429 too_many_attempts` before any hash, and a busy server `503 server_busy`, with nothing counted or changed; a right password whose address other attempts locked while it was being checked answers `429 too_many_attempts` too, whatever the code, so that no code's refusal tells one of many guesses sent at once that it was right, and nothing changes;
  - a confirmation dropped while it is being written still turns two-factor on, one dropped while its wrong password is being counted is still counted, and one dropped during the password check counts and changes nothing;
  - the admin's set-up has a password input, shows a wrong password there and keeps the key, and the E2E test of the set-up types the password.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| No password: the session and one valid code, as built | research: DECISIONS R51 (D228) | Not chosen: "Yes, ask for it". A stolen session could add its own authenticator and keep the owner out. |
| The password on the start | section 1 | The start changes nothing that protects the account, and the checked password would have to be carried to the confirmation between two requests; the turn-off and the own e-mail address change ask for it on the request that makes the change. |
| A wrong first code counted like a wrong password | research: DECISIONS R51 (D227) | Not chosen: "Yes, as built". The session holder has the secret, so counting the code protects nothing. |

## References

- research: DECISIONS R43 (D192), R49 (D217), R51 (D227, D228)
- Amends: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6; [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md) §1 and its "What must be true in code and tests"
- Related: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md); [parity.md](../parity.md) AUTH-07, NEW-09
