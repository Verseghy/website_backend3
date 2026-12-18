# 0057. Sign-in database steps that outlive a disconnect

- Status: Amended by [0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md) (2026-12-08), by [0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md), [0066](0066-reset-link-steps-that-outlive-a-disconnect-and-end-the-addre.md) and [0067](0067-two-factor-sign-in-code-steps-that-outlive-a-disconnect.md) (2026-12-09) and by [0072](0072-a-script-s-sign-in-code-check-that-outlives-a-disconnect.md) (2026-12-10)
- Decision questions: none: records the maintainer's answers of 2026-12-08 to items D198 and D199 of the third decision register (research: DECISIONS R45 (D198, D199)), on sign-ins that find no free database connection and on database steps that run on after the client has disconnected. It amends [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3.

## Context

A password sign-in and an own password change use the database in two steps: one before the password check, which reads the sign-in throttle and the account, and one after it, which records the outcome. Both steps run under one of a few places, so that the sign-ins leave connections of the pool to the other requests (`src/models/sign_in_connections.rs`).

The limit holds only if a place stays taken for as long as its connection is in use. When a request is dropped in the middle of a statement, its connection is in use until the database has answered the statement and the rollback. So the place has to belong to the work, not to the request, and a step that has started runs to its end when the client disconnects.

ADR 0016 §3 says: "`BackgroundAsync` and `tokio::spawn` are not used outside tests." The step uses neither: it runs on tokio's blocking pool, and the request awaits it. But after a disconnect nobody awaits it, which is the effect that the rule is there to prevent.

The maintainer answered both questions on 2026-12-08, with the recommended options:

- **D199**, "May a database step of a sign-in or own password change that has already started run to its end after the browser has disconnected?": "Yes, and record it as an exception in a short ADR" (research: DECISIONS R45 (D199)).
- **D198**, "May a sign-in or an own password change that gets no database connection in time answer 503 „server_busy”, as you accepted for a busy password check (D183)?": "Yes, the same 503" (research: DECISIONS R45 (D198)).

## Decision

### 1. A started step runs to its end

- **What.** A database step of a password sign-in (browser or script) or of an own password change that has started runs to its end after the client has disconnected, its commit included.
- **How.** Only through `SignInConnections::step`, so there are never more such steps than places.
- **Before the start.** A client that disconnects while its request waits for a place leaves the queue, and nothing runs.
- **End of the process.** PostgreSQL rolls back a step that the end of the process cuts short. It is not retried: the client was promised nothing.

### 2. No connection in time is `503 server_busy`

A sign-in or own password change that gets no place or no database connection in time answers `503 server_busy` with `Retry-After`, as for a password that could not be hashed in time (research: DECISIONS R41 (D183)). The same holds when the database accepts no connection at all. Nothing is counted or recorded then.

### 3. What this amends

| Amended text of ADR 0016 | Change |
|---|---|
| §3: "`BackgroundAsync` and `tokio::spawn` are not used outside tests." | Still holds. The database steps of section 1 are the one accepted exception to its purpose: they may run on with nobody awaiting them. |

Everything else in ADR 0016 holds: work that has to be done later is a job on the Postgres queue. A further exception needs its own ADR. The clippy ban of [ADR 0008](0008-code-layout-a-pure-src-domain-beside-loco-models.md) does not change.

## Consequences

- Positive: the number of sign-ins that use the database at once is bounded, also when clients disconnect.
- Negative: an own password change can succeed without the browser learning of it. The new password is stored and the account's other sessions end, and so does that browser's own session: the person signs in again with the new password.
- Neutral: after a disconnect, a failed sign-in is still counted, and an accepted one is still recorded.
- Follow-up work: none.
- What must be true in code and tests:
  - a request dropped during a step keeps the step's place until the work has ended, and the work commits;
  - a request dropped while it waits for a place runs nothing;
  - a right password, a wrong one and an unknown address get the same `503` when no connection is free, and nothing is counted or recorded.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Stop the step when the client disconnects | research: DECISIONS R45 (D199) | Not chosen. The place would be free before its connection is, so the number of places would bound nothing. |
| Keep the `500` when no connection is free | research: DECISIONS R45 (D198) | Not chosen: "Yes, the same 503". A general server error does not say that trying again soon may help. |

## References

- research: DECISIONS R41 (D183), R45 (D198, D199)
- Amends: [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §4, §6; [ADR 0008](0008-code-layout-a-pure-src-domain-beside-loco-models.md), Enforcement; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; [parity.md](../parity.md) AUTH-03
