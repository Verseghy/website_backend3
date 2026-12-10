# 0065. Own account password check steps that outlive a disconnect

- Status: Amended by [0069](0069-the-current-password-to-turn-two-factor-sign-in-on.md) (2026-12-09)
- Decision questions: none: records the maintainer's answer of 2026-12-09 to item D217 of the third decision register (research: DECISIONS R49 (D217)), on the password checks of the own account page whose client disconnects. It amends [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1 and §2, which [ADR 0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md) amended before.

## Context

The own account page, „Fiókom”, asks for the current password more than once. A new e-mail address needs it (ADR 0006 §7), and so does turning two-factor sign-in off (ADR 0006 §6, "Turning it off"), which also needs a current code. Generating new recovery codes will need the password and a current code too (§6, "Recovery codes"). Each of these checks goes through the sign-in throttle as the own password change does (ADR 0023 §3): a step in the database before the password check, the throttle check, and a step after it, which records the outcome.

[ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1 lets a started step run to its end after a disconnect for a sign-in and an own password change, [ADR 0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md) adds the own e-mail address change, and both ask for a new ADR for any further check. Turning two-factor off was therefore planned to wait for this answer, so that it is built the right way at once.

The maintainer answered on 2026-12-09, with the recommended option:

- **D217**, "Turning off two-factor sign-in and getting new recovery codes will ask for the password. May a database step of these that has already started run to its end after the browser has disconnected, as for the password and e-mail changes (D199, D203)?": "Yes, the same as for the other two" (research: DECISIONS R49 (D217)). The option said that a short ADR covers every password check on the own account page, so that the question does not come back, and that every wrong password is counted.

## Decision

### 1. A started step runs to its end

- **What.** ADR 0057 §1 also covers the database steps of every check of the current password on the own account page: one that has started runs to its end after the client has disconnected, its commit included, whatever it records. That is the counted failure or the change. Today the checks are the own e-mail address change (already ADR 0060's) and turning two-factor sign-in off; later checks on the page, such as new recovery codes, are covered without another ADR.
- **What a step counts.** This ADR does not decide what counts as a failure. A wrong current password counts as a failed sign-in (research: DECISIONS R43 (D192)). When the same request also checks a code, as turning two-factor off does, a wrong code counts too, because the sign-in throttle covers every step that checks a secret ([ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3). Its count is part of the same started step, so it outlives a disconnect as well.
- **How.** Through `SignInConnections::step`, like the sign-in and the own password change.
- **Before the start.** A client that disconnects while its request waits for a place, or while its password is being checked, starts no further step. It gets no answer, and nothing is counted or changed.
- **Not covered.** A request of the page that checks no password, such as saving the name, takes no place. A disconnect stops it, and the database rolls it back (ADR 0016 §3). Today starting a two-factor set-up and confirming it with its first code check no password either.

### 2. No connection in time is `503 server_busy`

ADR 0057 §2 also covers these checks: without a place or a database connection in time the request answers `503 server_busy` with `Retry-After`, and that step counts and changes nothing.

### 3. What this amends

| Amended text of ADR 0057, as ADR 0060 gives it | Change |
|---|---|
| §1, "What": "A database step of a password sign-in (browser or script) or of an own password change", with ADR 0060's own e-mail address change | Every check of the current password on the own account page as well. |
| §2: "A sign-in or own password change that gets no place or no database connection in time", with ADR 0060's own e-mail address change | Every check of the current password on the own account page as well. |

Everything else in ADR 0057 and ADR 0060 holds. A check of a password anywhere else than the sign-in, the own password change and the own account page still needs an ADR of its own before its steps may run on after a disconnect.

## Consequences

- Positive: one rule for every password check of the own account, and the number of places bounds all of them, also when clients disconnect. A signed-in person cannot keep a counted failure from being recorded by disconnecting at the right moment, whether a password or, under ADR 0023 §3, a code failed.
- Negative: two-factor sign-in can be turned off without the browser learning of it. Every session of the account has ended then, the one that asked included, so the next request asks for a sign-in; the account page shows the state after it.
- Follow-up work: the recovery codes (ADR 0006 §6) use the same steps when they come.
- What must be true in code and tests:
  - a turn-off dropped while it is being written still turns two-factor off, with its entry and the cleared throttle counter;
  - a turn-off dropped while its wrong password is being counted is still counted, and can lock the address;
  - a turn-off with the right password and a wrong code, dropped while the code is being counted, is still counted, and can lock the address;
  - a turn-off dropped during the password check counts and changes nothing;
  - a confirmation of a set-up ends with its request.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| No: a disconnect stops the step and nothing changes | research: DECISIONS R49 (D217) | Not chosen: "Yes, the same as for the other two". A signed-in person who disconnects at the right moment could keep a wrong password from being counted. |

## References

- research: DECISIONS R45 (D198, D199), R47 (D203), R49 (D217)
- Amends: [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1, §2
- Related: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6, §7; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; [ADR 0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md); [parity.md](../parity.md) AUTH-07, NEW-09
