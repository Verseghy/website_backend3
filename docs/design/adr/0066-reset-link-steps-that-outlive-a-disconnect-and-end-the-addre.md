# 0066. Reset link steps that outlive a disconnect and end the address lock

- Status: Amended by [0070](0070-temporary-passwords-checked-at-sign-in-and-ending-the-lock.md) (2026-12-10)
- Decision questions: none: records the maintainer's answers of 2026-12-09 to items D219, D220 and D221 of the third decision register (research: DECISIONS R50 (D219, D220, D221)), on the use of a one-time reset link. It amends [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1 and §2, as [ADR 0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md) §3 and [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md) §3 give them, and the "Per account" row of [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3.

## Context

A person who got a one-time reset link sets a new password with it at `POST /api/admin/auth/reset-password`, without a session ([ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §5, as [ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md) amends it). The use goes through the sign-in throttle of ADR 0023 §3, on a counter of the link and on the client address, and hashes the new password under the sign-ins' permits. Like a sign-in, it uses the database twice: the throttle check with the lookup of the link before the hash, and the record of the outcome after it, which is either the new password with the link marked used, or the counted refusal.

[ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1 lets a started database step run to its end after a disconnect for a sign-in and an own password change, ADR 0060 adds the own e-mail address change, and [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md) every check of the current password on the own account page. ADR 0057 §3 leaves any further exception to a new ADR, and ADR 0065 §3 repeats it for a check of a password anywhere else than the sign-in, the own password change and the own account page. The reset page is none of these, so the use of a reset link was built with its statements on the request: a disconnect stopped them and the database rolled them back, a busy pool answered the ordinary `500`, and its statements were not bounded by the sign-ins' places in the pool.

Two more things were open:

- **The lock of the address.** After 5 consecutive failed sign-ins an e-mail address is locked for 1 minute, and each failure after a lock has expired doubles the next lock, up to 15 minutes (ADR 0023 §3). A person who has forgotten their password has often tried several. The link counts on a counter of its own, so its use left the lock of the address running.
- **Refused links.** A link that is unknown, used, expired, voided, or refused because its account or its issuer changed is counted, but writes no activity entry. [ADR 0050](0050-account-locked-entries-for-known-accounts-only.md) §4 keeps failures other than those of a live account's sign-in in the throttle's storage and the metrics only, and no ADR named reset links.

The maintainer answered on 2026-12-09, each time with the recommended option:

- **D219**, "When somebody sets a new password with a reset link, may a database step that has already started run to its end after the browser has disconnected, as for the sign-in and the own account page (D199, D203, D217)?": "Yes, the same as for the sign-in" (research: DECISIONS R50 (D219)).
- **D220**, "When somebody tries a reset link that is used up, expired, replaced by a newer one, or no longer allowed, should the activity log show it?": "No, as built" (research: DECISIONS R50 (D220)).
- **D221**, "Somebody who forgot their password tried several wrong ones, so sign-ins with their address are locked for up to 15 minutes. If they then set a new password with a reset link, should the lock end at once?": "Yes, end the lock" (research: DECISIONS R50 (D221)). The chosen option adds: "Locks on their network address stay."

## Decision

### 1. A started step runs to its end

- **What.** ADR 0057 §1 also covers the database steps of the use of a reset link: one that has started runs to its end after the client has disconnected, its commit included. The new password is set, the link used, the account's sessions ended and `password_changed` written; or the refused link is counted.
- **How.** Through `SignInConnections::step`, like the sign-in, the own password change and the password checks of the own account page, in two steps: the throttle check with the lookup of the link, and one step that records the outcome, so that one answer's record never waits for a second place. For a link that is not open, that second step counts the failure, with no hash before it.
- **Before the start.** A client that disconnects while its request waits for a place, or while its new password is being hashed, starts no further step. It gets no answer, nothing is counted or changed, and the link still works.
- **Every check stays.** The throttle comes before any hash, the link is judged open at the instant its request came in, on the app clock, and the rule of ADR 0062 is asked again with the grants that the issuer and the account hold at the use (research: DECISIONS R49 (D215, D216)).

### 2. No connection in time is `503 server_busy`

ADR 0057 §2 also covers the use of a reset link: without a place or a database connection in time it answers `503 server_busy` with `Retry-After`, the same for an open link and for one that is not open, and that step counts and changes nothing. The link stays usable.

### 3. A used link ends the lock on its account's e-mail address

- **What.** The transaction that sets the new password also removes the throttle counter of the account's e-mail address, as the account stores it then. A running lock ends, and the failures before it are forgotten, as after a successful sign-in. Every spelling of the address that finds the account shares that counter (ADR 0023 §3), so the lock ends for all of them.
- **Only with the new password.** A link that is refused, and a use that fails and rolls back, end nothing.
- **Client addresses.** The failures counted per client address, for IPv6 per /64 network (ADR 0050 §3), stay: a client whose window is full still waits, also the one that used the link.
- **Never a wait.** The counter is removed only when no other transaction holds its row at that moment, and the use never waits for it. The use holds the account's row by then, and a sign-in that records its outcome locks the counter before the account's row, so a wait could deadlock the two. A sign-in on the same address that records its outcome at that very moment therefore leaves the counter as it writes it.
- **Entries.** `password_changed` records the use. No `account_unlocked` entry is written: that action stays the unlock by an `edit users` holder of ADR 0023 §3.

### 4. A link that cannot be used writes no activity entry

As built: a reset link that is unknown, used, expired, voided, or refused because its account or its issuer changed writes no activity entry, also when it names a live account. It is counted on the link's counter and on the client address, and in the sign-in metrics. This is how ADR 0050 §4 reads for reset links: such a failure is one of the "Other failures and locks", which "are kept only in the throttle's own storage and counted in the metrics". A link has 256 random bits and cannot be guessed, so these attempts are mostly old links clicked again. This section amends nothing.

### 5. What this amends

| Amended text | Change |
|---|---|
| ADR 0057 §1, "What", as ADR 0060 §3 and ADR 0065 §3 give it: "A database step of a password sign-in (browser or script) or of an own password change", with ADR 0060's own e-mail address change and ADR 0065's every check of the current password on the own account page | The use of a one-time reset link as well. |
| ADR 0057 §2, as ADR 0060 §3 and ADR 0065 §3 give it: "A sign-in or own password change that gets no place or no database connection in time", with ADR 0060's own e-mail address change and ADR 0065's every check of the current password on the own account page | The use of a one-time reset link as well. |
| ADR 0023 §3, Per account: "A success resets the counter." | So does the use of a reset link for the account that has the address (section 3). Client addresses keep their failures. |

Everything else in ADR 0057, ADR 0060, ADR 0065 and ADR 0023 holds, the rule of ADR 0057 §3 that a further exception needs its own ADR (as ADR 0065 §3 repeats it) and the Audit row of ADR 0023 §3 as ADR 0050 §4 gives it included.

## Consequences

- Positive: one rule for every password check that exists, and the number of places bounds the reset links too, also when clients disconnect. A flood of made-up tokens takes no more of the pool than the sign-ins' places.
- Positive: after a reset, the person signs in with the new password at once.
- Negative: after a disconnect, the new password may be set and the link used without the browser showing it. The person then signs in with the new password.
- Negative: whoever holds an open link for an account can end the lock on its address. That is the account's owner, or the issuer, who could set the password with the link anyway (ADR 0062).
- Neutral: refused links stay out of the activity log; the throttle and the metrics count them.
- Follow-up work: none.
- What must be true in code and tests:
  - a request dropped while its use of a link waits for the account's row still sets the password and uses the link, with its entry, and the new password signs in;
  - a request dropped while its refused link is being counted is still counted, and can lock the link;
  - a request dropped while its password is being hashed changes and counts nothing, and the link still works;
  - without a place in time, the throttle check, the step that uses the link and the count of a link that is not open answer `503 server_busy`, and nothing is counted or changed;
  - an address that failed sign-ins locked, in any spelling, signs in with the new password right after the use, while a refused or failed use leaves the lock, and a client address whose window is full still waits;
  - the removal of the address's counter commits or rolls back with the new password, keeps the client's failures and never waits for a row that another transaction holds;
  - a link that cannot be used writes no activity entry.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Keep it as built: a disconnect stops the step | research: DECISIONS R50 (D219) | Not chosen: "Yes, the same as for the sign-in". It needs a second rule, a busy database answers with a general error, and the reset links are not bounded by the sign-ins' places. |
| A refused link as a failed sign-in of its account | research: DECISIONS R50 (D220) | Not chosen: "No, as built". A link cannot be guessed, so the entries would mostly show old links clicked again. |
| Keep the lock until it runs out | research: DECISIONS R50 (D221) | Not chosen: "Yes, end the lock". The link already proves that the person may set the password, and a wait of up to 15 minutes after a reset only confuses them. |
| Wait for the counter's row | not offered; considered while writing this ADR | The use and a sign-in on the same address could deadlock (section 3). |

## References

- research: DECISIONS R45 (D198, D199), R47 (D203), R49 (D215, D216, D217), R50 (D219, D220, D221)
- Amends: [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1, §2, as ADR 0060 and ADR 0065 give them; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3
- Related: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §5; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3; [ADR 0050](0050-account-locked-entries-for-known-accounts-only.md) §3, §4; [ADR 0060](0060-own-e-mail-change-steps-that-outlive-a-disconnect.md); [ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md); [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md); [parity.md](../parity.md) AUTH-05, AUTH-09
