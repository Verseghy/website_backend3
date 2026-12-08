# 0060. Own e-mail change steps that outlive a disconnect

- Status: Accepted (2026-12-08)
- Decision questions: none: records the maintainer's answer of 2026-12-08 to item D203 of the third decision register (research: DECISIONS R47 (D203)), on an own e-mail address change whose client disconnects. It amends [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1 and §2.

## Context

A signed-in person changes their own name and e-mail address with `PUT /api/admin/account`. A new address needs the current password, which goes through the sign-in throttle as in an own password change. So the change has the same two database steps, under the same places: the throttle check before the password check, and the record of the outcome after it.

[ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1 lets a started step run to its end after a disconnect for a sign-in and an own password change only, and asks for a new ADR for any further exception. The e-mail change was therefore built with a step of its own kind, which ended with its request.

The maintainer answered on 2026-12-08, with the recommended option:

- **D203**, "May a database step of an own e-mail address change that has already started run to its end after the browser has disconnected, as you allowed for a sign-in and an own password change (D199)?": "Yes, the same as for the password" (research: DECISIONS R47 (D203)).

## Decision

### 1. A started step runs to its end

- **What.** ADR 0057 §1 also covers the database steps of an own e-mail address change: one that has started runs to its end after the client has disconnected, its commit included. The wrong current password is counted, or the new address stored.
- **How.** Through `SignInConnections::step`, like the other two. The separate kind of step is removed.
- **Before the start.** A client that disconnects while its request waits for a place, or while its password is being checked, starts no further step. It gets no answer, and nothing is counted or changed. A sign-in and an own password change do the same.
- **Not covered.** A save that keeps the address checks no password and takes no place. A disconnect stops it, and the database rolls it back.

### 2. No connection in time is `503 server_busy`

ADR 0057 §2 also covers the own e-mail address change: without a place or a database connection in time it answers `503 server_busy` with `Retry-After`, and that step counts and changes nothing.

### 3. What this amends

| Amended text of ADR 0057 | Change |
|---|---|
| §1, "What": "A database step of a password sign-in (browser or script) or of an own password change" | An own e-mail address change as well. |
| §2: "A sign-in or own password change that gets no place or no database connection in time" | An own e-mail address change as well. |

Everything else in ADR 0057 holds, its rule that a further exception needs its own ADR included: the database steps of any other check of a password may run on after a disconnect only once an ADR names that check.

## Consequences

- Positive: one rule for every password check that exists, and the number of places bounds all of them, also when clients disconnect.
- Negative: an own e-mail address change can succeed without the browser learning of it. The session holds, so the page shows the new address after a reload. After a sign-out, only the new address signs in.
- Follow-up work: none.
- What must be true in code and tests:
  - a request dropped while its new address is being saved still stores the address, with its revision and its entry;
  - a request dropped while its wrong password is being counted is still counted, and can lock the address;
  - a request dropped during the password check counts and changes nothing;
  - a save that keeps the address ends with its request.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Keep it as built: a disconnect stops the step | research: DECISIONS R47 (D203) | Not chosen: "Yes, the same as for the password". It needs a second rule and a second kind of step. |

## References

- research: DECISIONS R45 (D198, D199), R47 (D203)
- Amends: [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1, §2
- Related: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §7; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; [parity.md](../parity.md) AUTH-07
