# 0061. A different password in a forced password change

- Status: Accepted (2026-12-08)
- Decision questions: none: records the maintainer's answers of 2026-12-08 to items D206 and D207 of the third decision register (research: DECISIONS R48 (D206, D207)), on the new password of a forced change and on a temporary password that expires during it. It amends [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6 and settles a reading of its §5.

## Context

[ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §4 gives an account that has to change its password only a `password_change` session. There are three reasons for it: `must_change_password` is set, the password is a temporary one (§5), or it is a legacy password shorter than 12 characters (§6).

ADR 0006 left two points open:

- Its only rule for a new password is the length, 12 to 128 characters (§6). So a temporary password could be "changed" to itself, and the admin who issued it would still know it.
- It gives a temporary password an expiry (§5), but does not say what happens to a session that was opened before it.

The maintainer answered on 2026-12-08, both times with the recommended option:

- **D206**, "When somebody has to replace a temporary password, may the new password be the same one again?": "No, it must be a different one" (research: DECISIONS R48 (D206)). The chosen option is about the password that was just used to sign in, so it covers every forced change, not only a temporary password.
- **D207**, "Somebody signs in with a temporary password just before it expires. May they still finish the password change afterwards?": "Yes, as built" (research: DECISIONS R48 (D207)).

## Decision

### 1. A forced change needs a different password

- **What.** With a `password_change` session, whatever the reason for it, `POST /api/admin/auth/change-password` refuses a new password that is the current one again: `422 password.unchanged` on the field `new_password`. The admin shows the Hungarian message at that input.
- **What counts as the same.** The two typed passwords are compared after NFC normalisation, as §6 of ADR 0006 counts their length. A sign-in takes a password only as typed, so this refuses every password that a sign-in would take for the current one, and also the same text with its accents typed another way. Nothing else is compared: a password that differs in one letter or in case is a different one.
- **The order.** First the length of the new password, which needs no knowledge of the account, as in every password change. Then the sign-in throttle and the current password. Then the comparison. So only somebody who knows the current password gets this answer; a wrong one gets the same counted `401` whatever the new password is.
- **The refusal changes nothing.** It counts no failed attempt, keeps the throttle counter as it was, writes no activity entry and keeps the session. It is given only after the throttle was read again: an address that other attempts locked meanwhile answers `429`, and where no failure can be counted the answer is the same `500` as for a wrong password.
- **The cost.** The refused password is not hashed. A right and a wrong current password cost the same here too.

The own password change of a full `admin` session stays as it was: only the length counts. There is no password history.

### 2. A session opened in time may finish the change

The expiry of a temporary password is a rule of the sign-in. A `password_change` session that was opened before it may still set the new password afterwards. Nothing extends such a session, so this ends at most one session lifetime (`auth.jwt.expiration`, 2 hours) after the expiry. Until then the session can do nothing but change the password, read `auth/me` and sign out.

### 3. What this amends

| Text of ADR 0006 | Change |
|---|---|
| §6, "Password rule": "One rule applies on every path that sets a password" | Still the one rule of every path. A forced change also needs a password other than the current one (section 1). |
| §5, the temporary password's expiry | Unchanged; section 2 is its reading for a session that is already open. |

Everything else in ADR 0006 holds.

## Consequences

- Positive: after a forced change the admin who issued a temporary password no longer knows the account's password.
- Negative: somebody whose password is long enough but must change cannot keep it. A small change of it is accepted.
- Follow-up work: none.
- What must be true in code and tests:
  - every reason for a forced change refuses the same password again; a legacy password shorter than 12 characters already fails the length;
  - a wrong current password answers `401 invalid_credentials` and counts, also when the new password is the same or is the real one;
  - the refusal leaves the account, the throttle counter, the activity log and the session as they were;
  - an attempt whose address was locked meanwhile, or that cannot be counted, never answers `password.unchanged`;
  - a full session may set its own password again;
  - an expired temporary password opens no session, and a session opened before that still changes it.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Only the length counts, also in a forced change | research: DECISIONS R48 (D206) | Not chosen: "No, it must be a different one". The change exists so that only the owner knows the password. |
| The expiry is final, also for an open session | research: DECISIONS R48 (D207) | Not chosen: "Yes, as built". The person proved in time that they know the password, and a refusal would only make work for the admin. |
| Verify the new password against the stored hash | not offered; considered while writing this ADR | It costs another hash and finds nothing more: the sign-in before a forced change has stored an Argon2id hash of the typed password. |

## References

- research: DECISIONS R48 (D206, D207)
- Amends: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6
- Related: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5; [ADR 0021](0021-hungarian-only-admin-ui.md) §4; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md); [parity.md](../parity.md) AUTH-05, AUTH-09
